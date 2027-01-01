# Draw the fleet

Pair a build from `oxel-vehicle` with its model here. The [mountain pass](../../../examples/drive/src/picture.rs) shows both paths in a window and in recordings.

- For the pickup, make one `truck::Truck` per view. Call `update` with its pose, paint in linear RGB, braking and snow load. Use `another` for each visitor to share the meshes, textures and pipelines. Keep it by stable ID until departure, and call `follow_style` after restyling the original. Call `reset_pose` after a cut.
- For a sedan, rally car, buggy, six-wheeler or motorcycle, get the model with e.g. `SEDAN.rig()`. Make `rig.solids(&gpu)` once and call `rig.show` before each draw. The location is the sprung centre in world coordinates. For multiple cars, upload each kind's shapes once and give each of its parts a stable key unique to the car and part. Add the lights from `rig.lights`. The driver's pose comes from `rig.driver`.
- For mud and snow, make the surfaces with `coats::pickup` or `coats::recut`. Update one `Coated` per part from the simulation. Keep a `coats::Layers` per view, retain the visible coats and show their samples at the part poses. The pickup's body comes first, then its four wheels with `truck::wheel_turn`. Submit `layers.coats` with the other actors.
- A `Landscape` sets up the pickup's baked visibility. When making a `Renderer` yourself pass `Some(truck::ACCESS)`. `Renderer::draw` records the pose for the next picture.

Keep the [pickup](../assets/vehicle/ATTRIBUTION.md) and [fleet](../assets/vehicle/fleet/ATTRIBUTION.md) credits with the game.
