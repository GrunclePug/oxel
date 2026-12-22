//! The ray-traced tier's caster scene (docs/rendering.md): compacted
//! bottom-level acceleration structures for every model level and resident
//! terrain patch (quads only, no skirts), posed solid-only bottom levels for
//! animated bodies, and a single top level anchored to a coarsely snapped `f64`
//! origin, rebuilt every frame from every caster intersecting the conservative
//! swept caster volume. Caps on instances, resident bytes and per-frame build
//! scratch are enforced on the CPU before submission by easing the ring radius
//! smoothly (or shrinking immediately on a hard cap, falling back to cascades
//! when no radius fits). `shaders/rt_world.wgsl` traces the sun's (or moon's)
//! disk against it.

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;

use oxel_core::EntityKey;
use oxel_core::chunk::CHUNK_SIZE;
use oxel_core::glam::{DQuat, DVec2, DVec3, Mat4, Vec3};

use crate::RenderError;
use crate::terrain::{NodeKey, PATCH_SURFACE_VERTICES, QUADRANT_SURFACE_INDICES, TerrainState};

/// The most casters the top level holds.
pub(crate) const CAPACITY: u32 = 16384;
/// Radius (m) within which land receivers take the traced sun term (inside the
/// unmorphed level-0 terrain ring, `MORPH_START * 32 m` = 62.72 m).
pub(crate) const RING: f32 = 60.0;
/// Width (m) of the band at the ring's edge where the traced term hands back
/// to the cascades.
pub(crate) const BAND: f32 = 10.0;
/// How far (m) a sun ray reaches up-light from each receiver.
pub(crate) const REACH: f32 = 120.0;
/// Rays across the sun's disk per texel.
pub(crate) const SUN_RAYS: u32 = 8;
/// World-space ambient occlusion ray reach (m).
pub(crate) const RT_AO_RADIUS: f32 = 1.0;
/// Fixed cosine-weighted ambient occlusion rays per texel.
pub(crate) const RT_AO_RAYS: u32 = 16;
/// `debug_mask` bit 4 (RT tier only): foliage cards and proxy-mismatched
/// plants that stay on cascades and SSAO.
pub(crate) const MASK_FOLIAGE: u32 = 16;
/// TLAS instance mask bit for sun/moon shadow rays.
pub(crate) const RT_MASK_SUN: u8 = 0x01;
/// TLAS instance mask bit for ambient occlusion rays.
pub(crate) const RT_MASK_AO: u8 = 0x02;
/// Format of the RT-tier-only ambient occlusion attachment (`r = open`, `g = w`).
pub(crate) const RT_AO_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rg8Unorm;
/// Number of simulation ticks over which the ring eases across its full width.
const EASE_TICKS: f32 = 30.0;
/// Slot key for a full four-quadrant terrain patch BLAS; `0..4` are single quadrants.
const FULL_PATCH: u8 = 4;

/// Conservative BLAS resident byte estimate per triangle before compaction.
const BYTES_PER_TRI_UNCOMPACTED: u64 = 128;
/// Conservative BLAS resident byte estimate per triangle after compaction.
const BYTES_PER_TRI_COMPACTED: u64 = 64;
/// Conservative per-frame build scratch estimate per built triangle.
const SCRATCH_PER_TRI: u64 = 96;
/// Conservative TLAS build scratch estimate per instance.
const SCRATCH_PER_INSTANCE: u64 = 128;

/// CPU-enforced limits for ray-traced shadow casters.
/// Soft thresholds are `soft_percent` of each hard cap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RtCaps {
    /// Maximum TLAS instances per frame (clamped to the device's limit and `CAPACITY`).
    pub max_instances: u32,
    /// Maximum estimated resident BLAS bytes across models, terrain and bodies.
    pub max_resident_bytes: u64,
    /// Maximum estimated per-frame BLAS + TLAS build scratch bytes.
    pub max_build_scratch_bytes: u64,
    /// Soft threshold percentage (`1..=100`) used to compute the ring's target radius.
    pub soft_percent: u32,
}

impl Default for RtCaps {
    fn default() -> Self {
        Self {
            max_instances: CAPACITY,
            max_resident_bytes: 256 * 1024 * 1024,
            max_build_scratch_bytes: 64 * 1024 * 1024,
            soft_percent: 85,
        }
    }
}

impl RtCaps {
    fn clamped(self, device: &wgpu::Device) -> Self {
        let limit = device.limits().max_tlas_instance_count.min(CAPACITY);
        Self {
            max_instances: self.max_instances.min(limit),
            max_resident_bytes: self.max_resident_bytes,
            max_build_scratch_bytes: self.max_build_scratch_bytes,
            soft_percent: self.soft_percent.clamp(1, 100),
        }
    }

    fn soft_instances(self) -> u32 {
        if self.max_instances == 0 {
            0
        } else {
            (((u64::from(self.max_instances) * u64::from(self.soft_percent)) / 100) as u32).max(1)
        }
    }

    fn soft_resident_bytes(self) -> u64 {
        (self
            .max_resident_bytes
            .saturating_mul(u64::from(self.soft_percent)))
            / 100
    }

    fn soft_build_scratch_bytes(self) -> u64 {
        (self
            .max_build_scratch_bytes
            .saturating_mul(u64::from(self.soft_percent)))
            / 100
    }
}

/// Telemetry from the ray-traced tier's caster scene, for profiling and gates.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RtStats {
    /// Active shadow ring radius (m) this frame (`0.0` during a cascade fallback).
    pub ring: f32,
    /// Target ring radius (m) computed from the full scene against soft caps.
    pub target_ring: f32,
    /// Active ambient occlusion ring radius (m) this frame (`0.0` when disabled
    /// or column coverage is incomplete).
    pub ao_ring: f32,
    /// TLAS instances built this frame.
    pub instances: u32,
    /// Estimated resident BLAS bytes.
    pub resident_bytes: u64,
    /// Estimated build scratch bytes submitted this frame.
    pub build_scratch_bytes: u64,
    /// Frames where the soft cap lowered the target ring below the scene maximum.
    pub soft_eases: u64,
    /// Frames where a hard cap shrank the ring immediately within a tick.
    pub hard_shrinks: u64,
    /// Frames where no radius fit and the frame fell back to full cascades.
    pub fallbacks: u64,
}

/// The ray-traced tier's shading parameters. Matches `RtParams` in
/// shaders/rt_world.wgsl.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct GpuRt {
    /// x: shadow ring (m), y: shadow handoff band (m), z: ray reach (m), w: sun rays.
    ring: [f32; 4],
    /// xyz: `eye - tlas_origin`, shifting camera-relative points into TLAS space; w: unused.
    eye_offset: [f32; 4],
    /// x: AO ring (m), y: AO handoff band (m), z: AO radius (m), w: AO rays.
    ao: [f32; 4],
}

// Byte layout of rt_world.wgsl RtParams.
const _: () = {
    use std::mem::offset_of;
    assert!(size_of::<GpuRt>() == 48);
    assert!(offset_of!(GpuRt, ring) == 0);
    assert!(offset_of!(GpuRt, eye_offset) == 16);
    assert!(offset_of!(GpuRt, ao) == 32);
};

/// The world shaders' source for the `Rt` tier: the raster source with ray
/// queries enabled, the raster `sun_shadow` renamed `sun_shadow_raster`,
/// unsnapped position derivatives captured before any discard, land receivers
/// routed through `sun_shadow_world_rt` (foliage cards kept on the cascades),
/// and `rt_world.wgsl` appended.
///
/// # Errors
///
/// [`RenderError::Format`] when the raster source no longer has the lines
/// this rewrites.
pub(crate) fn world_source(raster: &str) -> Result<String, RenderError> {
    let replace = |s: &str, from: &str, to: &str| -> Result<String, RenderError> {
        if s.matches(from).count() != 1 {
            return Err(RenderError::Format(format!(
                "the ray-traced tier's world shader expects exactly one `{}`",
                from.trim()
            )));
        }
        Ok(s.replacen(from, to, 1))
    };
    let s = replace(
        raster,
        "fn sun_shadow(p: vec3<f32>, n: vec3<f32>) -> f32 {",
        "fn sun_shadow_raster(p: vec3<f32>, n: vec3<f32>) -> f32 {",
    )?;
    let s = replace(
        &s,
        "    @location(4) normal: vec4<f32>,\n}",
        "    @location(4) normal: vec4<f32>,\n    @location(5) rt_ao: vec2<f32>,\n}",
    )?;
    let s = replace(
        &s,
        "fn shade_world(in: VertexOut) -> FragmentOut {\n    let geo_n = normalize(in.normal);",
        "fn shade_world(in: VertexOut) -> FragmentOut {\n    let rt_dp_dx = dpdxFine(in.rel_pos);\n    let rt_dp_dy = dpdyFine(in.rel_pos);\n    let rt_dn_dx = dpdxFine(in.normal);\n    let rt_dn_dy = dpdyFine(in.normal);\n    let rt_duv_dx = dpdxFine(in.uv);\n    let rt_duv_dy = dpdyFine(in.uv);\n    let geo_n = normalize(in.normal);\n    var ao_n = geo_n;",
    )?;
    let s = replace(
        &s,
        "            let d = center - in.uv;\n            p = in.rel_pos + in.tangent * d.x + in.bitangent * d.y;",
        "            let d = center - in.uv;\n            p = in.rel_pos + in.tangent * d.x + in.bitangent * d.y;\n            let rt_det = rt_duv_dx.x * rt_duv_dy.y - rt_duv_dy.x * rt_duv_dx.y;\n            if abs(rt_det) > 1e-12 {\n                let rt_s = vec2<f32>(\n                    d.x * rt_duv_dy.y - rt_duv_dy.x * d.y,\n                    rt_duv_dx.x * d.y - d.x * rt_duv_dx.y,\n                ) / rt_det;\n                let n_at_p = in.normal + rt_dn_dx * rt_s.x + rt_dn_dy * rt_s.y;\n                if dot(n_at_p, geo_n) > 0.0 && dot(n_at_p, n_at_p) > 1e-6 {\n                    ao_n = normalize(n_at_p);\n                }\n            }",
    )?;
    let s = replace(
        &s,
        "    let foliage_only = foliage && !skin;",
        "    let foliage_only = foliage && !skin;\n    let rt_foliage = foliage_only || (in.mask & MASK_FOLIAGE) != 0u;",
    )?;
    let s = replace(
        &s,
        "vis = sun_shadow(p, geo_n);",
        "vis = sun_shadow_world_rt(p, in.rel_pos, geo_n, rt_dp_dx, rt_dp_dy, footprint, pom_depth, rt_foliage);",
    )?;
    let s = replace(
        &s,
        "    out.mask = (in.flags & FLAG_STATIC) | in.mask;",
        "    out.mask = (in.flags & FLAG_STATIC) | in.mask | select(0u, MASK_FOLIAGE, rt_foliage);\n    if (in.surface & SURFACE_EMISSIVE) != 0u {\n        out.rt_ao = vec2<f32>(1.0, 1.0);\n    } else if (in.mask & MASK_VIEWMODEL) != 0u || rt_foliage || show_sun_debug(frame.sun_debug.x) {\n        out.rt_ao = vec2<f32>(1.0, 0.0);\n    } else {\n        out.rt_ao = rt_ao_world(p, in.rel_pos, geo_n, ao_n, rt_dp_dx, rt_dp_dy, footprint, pom_depth);\n    }",
    )?;
    Ok([
        "enable wgpu_ray_query;\n",
        &s,
        include_str!("shaders/rt_world.wgsl"),
    ]
    .concat())
}

