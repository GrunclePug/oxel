# terrain-vehicle

Rigid-body dynamics of an off-road pickup (and single-wheel soil-bin carriage) with tyres, suspension, driveline, petrol engine, gearbox, tread cargo, and water interaction, in SI units (right-handed, +X right, +Y up, +Z forward).

## What it computes

- **Articulated chassis and suspension:** Eliminates the four prismatic wheel guides analytically into a 14-coordinate system (chassis 6-DOF, four guide speeds, four wheel spins) integrated with midpoint drift-kick-drift, subdivided to at most `rigid::MAX_STEP` (`1/240` s; tested at 60 to 240 Hz).
- **Tyres and soft ground:** Dual-ellipsoid rubber and alloy contact (`rigid::tyre_distance`), Bekker / Janosi-Hanamoto / Wong-Reece soft-bed traction and sinkage (`rigid::bed::Track`), and lug-resolved footprint scattering with carried mineral and snow stock (`Tread`, `rigid::adhesion`).
- **Powertrain, fluids, and drag:** 4.3 L V6 engine and 6-speed gearbox via `terrain-burn`, 4WD/diff-lock/traction control/ABS, hydroplaning (`rigid::planing`), immersion queries for wheels and seven hull nodes, and aerodynamic drag fitted to EPA pickup coast-down data.

## Starting points

- `Vehicle` — full pickup (`spawn`, `step`, `wade`, `rescue`, `relocate`, `tread`) or single-wheel bench (`on_carriage`).
- `Road` — what tyres need of a ground on top of `terrain_systems::ground::Ground` (`Surface`, `Strength`, `Contact`, `Immersion`), which the caller supplies: treads, `Cargo` exchange, `bed::Bed`. All of it has defaults.
- `Controls` and `TyreKind` — driver inputs (`throttle`, `steer`, `brake`, 4WD, diff lock, low gear, tread).
- `Rolling` and `Tread` — what a wheel adds to a `Contact`, and its lugs.
- `rigid::bed::Track` and `rigid::planing` — standalone soft-soil wheel and hydroplaning models.

## Example

```rust
use terrain_systems::ground::{Ground, Surface};
use terrain_vehicle::{Controls, Road, Vehicle};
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

## Running tests

```sh
cargo test -p terrain-vehicle
```

Integration test targets: `native_banks`, `native_bed`, `native_body`, `native_cargo`, `native_driveline`, `native_envelope`, `native_flight`, `native_grip`, `native_patch`, `native_power`, `native_road`, `native_rut`, `native_sand`, `native_tread`.

## Dependencies, data, and limits

- **Dependencies:** `terrain-burn` (engine and gearbox), `terrain-systems` (the contract with the ground, `Air`, `Body`, `Push`, `Skin`).
- **Data:** `data/tyre/relief_um.bin` lug-height map; see [data/tyre/ATTRIBUTION.md](data/tyre/ATTRIBUTION.md).
- **Limits:** Relative grip across `TyreKind` is phenomenological (`contact.rs`); side and top air drag use box approximations without crosswind yaw moment (`drag.rs`); hydroplaning caps water depth beneath the tyre at 25.4 mm, omits load sensitivity (2–4%), and is unmeasured on soft ground (`planing.rs`); fine mineral Atterberg limits use two calibration proxies (`adhesion.rs`); snow-to-tread capillary bonding is a provisional estimate (`tread/stock.rs`).
