//! A resumed renderer draws the same frames as the original. It restores
//! the anchor, light positions, lit set, shadow slots and levels of detail.
//! Cached shadow faces are independent of the camera position.

use oxel_asset::{AssetSet, MeshData, ModelId};
use oxel_core::glam::{DQuat, DVec3};
use oxel_core::{
    CameraState, EntityKey, Environment, Instance, InstanceFlags, PointLight, Snapshot,
};

use oxel_render::{AdapterChoice, Gpu, Image, RenderConfig, RenderState, Renderer};

/// Far from the origin, where eye-relative rounding is coarse.
const ORIGIN: DVec3 = DVec3::new(5000.0, 0.0, -3000.0);

fn place(key: u64, model: u32, pos: DVec3) -> Instance {
    Instance {
        key: EntityKey(key),
        model: ModelId(model),
        pos: ORIGIN + pos,
        rot: DQuat::IDENTITY,
        scale: 1.0,
        flags: InstanceFlags::STATIC | InstanceFlags::CASTS_SHADOW,
        fade: 0,
        skinned: None,
    }
}

/// Twelve shadowed lights down a corridor, more than are lit and far more
/// than hold shadow slots, each beside a post, and a camera walking down it
/// while turning from side to side: frame `t` of 80. One light sits on a grid
/// line and jitters across it.
fn frame(t: u32) -> Snapshot {
    let s = f64::from(t);
    let mut instances = vec![place(1, 0, DVec3::new(0.0, -0.1, -12.0))];
    let mut lights = Vec::new();
    for i in 0..12u32 {
        let z = -2.0 - 2.0 * f64::from(i);
        let side = if i % 2 == 0 { -1.0 } else { 1.0 };
        instances.push(place(10 + u64::from(i), 1, DVec3::new(side * 0.9, 0.8, z)));
        lights.push(PointLight {
            key: EntityKey(100 + u64::from(i)),
            pos: ORIGIN + DVec3::new(side * 1.5, 1.2, z),
            color: [0.9, 0.8, 0.6],
            radius: 4.0,
            shadows: true,
        });
    }
    // On a 1/16 m grid line, a millimetre either side.
    let jitter = if t.is_multiple_of(3) { 0.001 } else { -0.001 };
    lights[0].pos.x = ORIGIN.x - 1.5 + 1.0 / 32.0 + jitter;
    Snapshot {
        camera: CameraState {
            pos: ORIGIN + DVec3::new(0.1 * oxel_core::libm::sin(s * 0.2), 1.6, -0.2 * s),
            yaw: 0.3 * oxel_core::libm::sin(s * 0.1),
            pitch: -0.1 + 0.05 * oxel_core::libm::cos(s * 0.13),
            ..Default::default()
        },
        instances,
        lights,
        environment: Environment {
            ambient: [0.05, 0.05, 0.05],
            ..Default::default()
        },
        ..Default::default()
    }
}

fn assets() -> AssetSet {
    AssetSet::from_meshes(
        vec![
            MeshData::cuboid([6.0, 0.2, 40.0], [0.8, 0.8, 0.8]),
            MeshData::cuboid([0.3, 1.6, 0.3], [0.8, 0.8, 0.8]),
        ],
        Vec::new(),
    )
}

/// Renders frame `t` (from `t - 1`, as a run does) and captures it.
fn draw(gpu: &Gpu, renderer: &mut Renderer, t: u32) -> Image {
    let prev = frame(t.saturating_sub(1));
    renderer.render(gpu, &prev, &frame(t), 1.0);
    renderer.capture(gpu).expect("capture")
}

#[test]
fn a_resumed_renderer_draws_what_the_running_one_does() {
    const FRAMES: u32 = 80;
    const AFTER: u32 = 12;
    let gpu = Gpu::new(&AdapterChoice::Software).unwrap_or_else(|e| panic!("{e}"));
    let assets = assets();
    // Compare every pixel and shadow slot across the same camera path on a small canvas.
    let config = RenderConfig {
        width: 128,
        height: 72,
        ..RenderConfig::default()
    };
    assert!(config.stabilizer.enabled);
    let mut running = Renderer::new(&gpu, config, &assets).expect("renderer");
    let mut images = Vec::new();
    let mut states = Vec::new();
    for t in 0..FRAMES {
        images.push(draw(&gpu, &mut running, t));
        states.push(running.state());
    }
    let mut fresh_differs = false;
    for k in [17u32, 41, 63] {
        let at = usize::try_from(k).expect("small");
        // Through text, as a save carries it.
        let text = states[at].to_ron().expect("write");
        let state = RenderState::from_ron(&text)
            .expect("read")
            .expect("this version");
        assert_eq!(state, states[at], "the state survives its text");
        assert!(state.anchor.is_some(), "the stabilizer keeps an anchor");
        let mut resumed = Renderer::new(&gpu, config, &assets).expect("renderer");
        resumed.resume(&state);
        // The saved tick is drawn again on load, unchanged, then the run goes on.
        for t in k..(k + AFTER).min(FRAMES) {
            let i = usize::try_from(t).expect("small");
            let image = draw(&gpu, &mut resumed, t);
            assert!(image == images[i], "resumed at {k}: frame {t} differs");
            assert_eq!(
                resumed.state(),
                states[i],
                "resumed at {k}: state after {t}"
            );
        }
        // Without the state, the same frames come out differently: what is
        // carried over matters here.
        let mut fresh = Renderer::new(&gpu, config, &assets).expect("renderer");
        for t in (k + 1)..(k + 4) {
            let i = usize::try_from(t).expect("small");
            fresh_differs |= draw(&gpu, &mut fresh, t) != images[i];
        }
    }
    assert!(fresh_differs, "the scene never depends on earlier frames");
}