/// The terrain shader's source for the `Rt` tier: adds `@invariant` to
/// `TerrainOut::clip` (so the depth prepass and shading pass match for `Equal`
/// depth), routes dry terrain through `sun_shadow_terrain_rt`, and writes
/// `out.rt_ao` from `rt_ao_terrain`.
///
/// # Errors
///
/// [`RenderError::Format`] when `terrain.wgsl` no longer has the lines this rewrites.
pub(crate) fn terrain_source(raster: &str) -> Result<String, RenderError> {
    let replace = |s: &str, from: &str, to: &str| -> Result<String, RenderError> {
        if s.matches(from).count() != 1 {
            return Err(RenderError::Format(format!(
                "the ray-traced tier's terrain shader expects exactly one `{}`",
                from.trim()
            )));
        }
        Ok(s.replacen(from, to, 1))
    };
    let s = replace(
        raster,
        "struct TerrainOut {\n    @builtin(position) clip: vec4<f32>,",
        "struct TerrainOut {\n    @builtin(position) @invariant clip: vec4<f32>,",
    )?;
    let s = replace(
        &s,
        "fn terrain_light(p: vec3<f32>, n: vec3<f32>, geo_n: vec3<f32>, plane: vec3<f32>, wet: f32, albedo: vec3<f32>, roughness: f32, ao: f32) -> Light2 {",
        "fn terrain_light(p: vec3<f32>, n: vec3<f32>, geo_n: vec3<f32>, plane: vec3<f32>, wet: f32, albedo: vec3<f32>, roughness: f32, ao: f32, footprint: f32) -> Light2 {",
    )?;
    let s = replace(
        &s,
        "if weights.x > 0.0 { vis += weights.x * sun_shadow(p, geo_n); }",
        "if weights.x > 0.0 { vis += weights.x * sun_shadow_terrain_rt(p, geo_n, plane, footprint); }",
    )?;
    let s = replace(
        &s,
        "    let light = terrain_light(p, n, geo_n, plane, wet, albedo, roughness, ao);\n    var out: FragmentOut;\n    let footprint = cell * sqrt(2.0) / TERRAIN_RHO;",
        "    let footprint = cell * sqrt(2.0) / TERRAIN_RHO;\n    let light = terrain_light(p, n, geo_n, plane, wet, albedo, roughness, ao);\n    var out: FragmentOut;",
    )?;
    let s = replace(
        &s,
        "let light = terrain_light(p, n, geo_n, plane, wet, albedo, roughness, ao);",
        "let light = terrain_light(p, n, geo_n, plane, wet, albedo, roughness, ao, footprint);",
    )?;
    let s = replace(
        &s,
        "    out.mask = FLAG_STATIC;",
        "    out.mask = FLAG_STATIC;\n    if show_sun_debug(frame.sun_debug.x) {\n        out.rt_ao = vec2<f32>(1.0, 0.0);\n    } else {\n        out.rt_ao = rt_ao_terrain(p, geo_n, plane, footprint);\n    }",
    )?;
    Ok(s)
}

/// The composite shader's source for the `Rt` tier: routes `ssao(center, n)`
/// through `composite_ao(pix, center, n, mask)` reading `rt_ao_tex` at
/// binding 12.
///
/// # Errors
///
/// [`RenderError::Format`] when `composite.wgsl` no longer has the line this rewrites.
pub(crate) fn composite_source(raster: &str) -> Result<String, RenderError> {
    let from = "        ao = ssao(center, n);";
    if raster.matches(from).count() != 1 {
        return Err(RenderError::Format(format!(
            "the ray-traced tier's composite shader expects exactly one `{}`",
            from.trim()
        )));
    }
    let s = raster.replacen(from, "        ao = composite_ao(pix, center, n, mask);", 1);
    Ok([s.as_str(), include_str!("shaders/rt_composite.wgsl")].concat())
}

/// Solid-only AO geometry classification for one model level.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SolidGeometry {
    /// Every triangle in the level is solid (no cutout/dither): shares the full
    /// BLAS with mask `RT_MASK_SUN | RT_MASK_AO`.
    Same,
    /// No solid triangles (pure cutout/dither cards): casts sun shadow only.
    None,
    /// Mixed level (solid + cutout/dither): solid triangles live in the RT-only
    /// solid index buffer for `RT_MASK_AO`.
    Separate { first_index: u32, index_count: u32 },
}

/// One model level's geometry in the renderer's packed buffers.
#[derive(Clone, Copy)]
pub(crate) struct LevelGeometry {
    pub(crate) first_index: u32,
    pub(crate) index_count: u32,
    pub(crate) base_vertex: i32,
    pub(crate) solid: SolidGeometry,
}

/// Validated model-level geometry metadata kept on the CPU so static model
/// BLASes can be created and built lazily only after caps pass.
#[derive(Clone, Copy)]
struct ModelGeom {
    first_index: u32,
    index_count: u32,
    first_vertex: u32,
    vertex_count: u32,
}

impl ModelGeom {
    fn triangles(self) -> u64 {
        u64::from(self.index_count / 3)
    }

    fn size_desc(self) -> wgpu::BlasTriangleGeometrySizeDescriptor {
        wgpu::BlasTriangleGeometrySizeDescriptor {
            vertex_format: wgpu::VertexFormat::Float32x3,
            vertex_count: self.vertex_count,
            index_format: Some(wgpu::IndexFormat::Uint32),
            index_count: Some(self.index_count),
            flags: wgpu::AccelerationStructureGeometryFlags::OPAQUE,
        }
    }
}

/// One static model or foliage proxy instance eligible to cast ray-traced
/// shadows and/or ambient occlusion this frame.
pub(crate) struct ModelCaster {
    pub(crate) model: usize,
    pub(crate) level: usize,
    pub(crate) pos: DVec3,
    pub(crate) rot: DQuat,
    pub(crate) scale: f32,
    pub(crate) center: DVec3,
    pub(crate) radius: f64,
    /// Bitmask of [`RT_MASK_SUN`] and [`RT_MASK_AO`].
    pub(crate) mask: u8,
}

/// One skinned body instance eligible to cast ray-traced shadows and/or
/// ambient occlusion this frame.
pub(crate) struct BodyCaster {
    pub(crate) key: EntityKey,
    pub(crate) body: u32,
    pub(crate) garments: u64,
    pub(crate) slice_idx: usize,
    pub(crate) first_index: u32,
    pub(crate) pose_sig: u64,
    pub(crate) pos: DVec3,
    pub(crate) rot: DQuat,
    pub(crate) scale: f32,
    pub(crate) center: DVec3,
    pub(crate) radius: f64,
    /// Bitmask of [`RT_MASK_SUN`] and [`RT_MASK_AO`].
    pub(crate) mask: u8,
}

/// Conservative 2D horizontal caster volume: the receiver ring swept up-light
/// by `reach`, widened for the key light's disk cone. Independent of camera
/// yaw/pitch, so turning never adds or removes casters.
#[derive(Clone, Copy, Debug)]
pub(crate) struct CasterVolume {
    pub(crate) eye: DVec3,
    pub(crate) tlas_origin: DVec3,
    pub(crate) sweep_xz: DVec2,
    pub(crate) cone_pad: f64,
    pub(crate) max_ring: f64,
}

impl CasterVolume {
    pub(crate) fn new(
        eye: DVec3,
        to_sun: Option<DVec3>,
        tan_r: f64,
        reach: f64,
        terrain_view_distance: Option<f64>,
    ) -> Self {
        let tlas_origin = DVec3::new(
            (eye.x / CHUNK_SIZE).floor(),
            (eye.y / CHUNK_SIZE).floor(),
            (eye.z / CHUNK_SIZE).floor(),
        ) * CHUNK_SIZE;
        let (sweep_xz, cone_pad, horiz_reach) = match to_sun {
            Some(dir) if dir.y > 0.0 => {
                let sweep = DVec2::new(dir.x, dir.z) * reach;
                let pad = reach * tan_r + 1.0;
                let horiz = sweep.length() + reach * tan_r * 1.1 + 1.0;
                (sweep, pad, horiz)
            }
            _ => (DVec2::ZERO, 1.0, 1.0),
        };
        let mut max_ring = f64::from(RING);
        if let Some(view) = terrain_view_distance {
            max_ring = max_ring.min((view - horiz_reach).max(0.0));
        }
        Self {
            eye,
            tlas_origin,
            sweep_xz,
            cone_pad,
            max_ring,
        }
    }

