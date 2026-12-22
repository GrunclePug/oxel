//! The renderer and simulation share one island. The reference counts rely
//! on this being the only test in the suite that opens the process-wide world.

use std::sync::Arc;

use oxel_app::TerrainEnv;
use oxel_core::SimRunner;
use oxel_demo::client::island_terrain;
use oxel_demo::island::{self, Island};

#[test]
fn the_simulation_and_the_renderer_share_one_world() {
    let cache = tempfile::tempdir().expect("tempdir");
    let env = TerrainEnv {
        cache: Some(cache.path().join("terrain")),
        threads: 2,
    };
    let terrain = island_terrain(&env).expect("the hook builds the island");
    let world = island::world();
    // The process's own reference, and the renderer's field.
    assert_eq!(Arc::strong_count(world), 2);
    let runner = SimRunner::<Island>::new(0).expect("start");
    assert!(Arc::ptr_eq(runner.game.world(), world));
    // The game's, and its chunk source's: no other world was made.
    assert_eq!(Arc::strong_count(world), 4);
    assert_eq!(island::generations(), 1);
    drop(terrain);
    assert_eq!(Arc::strong_count(world), 3);
}
