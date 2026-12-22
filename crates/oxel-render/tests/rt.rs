//! The ray-traced tier (docs/rendering.md): traced sun and moon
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
    fn sea_look(&self) -> oxel_water::WaterLook {
        Default::default()
    }
    fn water_geometry(&self) -> Option<oxel_water::WaterScene> {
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

    // Save/resume idempotence mid-ease: saving at tick 2 and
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

/// Coplanar cutout card drawn BEFORE an opaque model at identical depth: the
/// cutout's alpha=0 hole must discard before stencil increment so the opaque
/// prepass winner still shades cleanly, while the cutout's opaque half keeps
/// ownership via stencil.
#[test]
fn coplanar_cutout_hole_keeps_opaque_prepass_winner() {
    let gpu = Gpu::new_tier(&AdapterChoice::Software, Tier::Rt).unwrap_or_else(|e| panic!("{e}"));
    assert!(
        gpu.device
            .features()
            .contains(wgpu::Features::DEPTH32FLOAT_STENCIL8),
        "admitted Tier::Rt device must enable Depth32FloatStencil8"
    );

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
        &[-2.0, 0.0, 0.0, 2.0, 0.0, 0.0, 2.0, 4.0, 0.0, -2.0, 4.0, 0.0],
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
            {{"buffer":0,"byteOffset":{p_off},"byteLength":{p_len}}},
            {{"buffer":0,"byteOffset":{n_off},"byteLength":{n_len}}},
            {{"buffer":0,"byteOffset":{u_off},"byteLength":{u_len}}},
            {{"buffer":0,"byteOffset":{idx_off},"byteLength":12}}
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

    // Left half opaque green (alpha 255), right half cutout hole (alpha 0).
    let mut cutout_px = Vec::with_capacity(64 * 64 * 4);
    let mut surf_px = Vec::with_capacity(64 * 64 * 4);
    for _y in 0..64 {
        for x in 0..64 {
            let alpha = if x < 32 { 255 } else { 0 };
            cutout_px.extend_from_slice(&[40, 210, 50, alpha]);
            surf_px.extend_from_slice(&[128, 128, 220, 0]);
        }
    }
    let cutout_base = png_rgba(64, 64, &cutout_px);
    let cutout_surf = png_rgba(64, 64, &surf_px);
    let red_base = png_rgba(2, 2, &[220, 40, 40, 255].repeat(4));
    let red_surf = png_rgba(2, 2, &[128, 128, 220, 0].repeat(4));

    let sources = [
        (
            "material/cutout_green.ron",
            r#"Material(base: "cutout.base.png", surface: "cutout.surface.png", alpha: Cutout)"#,
        ),
        (
            "material/opaque_red.ron",
            r#"Material(base: "red.base.png", surface: "red.surface.png")"#,
        ),
        (
            "model/cutout_quad.ron",
            r#"Model(mesh: "quad.glb", materials: {"card_mat": "cutout_green"})"#,
        ),
        (
            "model/red_quad.ron",
            r#"Model(mesh: "quad.glb", materials: {"card_mat": "opaque_red"})"#,
        ),
    ];
    let binaries: [(&str, &[u8]); 5] = [
        ("material/cutout.base.png", &cutout_base),
        ("material/cutout.surface.png", &cutout_surf),
        ("material/red.base.png", &red_base),
        ("material/red.surface.png", &red_surf),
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
    let cutout_id = model_id("cutout_quad");
    let red_id = model_id("red_quad");

    let (_sun, mut sky) = sun_sky(45.0);
    // Shine onto the +Z faces so both quads are brightly front-lit.
    sky.sun = DVec3::new(0.0, 0.7, 0.7).normalize();
    sky.moon = -sky.sun;
    let snap = Snapshot {
        camera: look_at(DVec3::new(0.0, 2.0, 6.0), DVec3::new(0.0, 2.0, 0.0)),
        instances: vec![
            // Cutout drawn FIRST at identical depth to opaque red quad.
            place(1, cutout_id.0, DVec3::ZERO),
            place(2, red_id.0, DVec3::ZERO),
        ],
        environment: Environment {
            ambient: [0.05; 3],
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

    let left = info
        .projection
        .world_to_canvas(DVec3::new(-1.0, 2.0, 0.0))
        .expect("left");
    let right = info
        .projection
        .world_to_canvas(DVec3::new(1.0, 2.0, 0.0))
        .expect("right");
    let px_left = img.get(left.x as u32, left.y as u32);
    let px_right = img.get(right.x as u32, right.y as u32);
    assert!(
        px_left[1] > px_left[0].saturating_add(40) && px_left[1] > 80,
        "cutout opaque half should stay green: rgba={px_left:?}"
    );
    assert!(
        px_right[0] > px_right[1].saturating_add(40) && px_right[0] > 80,
        "cutout alpha=0 hole must keep coplanar opaque red winner (not black): rgba={px_right:?}"
    );
}

/// A merged `STATIC` batch of a pure-opaque mesh whose FIRST instance has
/// `fade == 0` and SECOND instance has `fade > 0` (dithered holes) must route
/// the whole batch through late stencil so coplanar opaque geometry behind the
/// second instance's dither holes still shades cleanly.
#[test]
fn coplanar_mixed_fade_batch_keeps_opaque_prepass_winner() {
    let gpu = Gpu::new_tier(&AdapterChoice::Software, Tier::Rt).unwrap_or_else(|e| panic!("{e}"));
    assert!(
        gpu.device
            .features()
            .contains(wgpu::Features::DEPTH32FLOAT_STENCIL8),
        "admitted Tier::Rt device must enable Depth32FloatStencil8"
    );

    let blue_base = png_rgba(2, 2, &[40, 70, 230, 255].repeat(4));
    let red_base = png_rgba(2, 2, &[230, 45, 45, 255].repeat(4));
    let flat_surf = png_rgba(2, 2, &[128, 128, 220, 0].repeat(4));
    let sources = [
        (
            "material/opaque_blue.ron",
            r#"Material(base: "blue.base.png", surface: "flat.surface.png")"#,
        ),
        (
            "material/opaque_red.ron",
            r#"Material(base: "red.base.png", surface: "flat.surface.png")"#,
        ),
        (
            "model/blue_box.ron",
            r#"Model(parts: [(name: "b", shape: Box(size: (4.0, 4.0, 0.2)), material: {"*": "opaque_blue"})])"#,
        ),
        (
            "model/red_box.ron",
            r#"Model(parts: [(name: "r", shape: Box(size: (4.0, 4.0, 0.2)), material: {"*": "opaque_red"})])"#,
        ),
    ];
    let binaries: [(&str, &[u8]); 3] = [
        ("material/blue.base.png", &blue_base),
        ("material/red.base.png", &red_base),
        ("material/flat.surface.png", &flat_surf),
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
    let blue_id = model_id("blue_box");
    let red_id = model_id("red_box");

    let (_sun, mut sky) = sun_sky(45.0);
    sky.sun = DVec3::new(0.0, 0.7, 0.7).normalize();
    sky.moon = -sky.sun;
    let mut fading_blue = place(2, blue_id.0, DVec3::ZERO);
    fading_blue.fade = 8; // 50% Bayer dither holes
    let snap = Snapshot {
        camera: look_at(DVec3::new(0.0, 0.0, 6.0), DVec3::ZERO),
        instances: vec![
            // Adjacent STATIC blue_box instances merge into one instanced batch:
            // instance 0 has fade == 0, instance 1 has fade == 8 and is coplanar with red_box.
            place(1, blue_id.0, DVec3::new(-12.0, 0.0, 0.0)),
            fading_blue,
            place(3, red_id.0, DVec3::ZERO),
        ],
        environment: Environment {
            ambient: [0.05; 3],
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

    let center = info
        .projection
        .world_to_canvas(DVec3::new(0.0, 0.0, 0.1))
        .expect("center");
    let cx = center.x as i32;
    let cy = center.y as i32;
    let (mut blue, mut red, mut dark) = (0usize, 0usize, 0usize);
    for dy in -12..=12 {
        for dx in -12..=12 {
            let px = img.get((cx + dx) as u32, (cy + dy) as u32);
            if brightness(px) < 40 {
                dark += 1;
            } else if px[2] > px[0].saturating_add(40) {
                blue += 1;
            } else if px[0] > px[2].saturating_add(40) {
                red += 1;
            }
        }
    }
    assert_eq!(
        dark, 0,
        "mixed-fade batch must not leave unshaded black stencil holes (blue={blue}, red={red}, dark={dark})"
    );
    assert!(
        blue > 50 && red > 50,
        "expected both surviving blue texels and coplanar red hole winners (blue={blue}, red={red})"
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

/// Renders the forced-RT reference fixture (terrain ridge + column + foliage
/// proxy) on `adapter` with `Tier::Rt`.
fn render_forced_rt_fixture(adapter: &AdapterChoice) -> Image {
    let gpu = Gpu::new_tier(adapter, Tier::Rt).unwrap_or_else(|e| panic!("{e}"));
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
}

/// Renders an AO-focused forced-RT reference fixture (indoor/outdoor corner
/// alcove + ceiling overhang + solid clutter + non-casting occluder) on
/// `adapter` with `Tier::Rt`.
fn render_forced_rt_ao_fixture(adapter: &AdapterChoice) -> Image {
    let gpu = Gpu::new_tier(adapter, Tier::Rt).unwrap_or_else(|e| panic!("{e}"));
    let assets = AssetSet::from_meshes(
        vec![
            MeshData::cuboid([16.0, 0.2, 16.0], [0.76, 0.74, 0.70]), // 0: floor
            MeshData::cuboid([0.4, 4.0, 10.0], [0.72, 0.70, 0.66]),  // 1: back/side wall
            MeshData::cuboid([5.0, 0.4, 5.0], [0.68, 0.66, 0.62]),   // 2: overhang roof
            MeshData::cuboid([1.0, 1.0, 1.0], [0.55, 0.50, 0.45]),   // 3: boulder/crate
        ],
        Vec::new(),
    );
    let (_sun, sky) = sun_sky(38.0);
    let snap = Snapshot {
        camera: look_at(DVec3::new(-4.5, 2.2, 5.5), DVec3::new(0.5, 1.0, -0.5)),
        instances: vec![
            place(1, 0, DVec3::new(0.0, -0.1, 0.0)),
            place(2, 1, DVec3::new(2.5, 2.0, -1.0)),
            Instance {
                key: EntityKey(3),
                model: ModelId(1),
                pos: DVec3::new(-1.0, 2.0, -4.0),
                rot: DQuat::from_rotation_y(std::f64::consts::FRAC_PI_2),
                scale: 1.0,
                flags: InstanceFlags::CASTS_SHADOW,
                fade: 0,
                skinned: None,
            },
            place(4, 2, DVec3::new(0.2, 3.0, -1.7)),
            // Non-casting solid occluder (AO-only) sitting on the floor in the alcove.
            Instance {
                key: EntityKey(5),
                model: ModelId(3),
                pos: DVec3::new(1.2, 0.5, -1.5),
                rot: DQuat::from_rotation_y(0.35),
                scale: 1.0,
                flags: InstanceFlags::default(),
                fade: 0,
                skinned: None,
            },
        ],
        environment: Environment {
            ambient: [0.32; 3],
            sky: Some(sky),
            ..Default::default()
        },
        ..Default::default()
    };
    let mut config = RenderConfig::default();
    config.stabilizer.enabled = false;
    let mut renderer = Renderer::new(&gpu, config, &assets).expect("renderer");
    renderer.render(&gpu, &snap, &snap, 1.0);
    renderer.capture_canvas(&gpu).expect("capture")
}

/// Forced-RT reference fixture: same-driver repeatability on lavapipe and a
/// pinned golden image (`tests/golden/rt-sun.png`).
#[test]
fn forced_rt_repeatability_and_golden() {
    let a = render_forced_rt_fixture(&AdapterChoice::Software);
    let b = render_forced_rt_fixture(&AdapterChoice::Software);
    assert!(
        a == b,
        "forced-RT renders on lavapipe must repeat byte for byte"
    );
    let golden_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/rt-sun.png");
    check_golden(&golden_path, &a, Tolerance::default()).unwrap_or_else(|e| panic!("{e}"));
}

/// Forced-RT AO reference fixture: same-driver repeatability on lavapipe and a
/// pinned golden image (`tests/golden/rt-ao.png`).
#[test]
fn forced_rt_ao_repeatability_and_golden() {
    let a = render_forced_rt_ao_fixture(&AdapterChoice::Software);
    let b = render_forced_rt_ao_fixture(&AdapterChoice::Software);
    assert!(
        a == b,
        "forced-RT AO renders on lavapipe must repeat byte for byte"
    );
    let golden_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/rt-ao.png");
    check_golden(&golden_path, &a, Tolerance::default()).unwrap_or_else(|e| panic!("{e}"));
}

/// Hardware-GPU repeatability and cross-driver (lavapipe vs discrete GPU) delta
/// on the forced-RT sun and AO reference fixtures. Run with `-- --ignored --nocapture`.
#[test]
#[ignore = "requires hardware Vulkan RT GPU"]
fn forced_rt_gpu_repeatability_and_cross_driver_delta() {
    for (name, render_fn) in [
        (
            "rt-sun",
            render_forced_rt_fixture as fn(&AdapterChoice) -> Image,
        ),
        (
            "rt-ao",
            render_forced_rt_ao_fixture as fn(&AdapterChoice) -> Image,
        ),
    ] {
        let gpu_a = render_fn(&AdapterChoice::Auto);
        let gpu_b = render_fn(&AdapterChoice::Auto);
        assert!(
            gpu_a == gpu_b,
            "{name}: forced-RT renders on hardware GPU must repeat byte for byte"
        );
        let cpu = render_fn(&AdapterChoice::Software);
        assert_eq!((gpu_a.width, gpu_a.height), (cpu.width, cpu.height));
        let total = cpu.rgba.len() / 4;
        let mut max_diff = 0u8;
        let mut diff_any = 0usize;
        let mut diff_gt_2 = 0usize;
        let mut diff_gt_4 = 0usize;
        for (a, b) in cpu
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .zip(gpu_a.rgba.as_chunks::<4>().0.iter())
        {
            let d = a
                .iter()
                .zip(b.iter())
                .map(|(x, y)| x.abs_diff(*y))
                .max()
                .unwrap_or(0);
            max_diff = max_diff.max(d);
            if d > 0 {
                diff_any += 1;
            }
            if d > 2 {
                diff_gt_2 += 1;
            }
            if d > 4 {
                diff_gt_4 += 1;
            }
        }
        let pct_gt_2 = 100.0 * diff_gt_2 as f64 / total as f64;
        println!(
            "forced-RT {name} lavapipe vs auto: max_channel_diff={max_diff}, \
             any={diff_any}/{total} ({:.3}%), >2={diff_gt_2}/{total} ({pct_gt_2:.3}%), >4={diff_gt_4}/{total} ({:.3}%)",
            100.0 * diff_any as f64 / total as f64,
            100.0 * diff_gt_4 as f64 / total as f64,
        );
        // Cross-driver tolerance (lavapipe vs discrete GPU).
        assert!(
            max_diff <= 12 && pct_gt_2 <= 0.1,
            "{name}: cross-driver delta exceeded the tolerance (max={max_diff}, >2={pct_gt_2:.3}%)"
        );
    }
}

/// Step 2 GPU visual + handoff-band gate helper:
/// 1. Renders sunlit third-person `woman` (`Tier::Raster` vs `Tier::Rt`, 1x & 2x)
///    to `OXEL_GATE_OUT` (if set) so her shadow with cutout hair excluded can be inspected.
/// 2. Runs stationary turn and walking translation across the 50-60 m shadow
///    handoff band (plus cap-ease) comparing whole-frame and in-band crawl/shimmer
///    between `Tier::Raster` and `Tier::Rt`.
#[test]
#[ignore = "requires hardware Vulkan RT GPU"]
fn step2_woman_shadow_and_handoff_band_gate() {
    use oxel_render::{CrawlCount, CrawlFrame, crawl};

    // 1. Third-person woman sunlit shadow at 1x (384x216) and 2x (768x432).
    if let Ok(out_dir) = std::env::var("OXEL_GATE_OUT") {
        let out_dir = Path::new(&out_dir);
        std::fs::create_dir_all(out_dir).expect("gate out dir");
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games/demo/assets");
        let (sources, binaries) = oxel_asset::build::read_body(&root, "woman").expect("woman body");
        const IDLE: &str =
            r#"Anim(skeleton: "woman", length: 1, looped: true, interp: Linear, tracks: [])"#;
        let mut text: Vec<(&str, &str)> = sources
            .iter()
            .map(|(n, s)| (n.as_str(), s.as_str()))
            .collect();
        text.push(("anim/idle.ron", IDLE));
        let bins: Vec<(&str, &[u8])> = binaries
            .iter()
            .map(|(n, b)| (n.as_str(), b.as_slice()))
            .collect();
        let mut assets = AssetSet::build_with(&text, &bins).expect("assets");
        let floor = MeshData::cuboid([40.0, 0.2, 40.0], [0.70, 0.68, 0.64]);
        assets.models = AssetSet::from_meshes(vec![floor], Vec::new()).models;

        let (_sun, sky) = sun_sky(32.0);
        let snap = Snapshot {
            camera: look_at(DVec3::new(1.2, 2.3, 3.8), DVec3::new(0.8, 0.85, 0.0)),
            instances: vec![
                place(1, 0, DVec3::new(0.0, -0.1, 0.0)),
                Instance {
                    key: EntityKey(10),
                    model: ModelId(0),
                    pos: DVec3::ZERO,
                    rot: DQuat::from_rotation_y(0.45),
                    scale: 1.0,
                    flags: InstanceFlags::CASTS_SHADOW,
                    fade: 0,
                    skinned: Some(Skinned::new(
                        BodyId(0),
                        AnimState::new(Clip::new(AnimId(0), Tick(0))),
                    )),
                },
            ],
            environment: Environment {
                ambient: [0.05; 3],
                sky: Some(sky),
                ..Default::default()
            },
            ..Default::default()
        };
        for (label, w, h) in [("1x", 384u32, 216u32), ("2x", 768u32, 432u32)] {
            for (tname, tier) in [("raster", Tier::Raster), ("rt", Tier::Rt)] {
                let gpu =
                    Gpu::new_tier(&AdapterChoice::Auto, tier).unwrap_or_else(|e| panic!("{e}"));
                let mut cfg = RenderConfig {
                    width: w,
                    height: h,
                    ..Default::default()
                };
                cfg.stabilizer.enabled = false;
                let mut r = Renderer::new(&gpu, cfg, &assets).expect("renderer");
                r.render(&gpu, &snap, &snap, 1.0);
                let img = r.capture_canvas(&gpu).expect("capture");
                img.write_png(&out_dir.join(format!("woman-shadow-{label}-{tname}.png")))
                    .expect("png");
            }
        }
    }

    // 2. Shadow handoff band (50-60 m) + cap-ease crawl & shimmer parity.
    let (assets, mats) = terrain_assets(vec![
        MeshData::cuboid([2.0, 12.0, 2.0], [0.55, 0.52, 0.48]),
        MeshData::cuboid([3.0, 8.0, 3.0], [0.45, 0.48, 0.52]),
    ]);
    let (_sun, sky) = sun_sky(28.0);
    let mut base_instances = Vec::new();
    // Place tall shadow-casting pillars straddling 45..65 m from eye at (0, 6, 0).
    for (k, &(x, z)) in [
        (-48.0, -28.0),
        (-52.0, -14.0),
        (-55.0, 0.0),
        (-58.0, 14.0),
        (-54.0, 26.0),
        (-42.0, 10.0),
        (-62.0, -8.0),
    ]
    .iter()
    .enumerate()
    {
        base_instances.push(place(10 + k as u64, k as u32 % 2, DVec3::new(x, 5.0, z)));
    }
    let band_mask = |frame: &CrawlFrame, r_lo: f64, r_hi: f64| -> CrawlFrame {
        let mut f = frame.clone();
        let (cw, ch) = f.projection.canvas;
        for y in 0..ch {
            for x in 0..cw {
                let i = (y * cw + x) as usize;
                if f.mask[i] & 1 == 0 || f.dist[i] <= 0.0 {
                    continue;
                }
                let c = oxel_core::glam::DVec2::new(f64::from(x) + 0.5, f64::from(y) + 0.5);
                let rel = f.projection.canvas_dir(c) * f64::from(f.dist[i]);
                let r = libm::hypot(rel.x, rel.z);
                if !(r_lo..=r_hi).contains(&r) {
                    f.mask[i] = 0;
                }
            }
        }
        f
    };

    let run_seq = |tier: Tier, walking: bool, cap_ease: bool| {
        let gpu = Gpu::new_tier(&AdapterChoice::Auto, tier).unwrap_or_else(|e| panic!("{e}"));
        let mut cfg = RenderConfig::default();
        if cap_ease && tier == Tier::Rt {
            cfg.rt_caps = RtCaps {
                max_instances: 16,
                soft_percent: 65, // soft cap = 10 instances -> eases when +8 extras arrive
                ..Default::default()
            };
        }
        let mut r = Renderer::new(&gpu, cfg, &assets).expect("renderer");
        if !cap_ease {
            r.set_terrain(
                &gpu,
                Some(Terrain {
                    field: Arc::new(RidgeField {
                        ridge: false,
                        plant: None,
                    }),
                    materials: mats,
                    view_distance: 256.0,
                }),
            )
            .expect("terrain");
        }
        let mut prev: Option<CrawlFrame> = None;
        let mut whole = CrawlCount::default();
        let mut band = CrawlCount::default();
        let mut steady_crawl_frames = 0u32;
        let mut band_steady_crawl_frames = 0u32;
        let mut rebases = 0u32;
        let mut min_ring = f32::INFINITY;
        let mut max_ring = 0.0f32;
        for i in 0..120u32 {
            let mut instances = base_instances.clone();
            if cap_ease {
                // Flat model floor so instance count stays small and soft cap eases cleanly.
                instances.push(place(1, 1, DVec3::new(-40.0, -4.0, 0.0)));
                if i >= 20 {
                    for j in 0..8u64 {
                        instances.push(place(
                            100 + j,
                            0,
                            DVec3::new(15.0 + j as f64 * 4.5, 5.0, -10.0 + j as f64 * 3.0),
                        ));
                    }
                }
            }
            let pos = if walking {
                DVec3::new(-f64::from(i) * 0.06, 6.0, 0.0)
            } else {
                DVec3::new(0.0, 6.0, 0.0)
            };
            let yaw = (90.0
                + if walking {
                    0.0
                } else {
                    -12.0 + 0.25 * f64::from(i)
                })
            .to_radians();
            let snap = Snapshot {
                tick: Tick(u64::from(i)),
                camera: CameraState {
                    pos,
                    yaw,
                    pitch: (-10.0_f64).to_radians(),
                    ..Default::default()
                },
                instances,
                environment: Environment {
                    ambient: [0.05; 3],
                    sky: Some(sky),
                    ..Default::default()
                },
                ..Default::default()
            };
            let info = r.render(&gpu, &snap, &snap, 1.0);
            if let Some(st) = r.rt_stats() {
                min_ring = min_ring.min(st.ring);
                max_ring = max_ring.max(st.ring);
            }
            let color = r.capture_prefog(&gpu).expect("prefog");
            let (dist, mask) = r.capture_debug(&gpu).expect("debug");
            let cur = CrawlFrame {
                projection: info.projection,
                color,
                dist,
                mask,
                display: None,
            };
            if let Some(p) = &prev {
                let cw = crawl(p, &cur);
                let (r_lo, r_hi) = if cap_ease { (20.0, 60.0) } else { (50.0, 60.0) };
                let cb = crawl(p, &band_mask(&cur, r_lo, r_hi));
                whole.add(cw);
                band.add(cb);
                if info.rebased {
                    rebases += 1;
                } else {
                    if cw.crawl > 0 {
                        steady_crawl_frames += 1;
                    }
                    if cb.crawl > 0 {
                        band_steady_crawl_frames += 1;
                    }
                }
            }
            prev = Some(cur);
        }
        (
            whole,
            band,
            rebases,
            steady_crawl_frames,
            band_steady_crawl_frames,
            min_ring,
            max_ring,
        )
    };

    for (label, walking, cap_ease) in [
        ("handoff-turn", false, false),
        ("handoff-walk", true, false),
        ("cap-ease-turn", false, true),
    ] {
        for (tname, tier) in [("raster", Tier::Raster), ("rt", Tier::Rt)] {
            let (w, b, reb, sc, bsc, rmin, rmax) = run_seq(tier, walking, cap_ease);
            println!(
                "step2 {label} {tname}: whole crawl={:.3}% shimmer={:.3}% ({}/{}) | \
                 in-band crawl={:.3}% shimmer={:.3}% ({}/{}) | rebases={reb} steady={sc} band_steady={bsc} ring={rmin:.1}..{rmax:.1}",
                w.crawl_pct(),
                w.shimmer_pct(),
                w.crawl,
                w.considered,
                b.crawl_pct(),
                b.shimmer_pct(),
                b.crawl,
                b.considered,
            );
            if !walking && !cap_ease {
                assert_eq!(
                    sc, 0,
                    "{label} {tname}: stationary turn must have 0 crawl between re-anchors"
                );
            }
        }
    }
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
        fn sea_look(&self) -> oxel_water::WaterLook {
            Default::default()
        }
        fn water_geometry(&self) -> Option<oxel_water::WaterScene> {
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

/// Exact byte-for-byte `Tier::Raster` readback digest across sunlit terrain +
/// foliage + models, water surface / near-water backdrop, and skinned body +
/// skinned viewmodel. Set `OXEL_RASTER_BASELINE=<path>` to verify against (or
/// `OXEL_CAPTURE_RASTER_BASELINE=<path>` to record) a pre-change baseline.
#[test]
fn raster_tier_readbacks_match_baseline_byte_for_byte() {
    let capture_path = std::env::var_os("OXEL_CAPTURE_RASTER_BASELINE");
    let check_path = std::env::var_os("OXEL_RASTER_BASELINE");
    if capture_path.is_none() && check_path.is_none() {
        return;
    }

    let gpu = Gpu::new_tier(&AdapterChoice::Software, Tier::Raster).expect("software raster gpu");
    let mut blob = Vec::new();
    let mut push_frame = |renderer: &mut Renderer, snap: &Snapshot| {
        renderer.render(&gpu, snap, snap, 1.0);
        let canvas = renderer.capture_canvas(&gpu).expect("canvas");
        let prefog = renderer.capture_prefog(&gpu).expect("prefog");
        let (dist, mask) = renderer.capture_debug(&gpu).expect("debug");
        blob.extend_from_slice(&canvas.rgba);
        blob.extend_from_slice(&prefog.rgba);
        for d in dist {
            blob.extend_from_slice(&d.to_le_bytes());
        }
        blob.extend_from_slice(&mask);
    };

    // Scene 1: Sunlit terrain + ridge + column + foliage proxy.
    {
        let (assets, mats) = terrain_assets(vec![
            MeshData::cuboid([0.8, 4.0, 0.8], [0.65, 0.60, 0.55]),
            MeshData::cuboid([1.2, 5.0, 1.2], [0.22, 0.45, 0.20]),
        ]);
        let (_sun, sky) = sun_sky(32.0);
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
        let snap = Snapshot {
            camera: look_at(DVec3::new(11.0, 7.0, 14.0), DVec3::new(9.0, 1.0, 0.0)),
            instances: vec![place(1, 0, DVec3::new(6.0, 2.0, 1.0))],
            environment: Environment {
                ambient: [0.05; 3],
                sky: Some(sky),
                ..Default::default()
            },
            ..Default::default()
        };
        push_frame(&mut renderer, &snap);
    }

    // Scene 2: Near-water backdrop + water surface + foreground model.
    {
        struct PondField;
        impl TerrainField for PondField {
            fn bounds(&self) -> ([f64; 2], [f64; 2]) {
                ([-128.0, -128.0], [128.0, 128.0])
            }
            fn sea_level(&self) -> Option<f64> {
                Some(0.0)
            }
            fn ocean_domain(&self) -> Option<oxel_render::terrain::OceanDomain> {
                None
            }
            fn sea_look(&self) -> oxel_water::WaterLook {
                Default::default()
            }
            fn water_geometry(&self) -> Option<oxel_water::WaterScene> {
                None
            }
            fn sample(&self, _origin: [f64; 2], _spacing: f64, side: usize) -> TerrainSamples {
                let n = side * side;
                let mut w = [0u8; TERRAIN_MATERIALS];
                w[0] = 255;
                TerrainSamples {
                    side,
                    heights: vec![-1.5; n],
                    normals: vec![[0.0, 1.0, 0.0]; n],
                    weights: vec![w; n],
                    water: vec![0.0; n],
                }
            }
        }
        let (assets, mats) =
            terrain_assets(vec![MeshData::cuboid([1.2, 2.5, 1.2], [0.7, 0.5, 0.4])]);
        let (_sun, sky) = sun_sky(35.0);
        let mut config = RenderConfig::default();
        config.stabilizer.enabled = false;
        let mut renderer = Renderer::new(&gpu, config, &assets).expect("renderer");
        renderer
            .set_terrain(
                &gpu,
                Some(Terrain {
                    field: Arc::new(PondField),
                    materials: mats,
                    view_distance: 128.0,
                }),
            )
            .expect("terrain");
        let snap = Snapshot {
            camera: look_at(DVec3::new(0.0, 0.25, 5.0), DVec3::new(0.0, -0.3, 0.0)),
            instances: vec![place(1, 0, DVec3::new(0.0, -0.2, 0.0))],
            environment: Environment {
                ambient: [0.05; 3],
                sky: Some(sky),
                ..Default::default()
            },
            ..Default::default()
        };
        push_frame(&mut renderer, &snap);
    }

    // Scene 3: Skinned woman body + skinned viewmodel arms.
    {
        const IDLE: &str = r#"Anim(
            skeleton: "woman",
            length: 40,
            looped: true,
            interp: Linear,
            tracks: [
                (bone: "upperarm_l", rot: [(0, (0.0, 0.0, 0.0)), (40, (0.0, 0.0, 0.0))]),
            ],
        )"#;
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games/demo/assets");
        let (sources, binaries) = oxel_asset::build::read_body(&root, "woman").expect("woman body");
        let mut text: Vec<(&str, &str)> = sources
            .iter()
            .map(|(n, s)| (n.as_str(), s.as_str()))
            .collect();
        text.push(("anim/idle.ron", IDLE));
        let bins: Vec<(&str, &[u8])> = binaries
            .iter()
            .map(|(n, b)| (n.as_str(), b.as_slice()))
            .collect();
        let mut assets = AssetSet::build_with(&text, &bins).expect("assets");
        let floor = MeshData::cuboid([20.0, 0.2, 20.0], [0.6, 0.6, 0.6]);
        assets.models = AssetSet::from_meshes(vec![floor], Vec::new()).models;
        let (_sun, sky) = sun_sky(40.0);
        let mut config = RenderConfig::default();
        config.stabilizer.enabled = false;
        let mut renderer = Renderer::new(&gpu, config, &assets).expect("renderer");
        let anim = AnimState::new(Clip::new(AnimId(0), Tick(0)));
        let snap = Snapshot {
            camera: look_at(DVec3::new(0.0, 1.5, 3.2), DVec3::new(0.0, 1.0, 0.0)),
            instances: vec![
                place(1, 0, DVec3::new(0.0, -0.1, 0.0)),
                Instance {
                    key: EntityKey(10),
                    model: ModelId(0),
                    pos: DVec3::ZERO,
                    rot: DQuat::IDENTITY,
                    scale: 1.0,
                    flags: InstanceFlags::CASTS_SHADOW,
                    fade: 0,
                    skinned: Some(Skinned::new(BodyId(0), anim)),
                },
            ],
            viewmodel: vec![Instance {
                key: EntityKey(20),
                model: ModelId(0),
                pos: DVec3::new(0.0, -1.5, 0.0),
                rot: DQuat::IDENTITY,
                scale: 1.0,
                flags: InstanceFlags::ARMS | InstanceFlags::STEADY,
                fade: 0,
                skinned: Some(Skinned::new(BodyId(0), anim)),
            }],
            environment: Environment {
                ambient: [0.08; 3],
                sky: Some(sky),
                ..Default::default()
            },
            ..Default::default()
        };
        push_frame(&mut renderer, &snap);
    }

    if let Some(path) = capture_path {
        std::fs::write(&path, &blob).expect("write raster baseline");
    }
    if let Some(path) = check_path {
        let want = std::fs::read(&path).expect("read raster baseline");
        assert_eq!(
            blob.len(),
            want.len(),
            "raster readback byte length changed"
        );
        assert!(
            blob == want,
            "Tier::Raster readbacks (canvas/prefog/dist/mask) differed from pre-change baseline!"
        );
    }
}

/// 1. Indoor and outdoor RTAO darkens occluded corners even when the blocker is
///    completely off-screen (where SSAO cannot see it).
/// 2. Visible non-`CASTS_SHADOW` solid models cast RTAO without casting sun shadows.
/// 3. `SHADOW_ONLY` first-person bodies cast sun shadows without creating an
///    invisible AO blob around the camera/feet.
/// 4. `Look.ssao = 0.0` turns RTAO off cleanly (`ao_ring == 0.0`).
#[test]
fn rtao_darkens_occluded_corners_including_offscreen_blockers() {
    let gpu_rt =
        Gpu::new_tier(&AdapterChoice::Software, Tier::Rt).unwrap_or_else(|e| panic!("{e}"));
    let gpu_raster =
        Gpu::new_tier(&AdapterChoice::Software, Tier::Raster).unwrap_or_else(|e| panic!("{e}"));

    // 0: floor, 1: solid blocker (4x0.5x4 overhang / pillar), 2: pillar
    let assets = AssetSet::from_meshes(
        vec![
            MeshData::cuboid([30.0, 0.2, 30.0], [0.75, 0.75, 0.75]),
            MeshData::cuboid([3.0, 0.4, 3.0], [0.6, 0.6, 0.6]),
            MeshData::cuboid([0.8, 4.0, 0.8], [0.6, 0.6, 0.6]),
        ],
        Vec::new(),
    );

    // Part A: Indoor (no sky) off-screen overhanging ceiling at y = 0.60..1.00 m
    // directly above the floor point (0, 0, -0.5). Camera sits at y = 0.50 m
    // pitched steeply down (-45 deg, so every frustum ray stays strictly below
    // y = 0.50 m and the ceiling is 100% off-screen — invisible to SSAO).
    let cam = look_at(DVec3::new(0.0, 0.50, 0.0), DVec3::new(0.0, 0.0, -0.5));
    let snap_open = Snapshot {
        camera: cam,
        instances: vec![place(1, 0, DVec3::new(0.0, -0.1, 0.0))],
        environment: Environment {
            ambient: [0.45; 3],
            sky: None,
            fog: None,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut snap_indoor = snap_open.clone();
    // Overhang 0.60 m above floor directly over (0, 0, -0.5), strictly above y = 0.50 m.
    snap_indoor
        .instances
        .push(place(2, 1, DVec3::new(0.0, 0.80, -0.5)));
    let render_probe = |gpu: &Gpu, snap: &Snapshot, ssao: f32, probe: DVec3| {
        let mut cfg = RenderConfig::default();
        cfg.stabilizer.enabled = false;
        cfg.look.ssao = ssao;
        let mut r = Renderer::new(gpu, cfg, &assets).expect("renderer");
        let info = r.render(gpu, snap, snap, 1.0);
        let img = r.capture_canvas(gpu).expect("capture");
        let c = info.projection.world_to_canvas(probe).expect("probe");
        (brightness(img.get(c.x as u32, c.y as u32)), r.rt_stats())
    };
    let probe_under = DVec3::new(0.0, 0.0, -0.5);
    let (rt_under, st_on) = render_probe(&gpu_rt, &snap_indoor, 0.8, probe_under);
    let (rt_open, _) = render_probe(&gpu_rt, &snap_open, 0.8, probe_under);
    let (raster_under, _) = render_probe(&gpu_raster, &snap_indoor, 0.8, probe_under);
    assert!(
        st_on.expect("rt stats").ao_ring > 50.0,
        "indoor RT must activate RTAO"
    );
    assert!(
        rt_under + 40 < rt_open,
        "off-screen overhang must darken floor under RTAO: under={rt_under}, open={rt_open}"
    );
    assert!(
        rt_under + 30 < raster_under,
        "RTAO must darken off-screen overhang where SSAO cannot see it: rt={rt_under}, raster={raster_under}"
    );

    // Look.ssao == 0.0 disables RTAO completely (`ao_ring == 0.0`) and restores brightness.
    let (rt_off_under, st_off) = render_probe(&gpu_rt, &snap_indoor, 0.0, probe_under);
    let (rt_off_open, _) = render_probe(&gpu_rt, &snap_open, 0.0, probe_under);
    assert_eq!(st_off.expect("rt stats").ao_ring, 0.0);
    assert!(
        rt_off_under.abs_diff(rt_off_open) <= 6,
        "Look.ssao=0.0 must remove RTAO darkening: under={rt_off_under}, open={rt_off_open}"
    );

    // Part B: Non-CASTS_SHADOW visible solid blocker casts strong contact RTAO
    // directly beneath it without casting a sun shadow onto nearby lit ground.
    let (_sun, sky) = sun_sky(30.0);
    let mut non_cast_overhang = place(3, 1, DVec3::new(0.0, 0.65, 0.0));
    non_cast_overhang.flags = InstanceFlags::STATIC; // explicitly NO CASTS_SHADOW
    let snap_outdoor = Snapshot {
        camera: look_at(DVec3::new(0.0, 0.42, 2.2), DVec3::new(0.0, 0.0, 0.0)),
        instances: vec![place(1, 0, DVec3::new(0.0, -0.1, 0.0)), non_cast_overhang],
        environment: Environment {
            ambient: [0.45; 3],
            sky: Some(sky),
            ..Default::default()
        },
        ..Default::default()
    };
    let (rt_under_nc, _) = render_probe(&gpu_rt, &snap_outdoor, 0.8, DVec3::new(0.0, 0.0, 0.0));
    let (rt_sun_spot, _) = render_probe(&gpu_rt, &snap_outdoor, 0.8, DVec3::new(1.8, 0.0, 0.0));
    let (rt_far_lit, _) = render_probe(&gpu_rt, &snap_outdoor, 0.8, DVec3::new(-2.2, 0.0, 0.0));
    assert!(
        rt_sun_spot.abs_diff(rt_far_lit) <= 12,
        "non-CASTS_SHADOW blocker must not cast sun shadow: spot={rt_sun_spot}, lit={rt_far_lit}"
    );
    assert!(
        rt_under_nc + 15 < rt_far_lit,
        "non-CASTS_SHADOW blocker must still cast contact RTAO: under={rt_under_nc}, lit={rt_far_lit}"
    );

    // Part C: SHADOW_ONLY blocker (like a first-person body) must NOT cast an AO blob.
    let mut shadow_only_overhang = place(2, 1, DVec3::new(0.0, 0.80, -0.5));
    shadow_only_overhang.flags =
        InstanceFlags::STATIC | InstanceFlags::CASTS_SHADOW | InstanceFlags::SHADOW_ONLY;
    snap_indoor.instances[1] = shadow_only_overhang;
    let (rt_so_under, _) = render_probe(&gpu_rt, &snap_indoor, 0.8, probe_under);
    let (rt_so_open, _) = render_probe(&gpu_rt, &snap_open, 0.8, probe_under);
    assert!(
        rt_so_under.abs_diff(rt_so_open) <= 6,
        "SHADOW_ONLY caster must not cast AO: under={rt_so_under}, open={rt_so_open}"
    );
}

/// Dithered/cutout grass/bush card proxies do not cast solid-quad AO onto solid
/// ground, whereas solid non-casting clutter (boulders/stumps) DOES cast contact RTAO.
#[test]
fn rtao_dithered_card_proxy_does_not_occlude_solid_ground() {
    let mut bin = Vec::new();
    let push_f32s = |bin: &mut Vec<u8>, vals: &[f32]| {
        let off = bin.len();
        for v in vals {
            bin.extend_from_slice(&v.to_le_bytes());
        }
        (off, bin.len() - off)
    };
    // Horizontal 3x3 m card at y = 0.25 m (above floor y = 0), facing down (-Y) & double-sided.
    let (p_off, p_len) = push_f32s(
        &mut bin,
        &[
            -1.5, 0.25, -1.5, 1.5, 0.25, -1.5, 1.5, 0.25, 1.5, -1.5, 0.25, 1.5,
        ],
    );
    let (n_off, n_len) = push_f32s(
        &mut bin,
        &[0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0],
    );
    let (u_off, u_len) = push_f32s(&mut bin, &[0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0]);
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
          "meshes":[{{"name":"card","primitives":[{{"attributes":{{"POSITION":0,"NORMAL":1,"TEXCOORD_0":2}},"indices":3,"material":0}}]}}],
          "buffers":[{{"byteLength":{}}}],
          "bufferViews":[
            {{"buffer":0,"byteOffset":{p_off},"byteLength":{p_len}}},
            {{"buffer":0,"byteOffset":{n_off},"byteLength":{n_len}}},
            {{"buffer":0,"byteOffset":{u_off},"byteLength":{u_len}}},
            {{"buffer":0,"byteOffset":{idx_off},"byteLength":12}}
          ],
          "accessors":[
            {{"bufferView":0,"componentType":5126,"count":4,"type":"VEC3","min":[-1.5,0.25,-1.5],"max":[1.5,0.25,1.5]}},
            {{"bufferView":1,"componentType":5126,"count":4,"type":"VEC3"}},
            {{"bufferView":2,"componentType":5126,"count":4,"type":"VEC2"}},
            {{"bufferView":3,"componentType":5123,"count":6,"type":"SCALAR"}}
          ]
        }}"#,
        bin.len()
    );
    let card_glb = pack_glb(&json, &bin);
    // Cutout base map with alpha=0 everywhere so the floor below is directly visible.
    let empty_base = png_rgba(2, 2, &[60, 160, 50, 0].repeat(4));
    let flat_surf = png_rgba(2, 2, &[128, 128, 220, 0].repeat(4));
    let solid_base = png_rgba(2, 2, &[140, 140, 140, 255].repeat(4));

    let sources = [
        ("material/floor.ron", r##"Material(color: "#c8c8c8")"##),
        (
            "material/cutout_card.ron",
            r#"Material(base: "empty.base.png", surface: "flat.surface.png", alpha: Cutout, double_sided: true, foliage: true)"#,
        ),
        (
            "material/solid_rock.ron",
            r#"Material(base: "solid.base.png", surface: "flat.surface.png")"#,
        ),
        (
            "model/floor.ron",
            r#"Model(parts: [(name: "f", shape: Box(size: (30.0, 0.2, 30.0)), material: {"*": "floor"})])"#,
        ),
        (
            "model/card.ron",
            r#"Model(mesh: "card.glb", materials: {"card_mat": "cutout_card"})"#,
        ),
        (
            "model/rock.ron",
            r#"Model(parts: [(name: "r", shape: Box(size: (1.2, 1.2, 1.2)), material: {"*": "solid_rock"})])"#,
        ),
    ];
    let binaries: [(&str, &[u8]); 4] = [
        ("material/empty.base.png", &empty_base),
        ("material/flat.surface.png", &flat_surf),
        ("material/solid.base.png", &solid_base),
        ("model/card.glb", &card_glb),
    ];
    let assets = AssetSet::build_with(&sources, &binaries).expect("assets build");
    let model_id = |name: &str| {
        ModelId(
            assets
                .models
                .iter()
                .position(|m| m.name == name)
                .expect("model") as u32,
        )
    };
    let floor_id = model_id("floor");
    let card_id = model_id("card");
    let rock_id = model_id("rock");

    let gpu = Gpu::new_tier(&AdapterChoice::Software, Tier::Rt).unwrap_or_else(|e| panic!("{e}"));
    let mut cfg = RenderConfig::default();
    cfg.stabilizer.enabled = false;
    let mut r = Renderer::new(&gpu, cfg, &assets).expect("renderer");
    let snap = Snapshot {
        camera: look_at(DVec3::new(0.0, 4.5, 6.0), DVec3::new(0.0, 0.0, 0.0)),
        instances: vec![
            place(1, floor_id.0, DVec3::new(0.0, -0.1, 0.0)),
            // Pure-cutout card at (-3, 0, 0) with CASTS_SHADOW: must NOT cast AO!
            place(2, card_id.0, DVec3::new(-3.0, 0.0, 0.0)),
            // Solid non-casting rock at (+3, 0.6, 0): MUST cast contact RTAO!
            Instance {
                key: EntityKey(3),
                model: rock_id,
                pos: DVec3::new(3.0, 0.6, 0.0),
                rot: DQuat::IDENTITY,
                scale: 1.0,
                flags: InstanceFlags::STATIC,
                fade: 0,
                skinned: None,
            },
        ],
        environment: Environment {
            ambient: [0.45; 3],
            sky: None,
            ..Default::default()
        },
        ..Default::default()
    };
    let info = r.render(&gpu, &snap, &snap, 1.0);
    let img = r.capture_canvas(&gpu).expect("capture");
    let px = |p: DVec3| {
        let c = info.projection.world_to_canvas(p).expect("in front");
        brightness(img.get(c.x as u32, c.y as u32))
    };
    let under_card = px(DVec3::new(-3.0, 0.0, 0.0));
    let open = px(DVec3::new(0.0, 0.0, 0.0));
    let beside_rock = px(DVec3::new(2.25, 0.0, 0.0));
    assert!(
        under_card.abs_diff(open) <= 6,
        "pure-cutout card must not cast solid-quad AO on floor: under_card={under_card}, open={open}"
    );
    assert!(
        beside_rock + 30 < open,
        "solid non-casting rock must cast contact RTAO on floor: beside_rock={beside_rock}, open={open}"
    );
}

/// 1. Plant AO casters come strictly from camera-independent resident columns:
///    turning the camera so a solid non-casting clutter blocker moves off-screen
///    keeps ground RTAO identical.
/// 2. `TerrainField::foliage_ao_radius` > `foliage_shadow_radius` expands clutter
///    streaming past the default ±2 column window, gates `ao_ring` while the
///    column is unloaded, and includes the oversized non-casting solid blocker
///    once resident.
#[test]
fn rtao_plant_ao_is_view_independent_and_crosses_column_boundaries() {
    use std::sync::atomic::{AtomicBool, Ordering};

    struct AoPlantField {
        clutter_col: (i32, i32),
        plant: Plant,
        ao_radius: f64,
        gate: Option<Arc<AtomicBool>>,
    }
    impl TerrainField for AoPlantField {
        fn bounds(&self) -> ([f64; 2], [f64; 2]) {
            ([-512.0, -512.0], [512.0, 512.0])
        }
        fn sea_level(&self) -> Option<f64> {
            None
        }
        fn ocean_domain(&self) -> Option<oxel_render::terrain::OceanDomain> {
            None
        }
        fn sea_look(&self) -> oxel_water::WaterLook {
            Default::default()
        }
        fn water_geometry(&self) -> Option<oxel_water::WaterScene> {
            None
        }
        fn foliage_ao_radius(&self) -> f64 {
            self.ao_radius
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
            if (cx, cz) == self.clutter_col {
                if let Some(gate) = &self.gate {
                    while !gate.load(Ordering::Acquire) {
                        std::thread::sleep(std::time::Duration::from_millis(5));
                    }
                }
                vec![self.plant.clone()]
            } else {
                Vec::new()
            }
        }
    }

    let gpu = Gpu::new_tier(&AdapterChoice::Software, Tier::Rt).unwrap_or_else(|e| panic!("{e}"));

    // Part A: View independence — non-casting solid boulder at (-2.0, 1.0, 0.0);
    // probe at (-0.8, 0.0, 0.0) stays on-screen for both camera yaws while the
    // boulder moves completely off-screen in yaw B.
    {
        let boulder = MeshData::cuboid([2.0, 2.0, 2.0], [0.5, 0.5, 0.5]);
        let (assets, mats) = terrain_assets(vec![boulder]);
        let plant = Plant {
            key: EntityKey((1 << 63) | 501),
            pos: DVec3::new(-2.0, 1.0, 0.0),
            yaw: 0.0,
            tilt: DQuat::IDENTITY,
            scale: 1.0,
            near: ModelId(0),
            mid: ModelId(0),
            impostors: [ModelId(0); 8],
            range: 64.0,
            near_range: 32.0,
            casts_shadow: false,
        };
        let mut cfg = RenderConfig::default();
        cfg.stabilizer.enabled = false;
        let mut r = Renderer::new(&gpu, cfg, &assets).expect("renderer");
        r.set_terrain(
            &gpu,
            Some(Terrain {
                field: Arc::new(AoPlantField {
                    clutter_col: (-1, 0),
                    plant,
                    ao_radius: 32.0,
                    gate: None,
                }),
                materials: mats,
                view_distance: 256.0,
            }),
        )
        .expect("terrain");

        let probe = DVec3::new(-0.75, 0.0, 0.0);
        let open = DVec3::new(2.0, 0.0, 0.0);
        let eye = DVec3::new(0.5, 2.2, 3.0);
        let sample_yaw = |r: &mut Renderer, target: DVec3| {
            let snap = Snapshot {
                camera: look_at(eye, target),
                environment: Environment {
                    ambient: [0.45; 3],
                    sky: None,
                    ..Default::default()
                },
                ..Default::default()
            };
            let info = r.render(&gpu, &snap, &snap, 1.0);
            let img = r.capture_canvas(&gpu).expect("capture");
            let c_p = info
                .projection
                .world_to_canvas(probe)
                .expect("probe visible");
            let c_o = info.projection.world_to_canvas(open).expect("open visible");
            (
                brightness(img.get(c_p.x as u32, c_p.y as u32)),
                brightness(img.get(c_o.x as u32, c_o.y as u32)),
                info.projection.world_to_canvas(DVec3::new(-2.0, 1.0, 0.0)),
            )
        };
        // View A: looking toward (-1, 0, 0) -> boulder is on-screen.
        let (p_on, o_on, _) = sample_yaw(&mut r, DVec3::new(-0.5, 0.0, 0.0));
        // View B: looking toward (+2.2, 0, 0) -> probe at -0.75 is still on-screen,
        // boulder center at -2.0 is off the left edge of the frustum!
        let (p_off, _, boulder_proj) = sample_yaw(&mut r, DVec3::new(2.2, 0.0, 0.0));
        assert!(
            boulder_proj.is_none_or(|q| q.x < 0.0),
            "boulder should be off-screen in view B: {boulder_proj:?}"
        );
        assert!(
            p_on + 20 < o_on,
            "clutter boulder must darken probe: on={p_on}, open={o_on}"
        );
        assert!(
            p_on.abs_diff(p_off) <= 6,
            "clutter RTAO must stay view-independent when boulder leaves frustum: on={p_on}, off={p_off}"
        );
    }

    // Part B: Oversized non-casting solid plant rooted in column (3, 0) at x = 200 m
    // (beyond default ±2 clutter window), with mesh extending back to x = 0 m.
    {
        let mut slab = MeshData::cuboid([3.0, 0.4, 3.0], [0.5, 0.5, 0.5]);
        for v in &mut slab.vertices {
            v.pos[0] -= 200.0;
            v.pos[1] += 0.45;
        }
        let (assets, mats) = terrain_assets(vec![slab]);
        let plant = Plant {
            key: EntityKey((1 << 63) | 502),
            pos: DVec3::new(200.0, 0.0, 0.0),
            yaw: 0.0,
            tilt: DQuat::IDENTITY,
            scale: 1.0,
            near: ModelId(0),
            mid: ModelId(0),
            impostors: [ModelId(0); 8],
            range: 250.0,
            near_range: 250.0,
            casts_shadow: false,
        };
        let gate = Arc::new(AtomicBool::new(false));
        let mut cfg = RenderConfig::default();
        cfg.stabilizer.enabled = false;
        cfg.terrain_sync = Some(false);
        let mut r = Renderer::new(&gpu, cfg, &assets).expect("renderer");
        r.set_terrain(
            &gpu,
            Some(Terrain {
                field: Arc::new(AoPlantField {
                    clutter_col: (3, 0),
                    plant: plant.clone(),
                    ao_radius: 205.0,
                    gate: Some(Arc::clone(&gate)),
                }),
                materials: mats,
                view_distance: 256.0,
            }),
        )
        .expect("terrain");

        let snap = Snapshot {
            camera: look_at(DVec3::new(0.0, 0.4, 1.5), DVec3::new(0.0, 0.0, 0.0)),
            environment: Environment {
                ambient: [0.45; 3],
                sky: None,
                ..Default::default()
            },
            ..Default::default()
        };
        // While column (3, 0) is gated, foliage_ao_radius = 205 m > column_distance = 192 m
        // must clamp ao_ring == 0.0!
        r.render(&gpu, &snap, &snap, 1.0);
        let st_gated = r.rt_stats().expect("rt stats");
        assert_eq!(
            st_gated.ao_ring, 0.0,
            "missing column (3,0) within foliage_ao_radius must gate ao_ring to 0"
        );
        // Release the gate so worker thread can exit cleanly when renderer drops.
        gate.store(true, Ordering::Release);
        drop(r);

        // Now verify sync streaming loads column (3, 0) beyond ±2 and darkens ground at x = 0.
        let mut cfg_sync = RenderConfig::default();
        cfg_sync.stabilizer.enabled = false;
        let mut r_sync = Renderer::new(&gpu, cfg_sync, &assets).expect("sync renderer");
        r_sync
            .set_terrain(
                &gpu,
                Some(Terrain {
                    field: Arc::new(AoPlantField {
                        clutter_col: (3, 0),
                        plant,
                        ao_radius: 205.0,
                        gate: None,
                    }),
                    materials: mats,
                    view_distance: 256.0,
                }),
            )
            .expect("terrain");
        let info = r_sync.render(&gpu, &snap, &snap, 1.0);
        let st_sync = r_sync.rt_stats().expect("rt stats");
        assert!(
            st_sync.ao_ring > 50.0,
            "once column (3,0) streams in, ao_ring should open: {}",
            st_sync.ao_ring
        );
        let img = r_sync.capture_canvas(&gpu).expect("capture");
        let px = |p: DVec3| {
            let c = info.projection.world_to_canvas(p).expect("in front");
            brightness(img.get(c.x as u32, c.y as u32))
        };
        let under = px(DVec3::new(0.0, 0.0, 0.0));
        let open = px(DVec3::new(0.0, 0.0, -3.5));
        assert!(
            under + 25 < open,
            "oversized clutter from column (3,0) must cast RTAO at origin: under={under}, open={open}"
        );
    }
}

/// Leaf cards, `near != mid` plant trunks, and non-casting plants set
/// `MASK_FOLIAGE` (bit 4 = 16) in `Tier::Rt` and stay off self-shadowing
/// against mismatched `mid` proxies, while `Tier::Raster` never sets bit 4.
#[test]
fn rtao_foliage_and_proxy_mismatch_stay_on_ssao_and_raster_mask_unchanged() {
    struct MismatchField(Vec<Plant>);
    impl TerrainField for MismatchField {
        fn bounds(&self) -> ([f64; 2], [f64; 2]) {
            ([-256.0, -256.0], [256.0, 256.0])
        }
        fn sea_level(&self) -> Option<f64> {
            None
        }
        fn ocean_domain(&self) -> Option<oxel_render::terrain::OceanDomain> {
            None
        }
        fn sea_look(&self) -> oxel_water::WaterLook {
            Default::default()
        }
        fn water_geometry(&self) -> Option<oxel_water::WaterScene> {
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
        fn foliage(&self, cx: i32, cz: i32) -> Vec<Plant> {
            if (cx, cz) == (0, 0) {
                self.0.clone()
            } else {
                Vec::new()
            }
        }
    }

    let (mut assets, mats) = terrain_assets(vec![
        // 0: small near trunk (1x3x1)
        MeshData::cuboid([1.0, 3.0, 1.0], [0.55, 0.40, 0.25]),
        // 1: bigger mid proxy (2.4x3.4x2.4) that would enclose the near trunk
        MeshData::cuboid([2.4, 3.4, 2.4], [0.25, 0.45, 0.20]),
        // 2: plain solid model
        MeshData::cuboid([1.0, 3.0, 1.0], [0.65, 0.65, 0.65]),
    ]);
    // Tag model 2 with no foliage flag; add a 4th model with foliage flag.
    let mut leaf = MeshData::cuboid([1.0, 3.0, 1.0], [0.25, 0.65, 0.25]);
    for v in &mut leaf.vertices {
        v.flags |= oxel_asset::mesh::FLAG_FOLIAGE;
    }
    let extra = AssetSet::from_meshes(vec![leaf], Vec::new());
    assets.models.push(extra.models[0].clone());

    let plants = vec![
        // Mismatched near (0) != mid (1) plant at x = -2.5
        Plant {
            key: EntityKey((1 << 63) | 1),
            pos: DVec3::new(-2.5, 1.5, 0.0),
            yaw: 0.0,
            tilt: DQuat::IDENTITY,
            scale: 1.0,
            near: ModelId(0),
            mid: ModelId(1),
            impostors: [ModelId(1); 8],
            range: 200.0,
            near_range: 80.0,
            casts_shadow: true,
        },
        // Non-casting plant (casts_shadow: false) at x = +2.5
        Plant {
            key: EntityKey((1 << 63) | 2),
            pos: DVec3::new(2.5, 1.5, 0.0),
            yaw: 0.0,
            tilt: DQuat::IDENTITY,
            scale: 1.0,
            near: ModelId(0),
            mid: ModelId(0),
            impostors: [ModelId(0); 8],
            range: 200.0,
            near_range: 80.0,
            casts_shadow: false,
        },
    ];
    let (_sun, sky) = sun_sky(40.0);
    let snap = Snapshot {
        camera: look_at(DVec3::new(0.0, 2.0, 8.0), DVec3::new(0.0, 1.5, 0.0)),
        instances: vec![
            // Solid non-foliage model at x = -0.8
            place(10, 2, DVec3::new(-0.8, 1.5, 0.0)),
            // Foliage-flagged model at x = +0.8
            place(11, 3, DVec3::new(0.8, 1.5, 0.0)),
        ],
        environment: Environment {
            ambient: [0.1; 3],
            sky: Some(sky),
            ..Default::default()
        },
        ..Default::default()
    };

    let mut trunk_b = [0u32; 2];
    for (ti, (tname, tier)) in [("raster", Tier::Raster), ("rt", Tier::Rt)]
        .into_iter()
        .enumerate()
    {
        let gpu = Gpu::new_tier(&AdapterChoice::Software, tier).unwrap_or_else(|e| panic!("{e}"));
        let mut cfg = RenderConfig::default();
        cfg.stabilizer.enabled = false;
        let mut r = Renderer::new(&gpu, cfg, &assets).expect("renderer");
        r.set_terrain(
            &gpu,
            Some(Terrain {
                field: Arc::new(MismatchField(plants.clone())),
                materials: mats,
                view_distance: 256.0,
            }),
        )
        .expect("terrain");
        let info = r.render(&gpu, &snap, &snap, 1.0);
        let img = r.capture_canvas(&gpu).expect("canvas");
        let (_dist, mask) = r.capture_debug(&gpu).expect("debug");
        let cw = info.projection.canvas.0;
        let mask_at = |p: DVec3| {
            let c = info.projection.world_to_canvas(p).expect("in front");
            mask[(c.y as u32 * cw + c.x as u32) as usize]
        };
        let c_trunk = info
            .projection
            .world_to_canvas(DVec3::new(-2.5, 1.5, 0.5))
            .expect("trunk");
        trunk_b[ti] = brightness(img.get(c_trunk.x as u32, c_trunk.y as u32));
        if tier == Tier::Raster {
            assert!(
                mask.iter().all(|&m| m & 16 == 0),
                "{tname}: Tier::Raster must never set MASK_FOLIAGE bit 4"
            );
        } else {
            assert_ne!(
                mask_at(DVec3::new(-2.5, 1.5, 0.5)) & 16,
                0,
                "near != mid plant must set MASK_FOLIAGE in Tier::Rt"
            );
            assert_ne!(
                mask_at(DVec3::new(2.5, 1.5, 0.5)) & 16,
                0,
                "non-casting plant must set MASK_FOLIAGE in Tier::Rt"
            );
            assert_ne!(
                mask_at(DVec3::new(0.8, 1.5, 0.5)) & 16,
                0,
                "foliage-flagged model must set MASK_FOLIAGE in Tier::Rt"
            );
            assert_eq!(
                mask_at(DVec3::new(-0.8, 1.5, 0.5)) & 16,
                0,
                "ordinary solid model must NOT set MASK_FOLIAGE"
            );
        }
    }
    assert!(
        trunk_b[1].abs_diff(trunk_b[0]) <= 15,
        "near != mid sunlit trunk must stay off its larger mid proxy shadow: rt={} vs raster={}",
        trunk_b[1],
        trunk_b[0]
    );
}

/// Async streaming missing columns keep RTAO off until columns arrive, ease
/// `current_ao_ring` smoothly upward, and save/resume mid-ease into a sync
/// renderer reproducing the exact saved `ao_ring` and image byte-for-byte.
#[test]
fn rtao_async_streaming_missing_columns_fall_back_to_ssao_and_resume_mid_ease() {
    use std::sync::atomic::{AtomicBool, Ordering};

    struct GatedField(Arc<AtomicBool>);
    impl TerrainField for GatedField {
        fn bounds(&self) -> ([f64; 2], [f64; 2]) {
            ([-256.0, -256.0], [256.0, 256.0])
        }
        fn sea_level(&self) -> Option<f64> {
            None
        }
        fn ocean_domain(&self) -> Option<oxel_render::terrain::OceanDomain> {
            None
        }
        fn sea_look(&self) -> oxel_water::WaterLook {
            Default::default()
        }
        fn water_geometry(&self) -> Option<oxel_water::WaterScene> {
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
        fn foliage(&self, cx: i32, cz: i32) -> Vec<Plant> {
            if (cx, cz) == (0, 0) {
                while !self.0.load(Ordering::Acquire) {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
            }
            Vec::new()
        }
    }

    let gpu = Gpu::new_tier(&AdapterChoice::Software, Tier::Rt).unwrap_or_else(|e| panic!("{e}"));
    let (assets, mats) = terrain_assets(vec![MeshData::cuboid([2.0, 2.0, 2.0], [0.6, 0.6, 0.6])]);
    let gate = Arc::new(AtomicBool::new(false));
    let mut cfg_async = RenderConfig::default();
    cfg_async.stabilizer.enabled = false;
    cfg_async.terrain_sync = Some(false);
    let mut r_async = Renderer::new(&gpu, cfg_async, &assets).expect("async renderer");
    r_async
        .set_terrain(
            &gpu,
            Some(Terrain {
                field: Arc::new(GatedField(Arc::clone(&gate))),
                materials: mats,
                view_distance: 256.0,
            }),
        )
        .expect("terrain");

    let make_snap = |tick: u64| Snapshot {
        tick: Tick(tick),
        camera: look_at(DVec3::new(2.0, 3.0, 6.0), DVec3::new(2.0, 0.5, 0.0)),
        instances: vec![place(1, 0, DVec3::new(2.0, 1.0, 0.0))],
        environment: Environment {
            ambient: [0.45; 3],
            sky: None,
            ..Default::default()
        },
        ..Default::default()
    };

    // Let terrain patches finish streaming while foliage column (0, 0) stays gated,
    // verifying ao_ring remains 0.0 throughout.
    for t in 0..20u64 {
        let s = make_snap(t);
        r_async.render(&gpu, &s, &s, 1.0);
        assert_eq!(r_async.rt_stats().expect("stats").ao_ring, 0.0);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }

    // Release gate and wait until async streaming opens ao_ring (easing upward).
    gate.store(true, Ordering::Release);
    let mut mid_tick = None;
    let mut prev_ao = 0.0f32;
    for tick in 20..80u64 {
        std::thread::sleep(std::time::Duration::from_millis(12));
        let s = make_snap(tick);
        r_async.render(&gpu, &s, &s, 1.0);
        let ao = r_async.rt_stats().expect("stats").ao_ring;
        if ao > 0.0 && ao < 50.0 {
            assert!(
                ao >= prev_ao && ao <= prev_ao + 2.01,
                "ao_ring must ease smoothly upward: prev={prev_ao}, now={ao}"
            );
            prev_ao = ao;
            if ao >= 4.0 {
                mid_tick = Some((tick, ao));
                break;
            }
        }
    }
    let (tick, mid_ao) = mid_tick.expect("expected async ao_ring to ease smoothly upward");
    let st_saved = r_async.rt_stats().expect("saved stats");
    let saved = r_async.state();
    assert_eq!(saved.rt_ao_ring, Some((mid_ao, tick)));
    let img_saved = r_async.capture_canvas(&gpu).expect("capture saved");

    // Resume mid-ease into a fresh sync renderer (full residency) on the same tick.
    let mut cfg_sync = RenderConfig::default();
    cfg_sync.stabilizer.enabled = false;
    cfg_sync.terrain_sync = Some(true);
    let mut r_sync = Renderer::new(&gpu, cfg_sync, &assets).expect("sync renderer");
    r_sync
        .set_terrain(
            &gpu,
            Some(Terrain {
                field: Arc::new(GatedField(Arc::clone(&gate))),
                materials: mats,
                view_distance: 256.0,
            }),
        )
        .expect("terrain");
    r_sync.resume(&saved);
    let s_same = make_snap(tick);
    r_sync.render(&gpu, &s_same, &s_same, 1.0);
    let st_resumed = r_sync.rt_stats().expect("resumed stats");
    let img_resumed = r_sync.capture_canvas(&gpu).expect("capture resumed");
    assert_eq!(
        st_resumed.ao_ring, mid_ao,
        "resumed sync renderer must preserve saved mid-ease ao_ring"
    );
    let diff_px = img_resumed
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(img_saved.rgba.as_chunks::<4>().0.iter())
        .filter(|(a, b)| a != b)
        .count();
    assert_eq!(
        diff_px, 0,
        "mid-ease resumed frame must match saved tick byte for byte \
         (diff_px={diff_px}, saved={st_saved:?}, resumed={st_resumed:?})"
    );
}

/// 1. Beyond `ao_ring` (and beyond 60 m), RT tier hands back to SSAO matching
///    `Tier::Raster`, while blending smoothly across `[ao_ring - 10 m, ao_ring]`.
/// 2. Hard-cap fallback drops `ao_ring == 0.0` and uses SSAO.
/// 3. AO-only (non-`CASTS_SHADOW`) instances count toward `RtCaps` and can tip
///    soft-cap easing cleanly.
#[test]
fn rtao_handoff_band_and_cap_fallback_use_ssao() {
    let gpu_rt =
        Gpu::new_tier(&AdapterChoice::Software, Tier::Rt).unwrap_or_else(|e| panic!("{e}"));
    let gpu_raster =
        Gpu::new_tier(&AdapterChoice::Software, Tier::Raster).unwrap_or_else(|e| panic!("{e}"));
    let assets = AssetSet::from_meshes(
        vec![
            MeshData::cuboid([20.0, 0.2, 90.0], [0.7, 0.7, 0.7]),
            MeshData::cuboid([3.0, 0.5, 3.0], [0.6, 0.6, 0.6]),
        ],
        Vec::new(),
    );

    // Part A: Beyond 60 m (`z = -64 m`), RT tier uses SSAO and matches Tier::Raster.
    let snap_far = Snapshot {
        camera: look_at(DVec3::new(0.0, 5.0, 0.0), DVec3::new(0.0, 0.0, -64.0)),
        instances: vec![
            place(1, 0, DVec3::new(0.0, -0.1, -40.0)),
            place(2, 1, DVec3::new(0.0, 0.65, -64.0)),
        ],
        environment: Environment {
            ambient: [0.45; 3],
            sky: None,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut cfg = RenderConfig::default();
    cfg.stabilizer.enabled = false;
    let mut r_rt = Renderer::new(&gpu_rt, cfg, &assets).expect("rt");
    let mut r_ra = Renderer::new(&gpu_raster, cfg, &assets).expect("raster");
    let inf_rt = r_rt.render(&gpu_rt, &snap_far, &snap_far, 1.0);
    r_ra.render(&gpu_raster, &snap_far, &snap_far, 1.0);
    let img_rt = r_rt.capture_canvas(&gpu_rt).expect("rt capture");
    let img_ra = r_ra.capture_canvas(&gpu_raster).expect("raster capture");
    let c_far = inf_rt
        .projection
        .world_to_canvas(DVec3::new(0.0, 0.0, -64.0))
        .expect("far probe");
    let px_rt = img_rt.get(c_far.x as u32, c_far.y as u32);
    let px_ra = img_ra.get(c_far.x as u32, c_far.y as u32);
    assert!(
        px_rt
            .iter()
            .zip(px_ra.iter())
            .all(|(a, b)| a.abs_diff(*b) <= 2),
        "beyond 60 m RT must match Raster SSAO: rt={px_rt:?}, raster={px_ra:?}"
    );

    // Part B: Hard-cap fallback (`max_instances: 1` with 2 casters at r=0) sets ao_ring == 0.
    let mut cfg_fb = RenderConfig::default();
    cfg_fb.stabilizer.enabled = false;
    cfg_fb.rt_caps = RtCaps {
        max_instances: 1,
        ..Default::default()
    };
    let mut r_fb = Renderer::new(&gpu_rt, cfg_fb, &assets).expect("fb");
    let snap_fb = Snapshot {
        camera: look_at(DVec3::new(0.0, 3.0, 5.0), DVec3::ZERO),
        instances: vec![
            place(1, 0, DVec3::new(0.0, -0.1, 0.0)),
            place(2, 1, DVec3::new(0.0, 0.65, 5.0)),
        ],
        environment: Environment {
            ambient: [0.45; 3],
            sky: None,
            ..Default::default()
        },
        ..Default::default()
    };
    r_fb.render(&gpu_rt, &snap_fb, &snap_fb, 1.0);
    let st_fb = r_fb.rt_stats().expect("fb stats");
    assert_eq!(st_fb.ring, 0.0);
    assert_eq!(st_fb.ao_ring, 0.0);

    let snap_near = Snapshot {
        camera: look_at(DVec3::new(0.0, 3.0, 5.0), DVec3::ZERO),
        instances: vec![
            place(1, 0, DVec3::new(0.0, -0.1, 0.0)),
            place(2, 1, DVec3::new(0.0, 0.65, 0.0)),
        ],
        environment: Environment {
            ambient: [0.45; 3],
            sky: None,
            ..Default::default()
        },
        ..Default::default()
    };

    // Part C: AO-only (non-CASTS_SHADOW) instances tip the soft cap and ease ring + ao_ring.
    let mut cfg_ao_cap = RenderConfig::default();
    cfg_ao_cap.stabilizer.enabled = false;
    cfg_ao_cap.rt_caps = RtCaps {
        max_instances: 8,
        soft_percent: 50, // soft cap = 4
        ..Default::default()
    };
    let mut r_cap = Renderer::new(&gpu_rt, cfg_ao_cap, &assets).expect("ao cap");
    let mut s0 = snap_near.clone();
    s0.tick = Tick(0);
    r_cap.render(&gpu_rt, &s0, &s0, 1.0);
    let st0 = r_cap.rt_stats().expect("st0");
    assert!((st0.ao_ring - 59.0).abs() < 1e-3);

    let mut s1 = s0;
    s1.tick = Tick(1);
    for i in 0..5u64 {
        s1.instances.push(Instance {
            key: EntityKey(20 + i),
            model: ModelId(1),
            pos: DVec3::new(0.0, 1.0, -18.0 - i as f64 * 6.0),
            rot: DQuat::IDENTITY,
            scale: 1.0,
            flags: InstanceFlags::STATIC, // AO-only (no CASTS_SHADOW)
            fade: 0,
            skinned: None,
        });
    }
    r_cap.render(&gpu_rt, &s1, &s1, 1.0);
    let st1 = r_cap.rt_stats().expect("st1");
    assert!(
        st1.target_ring < 60.0 && st1.ao_ring < st0.ao_ring,
        "AO-only instances must tip soft cap and ease ao_ring: st0={st0:?}, st1={st1:?}"
    );
}

/// Crawl and shimmer parity across the 49-59 m AO band, 50-60 m shadow band,
/// cap-ease, and a close-up curved smooth cylinder with magnified texels (> 6 px)
/// exercising unclamped texel-constant `ao_n` transport.
#[test]
fn rtao_crawl_and_shimmer_parity_across_handoff_band_cap_ease_and_curved_texels() {
    use oxel_render::{CrawlCount, CrawlFrame, crawl};

    // Build a smooth 24-sided cylinder (radius 1.0 m, height 2.5 m) in GLB with
    // textured UVs at ~16 texels/m so magnified texels span > 6 canvas pixels.
    let segs = 24usize;
    let mut pos = Vec::new();
    let mut nrm = Vec::new();
    let mut uvs = Vec::new();
    let mut idx = Vec::<u16>::new();
    for i in 0..=segs {
        let a = (i as f64) * std::f64::consts::TAU / (segs as f64);
        let (c, s) = (libm::cos(a) as f32, libm::sin(a) as f32);
        let u = (i as f32) / (segs as f32);
        pos.extend_from_slice(&[c, 0.0, s, c, 2.5, s]);
        nrm.extend_from_slice(&[c, 0.0, s, c, 0.0, s]);
        uvs.extend_from_slice(&[u, 0.0, u, 1.0]);
    }
    for i in 0..segs as u16 {
        let b = i * 2;
        idx.extend_from_slice(&[b, b + 2, b + 3, b, b + 3, b + 1]);
    }
    let mut bin = Vec::new();
    let push_f32s = |bin: &mut Vec<u8>, vals: &[f32]| {
        let off = bin.len();
        for v in vals {
            bin.extend_from_slice(&v.to_le_bytes());
        }
        (off, bin.len() - off)
    };
    let (p_off, p_len) = push_f32s(&mut bin, &pos);
    let (n_off, n_len) = push_f32s(&mut bin, &nrm);
    let (u_off, u_len) = push_f32s(&mut bin, &uvs);
    let idx_off = bin.len();
    for v in &idx {
        bin.extend_from_slice(&v.to_le_bytes());
    }
    while !bin.len().is_multiple_of(4) {
        bin.push(0);
    }
    let vcount = pos.len() / 3;
    let cyl_json = format!(
        r#"{{
          "asset":{{"version":"2.0"}},
          "scene":0,
          "scenes":[{{"nodes":[0]}}],
          "nodes":[{{"mesh":0}}],
          "materials":[{{"name":"cyl_mat"}}],
          "meshes":[{{"name":"cyl","primitives":[{{"attributes":{{"POSITION":0,"NORMAL":1,"TEXCOORD_0":2}},"indices":3,"material":0}}]}}],
          "buffers":[{{"byteLength":{}}}],
          "bufferViews":[
            {{"buffer":0,"byteOffset":{p_off},"byteLength":{p_len}}},
            {{"buffer":0,"byteOffset":{n_off},"byteLength":{n_len}}},
            {{"buffer":0,"byteOffset":{u_off},"byteLength":{u_len}}},
            {{"buffer":0,"byteOffset":{idx_off},"byteLength":{}}}
          ],
          "accessors":[
            {{"bufferView":0,"componentType":5126,"count":{vcount},"type":"VEC3","min":[-1,0,-1],"max":[1,2.5,1]}},
            {{"bufferView":1,"componentType":5126,"count":{vcount},"type":"VEC3"}},
            {{"bufferView":2,"componentType":5126,"count":{vcount},"type":"VEC2"}},
            {{"bufferView":3,"componentType":5123,"count":{},"type":"SCALAR"}}
          ]
        }}"#,
        bin.len(),
        idx.len() * 2,
        idx.len()
    );
    let cyl_glb = pack_glb(&cyl_json, &bin);
    let mut stone_px = Vec::with_capacity(64 * 64 * 4);
    for y in 0..64u32 {
        for x in 0..64u32 {
            let seam = (x % 16 == 0) || (y % 8 == 0);
            let h = ((x.wrapping_mul(37) ^ y.wrapping_mul(91)) & 15) as i32 - 8;
            let base = if seam { 140 } else { 176 + h };
            stone_px.extend_from_slice(&[base as u8, (base - 4) as u8, (base - 9) as u8, 255]);
        }
    }
    let stone_base = png_rgba(64, 64, &stone_px);
    let flat_surf = png_rgba(64, 64, &[128, 128, 220, 0].repeat(64 * 64));
    let sources = [
        (
            "material/stone.ron",
            r#"Material(base: "stone.base.png", surface: "flat.surface.png", texel_density: 16.0)"#,
        ),
        (
            "model/floor.ron",
            r#"Model(parts: [(name: "f", shape: Box(size: (120.0, 0.2, 120.0)), material: {"*": "stone"})])"#,
        ),
        (
            "model/pillar.ron",
            r#"Model(parts: [(name: "p", shape: Box(size: (2.5, 10.0, 2.5)), material: {"*": "stone"})])"#,
        ),
        (
            "model/cyl.ron",
            r#"Model(mesh: "cyl.glb", materials: {"cyl_mat": "stone"})"#,
        ),
    ];
    let binaries: [(&str, &[u8]); 3] = [
        ("material/stone.base.png", &stone_base),
        ("material/flat.surface.png", &flat_surf),
        ("model/cyl.glb", &cyl_glb),
    ];
    let assets = AssetSet::build_with(&sources, &binaries).expect("assets");
    let model_id = |name: &str| {
        assets
            .models
            .iter()
            .position(|m| m.name == name)
            .expect("model") as u32
    };
    let floor_id = model_id("floor");
    let pillar_id = model_id("pillar");
    let cyl_id = model_id("cyl");
    let (_sun, sky) = sun_sky(30.0);

    let band_mask = |frame: &CrawlFrame, r_lo: f64, r_hi: f64| -> CrawlFrame {
        let mut f = frame.clone();
        let (cw, ch) = f.projection.canvas;
        for y in 0..ch {
            for x in 0..cw {
                let i = (y * cw + x) as usize;
                if f.mask[i] & 1 == 0 || f.dist[i] <= 0.0 {
                    continue;
                }
                let c = oxel_core::glam::DVec2::new(f64::from(x) + 0.5, f64::from(y) + 0.5);
                let rel = f.projection.canvas_dir(c) * f64::from(f.dist[i]);
                let r = libm::hypot(rel.x, rel.z);
                if !(r_lo..=r_hi).contains(&r) {
                    f.mask[i] = 0;
                }
            }
        }
        f
    };

    let run = |tier: Tier, walking: bool, cap_ease: bool, with_sky: bool| {
        let gpu = Gpu::new_tier(&AdapterChoice::Software, tier).unwrap_or_else(|e| panic!("{e}"));
        let mut cfg = RenderConfig::default();
        if cap_ease && tier == Tier::Rt {
            cfg.rt_caps = RtCaps {
                max_instances: 10,
                soft_percent: 60,
                ..Default::default()
            };
        }
        let mut r = Renderer::new(&gpu, cfg, &assets).expect("renderer");
        let mut prev: Option<CrawlFrame> = None;
        let mut whole = CrawlCount::default();
        let mut band = CrawlCount::default();
        let mut near = CrawlCount::default();
        let mut steady = 0u32;
        let mut min_ao = f32::INFINITY;
        let mut max_ao = 0.0f32;
        let frames = 24u32;
        for i in 0..frames {
            let mut instances = vec![
                place(1, floor_id, DVec3::new(0.0, -0.1, -35.0)),
                // Close-up smooth curved cylinder (magnified texels > 6 px) with side occluder.
                place(2, cyl_id, DVec3::new(-1.2, 0.0, -2.8)),
                place(3, pillar_id, DVec3::new(-2.8, 5.0, -2.8)),
                // Pillars straddling the 49-59 m AO band & 50-60 m shadow band.
                place(4, pillar_id, DVec3::new(-4.0, 5.0, -52.0)),
                place(5, pillar_id, DVec3::new(4.0, 5.0, -56.0)),
            ];
            if cap_ease && i >= 6 {
                for j in 0..4u64 {
                    instances.push(place(
                        20 + j,
                        pillar_id,
                        DVec3::new(14.0 + j as f64 * 4.0, 5.0, -25.0 - j as f64 * 5.0),
                    ));
                }
            }
            let pos = if walking {
                DVec3::new(0.0, 1.8, -f64::from(i) * 0.08)
            } else {
                DVec3::new(0.0, 1.8, 0.0)
            };
            let yaw = if walking {
                0.0
            } else {
                (-4.0 + 0.55 * f64::from(i)).to_radians()
            };
            let snap = Snapshot {
                tick: Tick(u64::from(i)),
                camera: CameraState {
                    pos,
                    yaw,
                    pitch: (-5.0_f64).to_radians(),
                    ..Default::default()
                },
                instances,
                environment: Environment {
                    ambient: [0.35; 3],
                    sky: with_sky.then_some(sky),
                    ..Default::default()
                },
                ..Default::default()
            };
            let info = r.render(&gpu, &snap, &snap, 1.0);
            if let Some(st) = r.rt_stats() {
                min_ao = min_ao.min(st.ao_ring);
                max_ao = max_ao.max(st.ao_ring);
            }
            let color = r.capture_prefog(&gpu).expect("prefog");
            let (dist, mask) = r.capture_debug(&gpu).expect("debug");
            let cur = CrawlFrame {
                projection: info.projection,
                color,
                dist,
                mask,
                display: None,
            };
            if let Some(p) = &prev {
                let cw = crawl(p, &cur);
                let cb = crawl(p, &band_mask(&cur, 49.0, 60.0));
                let cn = crawl(p, &band_mask(&cur, 0.0, 6.0));
                whole.add(cw);
                band.add(cb);
                near.add(cn);
                if !info.rebased && cw.crawl > 0 {
                    steady += 1;
                }
            }
            prev = Some(cur);
        }
        println!(
            "rtao_crawl tier={tier:?} walk={walking} cap_ease={cap_ease} sky={with_sky}: \
             whole={:.3}%/{:.3}% near0-6m={:.3}%/{:.3}% band49-60m={:.3}%/{:.3}% (n={}) steady={steady} ao={min_ao:.1}..{max_ao:.1}",
            whole.crawl_pct(),
            whole.shimmer_pct(),
            near.crawl_pct(),
            near.shimmer_pct(),
            band.crawl_pct(),
            band.shimmer_pct(),
            band.considered,
        );
        (whole, band, steady, min_ao, max_ao)
    };

    // 1. Stationary turn (with re-anchors) across curved cylinder + 49-60 m band.
    let (ra_w, ra_b, ra_s, _, _) = run(Tier::Raster, false, false, true);
    let (rt_w, rt_b, rt_s, _, _) = run(Tier::Rt, false, false, true);
    // 2a. Walking translation (AO-only, sky=None) across 49-59 m AO band.
    let (ra_ao_w, ra_ao_b, _, _, _) = run(Tier::Raster, true, false, false);
    let (rt_ao_w, rt_ao_b, _, _, _) = run(Tier::Rt, true, false, false);
    // 2b. Walking translation (full sun + AO) across 49-60 m bands.
    let (ra_ww, ra_wb, _, _, _) = run(Tier::Raster, true, false, true);
    let (rt_ww, rt_wb, _, _, _) = run(Tier::Rt, true, false, true);
    // 3. Cap-ease run: verify ao_ring eases smoothly downward without huge crawl.
    let (ra_cw, _, _, _, _) = run(Tier::Raster, false, true, true);
    let (rt_cw, _, _, min_ao, max_ao) = run(Tier::Rt, false, true, true);

    assert_eq!(ra_s, 0);
    assert_eq!(
        rt_s, 0,
        "stationary RT turn must have 0 crawling frames between re-anchors"
    );
    assert!(
        rt_w.shimmer_pct() <= ra_w.shimmer_pct() + 0.15,
        "RT turn shimmer {:.3}% regressed vs raster {:.3}%",
        rt_w.shimmer_pct(),
        ra_w.shimmer_pct()
    );
    assert!(
        rt_b.shimmer_pct() <= ra_b.shimmer_pct() + 0.25,
        "RT in-band turn shimmer {:.3}% regressed vs raster {:.3}%",
        rt_b.shimmer_pct(),
        ra_b.shimmer_pct()
    );
    assert!(
        rt_ao_w.crawl_pct() <= ra_ao_w.crawl_pct() + 0.5
            && rt_ao_w.shimmer_pct() <= ra_ao_w.shimmer_pct() + 0.15
            && rt_ao_b.shimmer_pct() <= ra_ao_b.shimmer_pct() + 1.0,
        "RT AO-only walk regressed: whole {:.3}%/{:.3}% vs {:.3}%/{:.3}%, band {:.3}% vs {:.3}%",
        rt_ao_w.crawl_pct(),
        rt_ao_w.shimmer_pct(),
        ra_ao_w.crawl_pct(),
        ra_ao_w.shimmer_pct(),
        rt_ao_b.shimmer_pct(),
        ra_ao_b.shimmer_pct()
    );
    assert!(
        rt_ww.crawl_pct() <= ra_ww.crawl_pct() + 0.5
            && rt_ww.shimmer_pct() <= ra_ww.shimmer_pct() + 0.15,
        "RT walk whole crawl/shimmer {:.3}%/{:.3}% regressed vs raster {:.3}%/{:.3}%",
        rt_ww.crawl_pct(),
        rt_ww.shimmer_pct(),
        ra_ww.crawl_pct(),
        ra_ww.shimmer_pct()
    );
    assert!(
        rt_wb.shimmer_pct() <= ra_wb.shimmer_pct() + 2.0,
        "RT in-band walk shimmer {:.3}% regressed vs raster {:.3}%",
        rt_wb.shimmer_pct(),
        ra_wb.shimmer_pct()
    );
    assert!(
        min_ao < max_ao - 2.0,
        "expected cap-ease to shrink ao_ring: {min_ao}..{max_ao}"
    );
    assert!(
        rt_cw.shimmer_pct() <= ra_cw.shimmer_pct() + 0.25,
        "cap-ease shimmer {:.3}% regressed vs raster {:.3}%",
        rt_cw.shimmer_pct(),
        ra_cw.shimmer_pct()
    );
}

/// Near-water backdrop (`save_backdrop = true`) with foreground solid geometry,
/// water surface, and skinned `ARMS` viewmodel in `Tier::Rt`.
#[test]
fn rtao_near_water_backdrop_and_skinned_viewmodel() {
    struct NearPondField;
    impl TerrainField for NearPondField {
        fn bounds(&self) -> ([f64; 2], [f64; 2]) {
            ([-128.0, -128.0], [128.0, 128.0])
        }
        fn sea_level(&self) -> Option<f64> {
            Some(0.0)
        }
        fn ocean_domain(&self) -> Option<oxel_render::terrain::OceanDomain> {
            None
        }
        fn sea_look(&self) -> oxel_water::WaterLook {
            Default::default()
        }
        fn water_geometry(&self) -> Option<oxel_water::WaterScene> {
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
                    let h = if x < -1.0 { 1.2 } else { -1.2 };
                    heights.push(h as f32);
                    normals.push([0.0, 1.0, 0.0]);
                    let mut w = [0u8; TERRAIN_MATERIALS];
                    w[0] = 255;
                    weights.push(w);
                    water.push(0.0);
                }
            }
            TerrainSamples {
                side,
                heights,
                normals,
                weights,
                water,
            }
        }
    }

    const IDLE: &str =
        r#"Anim(skeleton: "woman", length: 1, looped: true, interp: Linear, tracks: [])"#;
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games/demo/assets");
    let (sources, binaries) = oxel_asset::build::read_body(&root, "woman").expect("woman body");
    let mut text: Vec<(&str, &str)> = sources
        .iter()
        .map(|(n, s)| (n.as_str(), s.as_str()))
        .collect();
    text.push(("anim/idle.ron", IDLE));
    let bins: Vec<(&str, &[u8])> = binaries
        .iter()
        .map(|(n, b)| (n.as_str(), b.as_slice()))
        .collect();
    let mut assets = AssetSet::build_with(&text, &bins).expect("assets");
    let (mut terrain_set, mats) =
        terrain_assets(vec![MeshData::cuboid([1.2, 2.0, 1.2], [0.6, 0.55, 0.5])]);
    assets.models = terrain_set.models;
    let map_base = assets.maps.len() as u32;
    let mat_base = assets.materials.len() as u32;
    assets.maps.append(&mut terrain_set.maps);
    for mut m in terrain_set.materials {
        m.surface.layer += map_base;
        assets.materials.push(m);
    }
    let mats = mats.map(|id| MaterialId(id.0 + mat_base));

    let gpu = Gpu::new_tier(&AdapterChoice::Software, Tier::Rt).unwrap_or_else(|e| panic!("{e}"));
    let mut cfg = RenderConfig::default();
    cfg.stabilizer.enabled = false;
    let mut r = Renderer::new(&gpu, cfg, &assets).expect("renderer");
    r.set_terrain(
        &gpu,
        Some(Terrain {
            field: Arc::new(NearPondField),
            materials: mats,
            view_distance: 192.0,
        }),
    )
    .expect("terrain");

    let (_sun, sky) = sun_sky(40.0);
    let anim = AnimState::new(Clip::new(AnimId(0), Tick(0)));
    let snap = Snapshot {
        // Right near sea_level (y = 0.08 m) -> triggers near_water & save_backdrop = true.
        camera: look_at(DVec3::new(0.0, 0.08, 4.0), DVec3::new(1.0, -0.2, -4.0)),
        instances: vec![place(1, 0, DVec3::new(2.0, 0.2, -2.0))],
        viewmodel: vec![Instance {
            key: EntityKey(20),
            model: ModelId(0),
            pos: DVec3::new(0.0483, -1.4791, -0.0804),
            rot: DQuat::IDENTITY,
            scale: 1.0,
            flags: InstanceFlags::ARMS | InstanceFlags::HOLD | InstanceFlags::STEADY,
            fade: 0,
            skinned: Some(Skinned::new(BodyId(0), anim)),
        }],
        environment: Environment {
            ambient: [0.25; 3],
            sky: Some(sky),
            ..Default::default()
        },
        ..Default::default()
    };
    let info = r.render(&gpu, &snap, &snap, 1.0);
    let img = r.capture_canvas(&gpu).expect("capture");
    let (_dist, mask) = r.capture_debug(&gpu).expect("debug");
    let vm_pixels = mask.iter().filter(|&&m| m & 2 != 0).count();
    let water_pixels = mask.iter().filter(|&&m| m & 4 != 0).count();
    assert!(
        water_pixels > 50,
        "near-water scene must render water surface ({water_pixels} px)"
    );
    assert!(
        vm_pixels > 20,
        "near-water scene must render skinned viewmodel ({vm_pixels} px)"
    );
    // Verify the foreground model rendered non-black with RTAO active.
    let c_fg = info
        .projection
        .world_to_canvas(DVec3::new(2.0, 0.8, -1.4))
        .expect("fg visible");
    let b_fg = brightness(img.get(c_fg.x as u32, c_fg.y as u32));
    assert!(
        b_fg > 80,
        "foreground model over near-water backdrop should shade cleanly ({b_fg})"
    );
}

/// Skinned `woman` body (with cutout hair, lashes, brows) and a parallax stone
/// corner render cleanly in `Tier::Rt` with RTAO active and no self-occlusion acne.
#[test]
fn rtao_curved_body_and_parallax_no_self_occlusion() {
    const IDLE: &str =
        r#"Anim(skeleton: "woman", length: 1, looped: true, interp: Linear, tracks: [])"#;
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games/demo/assets");
    let (sources, binaries) = oxel_asset::build::read_body(&root, "woman").expect("woman body");
    let mut text: Vec<(&str, &str)> = sources
        .iter()
        .map(|(n, s)| (n.as_str(), s.as_str()))
        .collect();
    text.push(("anim/idle.ron", IDLE));
    let bins: Vec<(&str, &[u8])> = binaries
        .iter()
        .map(|(n, b)| (n.as_str(), b.as_slice()))
        .collect();
    let mut assets = AssetSet::build_with(&text, &bins).expect("assets");

    // Add a parallax-mapped stone material (depth = 0.04 m) + corner floor & wall.
    let mut height_px = Vec::with_capacity(64 * 64);
    for y in 0..64u32 {
        for x in 0..64u32 {
            // Smooth cobble relief in [120, 255]
            let h = if (x % 16) < 2 || (y % 16) < 2 {
                120u8
            } else {
                245u8
            };
            height_px.push(h);
        }
    }
    let pom_maps = MaterialMaps {
        name: "pom_stone".into(),
        size: 64,
        albedo: vec![[180, 175, 170]; 64 * 64],
        normal: vec![[128, 128, 255]; 64 * 64],
        roughness: vec![210; 64 * 64],
        metallic: vec![0; 64 * 64],
        ao: vec![255; 64 * 64],
        height: height_px,
        depth: 0.04,
    };
    let map_idx = assets.maps.len() as u32;
    assets.maps.push(pom_maps);
    let mat_id = MaterialId(assets.materials.len() as u32);
    assets.materials.push(MaterialData {
        surface: Surface {
            flags: FLAG_PBR,
            layer: map_idx,
            ..Surface::textured(map_idx, MATERIAL_DENSITY)
        },
        color: [1.0, 1.0, 1.0],
    });
    let mut floor = MeshData::cuboid([20.0, 0.2, 20.0], [1.0, 1.0, 1.0]);
    for v in &mut floor.vertices {
        v.layer = map_idx;
        v.flags = FLAG_PBR;
    }
    let mut wall = MeshData::cuboid([0.5, 4.0, 10.0], [1.0, 1.0, 1.0]);
    for v in &mut wall.vertices {
        v.layer = map_idx;
        v.flags = FLAG_PBR;
    }
    let _ = mat_id;
    assets.models = AssetSet::from_meshes(vec![floor, wall], Vec::new()).models;

    let gpu_rt =
        Gpu::new_tier(&AdapterChoice::Software, Tier::Rt).unwrap_or_else(|e| panic!("{e}"));
    let gpu_ra =
        Gpu::new_tier(&AdapterChoice::Software, Tier::Raster).unwrap_or_else(|e| panic!("{e}"));
    let (_sun, sky) = sun_sky(42.0);
    let snap = Snapshot {
        camera: look_at(DVec3::new(0.0, 1.45, 2.6), DVec3::new(0.0, 1.25, 0.0)),
        instances: vec![
            place(1, 0, DVec3::new(0.0, -0.1, 0.0)),
            place(2, 1, DVec3::new(2.2, 2.0, 0.0)),
            Instance {
                key: EntityKey(10),
                model: ModelId(0),
                pos: DVec3::ZERO,
                rot: DQuat::IDENTITY,
                scale: 1.0,
                flags: InstanceFlags::CASTS_SHADOW,
                fade: 0,
                skinned: Some(Skinned::new(
                    BodyId(0),
                    AnimState::new(Clip::new(AnimId(0), Tick(0))),
                )),
            },
        ],
        environment: Environment {
            ambient: [0.25; 3],
            sky: Some(sky),
            ..Default::default()
        },
        ..Default::default()
    };
    let mut cfg = RenderConfig::default();
    cfg.stabilizer.enabled = false;
    let mut r_rt = Renderer::new(&gpu_rt, cfg, &assets).expect("rt");
    let mut r_ra = Renderer::new(&gpu_ra, cfg, &assets).expect("ra");
    let inf = r_rt.render(&gpu_rt, &snap, &snap, 1.0);
    r_ra.render(&gpu_ra, &snap, &snap, 1.0);
    let img_rt = r_rt.capture_canvas(&gpu_rt).expect("rt capture");
    let img_ra = r_ra.capture_canvas(&gpu_ra).expect("ra capture");

    // Check sunlit parallax floor & wall stay bright (no self-occlusion dark acne)
    // and woman's sunlit chest/face is not speckled black.
    for (name, pt) in [
        ("parallax-floor", DVec3::new(-1.0, 0.0, -0.5)),
        ("parallax-wall", DVec3::new(1.94, 1.4, 0.0)),
        ("woman-torso", DVec3::new(0.0, 1.25, 0.12)),
    ] {
        let c = inf.projection.world_to_canvas(pt).expect(name);
        let b_rt = brightness(img_rt.get(c.x as u32, c.y as u32));
        let b_ra = brightness(img_ra.get(c.x as u32, c.y as u32));
        assert!(
            b_rt * 2 >= b_ra,
            "{name} self-occluded under RT+RTAO: rt={b_rt} vs raster={b_ra}"
        );
    }
}

/// Step 3 GPU visual & tone-parity gate:
/// 1. Renders close-up `woman` face/neck/hair AO (`Tier::Raster` vs `Tier::Rt`,
///    1x `384x216` & 2x `768x432`, ambient & sunlit) to `OXEL_GATE_OUT`.
/// 2. Measures AO tone parity across the `49-59 m` handoff band on matching
///    occluded corner receivers just inside (`47 m`), mid-band (`54 m`), and
///    just outside (`61 m`).
#[test]
#[ignore = "requires hardware Vulkan RT GPU"]
fn step3_woman_ao_and_handoff_tone_parity_gate() {
    let out_dir = std::env::var("OXEL_GATE_OUT").ok();
    if let Some(dir) = &out_dir {
        let out_dir = Path::new(dir);
        std::fs::create_dir_all(out_dir).expect("gate out dir");
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games/demo/assets");
        let (sources, binaries) = oxel_asset::build::read_body(&root, "woman").expect("woman body");
        const IDLE: &str =
            r#"Anim(skeleton: "woman", length: 1, looped: true, interp: Linear, tracks: [])"#;
        let mut text: Vec<(&str, &str)> = sources
            .iter()
            .map(|(n, s)| (n.as_str(), s.as_str()))
            .collect();
        text.push(("anim/idle.ron", IDLE));
        let bins: Vec<(&str, &[u8])> = binaries
            .iter()
            .map(|(n, b)| (n.as_str(), b.as_slice()))
            .collect();
        let mut assets = AssetSet::build_with(&text, &bins).expect("assets");
        let floor = MeshData::cuboid([20.0, 0.2, 20.0], [0.68, 0.66, 0.62]);
        assets.models = AssetSet::from_meshes(vec![floor], Vec::new()).models;

        let (_sun, sky) = sun_sky(38.0);
        for (lit_name, env) in [
            (
                "sun",
                Environment {
                    ambient: [0.22; 3],
                    sky: Some(sky),
                    ..Default::default()
                },
            ),
            (
                "ambient",
                Environment {
                    ambient: [0.55; 3],
                    sky: None,
                    ..Default::default()
                },
            ),
        ] {
            let snap = Snapshot {
                camera: look_at(DVec3::new(-0.20, 1.54, -0.78), DVec3::new(0.0, 1.52, 0.0)),
                instances: vec![
                    place(1, 0, DVec3::new(0.0, -0.1, 0.0)),
                    Instance {
                        key: EntityKey(10),
                        model: ModelId(0),
                        pos: DVec3::ZERO,
                        rot: DQuat::from_rotation_y(0.15),
                        scale: 1.0,
                        flags: InstanceFlags::CASTS_SHADOW,
                        fade: 0,
                        skinned: Some(Skinned::new(
                            BodyId(0),
                            AnimState::new(Clip::new(AnimId(0), Tick(0))),
                        )),
                    },
                ],
                environment: env,
                ..Default::default()
            };
            for (label, w, h) in [("1x", 384u32, 216u32), ("2x", 768u32, 432u32)] {
                for (tname, tier) in [("raster", Tier::Raster), ("rt", Tier::Rt)] {
                    let gpu =
                        Gpu::new_tier(&AdapterChoice::Auto, tier).unwrap_or_else(|e| panic!("{e}"));
                    let mut cfg = RenderConfig {
                        width: w,
                        height: h,
                        ..Default::default()
                    };
                    cfg.stabilizer.enabled = false;
                    let mut r = Renderer::new(&gpu, cfg, &assets).expect("renderer");
                    r.render(&gpu, &snap, &snap, 1.0);
                    let img = r.capture_canvas(&gpu).expect("capture");
                    img.write_png(
                        &out_dir.join(format!("woman-ao-{lit_name}-{label}-{tname}.png")),
                    )
                    .expect("png");
                }
            }
        }
        render_forced_rt_ao_fixture(&AdapterChoice::Auto)
            .write_png(&out_dir.join("forced-rt-ao-auto.png"))
            .expect("rt-ao auto png");
        render_forced_rt_fixture(&AdapterChoice::Auto)
            .write_png(&out_dir.join("forced-rt-sun-auto.png"))
            .expect("rt-sun auto png");
    }

    // Tone parity across the 49-59 m AO handoff band: identical L-shaped wall+floor
    // receivers placed at 47 m (inside), 54 m (mid-band), and 61 m (outside),
    // under pure ambient light (no sky/sun).
    let assets = AssetSet::from_meshes(
        vec![
            MeshData::cuboid([80.0, 0.2, 80.0], [0.75, 0.75, 0.75]),
            MeshData::cuboid([4.0, 3.0, 0.4], [0.72, 0.72, 0.72]),
        ],
        Vec::new(),
    );
    let mut instances = vec![place(1, 0, DVec3::new(0.0, -0.1, -40.0))];
    let spots = [
        ("inside-47m", -10.0, -47.0),
        ("midband-54m", 0.0, -54.0),
        ("outside-61m", 10.0, -61.0),
    ];
    for (k, &(_, x, z)) in spots.iter().enumerate() {
        instances.push(place(10 + k as u64, 1, DVec3::new(x, 1.5, z - 0.5)));
    }
    let snap = Snapshot {
        camera: look_at(DVec3::new(0.0, 12.0, 0.0), DVec3::new(0.0, 0.0, -54.0)),
        instances,
        environment: Environment {
            ambient: [0.5; 3],
            sky: None,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut cfg = RenderConfig {
        width: 768,
        height: 432,
        ..Default::default()
    };
    cfg.stabilizer.enabled = false;
    let gpu_rt = Gpu::new_tier(&AdapterChoice::Auto, Tier::Rt).unwrap_or_else(|e| panic!("{e}"));
    let gpu_ra =
        Gpu::new_tier(&AdapterChoice::Auto, Tier::Raster).unwrap_or_else(|e| panic!("{e}"));
    let mut r_rt = Renderer::new(&gpu_rt, cfg, &assets).expect("rt");
    let mut r_ra = Renderer::new(&gpu_ra, cfg, &assets).expect("ra");
    let inf = r_rt.render(&gpu_rt, &snap, &snap, 1.0);
    r_ra.render(&gpu_ra, &snap, &snap, 1.0);
    let img_rt = r_rt.capture_canvas(&gpu_rt).expect("rt capture");
    let img_ra = r_ra.capture_canvas(&gpu_ra).expect("ra capture");
    let sample_patch = |img: &Image, world: DVec3| -> f64 {
        let c = inf.projection.world_to_canvas(world).expect("visible");
        let cx = c.x as i32;
        let cy = c.y as i32;
        let mut sum = 0.0f64;
        let mut n = 0.0f64;
        for dy in -1..=1 {
            for dx in -1..=1 {
                let px = (cx + dx).clamp(0, img.width as i32 - 1) as u32;
                let py = (cy + dy).clamp(0, img.height as i32 - 1) as u32;
                sum += f64::from(brightness(img.get(px, py))) / 3.0;
                n += 1.0;
            }
        }
        sum / n
    };
    for (name, x, z) in spots {
        let rt_corner = sample_patch(&img_rt, DVec3::new(x, 0.0, z));
        let ra_corner = sample_patch(&img_ra, DVec3::new(x, 0.0, z));
        let rt_open = sample_patch(&img_rt, DVec3::new(x, 0.0, z + 3.0));
        let ra_open = sample_patch(&img_ra, DVec3::new(x, 0.0, z + 3.0));
        println!(
            "tone-parity {name}: rt_corner={rt_corner:.1} (open={rt_open:.1}, drop={:.1}) | \
             raster_corner={ra_corner:.1} (open={ra_open:.1}, drop={:.1}) | delta_corner={:+.1}",
            rt_open - rt_corner,
            ra_open - ra_corner,
            rt_corner - ra_corner,
        );
    }
}