    /// Smallest receiver ring radius `<= max_ring` whose caster volume reaches
    /// the sphere `(center, radius)`, or `None` if outside `max_ring`.
    pub(crate) fn r_enter_sphere(&self, center: DVec3, radius: f64) -> Option<f32> {
        let v = DVec2::new(center.x - self.eye.x, center.z - self.eye.z);
        let d = point_to_segment(v, self.sweep_xz);
        let r = (d - self.cone_pad - radius).max(0.0);
        (r <= self.max_ring).then_some(r as f32)
    }

    /// Smallest AO ring radius `<= (max_ring - RT_AO_RADIUS)` whose 1 m AO
    /// hemisphere reaches the sphere `(center, radius)`, or `None` if outside.
    pub(crate) fn r_enter_ao_sphere(&self, center: DVec3, radius: f64) -> Option<f32> {
        let max_ao = (self.max_ring - f64::from(RT_AO_RADIUS)).max(0.0);
        if max_ao <= 0.0 {
            return None;
        }
        let d = DVec2::new(center.x - self.eye.x, center.z - self.eye.z).length();
        let r = (d - radius - f64::from(RT_AO_RADIUS)).max(0.0);
        (r <= max_ao).then_some(r as f32)
    }

    /// Smallest receiver ring radius `<= max_ring` whose caster volume reaches
    /// the horizontal box `[min_xz, max_xz]`, or `None` if outside `max_ring`.
    pub(crate) fn r_enter_xz_rect(&self, min_xz: [f64; 2], max_xz: [f64; 2]) -> Option<f32> {
        let lo = DVec2::new(min_xz[0] - self.eye.x, min_xz[1] - self.eye.z);
        let hi = DVec2::new(max_xz[0] - self.eye.x, max_xz[1] - self.eye.z);
        let d = segment_to_rect(self.sweep_xz, lo, hi);
        let r = (d - self.cone_pad).max(0.0);
        (r <= self.max_ring).then_some(r as f32)
    }

    fn eye_offset_f32(&self) -> [f32; 4] {
        let o = (self.eye - self.tlas_origin).as_vec3();
        [o.x, o.y, o.z, 0.0]
    }
}

