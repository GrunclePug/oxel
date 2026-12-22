use oxel_asset::AssetSet;
use oxel_core::{Snapshot, glam::DVec3};
use oxel_demo::fishing::{State, Step};
use oxel_lifeskill::fishing::FishingModels;
use oxel_render::{AdapterChoice, Gpu, RenderConfig, Renderer};

#[test]
fn recast_after_tick_uses_only_new_geometry() {
    let mut state = State::default();
    state.apply(Step::Cast).unwrap();
    state.apply(Step::Tick(3)).unwrap();
    let mut assets = AssetSet::default();
    let models = FishingModels::add_to(&mut assets);
    let mut old = Snapshot::default();
    state.extract(&mut old, models);
    state.apply(Step::Cancel).unwrap();
    state.apply(Step::Cast).unwrap();
    state.apply(Step::Tick(1)).unwrap();
    let mut new = Snapshot::default();
    state.extract(&mut new, models);
    assert_ne!(old.lines[0].serial, new.lines[0].serial);
    new.camera.pos = DVec3::new(2.0, 2.3, 5.0);
    old.camera = new.camera;
    let gpu = Gpu::new(&AdapterChoice::Software).unwrap();
    let mut renderer = Renderer::new(&gpu, RenderConfig::default(), &assets).unwrap();
    renderer.render(&gpu, &old, &new, 0.0);
    let actual = renderer.capture_canvas(&gpu).unwrap();
    old.lines = new.lines.clone();
    renderer.render(&gpu, &old, &new, 0.0);
    assert_eq!(actual, renderer.capture_canvas(&gpu).unwrap());

    // A missing line would also match the reference.
    new.lines.clear();
    renderer.render(&gpu, &new, &new, 0.0);
    assert_ne!(actual, renderer.capture_canvas(&gpu).unwrap());
}
