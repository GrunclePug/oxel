//! The ray-traced tier (docs/raytracing.md, step 2): traced sun and moon
//! shadows from models, terrain hills, posed skinned bodies (with cutout parts
//! left out), and foliage proxies; far casters beyond the cutoff plane; cap
//! easing and cascade fallback; low-sun and concave-corner self-intersection
//! freedom; same-driver repeatability; and the raster tier left untouched.

use std::path::Path;
use std::sync::Arc;

use oxel_asset::mesh::{FLAG_PBR, Surface};
use oxel_asset::{
    AnimId, AssetSet, BodyId, MATERIAL_DENSITY, MaterialData, MaterialId, MaterialMaps, MeshData,
    ModelId,
};
use oxel_core::glam::{DQuat, DVec3};
use oxel_core::snapshot::Sky;
use oxel_core::{
    AnimState, CameraState, Clip, EntityKey, Environment, Instance, InstanceFlags, Skinned,
    Snapshot, Tick, libm,
};
use oxel_render::foliage::Plant;
use oxel_render::{
    AdapterChoice, Gpu, Image, RenderConfig, RenderError, Renderer, RtCaps, TERRAIN_MATERIALS,
    Terrain, TerrainField, TerrainSamples, Tier, Tolerance, check_golden,
};

fn place(key: u64, model: u32, pos: DVec3) -> Instance {
    Instance {
        key: EntityKey(key),
        model: ModelId(model),
        pos,
        rot: DQuat::IDENTITY,
        scale: 1.0,
        flags: InstanceFlags::STATIC | InstanceFlags::CASTS_SHADOW,
        fade: 0,
        skinned: None,
    }
}

fn brightness(p: [u8; 4]) -> u32 {
    u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2])
}

fn sun_sky(elevation_deg: f64) -> (DVec3, Sky) {
    let e = elevation_deg.to_radians();
    let sun = DVec3::new(-libm::cos(e), libm::sin(e), 0.0);
    let sky = Sky {
        hour: 15.0,
        sun,
        moon: -sun,
        pole: DVec3::new(0.0, 0.7, -0.7).normalize(),
        illuminance: 8.0,
        haze: 1.0,
        daylight: 1.0,
    };
    (sun, sky)
}

fn look_at(eye: DVec3, at: DVec3) -> CameraState {
    let f = (at - eye).normalize();
    CameraState {
        pos: eye,
        yaw: libm::atan2(-f.x, -f.z),
        pitch: libm::asin(f.y),
        ..Default::default()
    }
}

fn terrain_assets(extra_meshes: Vec<MeshData>) -> (AssetSet, [MaterialId; TERRAIN_MATERIALS]) {
    let mut set = AssetSet::from_meshes(extra_meshes, Vec::new());
    for i in 0..TERRAIN_MATERIALS {
        set.maps.push(MaterialMaps::filled(
            &format!("rt_mat_{i}"),
            [170, 175, 165],
            200,
            0,
        ));
        set.materials.push(MaterialData {
            surface: Surface {
                flags: FLAG_PBR,
                layer: i as u32,
                ..Surface::textured(i as u32, MATERIAL_DENSITY)
            },
            color: [0.6, 0.6, 0.6],
        });
    }
    let ids = std::array::from_fn(|i| MaterialId(i as u32));
    (set, ids)
}

/// A 4 m column on open ground under a sun 35 degrees up in the west,
/// rendered in `tier`: the image and where its shadow's points fall.
fn column(tier: Tier) -> (Image, Vec<u32>, Vec<u32>) {
    let gpu = Gpu::new_tier(&AdapterChoice::Software, tier).unwrap_or_else(|e| panic!("{e}"));
    let assets = AssetSet::from_meshes(
        vec![
            MeshData::cuboid([80.0, 0.2, 80.0], [0.6, 0.6, 0.6]),
            MeshData::cuboid([0.6, 4.0, 0.6], [0.6, 0.6, 0.6]),
        ],
        Vec::new(),
    );
    let (sun, sky) = sun_sky(35.0);
    let top = DVec3::new(0.0, 4.0, 0.0);
    let tip = top - sun * (top.y / sun.y);
    let eye = DVec3::new(tip.x * 0.5, 7.0, 9.0);
    let at = DVec3::new(tip.x * 0.5, 0.0, 0.0);
    let snapshot = Snapshot {
        camera: look_at(eye, at),
        instances: vec![
            place(1, 0, DVec3::new(0.0, -0.1, 0.0)),
            place(2, 1, DVec3::new(0.0, 2.0, 0.0)),
        ],
        environment: Environment {
            ambient: [0.0; 3],
            fog: None,
            weather: Default::default(),
            sky: Some(sky),
        },
        ..Default::default()
    };
    let mut config = RenderConfig::default();
    config.stabilizer.enabled = false;
    let mut renderer = Renderer::new(&gpu, config, &assets).expect("renderer");
    let info = renderer.render(&gpu, &snapshot, &snapshot, 1.0);
    let image = renderer.capture_canvas(&gpu).expect("capture");
    let pixel = |p: DVec3| {
        let c = info.projection.world_to_canvas(p).expect("in front");
        brightness(image.get(c.x as u32, c.y as u32))
    };
    let along = |d: f64| DVec3::new(d, 0.0, 0.0);
    let shadow = [along(tip.x * 0.5), along(tip.x - 0.4)].map(pixel).to_vec();
    let lit = [
        along(tip.x + 0.4),
        DVec3::new(tip.x * 0.5, 0.0, 1.2),
        along(-tip.x * 0.5),
    ]
    .map(pixel)
    .to_vec();
    (image, shadow, lit)
}

/// The traced sun shadows the ground where the column's top puts it, like
/// the cascades do, and the two tiers otherwise agree.
#[test]
fn the_traced_sun_shadows_where_the_geometry_says() {
    let out =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/oxel-test-out/rt");
    std::fs::create_dir_all(&out).expect("out dir");
    let (raster, _, _) = column(Tier::Raster);
    let (traced, shadow, lit) = column(Tier::Rt);
    raster
        .write_png(&out.join("column-raster.png"))
        .expect("png");
    traced.write_png(&out.join("column-rt.png")).expect("png");
    let darkest_lit = lit.iter().copied().min().expect("points");
    for s in &shadow {
        assert!(
            s * 3 < darkest_lit * 2,
            "traced shadow {s} against the darkest lit point {darkest_lit}"
        );
    }
    let differ = raster
        .rgba
        .chunks(4)
        .zip(traced.rgba.chunks(4))
        .filter(|(a, b)| a.iter().zip(b.iter()).any(|(x, y)| x.abs_diff(*y) > 24))
        .count();
    let total = raster.rgba.len() / 4;
    println!("{differ} of {total} pixels differ by more than 24");
    assert!(differ * 20 < total, "{differ} of {total} pixels differ");
}

/// Asking for `Tier::Rt` in `RenderConfig` on a `Tier::Raster` device fails loudly.
#[test]
fn rt_config_rejected_on_raster_device() {
    let gpu = Gpu::new(&AdapterChoice::Software).unwrap_or_else(|e| panic!("{e}"));
    let assets = AssetSet::from_meshes(
        vec![MeshData::cuboid([1.0, 1.0, 1.0], [0.5, 0.5, 0.5])],
        Vec::new(),
    );
    let config = RenderConfig {
        tier: Some(Tier::Rt),
        ..Default::default()
    };
    let err = match Renderer::new(&gpu, config, &assets) {
        Err(e) => e,
        Ok(_) => panic!("Rt config on Raster device must fail"),
    };
    assert!(
        matches!(err, RenderError::RtUnavailable { .. }),
        "expected RtUnavailable, got {err:?}"
    );
}

/// A steep 12 m ridge in the west (`-X`) overlooking a flat valley at `y = 0`,
/// with an optional tree proxy planted on the flat ground.
struct RidgeField {
    ridge: bool,
    plant: Option<Plant>,
}

impl RidgeField {
    fn height(&self, x: f64) -> f64 {
        if !self.ridge || x >= -6.0 {
            return 0.0;
        }
        // Smooth ridge cresting at x = -14 (height 12 m), back down past x = -22.
        let t = ((x + 14.0) / 8.0).abs();
        if t >= 1.0 {
            0.0
        } else {
            let s = 1.0 - t * t * (3.0 - 2.0 * t);
            12.0 * s
        }
    }
}

