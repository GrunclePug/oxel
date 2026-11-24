//! The ray-traced tier (docs/raytracing.md): the traced sun term shadows
//! where the geometry says, on lavapipe, and the raster tier is untouched.

use oxel_asset::{AssetSet, MeshData, ModelId};
use oxel_core::glam::{DQuat, DVec3};
use oxel_core::snapshot::Sky;
use oxel_core::{CameraState, EntityKey, Environment, Instance, InstanceFlags, Snapshot, libm};

use oxel_render::{AdapterChoice, Gpu, Image, RenderConfig, Renderer, Tier};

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
    let e = 35f64.to_radians();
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
    let top = DVec3::new(0.0, 4.0, 0.0);
    let tip = top - sun * (top.y / sun.y);
    let eye = DVec3::new(tip.x * 0.5, 7.0, 9.0);
    let at = DVec3::new(tip.x * 0.5, 0.0, 0.0);
    let f = (at - eye).normalize();
    let snapshot = Snapshot {
        camera: CameraState {
            pos: eye,
            yaw: libm::atan2(-f.x, -f.z),
            pitch: libm::asin(f.y),
            ..Default::default()
        },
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
    // Away from shadow edges the tiers match: count pixels that differ a lot.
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