/// Distance from `p` to the segment `0..=b`.
fn point_to_segment(p: DVec2, b: DVec2) -> f64 {
    let len2 = b.length_squared();
    let t = if len2 > 1e-12 {
        (p.dot(b) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    p.distance(b * t)
}

/// Distance from `p` to the axis-aligned box `[lo, hi]`.
fn point_to_rect(p: DVec2, lo: DVec2, hi: DVec2) -> f64 {
    p.distance(p.clamp(lo, hi))
}

/// Distance from the segment `0..=b` to the axis-aligned box `[lo, hi]`.
fn segment_to_rect(b: DVec2, lo: DVec2, hi: DVec2) -> f64 {
    let mut t_lo = 0.0_f64;
    let mut t_hi = 1.0_f64;
    let mut intersects = true;
    for (dir, min_c, max_c) in [(b.x, lo.x, hi.x), (b.y, lo.y, hi.y)] {
        if dir.abs() < 1e-12 {
            if 0.0 < min_c || 0.0 > max_c {
                intersects = false;
                break;
            }
        } else {
            let inv = 1.0 / dir;
            let a = min_c * inv;
            let c = max_c * inv;
            t_lo = t_lo.max(a.min(c));
            t_hi = t_hi.min(a.max(c));
            if t_lo > t_hi {
                intersects = false;
                break;
            }
        }
    }
    if intersects {
        return 0.0;
    }
    let mut best = point_to_rect(DVec2::ZERO, lo, hi).min(point_to_rect(b, lo, hi));
    for corner in [lo, DVec2::new(hi.x, lo.y), DVec2::new(lo.x, hi.y), hi] {
        best = best.min(point_to_segment(corner, b));
    }
    best
}

fn affine_row_major(m: Mat4) -> [f32; 12] {
    let r = [m.row(0), m.row(1), m.row(2)];
    [
        r[0].x, r[0].y, r[0].z, r[0].w, r[1].x, r[1].y, r[1].z, r[1].w, r[2].x, r[2].y, r[2].z,
        r[2].w,
    ]
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CompactState {
    /// Built in the current frame's command encoder; prepare after `queue.submit`.
    PendingPrepare,
    /// `prepare_compaction_async` was requested; compact once ready.
    Preparing,
    /// Replaced with its compacted copy.
    Compacted,
}

struct StaticBlas {
    blas: wgpu::Blas,
    state: CompactState,
    triangles: u64,
}

impl StaticBlas {
    fn resident_bytes(&self) -> u64 {
        let per = if self.state == CompactState::Compacted {
            BYTES_PER_TRI_COMPACTED
        } else {
            BYTES_PER_TRI_UNCOMPACTED
        };
        self.triangles.saturating_mul(per)
    }

    fn prepare_if_pending(&mut self) {
        if self.state == CompactState::PendingPrepare {
            self.blas.prepare_compaction_async(|_| {});
            self.state = CompactState::Preparing;
        }
    }

    fn compact_if_ready(&mut self, queue: &wgpu::Queue) {
        if self.state == CompactState::Preparing && self.blas.ready_for_compaction() {
            self.blas = queue.compact_blas(&self.blas);
            self.state = CompactState::Compacted;
        }
    }
}

/// Terrain patch selection passed to [`RtScene::prepare_and_build`].
pub(crate) struct RtTerrain<'a> {
    pub(crate) state: &'a TerrainState,
    pub(crate) selected: &'a [(NodeKey, u8)],
    pub(crate) generation: u64,
}

/// One posed skinned body's bottom-level acceleration structure, rebuilt only
/// when its pose signature, detail level or garment set changes.
struct BodyBlas {
    body: u32,
    garments: u64,
    slice_idx: usize,
    pose_sig: u64,
    vertex_count: u32,
    index_count: u32,
    vertex_buf: wgpu::Buffer,
    blas: wgpu::Blas,
    last_frame: u64,
}

impl BodyBlas {
    fn resident_bytes(&self) -> u64 {
        body_resident_bytes(self.vertex_count, self.index_count)
    }
}

fn body_resident_bytes(vertex_count: u32, index_count: u32) -> u64 {
    let tris = u64::from(index_count / 3);
    tris.saturating_mul(BYTES_PER_TRI_UNCOMPACTED)
        .saturating_add(u64::from(vertex_count).saturating_mul(12))
}

/// One candidate caster entry sorted by `r_enter` for cap sizing before any
/// GPU build is submitted.
struct Candidate {
    r_enter: f32,
    /// Cache- and compaction-independent resident byte cost for soft-cap
    /// target sizing (taken from the scene alone so `target_ring` cannot hunt
    /// or depend on warm vs cold cache history).
    scene_resident: u64,
    /// Cache-independent steady-state per-frame rebuild scratch (bodies only).
    scene_scratch: u64,
    /// Actual incremental resident byte cost this frame for hard-cap enforcement.
    added_resident: u64,
    /// Actual BLAS build scratch submitted this frame for hard-cap enforcement.
    build_scratch: u64,
    kind: CandidateKind,
}

enum CandidateKind {
    Model {
        model: usize,
        level: usize,
        solid_only: bool,
        mask: u8,
        transform: [f32; 12],
    },
    Body {
        index: usize,
        mask: u8,
        transform: [f32; 12],
    },
    Terrain {
        key: NodeKey,
        slot: u8,
        transform: [f32; 12],
    },
}

/// Computes the active AO ring radius for this frame: clamps downward
/// immediately whenever coverage or `active_ring` shrinks, and eases smoothly
/// upward at `step` metres per tick so async column streaming never pops.
fn ease_ao_ring(prev: Option<f32>, hard_ao_ring: f32, step: f32) -> f32 {
    if hard_ao_ring <= 0.0 {
        return 0.0;
    }
    match prev {
        None => hard_ao_ring,
        Some(p) if hard_ao_ring <= p => hard_ao_ring,
        Some(p) => (p + step).min(hard_ao_ring),
    }
}

/// Instance, resident-memory and build-scratch budget for [`max_radius_under`].
#[derive(Clone, Copy)]
struct Budget {
    instances: u32,
    resident: u64,
    scratch: u64,
}

/// Largest ring radius `<= max_ring` where every candidate with `r_enter <= r`
/// stays within `budget`. `cost` supplies the `(resident, scratch)` increment
/// for each candidate in sorted `r_enter` order. Returns `(false, 0.0)` if
/// even `r = 0` exceeds `budget`.
fn max_radius_under(
    sorted: &[Candidate],
    max_ring: f32,
    base: (u64, u64),
    budget: Budget,
    mut cost: impl FnMut(&Candidate) -> (u64, u64),
) -> (bool, f32) {
    if base.0 > budget.resident || base.1 > budget.scratch {
        return (false, 0.0);
    }
    let mut inst = 0u32;
    let mut res = base.0;
    let mut scratch = base.1;
    let mut i = 0usize;
    while i < sorted.len() {
        let r = sorted[i].r_enter;
        // Process every candidate sharing the same entry radius together so no
        // caster inside the resulting ring is ever dropped.
        let mut j = i;
        while j < sorted.len() && (sorted[j].r_enter - r).abs() <= 1e-6 {
            let (d_res, d_scratch) = cost(&sorted[j]);
            inst = inst.saturating_add(1);
            res = res.saturating_add(d_res);
            scratch = scratch.saturating_add(d_scratch);
            j += 1;
        }
        if inst > budget.instances || res > budget.resident || scratch > budget.scratch {
            if r <= 0.0 {
                return (false, 0.0);
            }
            return (true, (r - 1e-3).max(0.0));
        }
        i = j;
    }
    (true, max_ring)
}

/// The ray-traced tier's caster scene.
pub(crate) struct RtScene {
    caps: RtCaps,
    /// Allocated TLAS instance capacity (`<= caps.max_instances`, bounded by
    /// scratch budget so wgpu's TLAS scratch stays inside the configured cap).
    tlas_capacity: u32,
    /// Validated per-model, per-level geometry ranges (CPU-only metadata).
    model_geoms: Vec<Vec<Option<ModelGeom>>>,
    /// Per-model, per-level solid-only AO geometry ranges for mixed LODs
    /// (indexed into `ao_indices`).
    model_ao_geoms: Vec<Vec<Option<ModelGeom>>>,
    /// Whether each model level is pure solid (shares its full BLAS for AO).
    model_pure_solid: Vec<Vec<bool>>,
    /// Per model, per level, its lazily built full static bottom level.
    models: Vec<Vec<Option<StaticBlas>>>,
    /// Per model, per level, its lazily built solid-only AO bottom level (mixed LODs only).
    models_ao: Vec<Vec<Option<StaticBlas>>>,
    /// Solid-only index buffer for mixed model LODs (RT tier only).
    ao_indices: wgpu::Buffer,
    /// Shared surface-quad index buffer for terrain patches (no skirts).
    terrain_indices: wgpu::Buffer,
    /// Resident terrain patch/quadrant BLASes keyed by `(node, slot)` where
    /// `slot == 4` is all four quadrants and `0..4` is one quadrant.
    terrain_blases: BTreeMap<(NodeKey, u8), StaticBlas>,
    /// Generation of `TerrainState` the cached terrain BLASes belong to.
    terrain_generation: u64,
    /// Resident posed body BLASes keyed by entity key.
    body_blases: BTreeMap<EntityKey, BodyBlas>,
    frame: u64,
    /// Active shadow ring radius being eased toward the scene's target radius.
    current_ring: Option<f32>,
    /// Active AO ring radius being eased upward toward `hard_ao_ring`.
    current_ao_ring: Option<f32>,
    last_tick: Option<u64>,
    stats: RtStats,
    tlas: wgpu::Tlas,
    params: wgpu::Buffer,
    /// Casters in the top level this frame.
    count: usize,
}

impl RtScene {
    /// The top level, shading parameters and shared terrain surface index
    /// buffer; models register their geometry with [`RtScene::add_models`] and
    /// build lazily once caps pass.
    pub(crate) fn new(gpu: &crate::Gpu, caps: RtCaps) -> Self {
        let device = &gpu.device;
        let caps = caps.clamped(device);
        // Keep the TLAS's allocated instance capacity within a quarter of the
        // soft scratch budget (still 16384 under default caps) so wgpu's
        // capacity-sized TLAS scratch never crowds out BLAS builds.
        let scratch_bound =
            u32::try_from((caps.soft_build_scratch_bytes() / 4) / SCRATCH_PER_INSTANCE)
                .unwrap_or(u32::MAX);
        let tlas_capacity = caps.max_instances.min(scratch_bound.max(1)).max(1);
        let tlas = device.create_tlas(&wgpu::CreateTlasDescriptor {
            label: Some("rt casters"),
            max_instances: tlas_capacity,
            flags: wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE,
            update_mode: wgpu::AccelerationStructureUpdateMode::Build,
        });
        // Initialize the empty TLAS once so wgpu's built_index is populated even
        // when frame 0 falls back to cascades and skips per-frame builds.
        {
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("rt init"),
            });
            encoder.build_acceleration_structures(
                std::iter::empty::<&wgpu::BlasBuildEntry<'_>>(),
                std::iter::once(&tlas),
            );
            gpu.queue.submit([encoder.finish()]);
        }
        let params = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("rt params"),
            size: size_of::<GpuRt>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let quad_indices = crate::terrain::surface_quad_indices();
        let terrain_indices = crate::renderer::buffer_init(
            device,
            "rt terrain indices",
            bytemuck::cast_slice(&quad_indices),
            wgpu::BufferUsages::INDEX | wgpu::BufferUsages::BLAS_INPUT,
        );
        let ao_indices = crate::renderer::buffer_init(
            device,
            "rt model ao indices",
            bytemuck::cast_slice(&[0u32]),
            wgpu::BufferUsages::INDEX | wgpu::BufferUsages::BLAS_INPUT,
        );
        Self {
            caps,
            tlas_capacity,
            model_geoms: Vec::new(),
            model_ao_geoms: Vec::new(),
            model_pure_solid: Vec::new(),
            models: Vec::new(),
            models_ao: Vec::new(),
            ao_indices,
            terrain_indices,
            terrain_blases: BTreeMap::new(),
            terrain_generation: 0,
            body_blases: BTreeMap::new(),
            frame: 0,
            current_ring: None,
            current_ao_ring: None,
            last_tick: None,
            stats: RtStats::default(),
            tlas,
            params,
            count: 0,
        }
    }

    fn tlas_scratch(&self) -> u64 {
        u64::from(self.tlas_capacity).saturating_mul(SCRATCH_PER_INSTANCE)
    }

    /// Latest frame's RT telemetry.
    pub(crate) fn stats(&self) -> RtStats {
        self.stats
    }

    /// Current eased shadow ring radius and its tick, for [`crate::RenderState`].
    pub(crate) fn ring_state(&self) -> Option<(f32, u64)> {
        Some((self.current_ring?, self.last_tick?))
    }

    /// Current eased AO ring radius and its tick, for [`crate::RenderState`].
    pub(crate) fn ao_ring_state(&self) -> Option<(f32, u64)> {
        Some((self.current_ao_ring?, self.last_tick?))
    }

    /// Restores saved ring and AO ring easing state (or clears it when `None`).
    pub(crate) fn restore_easing(
        &mut self,
        saved_ring: Option<(f32, u64)>,
        saved_ao_ring: Option<(f32, u64)>,
    ) {
        self.current_ring = saved_ring.map(|(r, _)| r);
        self.current_ao_ring = saved_ao_ring.map(|(r, _)| r);
        self.last_tick = saved_ring
            .map(|(_, t)| t)
            .or_else(|| saved_ao_ring.map(|(_, t)| t));
    }

    /// Registers every model level's full and solid-only geometry ranges on the
    /// CPU without allocating or building any GPU acceleration structures until
    /// a level enters the caster volume and clears the configured caps.
    ///
    /// # Errors
    ///
    /// [`RenderError::Format`] for geometry beyond 32-bit counts.
    pub(crate) fn add_models(
        &mut self,
        device: &wgpu::Device,
        levels: &[Vec<Option<LevelGeometry>>],
        indices: &[u32],
        ao_indices: &[u32],
    ) -> Result<(), RenderError> {
        let too_big = || RenderError::Format("ray-traced geometry exceeds 32-bit counts".into());
        let mut model_geoms = Vec::with_capacity(levels.len());
        let mut model_ao_geoms = Vec::with_capacity(levels.len());
        let mut model_pure_solid = Vec::with_capacity(levels.len());
        let mut models = Vec::with_capacity(levels.len());
        let mut models_ao = Vec::with_capacity(levels.len());
        for model in levels {
            let mut geom_row = Vec::with_capacity(model.len());
            let mut ao_geom_row = Vec::with_capacity(model.len());
            let mut pure_row = Vec::with_capacity(model.len());
            let mut blas_row = Vec::with_capacity(model.len());
            let mut ao_blas_row = Vec::with_capacity(model.len());
            for level in model {
                let (geom, ao_geom, pure_solid) = match level {
                    Some(l) if l.index_count > 0 => {
                        let first = usize::try_from(l.first_index).map_err(|_| too_big())?;
                        let count = usize::try_from(l.index_count).map_err(|_| too_big())?;
                        let first_vertex = u32::try_from(l.base_vertex).map_err(|_| too_big())?;
                        let vertex_count = indices[first..first + count]
                            .iter()
                            .max()
                            .map_or(0, |m| m + 1);
                        let full = ModelGeom {
                            first_index: l.first_index,
                            index_count: l.index_count,
                            first_vertex,
                            vertex_count,
                        };
                        match l.solid {
                            SolidGeometry::Same => (Some(full), None, true),
                            SolidGeometry::None => (Some(full), None, false),
                            SolidGeometry::Separate {
                                first_index: ao_first_u32,
                                index_count: ao_count_u32,
                            } => {
                                let ao_first =
                                    usize::try_from(ao_first_u32).map_err(|_| too_big())?;
                                let ao_count =
                                    usize::try_from(ao_count_u32).map_err(|_| too_big())?;
                                let ao_vcount = ao_indices[ao_first..ao_first + ao_count]
                                    .iter()
                                    .max()
                                    .map_or(0, |m| m + 1);
                                let ao = (ao_count_u32 > 0 && ao_vcount > 0).then_some(ModelGeom {
                                    first_index: ao_first_u32,
                                    index_count: ao_count_u32,
                                    first_vertex,
                                    vertex_count: ao_vcount,
                                });
                                (Some(full), ao, false)
                            }
                        }
                    }
                    _ => (None, None, false),
                };
                geom_row.push(geom);
                ao_geom_row.push(ao_geom);
                pure_row.push(pure_solid);
                blas_row.push(None);
                ao_blas_row.push(None);
            }
            model_geoms.push(geom_row);
            model_ao_geoms.push(ao_geom_row);
            model_pure_solid.push(pure_row);
            models.push(blas_row);
            models_ao.push(ao_blas_row);
        }
        let non_empty: &[u32] = if ao_indices.is_empty() {
            &[0]
        } else {
            ao_indices
        };
        self.ao_indices = crate::renderer::buffer_init(
            device,
            "rt model ao indices",
            bytemuck::cast_slice(non_empty),
            wgpu::BufferUsages::INDEX | wgpu::BufferUsages::BLAS_INPUT,
        );
        self.model_geoms = model_geoms;
        self.model_ao_geoms = model_ao_geoms;
        self.model_pure_solid = model_pure_solid;
        self.models = models;
        self.models_ao = models_ao;
        Ok(())
    }

    /// Polls for completed static BLAS compaction queries and replaces ready
    /// BLASes with their compacted copies.
    pub(crate) fn maintain(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        let _ = device.poll(wgpu::PollType::Poll);
        for sb in self
            .models
            .iter_mut()
            .chain(self.models_ao.iter_mut())
            .flatten()
            .flatten()
        {
            sb.compact_if_ready(queue);
        }
        for sb in self.terrain_blases.values_mut() {
            sb.compact_if_ready(queue);
        }
    }

    /// Starts asynchronous compaction preparation for any static BLAS built in
    /// the just-submitted frame encoder.
    pub(crate) fn after_submit(&mut self) {
        for sb in self
            .models
            .iter_mut()
            .chain(self.models_ao.iter_mut())
            .flatten()
            .flatten()
        {
            sb.prepare_if_pending();
        }
        for sb in self.terrain_blases.values_mut() {
            sb.prepare_if_pending();
        }
    }

    /// The top level, for the world bind group.
    pub(crate) fn tlas(&self) -> &wgpu::Tlas {
        &self.tlas
    }

    /// The shading parameters, for the world bind group.
    pub(crate) fn params(&self) -> &wgpu::Buffer {
        &self.params
    }

    fn resident_bytes(&self) -> u64 {
        let models: u64 = self
            .models
            .iter()
            .chain(self.models_ao.iter())
            .flatten()
            .flatten()
            .map(StaticBlas::resident_bytes)
            .sum();
        let terrain: u64 = self
            .terrain_blases
            .values()
            .map(StaticBlas::resident_bytes)
            .sum();
        let bodies: u64 = self
            .body_blases
            .values()
            .map(BodyBlas::resident_bytes)
            .sum();
        models.saturating_add(terrain).saturating_add(bodies)
    }

    /// Prepares the frame's casters (models, foliage proxies, posed bodies and
    /// terrain patches) inside `volume`, checks CPU caps before creating or
    /// submitting any GPU builds (easing the ring smoothly or shrinking on a
    /// hard cap, falling back to full cascades if no radius fits), fills the
    /// top level in `tlas_origin` coordinates, writes shading parameters, and
    /// records one batched `build_acceleration_structures` call on `encoder`.
    #[expect(
        clippy::too_many_arguments,
        reason = "batched per-frame RT scene build needs device, queue, encoder, tick and all caster sources"
    )]
    pub(crate) fn prepare_and_build<'a>(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        tick: u64,
        volume: &CasterVolume,
        ao_enabled: bool,
        resident_ao_radius: f32,
        models: &[ModelCaster],
        model_buffers: (&wgpu::Buffer, &wgpu::Buffer, u64),
        bodies: &[BodyCaster],
        body_mesh: &impl Fn(&BodyCaster) -> Option<(&'a wgpu::Buffer, u32, &'a [[f32; 3]])>,
        terrain: Option<RtTerrain<'_>>,
    ) {
        self.frame += 1;
        let frame = self.frame;

        // Evict stale terrain BLASes when the terrain field changed or patches evicted.
        match &terrain {
            Some(t) => {
                if self.terrain_generation != t.generation {
                    self.terrain_blases.clear();
                    self.terrain_generation = t.generation;
                } else {
                    self.terrain_blases
                        .retain(|(k, _), _| t.state.patches.contains_key(k));
                }
            }
            None => self.terrain_blases.clear(),
        }
        self.body_blases.retain(|_, b| b.last_frame + 60 >= frame);

        // Gather every candidate caster in the maximum volume with its entry
        // radius and both scene-only (cache-independent) and actual incremental
        // resident/build-scratch costs (no GPU work yet).
        let max_ring = volume.max_ring as f32;
        let max_ao_ring = if ao_enabled {
            (max_ring - RT_AO_RADIUS).min(resident_ao_radius).max(0.0)
        } else {
            0.0
        };
        let mut candidates: Vec<Candidate> = Vec::with_capacity(models.len() + bodies.len() + 64);

        for inst in models {
            let Some((level, geom)) = self.model_geoms.get(inst.model).and_then(|levels| {
                let cap = inst.level.min(levels.len().saturating_sub(1));
                let idx = levels[..=cap].iter().rposition(Option::is_some)?;
                Some((idx, levels[idx]?))
            }) else {
                continue;
            };
            let pure_solid = self
                .model_pure_solid
                .get(inst.model)
                .and_then(|r| r.get(level))
                .copied()
                .unwrap_or(false);
            let ao_geom = self
                .model_ao_geoms
                .get(inst.model)
                .and_then(|r| r.get(level))
                .copied()
                .flatten();
            let want_sun = inst.mask & RT_MASK_SUN != 0;
            let want_ao = ao_enabled && max_ao_ring > 0.0 && inst.mask & RT_MASK_AO != 0;
            let offset = (inst.pos - volume.tlas_origin).as_vec3();
            let m = Mat4::from_scale_rotation_translation(
                Vec3::splat(inst.scale),
                inst.rot.as_quat(),
                offset,
            );
            let transform = affine_row_major(m);
            let push_model = |candidates: &mut Vec<Candidate>,
                              r_enter: f32,
                              g: ModelGeom,
                              solid_only: bool,
                              mask: u8| {
                let tris = g.triangles();
                let store = if solid_only {
                    &self.models_ao
                } else {
                    &self.models
                };
                let unbuilt = store
                    .get(inst.model)
                    .and_then(|row| row.get(level))
                    .and_then(Option::as_ref)
                    .is_none();
                candidates.push(Candidate {
                    r_enter,
                    scene_resident: tris.saturating_mul(BYTES_PER_TRI_UNCOMPACTED),
                    scene_scratch: 0,
                    added_resident: if unbuilt {
                        tris.saturating_mul(BYTES_PER_TRI_UNCOMPACTED)
                    } else {
                        0
                    },
                    build_scratch: if unbuilt {
                        tris.saturating_mul(SCRATCH_PER_TRI)
                    } else {
                        0
                    },
                    kind: CandidateKind::Model {
                        model: inst.model,
                        level,
                        solid_only,
                        mask,
                        transform,
                    },
                });
            };
            if pure_solid {
                if want_sun {
                    if let Some(r_enter) = volume.r_enter_sphere(inst.center, inst.radius) {
                        let mask = RT_MASK_SUN | if want_ao { RT_MASK_AO } else { 0 };
                        push_model(&mut candidates, r_enter, geom, false, mask);
                    }
                } else if want_ao
                    && let Some(r_enter) = volume.r_enter_ao_sphere(inst.center, inst.radius)
                    && r_enter <= max_ao_ring
                {
                    push_model(&mut candidates, r_enter, geom, false, RT_MASK_AO);
                }
            } else {
                if want_sun && let Some(r_enter) = volume.r_enter_sphere(inst.center, inst.radius) {
                    push_model(&mut candidates, r_enter, geom, false, RT_MASK_SUN);
                }
                if want_ao
                    && let Some(ao_g) = ao_geom
                    && let Some(r_enter) = volume.r_enter_ao_sphere(inst.center, inst.radius)
                    && r_enter <= max_ao_ring
                {
                    push_model(&mut candidates, r_enter, ao_g, true, RT_MASK_AO);
                }
            }
        }

        for (i, inst) in bodies.iter().enumerate() {
            let want_sun = inst.mask & RT_MASK_SUN != 0;
            let want_ao = ao_enabled && max_ao_ring > 0.0 && inst.mask & RT_MASK_AO != 0;
            let mask =
                (if want_sun { RT_MASK_SUN } else { 0 }) | (if want_ao { RT_MASK_AO } else { 0 });
            if mask == 0 {
                continue;
            }
            let r_enter = if want_sun {
                volume.r_enter_sphere(inst.center, inst.radius)
            } else {
                volume
                    .r_enter_ao_sphere(inst.center, inst.radius)
                    .filter(|&r| r <= max_ao_ring)
            };
            let Some(r_enter) = r_enter else {
                continue;
            };
            let Some((_, idx_count, positions)) = body_mesh(inst) else {
                continue;
            };
            let Ok(vertex_count) = u32::try_from(positions.len()) else {
                continue;
            };
            if vertex_count == 0 || idx_count == 0 {
                continue;
            }
            let tris = u64::from(idx_count / 3);
            let scene_resident = body_resident_bytes(vertex_count, idx_count);
            let scene_scratch = tris.saturating_mul(SCRATCH_PER_TRI);
            let (added_resident, build_scratch) = match self.body_blases.get(&inst.key) {
                Some(entry)
                    if entry.body == inst.body
                        && entry.garments == inst.garments
                        && entry.slice_idx == inst.slice_idx
                        && entry.vertex_count == vertex_count
                        && entry.index_count == idx_count =>
                {
                    let scratch = if entry.pose_sig != inst.pose_sig {
                        scene_scratch
                    } else {
                        0
                    };
                    (0, scratch)
                }
                existing => {
                    let old_bytes = existing.map_or(0, BodyBlas::resident_bytes);
                    (scene_resident.saturating_sub(old_bytes), scene_scratch)
                }
            };
            let offset = (inst.pos - volume.tlas_origin).as_vec3();
            let m = Mat4::from_scale_rotation_translation(
                Vec3::splat(inst.scale),
                inst.rot.as_quat(),
                offset,
            );
            candidates.push(Candidate {
                r_enter,
                scene_resident,
                scene_scratch,
                added_resident,
                build_scratch,
                kind: CandidateKind::Body {
                    index: i,
                    mask,
                    transform: affine_row_major(m),
                },
            });
        }

        if let Some(t) = &terrain {
            for &(key, mask) in t.selected {
                if mask == 0 || !t.state.patches.contains_key(&key) {
                    continue;
                }
                let [x0, z0] = key.origin();
                let size = key.size();
                let half = size * 0.5;
                let transform = affine_row_major(Mat4::from_translation(
                    (DVec3::new(x0, 0.0, z0) - volume.tlas_origin).as_vec3(),
                ));
                if mask == 0b1111 {
                    let Some(r_enter) = volume.r_enter_xz_rect([x0, z0], [x0 + size, z0 + size])
                    else {
                        continue;
                    };
                    let cached = self.terrain_blases.contains_key(&(key, FULL_PATCH));
                    let tris = u64::from(4 * QUADRANT_SURFACE_INDICES / 3);
                    let res = tris.saturating_mul(BYTES_PER_TRI_UNCOMPACTED);
                    candidates.push(Candidate {
                        r_enter,
                        scene_resident: res,
                        scene_scratch: 0,
                        added_resident: if cached { 0 } else { res },
                        build_scratch: if cached {
                            0
                        } else {
                            tris.saturating_mul(SCRATCH_PER_TRI)
                        },
                        kind: CandidateKind::Terrain {
                            key,
                            slot: FULL_PATCH,
                            transform,
                        },
                    });
                } else {
                    for q in 0..4u8 {
                        if mask & (1 << q) == 0 {
                            continue;
                        }
                        let qx = x0 + f64::from(q & 1) * half;
                        let qz = z0 + f64::from(q >> 1) * half;
                        let Some(r_enter) =
                            volume.r_enter_xz_rect([qx, qz], [qx + half, qz + half])
                        else {
                            continue;
                        };
                        let cached = self.terrain_blases.contains_key(&(key, q));
                        let tris = u64::from(QUADRANT_SURFACE_INDICES / 3);
                        let res = tris.saturating_mul(BYTES_PER_TRI_UNCOMPACTED);
                        candidates.push(Candidate {
                            r_enter,
                            scene_resident: res,
                            scene_scratch: 0,
                            added_resident: if cached { 0 } else { res },
                            build_scratch: if cached {
                                0
                            } else {
                                tris.saturating_mul(SCRATCH_PER_TRI)
                            },
                            kind: CandidateKind::Terrain {
                                key,
                                slot: q,
                                transform,
                            },
                        });
                    }
                }
            }
        }

        // If resident cache is near the soft byte cap, evict unreferenced
        // static model, terrain and body BLASes before sizing the hard cap.
        if self.resident_bytes() > self.caps.soft_resident_bytes() {
            let mut keep_models = std::collections::BTreeSet::new();
            let mut keep_terrain = std::collections::BTreeSet::new();
            let mut keep_bodies = std::collections::BTreeSet::new();
            for c in &candidates {
                match c.kind {
                    CandidateKind::Model {
                        model,
                        level,
                        solid_only,
                        ..
                    } => {
                        keep_models.insert((model, level, solid_only));
                    }
                    CandidateKind::Terrain { key, slot, .. } => {
                        keep_terrain.insert((key, slot));
                    }
                    CandidateKind::Body { index, .. } => {
                        keep_bodies.insert(bodies[index].key);
                    }
                }
            }
            for (m, row) in self.models.iter_mut().enumerate() {
                for (l, slot) in row.iter_mut().enumerate() {
                    if !keep_models.contains(&(m, l, false)) {
                        *slot = None;
                    }
                }
            }
            for (m, row) in self.models_ao.iter_mut().enumerate() {
                for (l, slot) in row.iter_mut().enumerate() {
                    if !keep_models.contains(&(m, l, true)) {
                        *slot = None;
                    }
                }
            }
            self.terrain_blases.retain(|k, _| keep_terrain.contains(k));
            self.body_blases.retain(|k, _| keep_bodies.contains(k));
        }

        candidates.sort_by(|a, b| a.r_enter.total_cmp(&b.r_enter));
        let tlas_scratch = self.tlas_scratch();
        let max_inst = self.caps.max_instances.min(self.tlas_capacity);
        let soft_inst = self.caps.soft_instances().min(max_inst);

        // Soft target is computed purely from the scene geometry (independent of
        // warm/cold cache history or compaction timing) so it cannot hunt.
        let mut scene_models = std::collections::BTreeSet::new();
        let (soft_ok, soft_ring) = max_radius_under(
            &candidates,
            max_ring,
            (0, tlas_scratch),
            Budget {
                instances: soft_inst,
                resident: self.caps.soft_resident_bytes(),
                scratch: self.caps.soft_build_scratch_bytes(),
            },
            |c| match c.kind {
                CandidateKind::Model {
                    model,
                    level,
                    solid_only,
                    ..
                } => {
                    if scene_models.insert((model, level, solid_only)) {
                        (c.scene_resident, c.scene_scratch)
                    } else {
                        (0, 0)
                    }
                }
                _ => (c.scene_resident, c.scene_scratch),
            },
        );

        // Hard cap enforces the actual GPU resident bytes and build scratch
        // submitted this frame (including TLAS capacity scratch and unbuilt
        // model/terrain/body BLASes) before allocating or submitting anything.
        let base_resident = self.resident_bytes();
        let mut new_models = std::collections::BTreeSet::new();
        let (hard_ok, hard_ring) = max_radius_under(
            &candidates,
            max_ring,
            (base_resident, tlas_scratch),
            Budget {
                instances: max_inst,
                resident: self.caps.max_resident_bytes,
                scratch: self.caps.max_build_scratch_bytes,
            },
            |c| match c.kind {
                CandidateKind::Model {
                    model,
                    level,
                    solid_only,
                    ..
                } => {
                    if new_models.insert((model, level, solid_only)) {
                        (c.added_resident, c.build_scratch)
                    } else {
                        (0, 0)
                    }
                }
                _ => (c.added_resident, c.build_scratch),
            },
        );
        let ticks = self.last_tick.map_or(0, |last| tick.saturating_sub(last));
        let step = (RING / EASE_TICKS) * ticks as f32;
        let target_ring = if soft_ok { soft_ring } else { 0.0 };
        let active_ring = if !hard_ok || max_ring <= 0.0 {
            if !hard_ok && max_ring > 0.0 {
                self.stats.fallbacks += 1;
                log::warn!(
                    "RT tier caps exceeded even at 0 m (resident {} B, max {} B, max {} instances, \
                     tlas scratch {} B / {} B): using full cascades this frame",
                    base_resident,
                    self.caps.max_resident_bytes,
                    max_inst,
                    tlas_scratch,
                    self.caps.max_build_scratch_bytes,
                );
            }
            0.0
        } else {
            let prev = self
                .current_ring
                .unwrap_or_else(|| target_ring.min(hard_ring));
            let eased = if self.current_ring.is_none() {
                prev
            } else {
                prev + (target_ring - prev).clamp(-step, step)
            };
            let clamped = eased.min(max_ring);
            if clamped > hard_ring {
                self.stats.hard_shrinks += 1;
                if hard_ring <= 0.0 && max_ring > 0.0 {
                    self.stats.fallbacks += 1;
                }
                log::warn!("RT tier hard cap shrank ring from {clamped:.1} m to {hard_ring:.1} m");
                hard_ring
            } else {
                if target_ring < max_ring {
                    self.stats.soft_eases += 1;
                }
                if clamped <= 0.0 && max_ring > 0.0 {
                    self.stats.fallbacks += 1;
                    log::warn!(
                        "RT tier soft cap eased ring to 0 m: using full cascades this frame"
                    );
                }
                clamped
            }
        };
        let hard_ao_ring = if ao_enabled && active_ring > RT_AO_RADIUS {
            (active_ring - RT_AO_RADIUS)
                .min(resident_ao_radius)
                .max(0.0)
        } else {
            0.0
        };
        let active_ao_ring = ease_ao_ring(self.current_ao_ring, hard_ao_ring, step);
        self.current_ring = Some(active_ring);
        self.current_ao_ring = Some(active_ao_ring);
        self.last_tick = Some(tick);

        // Fallback frame (`active_ring <= 0.0`): shader skips ray queries
        // completely, so skip all BLAS/TLAS builds and charge 0 scratch.
        if active_ring <= 0.0 {
            let params = GpuRt {
                ring: [0.0, 0.0, REACH, SUN_RAYS as f32],
                eye_offset: volume.eye_offset_f32(),
                ao: [0.0, 0.0, RT_AO_RADIUS, RT_AO_RAYS as f32],
            };
            queue.write_buffer(&self.params, 0, bytemuck::bytes_of(&params));
            self.stats.ring = 0.0;
            self.stats.target_ring = target_ring;
            self.stats.ao_ring = 0.0;
            self.stats.instances = 0;
            self.stats.resident_bytes = self.resident_bytes();
            self.stats.build_scratch_bytes = 0;
            return;
        }

        // Emit every candidate with `r_enter <= active_ring` (and AO-only
        // candidates only within `active_ao_ring`).
        let mut n = 0usize;
        let mut build_scratch = tlas_scratch;
        let mut model_builds: Vec<(
            usize,
            usize,
            bool,
            ModelGeom,
            wgpu::BlasTriangleGeometrySizeDescriptor,
        )> = Vec::new();
        let mut body_builds: Vec<(
            EntityKey,
            &'a wgpu::Buffer,
            wgpu::BlasTriangleGeometrySizeDescriptor,
        )> = Vec::new();
        let mut terrain_builds: Vec<(NodeKey, u8, wgpu::BlasTriangleGeometrySizeDescriptor)> =
            Vec::new();
        let mut model_tlas: Vec<(usize, usize, bool, u8, [f32; 12])> = Vec::new();
        let mut body_tlas: Vec<(EntityKey, u8, [f32; 12])> = Vec::new();
        let mut terrain_tlas: Vec<(NodeKey, u8, [f32; 12])> = Vec::new();

        for c in &candidates {
            if c.r_enter > active_ring {
                break;
            }
            match c.kind {
                CandidateKind::Model {
                    model,
                    level,
                    solid_only,
                    mask,
                    transform,
                } => {
                    if mask == RT_MASK_AO && (active_ao_ring <= 0.0 || c.r_enter > active_ao_ring) {
                        continue;
                    }
                    let geom = if solid_only {
                        self.model_ao_geoms
                            .get(model)
                            .and_then(|row| row.get(level))
                            .copied()
                            .flatten()
                    } else {
                        self.model_geoms
                            .get(model)
                            .and_then(|row| row.get(level))
                            .copied()
                            .flatten()
                    };
                    let Some(geom) = geom else {
                        continue;
                    };
                    let store = if solid_only {
                        &mut self.models_ao
                    } else {
                        &mut self.models
                    };
                    if let Some(slot) = store.get_mut(model).and_then(|row| row.get_mut(level)) {
                        if slot.is_none() {
                            let desc = geom.size_desc();
                            let blas = create_model_blas(device, &desc);
                            *slot = Some(StaticBlas {
                                blas,
                                state: CompactState::PendingPrepare,
                                triangles: geom.triangles(),
                            });
                            build_scratch = build_scratch
                                .saturating_add(geom.triangles().saturating_mul(SCRATCH_PER_TRI));
                            model_builds.push((model, level, solid_only, geom, desc));
                        }
                        model_tlas.push((model, level, solid_only, mask, transform));
                    }
                }
                CandidateKind::Body {
                    index,
                    mask,
                    transform,
                } => {
                    if mask == RT_MASK_AO && (active_ao_ring <= 0.0 || c.r_enter > active_ao_ring) {
                        continue;
                    }
                    let inst = &bodies[index];
                    let Some((idx_buf, idx_count, positions)) = body_mesh(inst) else {
                        continue;
                    };
                    let Ok(vertex_count) = u32::try_from(positions.len()) else {
                        continue;
                    };
                    let desc = body_size_desc(vertex_count, idx_count);
                    let needs_rebuild = match self.body_blases.get_mut(&inst.key) {
                        Some(entry)
                            if entry.body == inst.body
                                && entry.garments == inst.garments
                                && entry.slice_idx == inst.slice_idx
                                && entry.vertex_count == vertex_count
                                && entry.index_count == idx_count =>
                        {
                            entry.last_frame = frame;
                            if entry.pose_sig != inst.pose_sig {
                                queue.write_buffer(
                                    &entry.vertex_buf,
                                    0,
                                    bytemuck::cast_slice(positions),
                                );
                                entry.pose_sig = inst.pose_sig;
                                true
                            } else {
                                false
                            }
                        }
                        _ => {
                            let bytes = bytemuck::cast_slice(positions);
                            let vertex_buf = device.create_buffer(&wgpu::BufferDescriptor {
                                label: Some("rt body positions"),
                                size: (bytes.len() as u64).max(16),
                                usage: wgpu::BufferUsages::BLAS_INPUT
                                    | wgpu::BufferUsages::COPY_DST,
                                mapped_at_creation: false,
                            });
                            queue.write_buffer(&vertex_buf, 0, bytes);
                            let blas = device.create_blas(
                                &wgpu::CreateBlasDescriptor {
                                    label: Some("rt body"),
                                    flags: wgpu::AccelerationStructureFlags::PREFER_FAST_BUILD,
                                    update_mode: wgpu::AccelerationStructureUpdateMode::Build,
                                },
                                wgpu::BlasGeometrySizeDescriptors::Triangles {
                                    descriptors: vec![desc.clone()],
                                },
                            );
                            self.body_blases.insert(
                                inst.key,
                                BodyBlas {
                                    body: inst.body,
                                    garments: inst.garments,
                                    slice_idx: inst.slice_idx,
                                    pose_sig: inst.pose_sig,
                                    vertex_count,
                                    index_count: idx_count,
                                    vertex_buf,
                                    blas,
                                    last_frame: frame,
                                },
                            );
                            true
                        }
                    };
                    if needs_rebuild {
                        build_scratch = build_scratch.saturating_add(
                            u64::from(idx_count / 3).saturating_mul(SCRATCH_PER_TRI),
                        );
                        body_builds.push((inst.key, idx_buf, desc));
                    }
                    body_tlas.push((inst.key, mask, transform));
                }
                CandidateKind::Terrain {
                    key,
                    slot,
                    transform,
                } => {
                    let idx_count = if slot == FULL_PATCH {
                        4 * QUADRANT_SURFACE_INDICES
                    } else {
                        QUADRANT_SURFACE_INDICES
                    };
                    if let Entry::Vacant(e) = self.terrain_blases.entry((key, slot)) {
                        let desc = terrain_size_desc(idx_count);
                        let blas = create_terrain_blas(device, &desc);
                        let tris = u64::from(idx_count / 3);
                        e.insert(StaticBlas {
                            blas,
                            state: CompactState::PendingPrepare,
                            triangles: tris,
                        });
                        build_scratch =
                            build_scratch.saturating_add(tris.saturating_mul(SCRATCH_PER_TRI));
                        terrain_builds.push((key, slot, desc));
                    }
                    terrain_tlas.push((key, slot, transform));
                }
            }
        }
        for (model, level, solid_only, mask, transform) in model_tlas {
            let store = if solid_only {
                &self.models_ao
            } else {
                &self.models
            };
            if let Some(sb) = store
                .get(model)
                .and_then(|row| row.get(level))
                .and_then(Option::as_ref)
                && let Some(slot) = self.tlas.get_mut_single(n)
            {
                *slot = Some(wgpu::TlasInstance::new(&sb.blas, transform, 0, mask));
                n += 1;
            }
        }
        for (key, mask, transform) in body_tlas {
            if let Some(entry) = self.body_blases.get(&key)
                && let Some(slot) = self.tlas.get_mut_single(n)
            {
                *slot = Some(wgpu::TlasInstance::new(&entry.blas, transform, 0, mask));
                n += 1;
            }
        }
        for (key, slot_id, transform) in terrain_tlas {
            if let Some(sb) = self.terrain_blases.get(&(key, slot_id))
                && let Some(slot) = self.tlas.get_mut_single(n)
            {
                *slot = Some(wgpu::TlasInstance::new(
                    &sb.blas,
                    transform,
                    0,
                    RT_MASK_SUN | RT_MASK_AO,
                ));
                n += 1;
            }
        }

        // Clear what last frame held beyond this frame's casters.
        for i in n..self.count {
            if let Some(slot) = self.tlas.get_mut_single(i) {
                *slot = None;
            }
        }
        self.count = n;
        let band = BAND.min(active_ring);
        let ao_band = BAND.min(active_ao_ring);
        let params = GpuRt {
            ring: [active_ring, band, REACH, SUN_RAYS as f32],
            eye_offset: volume.eye_offset_f32(),
            ao: [active_ao_ring, ao_band, RT_AO_RADIUS, RT_AO_RAYS as f32],
        };
        queue.write_buffer(&self.params, 0, bytemuck::bytes_of(&params));

        self.stats.ring = active_ring;
        self.stats.target_ring = target_ring;
        self.stats.ao_ring = active_ao_ring;
        self.stats.instances = u32::try_from(n).unwrap_or(u32::MAX);
        self.stats.resident_bytes = self.resident_bytes();
        self.stats.build_scratch_bytes = build_scratch;

        // Build all new/updated BLASes (models, bodies and terrain) and the TLAS
        // in one batch.
        let (model_vbuf, model_ibuf, model_stride) = model_buffers;
        let mut blas_entries =
            Vec::with_capacity(model_builds.len() + body_builds.len() + terrain_builds.len());
        for (model, level, solid_only, geom, desc) in &model_builds {
            let store = if *solid_only {
                &self.models_ao
            } else {
                &self.models
            };
            let ibuf = if *solid_only {
                &self.ao_indices
            } else {
                model_ibuf
            };
            if let Some(sb) = store
                .get(*model)
                .and_then(|row| row.get(*level))
                .and_then(Option::as_ref)
            {
                blas_entries.push(wgpu::BlasBuildEntry {
                    blas: &sb.blas,
                    geometry: wgpu::BlasGeometries::TriangleGeometries(vec![
                        wgpu::BlasTriangleGeometry {
                            size: desc,
                            vertex_buffer: model_vbuf,
                            first_vertex: geom.first_vertex,
                            vertex_stride: model_stride,
                            index_buffer: Some(ibuf),
                            first_index: Some(geom.first_index),
                            transform_buffer: None,
                            transform_buffer_offset: None,
                        },
                    ]),
                });
            }
        }
        for (key, idx_buf, desc) in &body_builds {
            if let Some(entry) = self.body_blases.get(key) {
                blas_entries.push(wgpu::BlasBuildEntry {
                    blas: &entry.blas,
                    geometry: wgpu::BlasGeometries::TriangleGeometries(vec![
                        wgpu::BlasTriangleGeometry {
                            size: desc,
                            vertex_buffer: &entry.vertex_buf,
                            first_vertex: 0,
                            vertex_stride: size_of::<[f32; 3]>() as u64,
                            index_buffer: Some(idx_buf),
                            first_index: Some(0),
                            transform_buffer: None,
                            transform_buffer_offset: None,
                        },
                    ]),
                });
            }
        }
        if let Some(t) = &terrain {
            let stride = size_of::<crate::terrain::TerrainVertex>() as u64;
            for (key, slot_id, desc) in &terrain_builds {
                if let (Some(sb), Some(patch)) = (
                    self.terrain_blases.get(&(*key, *slot_id)),
                    t.state.patches.get(key),
                ) {
                    let first_index = if *slot_id == FULL_PATCH {
                        0
                    } else {
                        u32::from(*slot_id) * QUADRANT_SURFACE_INDICES
                    };
                    blas_entries.push(wgpu::BlasBuildEntry {
                        blas: &sb.blas,
                        geometry: wgpu::BlasGeometries::TriangleGeometries(vec![
                            wgpu::BlasTriangleGeometry {
                                size: desc,
                                vertex_buffer: &patch.vertices,
                                first_vertex: 0,
                                vertex_stride: stride,
                                index_buffer: Some(&self.terrain_indices),
                                first_index: Some(first_index),
                                transform_buffer: None,
                                transform_buffer_offset: None,
                            },
                        ]),
                    });
                }
            }
        }
        encoder.build_acceleration_structures(blas_entries.iter(), std::iter::once(&self.tlas));
    }
}