impl TerrainField for RidgeField {
    fn bounds(&self) -> ([f64; 2], [f64; 2]) {
        ([-256.0, -256.0], [256.0, 256.0])
    }
    fn sea_level(&self) -> Option<f64> {
        None
    }
    fn ocean_domain(&self) -> Option<oxel_render::terrain::OceanDomain> {
        None
    }
    fn sea_look(&self) -> oxel_core::water::WaterLook {
        Default::default()
    }
    fn water_geometry(&self) -> Option<oxel_core::water::WaterScene> {
        None
    }
    fn sample(&self, origin: [f64; 2], spacing: f64, side: usize) -> TerrainSamples {
        let n = side * side;
        let mut heights = Vec::with_capacity(n);
        let mut normals = Vec::with_capacity(n);
        let mut weights = Vec::with_capacity(n);
        let mut water = Vec::with_capacity(n);
        for _j in 0..side {
            for i in 0..side {
                let x = origin[0] + i as f64 * spacing;
                let h = self.height(x);
                let dh = (self.height(x + 0.5) - self.height(x - 0.5)) / 1.0;
                let norm = DVec3::new(-dh, 1.0, 0.0).normalize().as_vec3().to_array();
                heights.push(h as f32);
                normals.push(norm);
                let mut w = [0u8; TERRAIN_MATERIALS];
                w[0] = 255;
                weights.push(w);
                water.push(f32::NAN);
            }
        }
        let _ = origin[1];
        TerrainSamples {
            side,
            heights,
            normals,
            weights,
            water,
        }
    }
    fn foliage(&self, cx: i32, cz: i32) -> Vec<Plant> {
        if let Some(p) = &self.plant
            && cx == (p.pos.x / 64.0).floor() as i32
            && cz == (p.pos.z / 64.0).floor() as i32
        {
            return vec![p.clone()];
        }
        Vec::new()
    }
}

/// Hills and slopes cast traced shadows onto the valley floor, even when the
/// hill stands off camera, and foliage proxies cast traced shadows onto terrain.
#[test]
fn terrain_ridge_and_foliage_proxy_cast_traced_shadows() {
    let gpu = Gpu::new_tier(&AdapterChoice::Software, Tier::Rt).unwrap_or_else(|e| panic!("{e}"));
    let (sun, sky) = sun_sky(30.0);
    // 1. Ridge at x = -14, height 12 m -> shadow tip at x = -14 + 12 / tan(30°) ≈ +6.8 m.
    {
        let (assets, mats) = terrain_assets(Vec::new());
        let mut config = RenderConfig::default();
        config.stabilizer.enabled = false;
        let mut renderer = Renderer::new(&gpu, config, &assets).expect("renderer");
        renderer
            .set_terrain(
                &gpu,
                Some(Terrain {
                    field: Arc::new(RidgeField {
                        ridge: true,
                        plant: None,
                    }),
                    materials: mats,
                    view_distance: 256.0,
                }),
            )
            .expect("terrain");
        // Camera looks east (+X), so the western ridge is completely behind the camera!
        let eye = DVec3::new(-2.0, 6.0, 0.0);
        let at = DVec3::new(14.0, 0.0, 0.0);
        let snap = Snapshot {
            camera: look_at(eye, at),
            environment: Environment {
                ambient: [0.0; 3],
                sky: Some(sky),
                ..Default::default()
            },
            ..Default::default()
        };
        let info = renderer.render(&gpu, &snap, &snap, 1.0);
        let img = renderer.capture_canvas(&gpu).expect("capture");
        let px = |x: f64| {
            let c = info
                .projection
                .world_to_canvas(DVec3::new(x, 0.0, 0.0))
                .expect("in front");
            brightness(img.get(c.x as u32, c.y as u32))
        };
        let in_shadow = px(3.0);
        let in_sun = px(14.0);
        assert!(
            in_shadow * 3 < in_sun * 2,
            "off-camera ridge failed to shadow valley: shadow={in_shadow}, lit={in_sun}"
        );
    }

    // 2. Foliage opaque proxy (`plant.mid`: 1 m wide, 5 m tall pillar) at (-2, 0, 0)
    //    on flat terrain casts its shadow east onto x ≈ +3 m.
    {
        let proxy_mesh = MeshData::cuboid([1.2, 5.0, 1.2], [0.2, 0.5, 0.2]);
        let (assets, mats) = terrain_assets(vec![proxy_mesh]);
        let mut config = RenderConfig::default();
        config.stabilizer.enabled = false;
        let mut renderer = Renderer::new(&gpu, config, &assets).expect("renderer");
        let plant = Plant {
            key: EntityKey(1 << 63),
            pos: DVec3::new(-2.0, 2.5, 0.0),
            yaw: 0.0,
            tilt: DQuat::IDENTITY,
            scale: 1.0,
            near: ModelId(0),
            mid: ModelId(0),
            impostors: [ModelId(0); 8],
            range: 200.0,
            near_range: 0.0,
            casts_shadow: true,
        };
        renderer
            .set_terrain(
                &gpu,
                Some(Terrain {
                    field: Arc::new(RidgeField {
                        ridge: false,
                        plant: Some(plant),
                    }),
                    materials: mats,
                    view_distance: 256.0,
                }),
            )
            .expect("terrain");
        let tip = -2.0 + 5.0 / (sun.y / -sun.x);
        let eye = DVec3::new(2.0, 7.0, 10.0);
        let snap = Snapshot {
            camera: look_at(eye, DVec3::new(2.0, 0.0, 0.0)),
            environment: Environment {
                ambient: [0.0; 3],
                sky: Some(sky),
                ..Default::default()
            },
            ..Default::default()
        };
        let info = renderer.render(&gpu, &snap, &snap, 1.0);
        let img = renderer.capture_canvas(&gpu).expect("capture");
        let px = |p: DVec3| {
            let c = info.projection.world_to_canvas(p).expect("in front");
            brightness(img.get(c.x as u32, c.y as u32))
        };
        let in_shadow = px(DVec3::new(2.0, 0.0, 0.0));
        let in_sun = px(DVec3::new(tip + 2.0, 0.0, 0.0));
        let beside = px(DVec3::new(2.0, 0.0, 2.5));
        assert!(
            in_shadow * 3 < in_sun.min(beside) * 2,
            "foliage proxy failed to shadow terrain: shadow={in_shadow}, sun={in_sun}, beside={beside}"
        );
    }
}

