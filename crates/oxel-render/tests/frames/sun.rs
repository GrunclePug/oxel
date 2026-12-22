//! The sun's cascaded shadows land where the geometry says, and are cached.

use oxel_asset::{AssetSet, MeshData, ModelId};
use oxel_core::glam::{DQuat, DVec3};
use oxel_core::snapshot::Sky;
use oxel_core::{CameraState, EntityKey, Environment, Instance, InstanceFlags, Snapshot, libm};

use oxel_render::{AdapterChoice, Gpu, RenderConfig, Renderer};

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

/// A 4 m column 0.6 m square on open ground under a sun `elevation` degrees
/// up in the west (-X): its shadow runs east along +X to the tip
/// `4 / tan(elevation)` m out, hand-computed from the column's top.
#[test]
fn a_column_shadow_reaches_the_ground_where_the_sun_puts_it() {
    let gpu = Gpu::new(&AdapterChoice::Software).unwrap_or_else(|e| panic!("{e}"));
    let assets = AssetSet::from_meshes(
        vec![
            MeshData::cuboid([80.0, 0.2, 80.0], [0.6, 0.6, 0.6]),
            MeshData::cuboid([0.6, 4.0, 0.6], [0.6, 0.6, 0.6]),
        ],
        Vec::new(),
    );
    for elevation in [35.0f64, 50.0] {
        let e = elevation.to_radians();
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
        // The tip of the top's centre line, hand-computed: top + t * -sun at y = 0.
        let top = DVec3::new(0.0, 4.0, 0.0);
        let tip = top - sun * (top.y / sun.y);
        assert!((tip.x - 4.0 / libm::tan(e)).abs() < 1e-9);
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
        assert_eq!(info.cascade_redraws, 4, "a new sun draws every cascade");
        let image = renderer.capture_canvas(&gpu).expect("capture");
        let pixel = |p: DVec3| {
            let c = info.projection.world_to_canvas(p).expect("in front");
            brightness(image.get(c.x as u32, c.y as u32))
        };
        let along = |d: f64| DVec3::new(d, 0.0, 0.0);
        // Inside the shadow: halfway out, and just short of the tip.
        let shadow = [along(tip.x * 0.5), along(tip.x - 0.4)];
        // Lit: just past the tip, beside the shadow, and on the sun's side.
        let lit = [
            along(tip.x + 0.4),
            DVec3::new(tip.x * 0.5, 0.0, 1.2),
            along(-tip.x * 0.5),
        ];
        let darkest_lit = lit.map(pixel).into_iter().min().expect("points");
        for p in shadow {
            let s = pixel(p);
            assert!(
                // The sky light fills the shade: shade is below two thirds of sun.
                s * 3 < darkest_lit * 2,
                "{elevation} deg: shadow at {p} is {s}, the darkest lit point {darkest_lit}"
            );
        }

        // Nothing moved: every cascade is reused.
        let again = renderer.render(&gpu, &snapshot, &snapshot, 1.0);
        assert_eq!(again.cascade_redraws, 0, "{elevation} deg");

        // Move the static column and put a dynamic one in its old spot.
        // Removing the dynamic caster must uncover the freshly lit ground.
        let mut changed = snapshot.clone();
        changed.instances[1].pos.z += 3.0;
        let mut moving = place(3, 1, top * 0.5);
        moving.flags = InstanceFlags::CASTS_SHADOW;
        changed.instances.push(moving);
        let p = info.projection.world_to_canvas(shadow[0]).unwrap();
        let mut sample = |scene: &Snapshot| {
            renderer.render(&gpu, scene, scene, 1.0);
            let canvas = renderer.capture_canvas(&gpu).unwrap();
            brightness(canvas.get(p.x as u32, p.y as u32))
        };
        let shaded = sample(&changed);
        changed.instances.pop();
        let uncovered = sample(&changed);
        assert!(
            shaded * 3 < uncovered * 2,
            "stale shadow at {elevation} deg"
        );
    }
}