fn body_size_desc(vertex_count: u32, index_count: u32) -> wgpu::BlasTriangleGeometrySizeDescriptor {
    wgpu::BlasTriangleGeometrySizeDescriptor {
        vertex_format: wgpu::VertexFormat::Float32x3,
        vertex_count,
        index_format: Some(wgpu::IndexFormat::Uint32),
        index_count: Some(index_count),
        flags: wgpu::AccelerationStructureGeometryFlags::OPAQUE,
    }
}

fn terrain_size_desc(index_count: u32) -> wgpu::BlasTriangleGeometrySizeDescriptor {
    wgpu::BlasTriangleGeometrySizeDescriptor {
        vertex_format: wgpu::VertexFormat::Float32x3,
        vertex_count: PATCH_SURFACE_VERTICES,
        index_format: Some(wgpu::IndexFormat::Uint32),
        index_count: Some(index_count),
        flags: wgpu::AccelerationStructureGeometryFlags::OPAQUE,
    }
}

fn create_model_blas(
    device: &wgpu::Device,
    desc: &wgpu::BlasTriangleGeometrySizeDescriptor,
) -> wgpu::Blas {
    device.create_blas(
        &wgpu::CreateBlasDescriptor {
            label: Some("rt model"),
            flags: wgpu::AccelerationStructureFlags::ALLOW_COMPACTION
                | wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE,
            update_mode: wgpu::AccelerationStructureUpdateMode::Build,
        },
        wgpu::BlasGeometrySizeDescriptors::Triangles {
            descriptors: vec![desc.clone()],
        },
    )
}