/// A skinned body casts traced shadows, rebuilds its BLAS when its pose moves,
/// and still casts when `SHADOW_ONLY` (first-person player).
#[test]
fn skinned_body_casts_traced_shadow_and_updates_on_pose() {
    const RAISE: &str = r#"Anim(
        skeleton: "woman",
        length: 40,
        looped: false,
        interp: Linear,
        tracks: [
            (bone: "upperarm_l", rot: [(0, (0.0, 0.0, 0.0)), (40, (0.0, 0.0, 130.0))]),
        ],
    )"#;
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games/demo/assets");
    let (sources, binaries) = oxel_asset::build::read_body(&root, "woman").expect("woman body");
    let mut text: Vec<(&str, &str)> = sources
        .iter()
        .map(|(n, s)| (n.as_str(), s.as_str()))
        .collect();
    text.push(("anim/raise.ron", RAISE));
    let bins: Vec<(&str, &[u8])> = binaries
        .iter()
        .map(|(n, b)| (n.as_str(), b.as_slice()))
        .collect();
    let mut assets = AssetSet::build_with(&text, &bins).expect("assets");
    let floor = MeshData::cuboid([40.0, 0.2, 40.0], [0.65, 0.65, 0.65]);
    assets.models = AssetSet::from_meshes(vec![floor], Vec::new()).models;

    let gpu = Gpu::new_tier(&AdapterChoice::Software, Tier::Rt).unwrap_or_else(|e| panic!("{e}"));
    let mut config = RenderConfig::default();
    config.stabilizer.enabled = false;
    let mut renderer = Renderer::new(&gpu, config, &assets).expect("renderer");
    let (_sun, sky) = sun_sky(30.0);
    let make_snap = |tick: u64, shadow_only: bool| Snapshot {
        tick: Tick(tick),
        camera: look_at(DVec3::new(1.5, 4.5, 4.5), DVec3::new(1.2, 0.0, 0.0)),
        instances: vec![
            place(1, 0, DVec3::new(0.0, -0.1, 0.0)),
            Instance {
                key: EntityKey(10),
                model: ModelId(0),
                pos: DVec3::ZERO,
                rot: DQuat::IDENTITY,
                scale: 1.0,
                flags: if shadow_only {
                    InstanceFlags::CASTS_SHADOW | InstanceFlags::SHADOW_ONLY
                } else {
                    InstanceFlags::CASTS_SHADOW
                },
                fade: 0,
                skinned: Some(Skinned::new(
                    BodyId(0),
                    AnimState::new(Clip::new(AnimId(0), Tick(0))),
                )),
            },
        ],
        environment: Environment {
            ambient: [0.0; 3],
            sky: Some(sky),
            ..Default::default()
        },
        ..Default::default()
    };

    // Frame 0 (arms down)
    let snap0 = make_snap(0, false);
    let info0 = renderer.render(&gpu, &snap0, &snap0, 1.0);
    let img0 = renderer.capture_canvas(&gpu).expect("capture 0");
    let px = |img: &Image, info: &oxel_render::FrameInfo, p: DVec3| {
        let c = info.projection.world_to_canvas(p).expect("in front");
        brightness(img.get(c.x as u32, c.y as u32))
    };
    let body_shadow = px(&img0, &info0, DVec3::new(1.5, 0.0, 0.0));
    let lit = px(&img0, &info0, DVec3::new(1.5, 0.0, 1.8));
    assert!(
        body_shadow * 3 < lit * 2,
        "body failed to cast traced shadow: shadow={body_shadow}, lit={lit}"
    );

    // Frame 40 (left arm raised) -> shadow pixels on the ground must move.
    let snap40 = make_snap(40, false);
    renderer.render(&gpu, &snap40, &snap40, 1.0);
    let img40 = renderer.capture_canvas(&gpu).expect("capture 40");
    let changed = img0
        .rgba
        .chunks(4)
        .zip(img40.rgba.chunks(4))
        .filter(|(a, b)| a.iter().zip(b.iter()).any(|(x, y)| x.abs_diff(*y) > 20))
        .count();
    assert!(
        changed > 20,
        "raising her arm should update her posed shadow ({changed} pixels changed)"
    );

    // First-person SHADOW_ONLY body still casts its shadow onto the ground.
    let snap_fp = make_snap(0, true);
    let info_fp = renderer.render(&gpu, &snap_fp, &snap_fp, 1.0);
    let img_fp = renderer.capture_canvas(&gpu).expect("capture fp");
    let fp_shadow = px(&img_fp, &info_fp, DVec3::new(1.5, 0.0, 0.0));
    let fp_lit = px(&img_fp, &info_fp, DVec3::new(1.5, 0.0, 1.8));
    assert!(
        fp_shadow * 3 < fp_lit * 2,
        "SHADOW_ONLY body failed to cast traced shadow: shadow={fp_shadow}, lit={fp_lit}"
    );
}

/// Overlapping near (< 120 m) and far (> 120 m) casters across the cutoff plane,
/// plus a caster straddling the cutoff plane at 120 m (no light leak line).
#[test]
fn overlapping_near_and_far_casters_across_cutoff_plane() {
    let gpu = Gpu::new_tier(&AdapterChoice::Software, Tier::Rt).unwrap_or_else(|e| panic!("{e}"));
    let assets = AssetSet::from_meshes(
        vec![
            // 0: receiver floor
            MeshData::cuboid([60.0, 0.2, 60.0], [0.65, 0.65, 0.65]),
            // 1: near blocker (4 m cube)
            MeshData::cuboid([4.0, 4.0, 4.0], [0.5, 0.5, 0.5]),
            // 2: far / boundary blocker (10 m cube)
            MeshData::cuboid([10.0, 10.0, 10.0], [0.5, 0.5, 0.5]),
        ],
        Vec::new(),
    );
    let (sun, sky) = sun_sky(35.0);
    let along_sun = |target: DVec3, dist: f64| target + sun * dist;
    let near_only = DVec3::new(0.0, 0.0, -8.0);
    let cutoff_pt = DVec3::new(0.0, 0.0, 0.0);
    let overlap_pt = DVec3::new(0.0, 0.0, 8.0);
    let far_only = DVec3::new(0.0, 0.0, 16.0);
    let lit_pt = DVec3::new(0.0, 0.0, -16.0);

    let snap = Snapshot {
        camera: look_at(DVec3::new(22.0, 16.0, 0.0), DVec3::new(0.0, 0.0, 0.0)),
        instances: vec![
            place(1, 0, DVec3::new(0.0, -0.1, 0.0)),
            // Near caster 15 m up-light from near_only
            place(2, 1, along_sun(near_only, 15.0)),
            // Boundary caster right on the 120 m cutoff plane
            place(3, 2, along_sun(cutoff_pt, 120.0)),
            // Overlapping pair: near at 15 m AND far at 180 m on overlap_pt
            place(4, 1, along_sun(overlap_pt, 15.0)),
            place(5, 2, along_sun(overlap_pt, 180.0)),
            // Far-only caster at 180 m up-light from far_only
            place(6, 2, along_sun(far_only, 180.0)),
        ],
        environment: Environment {
            ambient: [0.0; 3],
            sky: Some(sky),
            ..Default::default()
        },
        ..Default::default()
    };
    let mut config = RenderConfig::default();
    config.stabilizer.enabled = false;
    let mut renderer = Renderer::new(&gpu, config, &assets).expect("renderer");
    let info = renderer.render(&gpu, &snap, &snap, 1.0);
    let img = renderer.capture_canvas(&gpu).expect("capture");
    let px = |p: DVec3| {
        let c = info.projection.world_to_canvas(p).expect("in front");
        brightness(img.get(c.x as u32, c.y as u32))
    };
    let lit = px(lit_pt);
    for (name, pt) in [
        ("near-only", near_only),
        ("cutoff-120m", cutoff_pt),
        ("near+far-overlap", overlap_pt),
        ("far-only-180m", far_only),
    ] {
        let s = px(pt);
        assert!(
            s * 3 < lit * 2,
            "{name} should be shadowed: got {s} vs lit {lit}"
        );
    }

    // Partial near blocker (cube edge centered on the sun ray so ~half the
    // disk rays miss the near caster): adding the far caster at 180 m must
    // darken the receiver further through `sun_shadow_far`.
    let partial_near_pos = along_sun(overlap_pt, 15.0) + DVec3::new(0.0, 0.0, 2.0);
    let snap_partial_near = Snapshot {
        instances: vec![
            place(1, 0, DVec3::new(0.0, -0.1, 0.0)),
            place(4, 1, partial_near_pos),
        ],
        ..snap.clone()
    };
    let info_pn = renderer.render(&gpu, &snap_partial_near, &snap_partial_near, 1.0);
    let img_pn = renderer.capture_canvas(&gpu).expect("capture partial near");
    let px_of = |img: &Image, info: &oxel_render::FrameInfo, p: DVec3| {
        let c = info.projection.world_to_canvas(p).expect("in front");
        brightness(img.get(c.x as u32, c.y as u32))
    };
    let partial_only = px_of(&img_pn, &info_pn, overlap_pt);
    let partial_lit = px_of(&img_pn, &info_pn, lit_pt);

    let snap_partial_both = Snapshot {
        instances: vec![
            place(1, 0, DVec3::new(0.0, -0.1, 0.0)),
            place(4, 1, partial_near_pos),
            place(5, 2, along_sun(overlap_pt, 180.0)),
        ],
        ..snap
    };
    let info_pb = renderer.render(&gpu, &snap_partial_both, &snap_partial_both, 1.0);
    let img_pb = renderer.capture_canvas(&gpu).expect("capture partial both");
    let partial_with_far = px_of(&img_pb, &info_pb, overlap_pt);
    assert!(
        partial_only < partial_lit - 20 && partial_with_far + 20 < partial_only,
        "partial near blocker should leave room for far filter to darken further: \
         lit={partial_lit}, partial_near={partial_only}, partial_near+far={partial_with_far}"
    );
}

