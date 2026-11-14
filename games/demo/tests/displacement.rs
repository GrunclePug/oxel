//! The displaced gallery stays within the visible triangle budget throughout the tour.

use oxel_core::{InputScript, SimRunner};
use oxel_demo::{Act, Demo};
use oxel_render::{AdapterChoice, Gpu, RenderConfig, Renderer};

#[test]
fn tour_stays_within_the_visible_triangle_budget() {
    let script = InputScript::<Act>::parse(include_str!("scripts/tour.input.ron"))
        .expect("the tour script parses");
    let frames = script.compile().expect("the tour compiles");
    let gpu = Gpu::new(&AdapterChoice::Software).expect("lavapipe");
    let config = RenderConfig {
        width: 384,
        height: 216,
        look: oxel_demo::client::look(),
        ..RenderConfig::default()
    };
    let mut renderer =
        Renderer::new(&gpu, config, &oxel_demo::assets::asset_set()).expect("the demo renders");
    let mut runner = SimRunner::<Demo>::new(script.seed).expect("the demo starts");
    let (mut visible, mut shadows, mut total) = (0, 0, 0);
    for tick in 0..=script.ticks {
        if tick > 0 {
            runner
                .step(&frames[usize::try_from(tick - 1).expect("tour index")])
                .expect("the tour steps");
        }
        let info = renderer.render(&gpu, runner.prev(), runner.curr(), 1.0);
        visible = visible.max(info.triangles);
        shadows = shadows.max(info.shadow_triangles);
        total += info.shadow_triangles;
        assert!(
            info.triangles <= 100_000,
            "tick {tick}: {} triangles",
            info.triangles
        );
    }
    println!(
        "tour: at most {visible} visible triangles, {shadows} in shadows, {total} shadow triangles in all"
    );
}