fn create_terrain_blas(
    device: &wgpu::Device,
    desc: &wgpu::BlasTriangleGeometrySizeDescriptor,
) -> wgpu::Blas {
    device.create_blas(
        &wgpu::CreateBlasDescriptor {
            label: Some("rt terrain"),
            flags: wgpu::AccelerationStructureFlags::ALLOW_COMPACTION
                | wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE,
            update_mode: wgpu::AccelerationStructureUpdateMode::Build,
        },
        wgpu::BlasGeometrySizeDescriptors::Triangles {
            descriptors: vec![desc.clone()],
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swept_volume_includes_up_light_casters_and_excludes_down_light() {
        let eye = DVec3::new(100.0, 5.0, -50.0);
        let sun = DVec3::new(-0.866, 0.5, 0.0).normalize();
        let vol = CasterVolume::new(eye, Some(sun), 0.01, 120.0, Some(1000.0));
        assert_eq!(
            vol.r_enter_sphere(eye + DVec3::new(-100.0, 20.0, 0.0), 1.0),
            Some(0.0)
        );
        assert_eq!(
            vol.r_enter_sphere(eye + DVec3::new(80.0, 0.0, 0.0), 1.0),
            None
        );
        assert_eq!(
            vol.r_enter_xz_rect([eye.x - 110.0, eye.z - 10.0], [eye.x - 80.0, eye.z + 10.0]),
            Some(0.0)
        );
        assert_eq!(
            vol.r_enter_xz_rect([eye.x - 10.0, eye.z + 70.0], [eye.x + 10.0, eye.z + 90.0]),
            None
        );
    }

    #[test]
    fn terrain_view_distance_clamps_ring() {
        let eye = DVec3::ZERO;
        let sun = DVec3::new(-1.0, 0.5, 0.0).normalize();
        let full = CasterVolume::new(eye, Some(sun), 0.01, 120.0, Some(500.0));
        assert!((full.max_ring - 60.0).abs() < 1e-6);
        let short = CasterVolume::new(eye, Some(sun), 0.01, 120.0, Some(130.0));
        assert!(short.max_ring < 30.0 && short.max_ring > 15.0);
        let tiny = CasterVolume::new(eye, Some(sun), 0.01, 120.0, Some(80.0));
        assert_eq!(tiny.max_ring, 0.0);
    }

    #[test]
    fn cap_sizing_never_splits_a_radius_and_falls_back_when_zero_exceeds() {
        let make = |r_enter| Candidate {
            r_enter,
            scene_resident: 100,
            scene_scratch: 0,
            added_resident: 100,
            build_scratch: 100,
            kind: CandidateKind::Model {
                model: 0,
                level: 0,
                solid_only: false,
                mask: RT_MASK_SUN | RT_MASK_AO,
                transform: [0.0; 12],
            },
        };
        let list = vec![make(0.0), make(0.0), make(20.0), make(20.0), make(40.0)];
        // Cap of 3 instances keeps r=0 (2 casters), excludes both casters at r=20.
        let (ok, r) = max_radius_under(
            &list,
            60.0,
            (0, 0),
            Budget {
                instances: 3,
                resident: u64::MAX,
                scratch: u64::MAX,
            },
            |c| (c.added_resident, c.build_scratch),
        );
        assert!(ok);
        assert!(r < 20.0 && r > 19.0, "got {r}");
        // Cap of 1 instance fails even at r=0 -> fallback.
        let (ok0, r0) = max_radius_under(
            &list,
            60.0,
            (0, 0),
            Budget {
                instances: 1,
                resident: u64::MAX,
                scratch: u64::MAX,
            },
            |c| (c.added_resident, c.build_scratch),
        );
        assert!(!ok0 && r0 == 0.0);
        // Base scratch exceeding scratch cap fails even at r=0 -> fallback.
        let (ok_s, r_s) = max_radius_under(
            &list,
            60.0,
            (0, 128),
            Budget {
                instances: 10,
                resident: u64::MAX,
                scratch: 64,
            },
            |c| (c.added_resident, c.build_scratch),
        );
        assert!(!ok_s && r_s == 0.0);
    }

    #[test]
    fn rt_ao_basis_is_orthonormal_and_continuous_across_equator() {
        let basis = |n: Vec3| -> (Vec3, Vec3) {
            if n.y < -0.9999 {
                let t = Vec3::Z.cross(n).normalize();
                return (t, n.cross(t));
            }
            let a = -1.0 / (1.0 + n.y);
            let b = n.x * n.z * a;
            let t = Vec3::new(1.0 + n.x * n.x * a, -n.x, b);
            let bt = Vec3::new(b, -n.z, 1.0 + n.z * n.z * a);
            (t, bt)
        };
        // Check orthonormality across all octants and both poles.
        for &(x, y, z) in &[
            (0.0, 1.0, 0.0),
            (0.0, -1.0, 0.0),
            (1.0, 0.0, 0.0),
            (-1.0, 0.0, 0.0),
            (0.0, 0.0, 1.0),
            (0.0, 0.0, -1.0),
            (1.0, 1.0, 1.0),
            (-1.0, 0.5, 0.25),
            (0.3, -0.7, -0.6),
            (0.01, -0.9998, 0.01),
            (0.0, -0.99995, 0.01),
        ] {
            let n = Vec3::new(x, y, z).normalize();
            let (t, bt) = basis(n);
            assert!(
                (t.length() - 1.0).abs() < 1e-4,
                "n={n:?} |t|={}",
                t.length()
            );
            assert!(
                (bt.length() - 1.0).abs() < 1e-4,
                "n={n:?} |bt|={}",
                bt.length()
            );
            assert!(t.dot(n).abs() < 1e-4, "n={n:?} t.n={}", t.dot(n));
            assert!(bt.dot(n).abs() < 1e-4, "n={n:?} bt.n={}", bt.dot(n));
            assert!(t.dot(bt).abs() < 1e-4, "n={n:?} t.bt={}", t.dot(bt));
        }
        // Check continuity across the entire vertical equator (n.y = ±1e-7).
        for step in 0..36 {
            let phi = (step as f32) * std::f32::consts::TAU / 36.0;
            let (c, s) = (oxel_core::libm::cosf(phi), oxel_core::libm::sinf(phi));
            let n_pos = Vec3::new(c, 1e-7, s).normalize();
            let n_neg = Vec3::new(c, -1e-7, s).normalize();
            let (tp, btp) = basis(n_pos);
            let (tn, btn) = basis(n_neg);
            assert!(
                (tp - tn).length() < 1e-5 && (btp - btn).length() < 1e-5,
                "equator discontinuity at phi={phi}: dp={}, dbt={}",
                (tp - tn).length(),
                (btp - btn).length()
            );
        }
    }

    #[test]
    fn rt_color_attachments_fit_default_32_byte_limit() {
        let formats = [
            wgpu::TextureFormat::Rgba16Float, // lit
            wgpu::TextureFormat::R32Float,    // dist
            wgpu::TextureFormat::R8Uint,      // mask
            wgpu::TextureFormat::Rgba16Float, // ambient
            wgpu::TextureFormat::Rgba16Float, // normal
            RT_AO_FORMAT,                     // rt_ao (Rg8Unorm)
        ];
        // WebGPU / wgpu-types `target_pixel_byte_cost` + `target_component_alignment`
        // packing calculation.
        let mut total = 0u32;
        for fmt in formats {
            let align = fmt.target_component_alignment().expect("renderable");
            let cost = fmt.target_pixel_byte_cost().expect("renderable");
            total = total.next_multiple_of(align) + cost;
        }
        assert_eq!(total, 32, "6 RT shading targets must pack into 32 B/sample");
        assert!(
            total <= wgpu::Limits::default().max_color_attachment_bytes_per_sample,
            "RT targets ({total} B) exceed default WebGPU 32 B/sample limit"
        );
    }

    #[test]
    fn rt_composite_source_rewrites_cleanly() {
        let base = concat!(
            include_str!("shaders/sun_debug.wgsl"),
            include_str!("shaders/water_optics.wgsl"),
            include_str!("shaders/composite.wgsl")
        );
        let rewritten = composite_source(base).expect("composite source rewrites");
        assert!(rewritten.contains("ao = composite_ao(pix, center, n, mask);"));
        assert!(rewritten.contains("@group(0) @binding(12) var rt_ao_tex: texture_2d<f32>;"));
        assert!(!rewritten.contains("        ao = ssao(center, n);"));
    }

    #[test]
    fn ao_ring_tracks_residency_easing_and_fallback() {
        // First frame initializes directly to hard_ao_ring.
        assert_eq!(ease_ao_ring(None, 59.0, 0.0), 59.0);
        // Async frame 0 with missing column near eye starts at 0.
        assert_eq!(ease_ao_ring(None, 0.0, 0.0), 0.0);
        // Once columns arrive, eases upward by step (RING / EASE_TICKS = 2.0 m/tick).
        let r1 = ease_ao_ring(Some(0.0), 59.0, 2.0);
        assert_eq!(r1, 2.0);
        let r2 = ease_ao_ring(Some(r1), 59.0, 2.0);
        assert_eq!(r2, 4.0);
        // Resume on the saved tick (step == 0.0) reproduces mid-ease ring identically.
        assert_eq!(ease_ao_ring(Some(r2), 59.0, 0.0), 4.0);
        // Shrinking residency or hard cap clamps downward immediately.
        assert_eq!(ease_ao_ring(Some(45.0), 22.0, 2.0), 22.0);
        // Hard fallback or disabled AO drops immediately to 0.
        assert_eq!(ease_ao_ring(Some(45.0), 0.0, 2.0), 0.0);
    }
}
