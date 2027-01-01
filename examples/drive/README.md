# Drive a mountain pass

Run from the workspace root with `cargo run --profile play -p oxel-drive`. Use W/S
to accelerate or reverse, A/D to steer, Space to brake and Escape to quit. On a
gamepad use the triggers, left stick and bottom face button. The game keeps
running if there is no sound device. Add `-- --sedan` to drive the sedan.

```sh
cargo test --profile play -p oxel-drive
cargo run --profile play -p oxel-drive -- --headless --capture pass
```

The headless driver aims at the lane centre 12 m ahead. The test runs
each car for 600 ticks at 60 Hz. It checks that each one
stays upright, remains in its lane, travels up the hill and makes sound in
memory. It opens no display, GPU, controller or audio device. Adding
`--capture pass` uses a GPU offscreen and writes the starting picture, one PNG
per second and the last picture. Use `--frames 120` for two seconds.

## Change the game

- Edit `pass` in `src/main.rs` to change the ground. Each column gives the
  elevation, soil, water level and snow depth in metres. The pickup and sedan
  use the builds from `oxel-vehicle` and the matching models from
  `oxel_scene_render::vehicle`. Both the window and recorder use `src/picture.rs`.
- To leave out the sky, remove the spell and the call to `world.set_sky`.
  The renderer keeps its fixed sun and skips the cloud pass.
- To add a boat, add `oxel-boat.workspace = true` under dependencies. Widen
  the ditch into a lake and keep its bed at least 2 m below the water. At a
  point on that water make `let mut boat = oxel_boat::Boat::landing_craft(at, 0.);`.
  Set `boat.controls` each tick and replace `world.step(dt, controls)` with
  `world.step_among(dt, controls, None, &mut [&mut boat])` so both craft
  advance in the same world. Draw the hull at `boat.pose()` with another
  stable part key. See `crates/oxel-boat/tests/lake.rs` for steering and wakes.

The [pickup and its occlusion texture](../../crates/oxel-scene-render/assets/vehicle/ATTRIBUTION.md) are adapted from “Desert Performance Pickup” by vinish.dev under CC BY 4.0. The [sedan](../../crates/oxel-scene-render/assets/vehicle/fleet/ATTRIBUTION.md) was built for Oxel.