/// CPU caps ease the ring down without dropping casters inside it, and a hard
/// cap exceeded even at 0 m falls back cleanly to full cascades.
#[test]
fn caps_ease_ring_and_fall_back_to_cascades() {
    let gpu = Gpu::new_tier(&AdapterChoice::Software, Tier::Rt).unwrap_or_else(|e| panic!("{e}"));
    let assets = AssetSet::from_meshes(
        vec![
            MeshData::cuboid([80.0, 0.2, 80.0], [0.6, 0.6, 0.6]),
            MeshData::cuboid([0.6, 4.0, 0.6], [0.6, 0.6, 0.6]),
        ],
        Vec::new(),
    );
    let (sun, sky) = sun_sky(35.0);
    let tip = DVec3::new(0.0, 4.0, 0.0) - sun * (4.0 / sun.y);
    let eye = DVec3::new(tip.x * 0.5, 7.0, 9.0);
    let make_snap = |tick: u64, extras: usize| {
        let mut instances = vec![
            place(1, 0, DVec3::new(0.0, -0.1, 0.0)),
            place(2, 1, DVec3::new(0.0, 2.0, 0.0)),
        ];
        for i in 0..extras {
            // Place down-light along +X so each enters at a larger ring radius.
            instances.push(place(
                10 + i as u64,
                1,
                DVec3::new(eye.x + 15.0 + i as f64 * 10.0, 2.0, eye.z),
            ));
        }
        Snapshot {
            tick: Tick(tick),
            camera: look_at(eye, DVec3::new(tip.x * 0.5, 0.0, 0.0)),
            instances,
            environment: Environment {
                ambient: [0.0; 3],
                sky: Some(sky),
                ..Default::default()
            },
            ..Default::default()
        }
    };

    // 1. Soft cap easing: start with 2 instances at full 60 m ring, then add
    //    distant casters so soft cap (3 of 6) targets a smaller ring and eases.
    let mut config = RenderConfig::default();
    config.stabilizer.enabled = false;
    config.rt_caps = RtCaps {
        max_instances: 6,
        soft_percent: 50, // soft cap = 3
        ..Default::default()
    };
    let mut renderer = Renderer::new(&gpu, config, &assets).expect("renderer");
    let s0 = make_snap(0, 0);
    renderer.render(&gpu, &s0, &s0, 1.0);
    let st0 = renderer.rt_stats().expect("rt stats");
    assert!((st0.ring - 60.0).abs() < 1e-3, "initial ring {}", st0.ring);

    // Tick 1: add 3 distant casters -> target_ring drops, ring eases smoothly by ~2 m/tick.
    let s1 = make_snap(1, 3);
    renderer.render(&gpu, &s1, &s1, 1.0);
    let st1 = renderer.rt_stats().expect("rt stats");
    assert!(st1.target_ring < 60.0, "soft cap should lower target_ring");
    assert!(
        st1.ring < st0.ring && st1.ring > st1.target_ring,
        "ring should ease smoothly: prev={}, now={}, target={}",
        st0.ring,
        st1.ring,
        st1.target_ring
    );
    assert!(st1.instances <= 6);

    // Warm vs cold cache independence: re-rendering the same scene keeps the
    // exact same soft target radius.
    let s2 = make_snap(2, 3);
    renderer.render(&gpu, &s2, &s2, 1.0);
    let st2 = renderer.rt_stats().expect("rt stats");
    assert_eq!(
        st2.target_ring, st1.target_ring,
        "soft target_ring must not depend on warm vs cold cache"
    );

    // Save/resume idempotence mid-ease (SPEC 8.8): saving at tick 2 and
    // resuming a fresh renderer reproduces the eased ring and image exactly.
    let saved = renderer.state();
    let img_t2 = renderer.capture_canvas(&gpu).expect("capture t2");
    assert_eq!(saved.rt_ring, Some((st2.ring, 2)));
    let mut resumed = Renderer::new(&gpu, config, &assets).expect("resumed renderer");
    resumed.resume(&saved);
    resumed.render(&gpu, &s2, &s2, 1.0);
    let st_resumed = resumed.rt_stats().expect("resumed rt stats");
    let img_resumed = resumed.capture_canvas(&gpu).expect("capture resumed");
    assert_eq!(
        st_resumed.ring, st2.ring,
        "resumed ring must match saved tick"
    );
    assert!(
        img_resumed == img_t2,
        "resuming mid-ease and redrawing the saved tick must be identical"
    );

    // 2. Hard cap fallback: cap of 1 instance with 2 casters at r_enter == 0 -> full cascades.
    let mut fb_snap = make_snap(0, 0);
    // Second column right beside the eye so both floor and column have r_enter == 0.
    fb_snap
        .instances
        .push(place(3, 1, DVec3::new(eye.x, 2.0, eye.z)));
    let mut fb_cfg = RenderConfig::default();
    fb_cfg.stabilizer.enabled = false;
    fb_cfg.rt_caps = RtCaps {
        max_instances: 1,
        ..Default::default()
    };
    let mut fb_renderer = Renderer::new(&gpu, fb_cfg, &assets).expect("renderer");
    let info = fb_renderer.render(&gpu, &fb_snap, &fb_snap, 1.0);
    let st_fb = fb_renderer.rt_stats().expect("rt stats");
    assert_eq!(st_fb.ring, 0.0);
    assert_eq!(st_fb.instances, 0);
    assert_eq!(st_fb.resident_bytes, 0);
    assert_eq!(st_fb.build_scratch_bytes, 0);
    assert_eq!(st_fb.fallbacks, 1);
    let img = fb_renderer.capture_canvas(&gpu).expect("capture fallback");
    let px = |p: DVec3| {
        let c = info.projection.world_to_canvas(p).expect("in front");
        brightness(img.get(c.x as u32, c.y as u32))
    };
    assert!(
        px(DVec3::new(tip.x * 0.5, 0.0, 0.0)) * 3 < px(DVec3::new(tip.x + 0.5, 0.0, 0.0)) * 2,
        "cascade fallback must still shadow the column"
    );

    // 3. Zero-scratch cap fallback: allocates no model BLASes and submits 0 scratch.
    let mut zero_cfg = RenderConfig::default();
    zero_cfg.stabilizer.enabled = false;
    zero_cfg.rt_caps = RtCaps {
        max_build_scratch_bytes: 0,
        ..Default::default()
    };
    let mut zero_renderer = Renderer::new(&gpu, zero_cfg, &assets).expect("zero scratch renderer");
    zero_renderer.render(&gpu, &s0, &s0, 1.0);
    let st_zero = zero_renderer.rt_stats().expect("zero rt stats");
    assert_eq!(st_zero.ring, 0.0);
    assert_eq!(st_zero.instances, 0);
    assert_eq!(st_zero.resident_bytes, 0);
    assert_eq!(st_zero.build_scratch_bytes, 0);
    assert_eq!(st_zero.fallbacks, 1);
}

/// Coplanar opaque models at identical depth: the RT shading pass shades and
/// traces only once per pixel and keeps the `Greater` prepass winner rather
/// than letting a later coplanar draw overwrite it.
#[test]
fn coplanar_models_keep_prepass_winner() {
    let gpu = Gpu::new_tier(&AdapterChoice::Software, Tier::Rt).unwrap_or_else(|e| panic!("{e}"));
    let assets = AssetSet::from_meshes(
        vec![
            MeshData::cuboid([4.0, 4.0, 0.2], [0.85, 0.12, 0.12]),
            MeshData::cuboid([4.0, 4.0, 0.2], [0.12, 0.18, 0.85]),
        ],
        Vec::new(),
    );
    let (_sun, sky) = sun_sky(45.0);
    // Camera on the sunlit -X side looking east at the coplanar -X faces.
    let snap = Snapshot {
        camera: look_at(DVec3::new(-5.0, 0.0, 0.0), DVec3::ZERO),
        instances: vec![
            place(1, 0, DVec3::ZERO), // red first: wins strict `Greater` prepass
            place(2, 1, DVec3::ZERO), // blue second: exact same depth
        ],
        environment: Environment {
            ambient: [0.0; 3],
            sky: Some(sky),
            ..Default::default()
        },
        ..Default::default()
    };
    let mut config = RenderConfig::default();
    config.stabilizer.enabled = false;
    let mut renderer = Renderer::new(&gpu, config, &assets).expect("renderer");
    let info = renderer.render(&gpu, &snap, &snap, 1.0);
    let img = renderer.capture_canvas(&gpu).expect("capture");
    let c = info
        .projection
        .world_to_canvas(DVec3::new(-2.0, 0.0, 0.0))
        .expect("in front");
    let px = img.get(c.x as u32, c.y as u32);
    assert!(
        px[0] > px[2].saturating_add(60),
        "coplanar second draw overwrote prepass winner: pixel rgba={px:?}"
    );
}

