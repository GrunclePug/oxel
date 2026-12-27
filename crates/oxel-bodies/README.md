# oxel-bodies

Rigid-body simulation on [Rapier](https://rapier.rs) (`rapier3d-f64`) inside a `oxel_ground::Domain`, coupling bodies to deformable ground, water, air, other bodies, and externally driven systems.

## What it computes

`Bodies::join` registers a system at rank `Domain::TOUCH` that substeps Rapier at up to `1/240 s` per step (guest collision tests check 15, 60, and 240 ticks/s). Nearby bodies share a local-origin bubble (merging within 30 m, splitting past 60 m) so coordinates stay near zero; sleeping bodies watch underlying terrain tiles and water and wake when disturbed.

- **Ground**: builds per-tile heightfields and feeds contact impulses back to `Land` to deform soil, using a flat-side `Seat` plane for resting faces, a slice-based bearing-pressure model (`dig`) with a local `Pit` collider for fast soft-soil impacts, or a body's `Skin` when `Bodies::plough` is enabled.
- **Water and air**: slices submerged bodies for buoyancy, surface displacement (`Land::float`), wave impulses, form drag (`oxel-hydro`), and added mass/inertia (fitted within 7% to DNVGL-RP-C205 2017 tables D-1/D-2), plus aerodynamic drag from `Ports::air`.
- **Rods**: what is slender (poles, posts, boards) is one body until bending breaks it, wherever it is hit. The moment along it comes from what touches it, its weight and its inertia, felt over the time in which it swings by itself. Wood comes apart, steel folds, concrete hangs by its bars for a while. One that stands in the ground is held as well as its soil can (Broms 1964), and better in a `Foot` of concrete. Joints that hold a rod bend it too: what goes through them follows from how each body moves, as long as no more than two of its joints are unknown. So a rail breaks between its posts, and a post under its sign. At rest it costs nothing.
- **Guest bodies**: `Bodies::meet` maintains stand-ins for bodies owned by other systems (registered automatically for `Domain::PICKUP` when present) and delivers collision impulses via `Ports::pushes`.

## Starting points

- `Bodies`: `join`, `add` / `throw`, `remove`, `push`, `lead`, `plough`, `meet`, `link` / `unlink`, `pose`, `state`, `rests`.
- `Rod`, `Section`, `Stuff`: `Bodies::plant` drives one into the ground, `Bodies::add_rod` lays one somewhere, `Bodies::lay_rod` and `Bodies::tie` put up a frame of several that has stood for long, and `Bodies::rods` lists all with the parts that broke off.
- `Solid`, `Part`, `Shape`: multi-part convex bodies (`Ball`, `Cuboid`, `Cylinder`, `Capsule`, `Hull`), ballast parts, friction (default 0.45, Bowden and Tabor 1950), and restitution.
- `Pose`: world `Location` and orientation quaternion.
- `Joint` and `Link`: `ball`, `hinge`, `weld`, and `strut` joints with optional `rubbing` and `breaking` limits.

```rust
use oxel_ground::{Column, Domain, Location};
use oxel_bodies::{Bodies, Pose, Shape, Solid};

let sand = |_: [f64; 2]| Column { soil: [0., 0.5, 0., 0.], ..Column::default() };
let mut world = Domain::new_box(sand, [[0., -2.], [4., 2.]]);
let bodies = Bodies::join(&mut world);
let wood = Solid::new(Shape::cuboid([0.4, 0.3, 0.4]), 300.);
let crate_ = bodies.add(&mut world, wood, Pose::at(Location::new(2., 1., 0.)));
bodies.push(&mut world, crate_, Location::new(2., 1., 0.), [40., 0., 0.]); // N s
for _ in 0..180 {
    world.step_empty(1. / 60., Location::ZERO);
}
let [x, y, _] = bodies.pose(&world, crate_).unwrap().at.relative_to(Location::ZERO);
assert!(x > 2.1 && y < 0.31 && bodies.rests(&world, crate_));
```

## Running tests and examples

- Tests (`ground`, `guests`, `pickup`, `rods`, `water`, plus unit and doc tests): `cargo test -p oxel-bodies`
- Examples: `cargo run --release -p oxel-bodies --example <crowd|flat|guest>`

## Dependencies, data, and limits

- **Workspace crates**: `oxel-ground` (`Domain`, `Land`), `oxel-systems` (ports, `Body`, `Push`, `Skin`, `ground`, `math`), `oxel-hydro` (drag tables), `oxel-soil` (strata around a foot), `oxel-vehicle` (pickup geometry). Uses `rapier3d-f64` (`rapier2d-f64` only for the `flat` example).
- **Data**: no external data files; physical constants and empirical fits are cited inline.
- **Limits**: `Domain` saving/loading is not implemented yet (`Yard::keep` refuses); systems registered with `Bodies::meet` must run after `Domain::TOUCH`, consume `Ports::pushes` at the start of their tick, and handle ground and water themselves; `Joint::rubbing` acts per axis (up to ~1.7x moment on oblique turns).
