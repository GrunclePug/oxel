# oxel-vehicle

Vehicles with one to eight wheels as data, and the dynamics that drive them: tyres, suspension, steering, brakes, driveline, petrol engine, gearbox, what sticks to a tread, water, and a rider who balances what has two wheels. SI units, right-handed axes with +X to the left, +Y up and +Z ahead.

Ready to drive in `fleet`: a four-door sedan, an off-road pickup, a motorcycle that leans, countersteers and falls over, a buggy, a six-wheeler and a rally car. A bench drives a single wheel through a soil bin.

## What it computes

- **Vehicles as data:** `build::Build` holds every number: body, wheels with their springs, tyres and brakes, axles, anti-roll bars and bogie beams, steering, driver aids, engine, gears and rider. `Vehicle::rebuild` changes them while it drives. `Build::check` finds what cannot be.
- **Articulated chassis and suspension:** Eliminates the wheel guides analytically into the six coordinates of the chassis and two for each wheel (guide speed and spin), integrated with midpoint drift-kick-drift, subdivided to at most `rigid::MAX_STEP` (`1/240` s; tested at 60 to 240 Hz).
- **Tyres and soft ground:** Dual-ellipsoid rubber and alloy contact (`rigid::tyre_distance`), Bekker / Janosi-Hanamoto / Wong-Reece soft-bed traction and sinkage (`rigid::bed::Track`), and lug-resolved footprint scattering with carried mineral and snow stock (`Tread`, `rigid::adhesion`).
- **Powertrain, fluids, and drag:** engine with clutch or converter and gearbox via `oxel_vehicle::burn`, 4WD/diff-lock/traction control/ABS, an engine that dies when it draws water, hydroplaning (`rigid::planing`), immersion queries for wheels and the closed parts of the body, and aerodynamic drag (the pickup's fitted to EPA coast-down data).
- **A rider:** moves their weight and countersteers into a bend. At a walk a boot can catch a fall within reach. The rider, frame and wheels share one momentum balance. See [driving the motorcycle](DRIVING.md#steering-the-motorcycle).

## Starting points

- `fleet` — the vehicles, one file each with the sources of its numbers. `Vehicle::new(fleet::motorcycle())` makes one.
- `Vehicle` — one that drives (`new`, `put`, `spawn` for the pickup, `step`, `wade`, `rescue`, `relocate`, `tread`) or single-wheel bench (`on_carriage`).
- `tuning::Tuning` — what a player can turn on a vehicle while it drives, for a menu: engine, gearbox, body, each axle, steering, grip, driver aids and rider (`oxel_systems::params`).
- `Road` — what tyres need of a ground on top of `oxel_systems::ground::Ground` (`Surface`, `Strength`, `Contact`, `Immersion`), which the caller supplies: treads, `Cargo` exchange, `bed::Bed`. All of it has defaults.
- `Controls` and `TyreKind` — driver inputs (`throttle`, `steer`, `brake`, 4WD, diff lock, low gear, tread).
- `Rolling` and `Tread` — what a wheel adds to a `Contact`, and its lugs.
- `rigid::bed::Track` and `rigid::planing` — standalone soft-soil wheel and hydroplaning models.

## Example

```rust
use oxel_systems::ground::{Ground, Surface};
use oxel_vehicle::{Controls, Road, Vehicle};
struct Flat;
impl Ground for Flat {
    fn sample(&self, _: f64, _: f64) -> Surface { Surface::default() }
}
impl Road for Flat {}
let mut v = Vehicle::spawn(0., 0., 0., &Flat);
for _ in 0..120 {
    v.step(1. / 60., Controls { throttle: 1., ..Controls::default() }, &mut Flat);
}
assert!(v.velocity[2] > 5.);
```

## Tyres and tracks

The axle carries a `TreadDesign`. Use `mount.tyre.tread(kind)` for its
depth and open fraction and `vehicle.tread(i)` for the whole ring. The
same gaps determine pressure, what water can enter and the relief of a
track. The contact carries the width and offset of the loaded strip.
When a motorcycle leans the ground records that strip on the shoulder.
A full groove cannot raise a fresh ridge. Slip sweeps the high parts of
the ring over the ground during the time a patch bears on it.

The pickup uses four road drains, measured all-terrain blocks, staggered
off-road blocks, directional mud paddles or a diamond chain over a road
tyre. The open shoulders and spacing follow the distinction between
[all-terrain blocks](https://www.bfgoodrichtires.com/auto/tire-highlights/all-terrain-t-a-ko3)
and [mud tyres](https://www.bfgoodrichtires.com/auto/tires/bfgoodrich-mud-terrain-t-a-km3).
The replacement designs are estimates. The lab's all-terrain setting
keeps each vehicle's own fitted tread. The off-road replacement has
about 100 mm between rows of blocks, from 20 rows on a small car to
34 on the six-wheeler. The motorcycle has
separate [90 mm front and 150 mm rear sections](https://www.pirelli.com/tyres/en-ww/motorcycle/catalogue/product/scorpion-rally-str).
The trailer has a 165 R 13 road pattern. In the lab it stands in the car
park and has no moving axle.

## Unattended traffic

Pass a requested `Detail` to `Vehicle::step_at` and read `Vehicle::detail()` for
the solver that actually ran. The far solver samples the middle of each
axle, shares the engine, gearbox and tyres with the full solver, and leaves
one reaction per wheel. It keeps the weight and distribution of dirt
already on the body and treads.
It cannot resolve a rut under just one wheel or throw loose soil. Water,
flight, a rider, a handbrake slide or a push can require full contact.
Keep driven vehicles close to a player in full detail. `traffic::Traffic`
chooses among the others by distance, closing speed and scene budget.

For groups that share a patch, `traffic::Lot` advances the awake vehicles
over the elapsed time. A road can distribute the axle calculations among
its workers. Ground combines the footprints in each coarse cell, solves
for snow and exposed soil, then writes in first-wheel order. A full
vehicle sees the tracks of every vehicle before it.
Use `drive` when an order changes and `wake` before a push or a load change.
Call `disturbed` if the ground or gravity changes under the group. Otherwise
an entirely parked group needs no visits to vehicles or ground.

## Running tests

```sh
cargo test -p oxel-vehicle
```

The integration tests cover the whole fleet, the pickup and traffic.
For the 60-second comparison, run the following on a CPU.

```sh
cargo test --profile play -p oxel-vehicle --test traffic compare_detail -- --ignored --nocapture
cargo test --profile play -p oxel-vehicle --test traffic powered_snow_turn -- --ignored --nocapture
```

This compares travel, final speed, total turn and bogging on uniform fresh
columns, including five changes of detail. The second run starts the sedan
from rest under power with two different snow packing pressures.
Run the two timing tests alone
on an idle machine. The first counts road calls on a uniform surface. The
second includes reading and changing the actual ground.

```sh
cargo test --profile play -p oxel-vehicle --test traffic cost_of_traffic -- --ignored --nocapture
cargo test --profile play -p oxel-ground --lib distant_on_the_map -- --ignored --nocapture
```

## Models

The matching [vehicle models](../oxel-scene-render/assets/vehicle/fleet/ATTRIBUTION.md) and their moving parts live in [`oxel_scene_render::vehicle`](../oxel-scene-render).

## Dependencies, data, and limits

- **Dependencies:** `oxel_vehicle::burn` (engine and gearbox), `oxel-systems` (the contract with the ground, `Air`, `Body`, `Push`, `Skin`).
- **Data:** Wheel and axle lug-height maps; see [data/tyre/ATTRIBUTION.md](data/tyre/ATTRIBUTION.md).
- **Limits:** Wheels move along straight guides, so camber and track do not change with the travel; there is no diesel and no turbo yet; the handlebar of a motorcycle follows the hands of its rider at once, without the forces of the road and the spinning wheel on it; relative grip across `TyreKind` is phenomenological (`contact.rs`); side and top air drag use box approximations without crosswind yaw moment (`drag.rs`); hydroplaning caps water depth beneath the tyre at 25.4 mm, omits load sensitivity (2–4%), and is unmeasured on soft ground (`planing.rs`); fine mineral Atterberg limits use two calibration proxies (`adhesion.rs`); snow-to-tread capillary bonding is a provisional estimate (`tread/stock.rs`).