/// Low-angle sun (5 deg) and a concave 90-degree corner: sunlit wall and floor
/// show no self-intersection acne, and the shadow holds tight into the corner.
#[test]
fn low_sun_and_concave_corner_no_self_intersection() {
    let gpu = Gpu::new_tier(&AdapterChoice::Software, Tier::Rt).unwrap_or_else(|e| panic!("{e}"));
    let assets = AssetSet::from_meshes(
        vec![
            MeshData::cuboid([40.0, 0.2, 40.0], [0.65, 0.65, 0.65]),
            MeshData::cuboid([0.5, 4.0, 10.0], [0.65, 0.65, 0.65]),
        ],
        Vec::new(),
    );
    // Low sun 5 degrees up in the west (-X): hits the -X face of the wall at x = 2
    // and shadows the floor behind it (x > 2.25). Camera views both sides cleanly
    // from south-west and slightly above.
    let (_sun, sky) = sun_sky(5.0);
    let snap = Snapshot {
        camera: look_at(DVec3::new(0.5, 7.0, 12.0), DVec3::new(2.0, 1.0, 0.0)),
        instances: vec![
            place(1, 0, DVec3::new(0.0, -0.1, 0.0)),
            place(2, 1, DVec3::new(2.0, 2.0, 0.0)),
        ],
        environment: Environment {
            ambient: [0.0; 3],
            sky: Some(sky),
            ..Default::default()
        },
        ..Default::default()
    };
    let mut config = RenderConfig::default();
    config.stabilizer.enabled = false;
    let mut renderer = Renderer::new(&gpu, config, &assets).expect("renderer");
    let info = renderer.render(&gpu, &snap, &snap, 1.0);
    let img = renderer.capture_canvas(&gpu).expect("capture");
    let px = |p: DVec3| {
        let c = info.projection.world_to_canvas(p).expect("in front");
        brightness(img.get(c.x as u32, c.y as u32))
    };
    // Sunlit floor in front of the corner and sunlit -X wall face must both be bright.
    let floor_lit = px(DVec3::new(0.0, 0.0, 0.0));
    let wall_lit = px(DVec3::new(1.74, 1.5, 0.0));
    // Floor tucked behind the wall (unobstructed from camera at y=7, z=12) must be shadowed.
    let floor_shadow = px(DVec3::new(4.5, 0.0, 0.0));
    // At 5 degrees elevation, sin(5°) ≈ 0.087 so sky ambient dominates the
    // horizontal floor while the vertical wall receives ~99.6% of direct sun.
    // The shadowed floor must still be clearly darker than the lit floor, and
    // the sunlit vertical wall must be brighter than the lit floor (no acne).
    assert!(
        floor_shadow + 40 < floor_lit,
        "low-sun floor shadow failed: shadow={floor_shadow}, lit={floor_lit}"
    );
    assert!(
        wall_lit > floor_lit,
        "low-sun wall face self-shadowed: wall={wall_lit}, floor_lit={floor_lit}, shadow={floor_shadow}"
    );
}

/// Asynchronous terrain streaming handoff (`terrain_sync: Some(false)`):
/// starts from coarse root patches (immediate fallback in the TLAS) and steps
/// across frames while background workers stream in finer quadrants/children,
/// verifying quadrant-mask BLAS transitions, compaction, and unbroken shadows.
#[test]
fn terrain_async_streaming_handoff_keeps_shadows() {
    let gpu = Gpu::new_tier(&AdapterChoice::Software, Tier::Rt).unwrap_or_else(|e| panic!("{e}"));
    let (assets, mats) = terrain_assets(Vec::new());
    let (_sun, sky) = sun_sky(30.0);
    let mut config = RenderConfig::default();
    config.stabilizer.enabled = false;
    config.terrain_sync = Some(false);
    let mut renderer = Renderer::new(&gpu, config, &assets).expect("renderer");
    renderer
        .set_terrain(
            &gpu,
            Some(Terrain {
                field: Arc::new(RidgeField {
                    ridge: true,
                    plant: None,
                }),
                materials: mats,
                view_distance: 256.0,
            }),
        )
        .expect("terrain");

    let snap = Snapshot {
        camera: look_at(DVec3::new(4.0, 7.0, 14.0), DVec3::new(4.0, 0.0, 0.0)),
        environment: Environment {
            ambient: [0.0; 3],
            sky: Some(sky),
            ..Default::default()
        },
        ..Default::default()
    };
    let mut seen_counts = std::collections::BTreeSet::new();
    let mut first_shadow_instances = None;
    let mut max_instances_after_shadow = 0u32;
    let mut converged_tick = None;
    for tick in 0..40u64 {
        let mut s = snap.clone();
        s.tick = Tick(tick);
        let info = renderer.render(&gpu, &s, &s, 1.0);
        let stats = renderer.rt_stats().expect("rt stats");
        assert!(
            stats.instances > 0,
            "tick {tick}: resident terrain fallback must always populate TLAS"
        );
        seen_counts.insert(stats.instances);
        let img = renderer.capture_canvas(&gpu).expect("capture");
        let px = |p: DVec3| {
            let c = info.projection.world_to_canvas(p).expect("in front");
            brightness(img.get(c.x as u32, c.y as u32))
        };
        let shadow = px(DVec3::new(-4.0, 0.0, 0.0));
        let lit = px(DVec3::new(14.0, 0.0, 0.0));
        if shadow * 3 < lit * 2 {
            first_shadow_instances.get_or_insert(stats.instances);
            max_instances_after_shadow = max_instances_after_shadow.max(stats.instances);
            let start = *converged_tick.get_or_insert(tick);
            // Keep stepping several frames while finer children continue to
            // replace parent quadrants, exercising handoff and compaction.
            if tick >= start + 6 && max_instances_after_shadow > first_shadow_instances.unwrap() {
                break;
            }
        } else if converged_tick.is_some() {
            panic!(
                "tick {tick}: ridge shadow dropped out across parent-to-child handoff \
                 (shadow={shadow}, lit={lit}, instances={})",
                stats.instances
            );
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(
        converged_tick.is_some(),
        "async terrain streaming should refine and cast the ridge shadow (instance counts seen: {seen_counts:?})"
    );
    assert!(
        seen_counts.len() >= 2,
        "expected TLAS instance count to evolve across streaming handoff (seen: {seen_counts:?})"
    );
}

/// Forced-RT reference fixture: same-driver repeatability on lavapipe and a
/// pinned golden image (`tests/golden/rt-sun.png`).
#[test]
fn forced_rt_repeatability_and_golden() {
    let gpu = Gpu::new_tier(&AdapterChoice::Software, Tier::Rt).unwrap_or_else(|e| panic!("{e}"));
    let (assets, mats) = terrain_assets(vec![
        MeshData::cuboid([0.8, 4.0, 0.8], [0.65, 0.60, 0.55]),
        MeshData::cuboid([1.2, 5.0, 1.2], [0.22, 0.45, 0.20]),
    ]);
    let (_sun, sky) = sun_sky(32.0);
    // Ridge shadow ends near x = 2 m; place the grey column and green foliage
    // proxy east of it so all three caster shadows read distinctly on lit ground.
    let snap = Snapshot {
        camera: look_at(DVec3::new(11.0, 7.0, 14.0), DVec3::new(9.0, 1.0, 0.0)),
        instances: vec![place(1, 0, DVec3::new(6.0, 2.0, 1.0))],
        environment: Environment {
            ambient: [0.0; 3],
            sky: Some(sky),
            ..Default::default()
        },
        ..Default::default()
    };
    let render_once = || {
        let mut config = RenderConfig::default();
        config.stabilizer.enabled = false;
        let mut renderer = Renderer::new(&gpu, config, &assets).expect("renderer");
        let plant = Plant {
            key: EntityKey(1 << 63),
            pos: DVec3::new(11.0, 2.5, -3.0),
            yaw: 0.4,
            tilt: DQuat::IDENTITY,
            scale: 1.0,
            near: ModelId(1),
            mid: ModelId(1),
            impostors: [ModelId(1); 8],
            range: 200.0,
            near_range: 0.0,
            casts_shadow: true,
        };
        renderer
            .set_terrain(
                &gpu,
                Some(Terrain {
                    field: Arc::new(RidgeField {
                        ridge: true,
                        plant: Some(plant),
                    }),
                    materials: mats,
                    view_distance: 256.0,
                }),
            )
            .expect("terrain");
        renderer.render(&gpu, &snap, &snap, 1.0);
        renderer.capture_canvas(&gpu).expect("capture")
    };
    let a = render_once();
    let b = render_once();
    assert!(
        a == b,
        "forced-RT renders on lavapipe must repeat byte for byte"
    );
    let golden_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/rt-sun.png");
    check_golden(&golden_path, &a, Tolerance::default()).unwrap_or_else(|e| panic!("{e}"));
}

/// Shadow-enabled clutter casts sun cascade shadows, point-light shadows, and
/// ray-traced shadows while `casts_shadow: false` clutter skips all three.
#[test]
fn clutter_casts_sun_point_and_rt_shadows() {
    struct ClutterField(Plant);
    impl TerrainField for ClutterField {
        fn bounds(&self) -> ([f64; 2], [f64; 2]) {
            ([-256.0, -256.0], [256.0, 256.0])
        }
        fn sea_level(&self) -> Option<f64> {
            None
        }
        fn ocean_domain(&self) -> Option<oxel_render::terrain::OceanDomain> {
            None
        }
        fn sea_look(&self) -> oxel_core::water::WaterLook {
            Default::default()
        }
        fn water_geometry(&self) -> Option<oxel_core::water::WaterScene> {
            None
        }
        fn sample(&self, _origin: [f64; 2], _spacing: f64, side: usize) -> TerrainSamples {
            let n = side * side;
            let mut w = [0u8; TERRAIN_MATERIALS];
            w[0] = 255;
            TerrainSamples {
                side,
                heights: vec![0.0; n],
                normals: vec![[0.0, 1.0, 0.0]; n],
                weights: vec![w; n],
                water: vec![f32::NAN; n],
            }
        }
        fn clutter(&self, cx: i32, cz: i32) -> Vec<Plant> {
            if (cx, cz) == (0, 0) {
                vec![self.0.clone()]
            } else {
                Vec::new()
            }
        }
    }

    let (assets, mats) = terrain_assets(vec![MeshData::cuboid([1.2, 4.0, 1.2], [0.6, 0.6, 0.6])]);
    let (sun, sky) = sun_sky(35.0);
    let pillar_pos = DVec3::new(0.0, 2.0, 0.0);
    let tip = DVec3::new(0.0, 4.0, 0.0) - sun * (4.0 / sun.y);
    let sun_shadow_pt = DVec3::new(tip.x * 0.5, 0.0, 0.0);
    let point_shadow_pt = DVec3::new(3.5, 0.0, 0.0);

    let render_brightness = |tier: Tier, casts_shadow: bool, point_light: bool, probe: DVec3| {
        let gpu = Gpu::new_tier(&AdapterChoice::Software, tier).unwrap_or_else(|e| panic!("{e}"));
        let mut config = RenderConfig::default();
        config.stabilizer.enabled = false;
        let mut renderer = Renderer::new(&gpu, config, &assets).expect("renderer");
        let plant = Plant {
            key: EntityKey((1 << 63) | 77),
            pos: pillar_pos,
            yaw: 0.0,
            tilt: DQuat::IDENTITY,
            scale: 1.0,
            near: ModelId(0),
            mid: ModelId(0),
            impostors: [ModelId(0); 8],
            range: 64.0,
            near_range: 32.0,
            casts_shadow,
        };
        renderer
            .set_terrain(
                &gpu,
                Some(Terrain {
                    field: Arc::new(ClutterField(plant)),
                    materials: mats,
                    view_distance: 256.0,
                }),
            )
            .expect("terrain");
        let snap = Snapshot {
            camera: look_at(DVec3::new(2.0, 7.0, 9.0), DVec3::new(2.0, 0.0, 0.0)),
            lights: if point_light {
                vec![oxel_core::PointLight {
                    key: EntityKey(99),
                    pos: DVec3::new(-4.0, 2.5, 0.0),
                    color: [16.0, 16.0, 16.0],
                    radius: 24.0,
                    shadows: true,
                }]
            } else {
                Vec::new()
            },
            environment: Environment {
                ambient: [0.0; 3],
                sky: (!point_light).then_some(sky),
                ..Default::default()
            },
            ..Default::default()
        };
        let info = renderer.render(&gpu, &snap, &snap, 1.0);
        let img = renderer.capture_canvas(&gpu).expect("capture");
        let c = info.projection.world_to_canvas(probe).expect("in front");
        brightness(img.get(c.x as u32, c.y as u32))
    };

    // 1. Sun shadow cascades (Raster tier)
    let sun_lit = render_brightness(Tier::Raster, false, false, sun_shadow_pt);
    let sun_dark = render_brightness(Tier::Raster, true, false, sun_shadow_pt);
    assert!(
        sun_dark * 3 < sun_lit * 2,
        "clutter must cast sun cascade shadow: dark={sun_dark} vs lit={sun_lit}"
    );

    // 2. Point-light shadow (Raster tier)
    let pt_lit = render_brightness(Tier::Raster, false, true, point_shadow_pt);
    let pt_dark = render_brightness(Tier::Raster, true, true, point_shadow_pt);
    assert!(
        pt_dark * 3 < pt_lit * 2,
        "clutter must cast point-light shadow: dark={pt_dark} vs lit={pt_lit}"
    );

    // 3. Ray-traced sun shadow (RT tier)
    let rt_lit = render_brightness(Tier::Rt, false, false, sun_shadow_pt);
    let rt_dark = render_brightness(Tier::Rt, true, false, sun_shadow_pt);
    assert!(
        rt_dark * 3 < rt_lit * 2,
        "clutter must cast RT sun shadow: dark={rt_dark} vs lit={rt_lit}"
    );
}

fn pack_glb(json: &str, bin: &[u8]) -> Vec<u8> {
    let mut jb = json.as_bytes().to_vec();
    while !jb.len().is_multiple_of(4) {
        jb.push(b' ');
    }
    let mut bb = bin.to_vec();
    while !bb.len().is_multiple_of(4) {
        bb.push(0);
    }
    let total = 12 + 8 + jb.len() + 8 + bb.len();
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(jb.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x4E4F_534Au32.to_le_bytes());
    out.extend_from_slice(&jb);
    out.extend_from_slice(&(bb.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x004E_4942u32.to_le_bytes());
    out.extend_from_slice(&bb);
    out
}

fn png_rgba(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, width, height);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut w = enc.write_header().expect("png header");
    w.write_image_data(rgba).expect("png data");
    drop(w);
    out
}

#[test]
fn pbr_cutout_casts_holed_shadows_and_foliage_backlights() {
    use oxel_asset::AssetSet;
    use oxel_core::{Instance, InstanceFlags};

    // Build a minimal 1-buffer GLB containing a 4x4 m quad in XY (x in [-2, 2], y in [0, 4])
    // with UV u in [0, 1] across left-to-right so left half (x < 0, u < 0.5) is opaque
    // (alpha 255) and right half (x > 0, u >= 0.5) is cutout (alpha 0) on both front and back.
    let mut bin = Vec::new();
    let push_f32s = |bin: &mut Vec<u8>, vals: &[f32]| {
        let off = bin.len();
        for v in vals {
            bin.extend_from_slice(&v.to_le_bytes());
        }
        (off, bin.len() - off)
    };
    let push_u16s = |bin: &mut Vec<u8>, vals: &[u16]| {
        let off = bin.len();
        for v in vals {
            bin.extend_from_slice(&v.to_le_bytes());
        }
        while !bin.len().is_multiple_of(4) {
            bin.push(0);
        }
        (off, vals.len() * 2)
    };
    let (pos_off, pos_len) = push_f32s(
        &mut bin,
        &[-2.0, 0.0, 0.0, 2.0, 0.0, 0.0, 2.0, 4.0, 0.0, -2.0, 4.0, 0.0],
    );
    let (nrm_off, nrm_len) = push_f32s(
        &mut bin,
        &[0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0],
    );
    let (uv_off, uv_len) = push_f32s(&mut bin, &[0.0, 1.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0]);
    let (idx_off, idx_len) = push_u16s(&mut bin, &[0, 1, 2, 0, 2, 3]);
    let quad_json = format!(
        r#"{{
          "asset":{{"version":"2.0"}},
          "scene":0,
          "scenes":[{{"nodes":[0]}}],
          "nodes":[{{"mesh":0}}],
          "materials":[{{"name":"card_mat"}}],
          "meshes":[{{"name":"card","primitives":[{{"attributes":{{"POSITION":0,"NORMAL":1,"TEXCOORD_0":2}},"indices":3,"material":0}}]}}],
          "buffers":[{{"byteLength":{}}}],
          "bufferViews":[
            {{"buffer":0,"byteOffset":{pos_off},"byteLength":{pos_len}}},
            {{"buffer":0,"byteOffset":{nrm_off},"byteLength":{nrm_len}}},
            {{"buffer":0,"byteOffset":{uv_off},"byteLength":{uv_len}}},
            {{"buffer":0,"byteOffset":{idx_off},"byteLength":{idx_len}}}
          ],
          "accessors":[
            {{"bufferView":0,"componentType":5126,"count":4,"type":"VEC3","min":[-2,0,0],"max":[2,4,0]}},
            {{"bufferView":1,"componentType":5126,"count":4,"type":"VEC3"}},
            {{"bufferView":2,"componentType":5126,"count":4,"type":"VEC2"}},
            {{"bufferView":3,"componentType":5123,"count":6,"type":"SCALAR"}}
          ]
        }}"#,
        bin.len()
    );
    let quad_glb = pack_glb(&quad_json, &bin);

    // 512x512 PBR base map: left half opaque bright green (alpha 255), right half cutout hole (alpha 0).
    let encode_png = |rgba: &[u8], side: u32| {
        let mut out = Vec::new();
        let mut enc = png::Encoder::new(&mut out, side, side);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut w = enc.write_header().expect("png header");
        w.write_image_data(rgba).expect("png data");
        drop(w);
        out
    };
    let mut base_px = Vec::with_capacity(512 * 512 * 4);
    let mut surf_px = Vec::with_capacity(512 * 512 * 4);
    for _y in 0..512 {
        for x in 0..512 {
            let alpha = if x < 256 { 255 } else { 0 };
            base_px.extend_from_slice(&[70, 175, 55, alpha]);
            surf_px.extend_from_slice(&[128, 128, 220, 0]);
        }
    }
    let base_png = encode_png(&base_px, 512);
    let surf_png = encode_png(&surf_px, 512);
    let solid_base = encode_png(&[70, 175, 55, 255], 1);
    let solid_surf = encode_png(&[128, 128, 220, 0], 1);

    let sources = [
        ("material/floor.ron", r##"Material(color: "#d8d8d8")"##),
        (
            "material/leaf_cutout.ron",
            r#"Material(base: "leaf.base.png", surface: "leaf.surface.png", alpha: Cutout, double_sided: true, foliage: true)"#,
        ),
        (
            "material/leaf_opaque.ron",
            r#"Material(base: "solid.base.png", surface: "solid.surface.png", double_sided: true, foliage: false)"#,
        ),
        (
            "model/floor.ron",
            r#"Model(parts: [(name: "f", shape: Box(size: (24.0, 0.2, 24.0)), material: {"*": "floor"})])"#,
        ),
        (
            "model/cutout_card.ron",
            r#"Model(mesh: "quad.glb", materials: {"card_mat": "leaf_cutout"})"#,
        ),
        (
            "model/opaque_card.ron",
            r#"Model(mesh: "quad.glb", materials: {"card_mat": "leaf_opaque"})"#,
        ),
    ];
    let binaries: [(&str, &[u8]); 5] = [
        ("material/leaf.base.png", &base_png),
        ("material/leaf.surface.png", &surf_png),
        ("material/solid.base.png", &solid_base),
        ("material/solid.surface.png", &solid_surf),
        ("model/quad.glb", &quad_glb),
    ];
    let assets = AssetSet::build_with(&sources, &binaries).expect("assets build");
    let model_id = |name: &str| {
        ModelId(
            assets
                .models
                .iter()
                .position(|m| m.name == name)
                .expect("model exists") as u32,
        )
    };
    let floor_id = model_id("floor");
    let cutout_id = model_id("cutout_card");
    let opaque_id = model_id("opaque_card");

    let gpu = Gpu::new_tier(&AdapterChoice::Software, Tier::Raster).expect("software gpu");
    let mut config = RenderConfig::default();
    config.stabilizer.enabled = false;
    let mut renderer = Renderer::new(&gpu, config, &assets).expect("renderer");

    // 1. PBR alpha-cutout shadow test: sun from (-cos 45, +sin 45, 0) shines toward +X through
    // the card rotated into the YZ plane: z < 0 is opaque (alpha=255), z > 0 is cutout (alpha=0).
    let (sun, sky) = sun_sky(45.0);
    let card_rot = DQuat::from_rotation_y(std::f64::consts::FRAC_PI_2);
    let snap_shadow = Snapshot {
        camera: look_at(DVec3::new(6.5, 6.0, 0.0), DVec3::new(1.8, 0.0, 0.0)),
        instances: vec![
            Instance {
                key: EntityKey(1),
                model: floor_id,
                pos: DVec3::new(0.0, -0.1, 0.0),
                rot: DQuat::IDENTITY,
                scale: 1.0,
                flags: InstanceFlags::STATIC,
                fade: 0,
                skinned: None,
            },
            Instance {
                key: EntityKey(2),
                model: cutout_id,
                pos: DVec3::new(0.0, 0.0, 0.0),
                rot: card_rot,
                scale: 1.0,
                flags: InstanceFlags::STATIC | InstanceFlags::CASTS_SHADOW,
                fade: 0,
                skinned: None,
            },
        ],
        environment: Environment {
            ambient: [0.02; 3],
            sky: Some(sky),
            ..Default::default()
        },
        ..Default::default()
    };
    let info = renderer.render(&gpu, &snap_shadow, &snap_shadow, 1.0);
    let img = renderer.capture_canvas(&gpu).expect("shadow capture");
    // Card local +X maps to world -Z under +PI/2 Y rotation: local x < 0 (opaque) -> world z > 0,
    // local x > 0 (cutout hole) -> world z < 0.
    let dark_c = info
        .projection
        .world_to_canvas(DVec3::new(1.8, 0.0, 1.0))
        .expect("dark probe");
    let hole_c = info
        .projection
        .world_to_canvas(DVec3::new(1.8, 0.0, -1.0))
        .expect("hole probe");
    let dark = brightness(img.get(dark_c.x as u32, dark_c.y as u32));
    let hole = brightness(img.get(hole_c.x as u32, hole_c.y as u32));
    assert!(
        dark * 5 < hole * 4,
        "PBR cutout shadow must cast dark shadow under opaque half ({dark}) and pass sun through alpha=0 hole ({hole})"
    );

    // 2. Backlit foliage transmission test: camera sits on the +X (shadowed) side of the card
    // looking toward the sun (-X/+Y) through the back face of the opaque half (z = +1.0).
    let mut render_backlit = |card: ModelId| {
        let target = DVec3::new(0.0, 2.0, 1.0);
        let eye = target - sun * 3.0;
        let snap = Snapshot {
            camera: look_at(eye, target),
            instances: vec![Instance {
                key: EntityKey(3),
                model: card,
                pos: DVec3::new(0.0, 0.0, 0.0),
                rot: card_rot,
                scale: 1.0,
                flags: InstanceFlags::STATIC,
                fade: 0,
                skinned: None,
            }],
            environment: Environment {
                ambient: [0.02; 3],
                sky: Some(sky),
                ..Default::default()
            },
            ..Default::default()
        };
        let inf = renderer.render(&gpu, &snap, &snap, 1.0);
        let im = renderer.capture_canvas(&gpu).expect("backlit capture");
        let pt = inf.projection.world_to_canvas(target).expect("card center");
        brightness(im.get(pt.x as u32, pt.y as u32))
    };
    let foliage_back = render_backlit(cutout_id);
    let opaque_back = render_backlit(opaque_id);
    assert!(
        foliage_back > opaque_back + 15,
        "backlit foliage card ({foliage_back}) must transmit sun radiance brighter than non-foliage card ({opaque_back})"
    );
}

/// 1. Materials with both `skin: true` and `foliage: true` preserve `skin: true`
///    lighting (no backlit foliage transmission or foliage indirect-specular damping).
/// 2. Small imported glTF cards spanning a high-res map select a coarse mip at
///    distance rather than collapsing to mip 0 via an absolute determinant clamp.
#[test]
fn skin_foliage_precedence_and_small_card_mip_selection() {
    use oxel_asset::AssetSet;
    use oxel_core::{Instance, InstanceFlags};

    // 256x256 1-texel checkerboard: mip 0 alternates bright/dark; mip >= 1 is uniform grey.
    let mut checker_rgba = vec![0u8; 256 * 256 * 4];
    for y in 0..256usize {
        for x in 0..256usize {
            let v = if (x ^ y) & 1 == 0 { 245 } else { 15 };
            let i = (y * 256 + x) * 4;
            checker_rgba[i..i + 4].copy_from_slice(&[v, v, v, 255]);
        }
    }
    let checker_base = png_rgba(256, 256, &checker_rgba);
    let checker_surf = png_rgba(256, 256, &[128, 128, 220, 0].repeat(256 * 256));
    let solid_base = png_rgba(2, 2, &[180, 130, 110, 255].repeat(4));
    let solid_surf = png_rgba(2, 2, &[128, 128, 110, 0].repeat(4));

    let make_quad = |half_w: f32, height: f32| -> Vec<u8> {
        let mut bin = Vec::new();
        let push_f32s = |bin: &mut Vec<u8>, vals: &[f32]| {
            let off = bin.len();
            for v in vals {
                bin.extend_from_slice(&v.to_le_bytes());
            }
            (off, bin.len() - off)
        };
        let (p_off, p_len) = push_f32s(
            &mut bin,
            &[
                -half_w, 0.0, 0.0, half_w, 0.0, 0.0, half_w, height, 0.0, -half_w, height, 0.0,
            ],
        );
        let (n_off, n_len) = push_f32s(
            &mut bin,
            &[0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0],
        );
        let (u_off, u_len) = push_f32s(&mut bin, &[0.0, 1.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0]);
        let idx_off = bin.len();
        for idx in [0u16, 1, 2, 0, 2, 3] {
            bin.extend_from_slice(&idx.to_le_bytes());
        }
        let json = format!(
            r#"{{
              "asset":{{"version":"2.0"}},
              "scene":0,
              "scenes":[{{"nodes":[0]}}],
              "nodes":[{{"mesh":0}}],
              "materials":[{{"name":"card_mat"}}],
              "meshes":[{{"name":"quad","primitives":[{{"attributes":{{"POSITION":0,"NORMAL":1,"TEXCOORD_0":2}},"indices":3,"material":0}}]}}],
              "buffers":[{{"byteLength":{}}}],
              "bufferViews":[
                {{"buffer":0,"byteOffset":{p_off},"byteLength":{p_len}}},
                {{"buffer":0,"byteOffset":{n_off},"byteLength":{n_len}}},
                {{"buffer":0,"byteOffset":{u_off},"byteLength":{u_len}}},
                {{"buffer":0,"byteOffset":{idx_off},"byteLength":12}}
              ],
              "accessors":[
                {{"bufferView":0,"componentType":5126,"count":4,"type":"VEC3","min":[{},{},0],"max":[{},{},0]}},
                {{"bufferView":1,"componentType":5126,"count":4,"type":"VEC3"}},
                {{"bufferView":2,"componentType":5126,"count":4,"type":"VEC2"}},
                {{"bufferView":3,"componentType":5123,"count":6,"type":"SCALAR"}}
              ]
            }}"#,
            bin.len(),
            -half_w,
            0.0,
            half_w,
            height
        );
        pack_glb(&json, &bin)
    };
    let big_glb = make_quad(1.5, 3.0);
    // 8 cm card across a 256x256 map: |t| = 0.08/256 ≈ 3.125e-4 -> tt*bb ≈ 9.5e-15 << 1e-12.
    let small_glb = make_quad(0.04, 0.08);

    let sources = [
        (
            "material/skin_only.ron",
            r#"Material(base: "solid.base.png", surface: "solid.surface.png", double_sided: true, skin: true)"#,
        ),
        (
            "material/skin_and_foliage.ron",
            r#"Material(base: "solid.base.png", surface: "solid.surface.png", double_sided: true, skin: true, foliage: true)"#,
        ),
        (
            "material/checker.ron",
            r#"Material(base: "checker.base.png", surface: "checker.surface.png")"#,
        ),
        (
            "model/skin_only.ron",
            r#"Model(mesh: "big.glb", materials: {"card_mat": "skin_only"})"#,
        ),
        (
            "model/skin_and_foliage.ron",
            r#"Model(mesh: "big.glb", materials: {"card_mat": "skin_and_foliage"})"#,
        ),
        (
            "model/small_checker.ron",
            r#"Model(mesh: "small.glb", materials: {"card_mat": "checker"})"#,
        ),
    ];
    let binaries: [(&str, &[u8]); 6] = [
        ("material/solid.base.png", &solid_base),
        ("material/solid.surface.png", &solid_surf),
        ("material/checker.base.png", &checker_base),
        ("material/checker.surface.png", &checker_surf),
        ("model/big.glb", &big_glb),
        ("model/small.glb", &small_glb),
    ];
    let assets = AssetSet::build_with(&sources, &binaries).expect("assets build");
    let model_id = |name: &str| {
        ModelId(
            assets
                .models
                .iter()
                .position(|m| m.name == name)
                .expect("model exists") as u32,
        )
    };

    let gpu = Gpu::new_tier(&AdapterChoice::Software, Tier::Raster).expect("software gpu");
    let mut config = RenderConfig::default();
    config.stabilizer.enabled = false;
    let mut renderer = Renderer::new(&gpu, config, &assets).expect("renderer");
    let (sun, sky) = sun_sky(40.0);

    // 1. Backlit skin+foliage matches skin-only byte-for-byte.
    let render_card = |renderer: &mut Renderer, card: ModelId| {
        let target = DVec3::new(0.0, 1.5, 0.0);
        let eye = target - sun * 3.5;
        let snap = Snapshot {
            camera: look_at(eye, target),
            instances: vec![Instance {
                key: EntityKey(1),
                model: card,
                pos: DVec3::ZERO,
                rot: DQuat::from_rotation_y(std::f64::consts::FRAC_PI_2),
                scale: 1.0,
                flags: InstanceFlags::STATIC,
                fade: 0,
                skinned: None,
            }],
            environment: Environment {
                ambient: [0.02; 3],
                sky: Some(sky),
                ..Default::default()
            },
            ..Default::default()
        };
        renderer.render(&gpu, &snap, &snap, 1.0);
        renderer.capture_canvas(&gpu).expect("capture")
    };
    let img_skin = render_card(&mut renderer, model_id("skin_only"));
    let img_both = render_card(&mut renderer, model_id("skin_and_foliage"));
    assert_eq!(
        img_skin.rgba, img_both.rgba,
        "skin: true + foliage: true must match skin: true lighting identically"
    );

    // 2. Small 8 cm checkerboard card viewed from 0.25 m away covers ~30x30 px across 256x256
    // texels (~8.5 texels/px -> mip 3), so its interior pixels must be smooth uniform grey,
    // not high-contrast mip 0 checkerboard speckles.
    let target = DVec3::new(0.0, 0.04, 0.0);
    let snap = Snapshot {
        camera: look_at(DVec3::new(0.0, 0.04, 0.25), target),
        instances: vec![Instance {
            key: EntityKey(2),
            model: model_id("small_checker"),
            pos: DVec3::ZERO,
            rot: DQuat::IDENTITY,
            scale: 1.0,
            flags: InstanceFlags::STATIC,
            fade: 0,
            skinned: None,
        }],
        environment: Environment {
            ambient: [0.25; 3],
            sky: Some(sky),
            ..Default::default()
        },
        ..Default::default()
    };
    let inf = renderer.render(&gpu, &snap, &snap, 1.0);
    let img = renderer.capture_canvas(&gpu).expect("checker capture");
    let center = inf.projection.world_to_canvas(target).expect("center");
    let cx = center.x as u32;
    let cy = center.y as u32;
    let mut lo = u32::MAX;
    let mut hi = 0u32;
    for dy in -6i32..=6 {
        for dx in -6i32..=6 {
            let b = brightness(img.get((cx as i32 + dx) as u32, (cy as i32 + dy) as u32));
            lo = lo.min(b);
            hi = hi.max(b);
        }
    }
    assert!(
        hi - lo < 25,
        "small 8 cm card should sample averaged coarse mip (uniform grey), got brightness range {lo}..={hi}"
    );
}
