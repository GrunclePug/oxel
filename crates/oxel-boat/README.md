# oxel-boat

Propeller-driven boat physics, wave generation, ground contact, and procedural geometry for a `oxel-ground` world, with standalone hydrodynamic modules.

## What it computes

- **Propellers (`prop`, `foil`)**: blade-element rings with dynamic inflow (Pitt and Peters), Prandtl tip loss, four-quadrant stall, Kirchhoff–Rayleigh cavitation, surface ventilation (Kozlowska 2019), and Wageningen B-series geometry (`prop::wageningen`).
- **Fins and rudders (`fin`)**: strip lift, drag, stall, and surface ventilation (Whicker and Fehlner 1958) inside the propeller jet.
- **Hulls (`hull`, `shapes`, `tow`)**: strip buoyancy, added-mass momentum transport across stations (Zarnick, Wagner spray/pile-up, Zhao–Faltinsen deadrise softening, Garme dry-transom pressure drop), and ITTC 1957 friction.
- **Own waves (`waves::Patch`)**: 2D FFT linear dispersive wave window around the hull that feeds wave slope back as wave resistance and shares waves with `oxel_ground::swell::Swell`.
- **Whole craft (`vessel`, `designs`, `limbs`, `look`, `craft`, `race`)**: piston outboards (`oxel_ground::burn`), kick-up legs and closed contact skins for grounding, procedural meshes, and optional 3D propeller-wash coupling (`race::Racing`).

`Boat` reads `Ground::gravity()` at its own position each tick. The default hull rate is 120 Hz on Earth and rises with the square root of gravity in stronger fields. At rest, weight and buoyancy change together, so the draught stays the same. The boat's wave patch follows local gravity. Waves that leave the patch follow the world's `Swell` solver, which still uses Earth gravity.

For a standalone vessel or a tow, set `Body::gravity` in m/s² on the vessel or starting body. A propeller tested alone uses `Propeller::gravity`. For regular waves, `Sea::under(gravity)` starts a wave train. Change `Train::gravity` and call `Train::advance(dt)` to keep crests in phase across a switch. `tests/gravity.rs` compares draught, heave, planing and drainage on Earth and the Moon. `waves::Patch` tests check matching waves from 15 to 240 steps/s. Beaching and stern-foam tests check 30–120 Hz and 30–240 Hz.

## Where to start

- `Boat` (`Boat::landing_craft`, `Boat::pose`, `Boat::gauges`, `Boat::controls`) — a 9.6 m twin-outboard landing craft implementing `oxel_ground::Guest`.
- `tuning::Tuning` — all that can be turned while it runs: total power, number and speeds of the engines, propeller, mount, hull, helm and steps. Send `Order::Set("engine/total power".into(), Value::Number(1e6))` of `oxel_ground::systems::params` to a `Boat`. More power makes the engines larger, up to 450 kW each, and then hangs more of them on the transom, up to six, with ballast in the bow against their weight (`hull/ballast against the engines`). The helm turns the wheel back when the boat leans too far in a turn (`helm/eases the wheel from a lean of`). Propellers grow with the power unless `propeller/grows with the power` is off. `Boat::fit` changes when `look::shapes_of` gives other shapes.
- `Controls` — helm inputs (`throttle`, `wheel`, `tilt` in `-1..=1`).
- `race::Racing` — wraps `Boat` with `oxel_boat::whitewater::Stirred` for 3D propeller wash.
- `vessel::Vessel` and `designs::{first, warrior, predator, tanker}` — standalone vessels stepped against any `body::Water`.
- `prop::Propeller` and `tow::Tank` — standalone propeller and towing-tank harnesses.
- `look::{shapes, parts}` — procedural meshes and transforms from a `Pose`.

## Build an open boat from a file

A game can ship its own copy of [the skiff plan](data/skiff.json). Read
the text into `skiff::Design::parse(&text)?` and call `launch` on that
design for each boat. The bundled 4.1 m example has three thwarts, a
4.4 kW tiller outboard and an 82 kg rower. Its dry mass with the rower
is 200 kg.

```rust
use oxel_boat::skiff::{Design, Orders};
use oxel_ground::Location;

let mut boat = Design::example().launch(Location::ZERO, 0.);
boat.crew(Orders { row: [true, true], ..Orders::default() });
```

Lengths are metres and masses are kilograms. The origin is the keel at the
transom. X points to port, Y up and Z forward. The hull uses the ten fields
of `shapes::Workboat`, with angles in degrees. The bare hull's `centre` is
[height, distance forward] and its `gyration` is [pitch radius, roll radius].
Seats are [distance forward, height] from stern to bow. `rowing_seat` counts
from zero. `floor` is a height and `drains` is the combined opening in m².
The engine gives its mass, shaft watts, reduction ratio, screw diameter and
pitch, and the depth of the plate below the keel.

The port rowlock is [X, Y, Z]. The other mirrors it. Measure the grip and
tip from the lock, and the blade by length and width. `strokes` counts cycles
per minute. `sweep` is the angle each way from abeam and `dip` the angle below
horizontal on the pull, both in degrees. The moving strips feel the relative
flow only where immersed. Each returns the opposite impulse to the water.

Use `Boat::crew` for held orders and `Boat::controls` for the motor. The port
and starboard oars finish their strokes when released. Standing or shifting
to the side moves the combined centre of mass. A positive `side` moves to
port. Hold `right` to apply a righting moment limited by the rower's weight
on an oar, then bail at 5 L/s. By default the weight in the plan stays
aboard throughout. The well carries the weight of the water it holds.

A game that supplies its own people calls `boat.load_crew(Some(loads))?`.
Set `skiff::Loads::rower` and the two `passengers` to the occupied masses
in kg, with zero on an empty thwart. The spare seats count from the stern,
skipping the rowing seat. `Skiff::hip`, `passenger`, `grip` and `rail_at`
give the targets for the game's skeleton. When the rower falls out, take
their mass off the seat. Set `swimmer` to their mass only while they have
a grip on the rail. This lets them right the boat from the water. Only
someone on board can row and bail. Pass `None` to restore the plan's weight.

In the lab, walk to the end of the Lake jetty and press E. N and Y toggle
the aft and forward passengers. J and K work the oars, I stands up and U
and O shift the rower across the boat. Swim with the movement keys. Hold B
to swim back, reach for the rail, pull, climb in and empty the well.
On a pad LB and RB row, X stands up and B recovers the boat. The left
stick shifts weight at idle and steers under power. The triggers run the
motor. D-pad up and down tilt it, left and right toggle the passengers.
The lab and host combine the people with the boat. Neither crate depends on the other.

On a shared Lake, start one lab with `--map lake --together --craft skiff`
and the other with `--map lake --together --craft person`. Walk down the
jetty and press E near the skiff. The host gives the walker the nearest
free passenger seat. I stands up, U and O lean to either side, and E
steps onto the jetty or into the lake. The helm keeps both oars. N and Y
are for single-player practice only. The host takes each person's mass
from the walker and calls `Boat::passengers` for the two spare thwarts.
To draw the same people on another machine, apply `Boat::stroke` with
`show_stroke` on a display model and use the seats on the person rows.

Build the meshes with `look::skiff::shapes(&boat)` and place them each frame
with `look::skiff::parts(&boat)`. The full solver runs at every distance.
The usual `state` functions store the design, crew and stroke in the BOAT
and HULL rows, so a save needs no path back to the file. Rows with separate
loads use revision 5. Ordinary hulls and fixed rowers keep revisions 3 and 4.
The game saves its own people.

### Why the skiff can roll again

With the lab's 80 kg rower seated and 103 L left after bailing, the skiff
displaces 301 kg. On an even keel that water is only 19 mm deep, but it can
move across a 1.57 m wide well. In [the inclining trial](tests/free_surface.rs)
we hold the trim level and heel the hull 0.1°. The initial metacentric height
falls from +1.63 m with the water held in place to −2.00 m with it free
to move. The negative value means a small lean grows when the rower stops
bracing. The [free surface correction (MCA, MSIS 43, Annex 1 §2.1.1)](https://assets.publishing.service.gov.uk/government/uploads/system/uploads/attachment_data/file/1151745/MSIS43_Intact_Stability_R05.23.pdf#page=103)
is `ρ L B³ / (12 m)` = 3.63 m for the 3.385 m long rectangular well.

The high edge of the floor dries at just 1.4° of heel. At 6.3° the water
forms a wedge whose centre is 0.538 m off the centreline, still 0.247 m
inboard of the low side. The righting arm is still negative (−31 mm),
but by 10° it is positive (+6.5 mm). The model assumes a level pool at
each step. Trim and waves change how far the boat rolls.

## Example and tests

```rust
let mut world = oxel_ground::Domain::new_empty(|_: [f64; 2]| oxel_ground::Column {
    height: -3., soil: [0., 0.6, 0., 0.], water_level: Some(0.), moisture: 0.3, ..oxel_ground::Column::default()
});
let mut boat = oxel_boat::Boat::landing_craft(oxel_ground::Location::ZERO, 0.);
boat.controls = oxel_boat::Controls { throttle: 1., wheel: 0., tilt: 0. };
let at = boat.pose().at;
world.step_among(1. / 60., oxel_ground::Controls::default(), Some(at), &mut [&mut boat]);
```

- Run tests: `cargo test -p oxel-boat` (`tests/lake.rs`, `tests/work.rs`, and unit tests; add `-- --ignored` for the `cost`, `waves_behind_it`, and `foam_behind_it` measurement tests).
- Sea trials on still water, at any step rate and with any parameter: `cargo run --release -p oxel-boat --example trial -- "engine/total power=2.2e6" rate=240`.
- Run the headless driving example: `cargo run --release -p oxel-boat --example drive -- depth=2 time=6 log=0.25`.

## Dependencies and limits

Uses `oxel-ground` (world, `Ground`/`Guest`, `burn` piston engines, `swell`, `foam`, `systems::skin`), `oxel_boat::whitewater` (3D propeller wash), `glam`, and `rustfft` (`oxel_ground::divide` in dev-dependencies for `tests/work.rs`).

Gearcase oil drag, gear efficiency (0.97) and hub exhaust temperature (80 °C) have adjustable, estimated defaults. The 1–2.5 m depth range for sharing propeller impulse with the shallow-water current has no direct measurement behind it. `designs::warrior` and `designs::predator` assume unpublished chine and deadrise geometry. `waves::Patch` solves linear dispersive waves only.

## Data and sources

See [data/SOURCES.md](data/SOURCES.md) for literature citations, licences, and the provenance of every file in `data/` and `data/expected.json`.

## Turning trial

```sh
cargo build --profile play --locked -p oxel-boat --example trial
uv run crates/oxel-boat/examples/turns.py
```

The plots and raw CSV files go to `target/captures/boat`. At zero seconds the helm orders full wheel in deep water, with feedback from the craft’s own waves. The helm starts from rest in `launch.png` and after seven seconds straight in the other runs. `power.png` varies installed power from 550 to 2200 kW. `lever.png` varies lever travel on the 2200 kW boat. Those differ because throttle opening varies with the square of lever travel. The trace reports the achieved steering angle and thrust. Add `wake=0` to a `trial trace=20` run to isolate the wave feedback.

Larger outboards add their full mass. Above stock power, `helm/assist under power` trims in as the bow lifts, limits sideways thrust at launch and eases the throttle in a tight turn. The wheel can open as the boat slows. For scale, [Planing Craft, Naval Engineers Journal, p. 99](https://foils.org/wp-content/uploads/2017/12/Naval-Engineers-Journal-Modern-Ships-and-Craft-71242.pdf#page=99) gives a high-speed turning diameter of order ten boat lengths. For 9.6 m at 18 m/s that implies about 21°/s in a steady circle. The published estimate is for the class of craft.

## Contact and rest

Keep a `solid::Hull` for each boat. Its `solid` method supplies the body
and pieces for `oxel_bodies::bumps::Mover`. Pass the resulting wrench
to `Boat::shove` before the water step. The rail, thwarts and floor follow
the keel even as someone walking across the boat moves its centre of mass.
A swimmer has their own body and takes their own impulse.

`slipway/hard surface` selects concrete, wood or ice for the bare hard bed under the hull. The world currently has one hard-bed material. Sand covers the selected material locally, according to its share of the loose layer. Each face uses the water depth in its contact column, interpolating from dry to wet friction over `slipway/water film`. These are adjustable estimates for a smooth painted hull. The [US Navy Salvor’s Handbook, Table 4-1](https://www.navsea.navy.mil/Portals/103/Documents/SUPSALV/Salvage%20Docs/Salvors%20Handbook_Rev2.pdf#page=111) gives 0.3–0.4 for freeing a hull on sand. The measured pull includes the bank the hull has to climb and the buried outboards. The sand settings are calibrated against this whole-boat result. `slipway/smooth hull` switches the contact law off for comparison. Propellers and legs always use the original soil law.

A boat at rest hands its waves back to the world. `sleep` controls the quiet interval and wake thresholds. The hull still listens for impulses, a change of gravity, immersion or current, passing waves, controls and changes to the bed. Exhaust temperature is shown in °C and stored in kelvin.

## Where the hull meets the water

`Boat::contact()` reports the same `HullContact` that goes to the drawing thread through `Wake` and to the three-dimensional water through `Work`. Each half-station spans `width` metres along the keel. Join consecutive roots on the same side, skipping rows whose inner point equals the root. Those rows dried during the tick and may still carry an impulse. The jet runs from its root to the chine as the hull moves past. The sheet can leave aft of the station that supplied it.

All impulses are on the water, in world axes. `other + sum(load) = total`. Each load includes the jet's share, `impulse`, measured relative to incoming water. Flow times the tick duration is the sheet volume before adhesion and local supply limits. The ground handles those limits and debits the water once. Rendering these rows must never apply an extra impulse or remove more water.

Run these from the repository root for the measured curves and the contact samples.

```sh
cargo build --profile play --locked -p oxel-boat --example planing --example strips
uv run crates/oxel-boat/examples/strips.py
out=target/captures/boat-5
target/play/examples/planing > "$out/planing.csv"
target/play/examples/planing --flat > "$out/flat.csv"
uv run crates/oxel-boat/examples/planing.py "$out/planing.csv"
uv run crates/oxel-boat/examples/planing.py "$out/flat.csv"
```

The planing trial compares the last six seconds at each commanded speed with [Savitsky (1964)](https://doi.org/10.5957/mt1.1964.1.4.71). The prismatic reference assumes forces through the centre of mass. The powered boat has outboard thrust below it and a rising forefoot. The strip plot instead samples the first time an accelerating boat reaches each speed. Both use 2.2 MW and the full mass of five outboards.

### Captive balance and porpoising

Hold all six coordinates, tow without engines and read the water's reaction at the transom keel. The CSV compares the launch on a flat surface and in its own waves with a straight 13° prism and [Savitsky's lift and pressure-centre equations](https://doi.org/10.5957/mt1.1964.1.4.71). Only the 0.31 m run includes wake feedback. The two other draughts, 0.25 and 0.37 m, show how the wetted footprint changes. The launch uses the game's 24 stations. The prism uses 48 per beam. All lengths ending in `_b` are in beams. Lift and drag are divided by dynamic pressure times beam squared. The pressure centre is the distance forward along the keel that gives the measured pitching moment under the normal force.

The reference drag uses ITTC-57 friction on the principal area at tow speed. It omits spray and paint roughness. For the solver, `static_cl` gives the floating part of the load put on the waves. For the fit it gives the change in lift on adding the speed-dependent term before the deadrise correction. These diagnostics help separate buoyancy from the dynamic contribution. The smaller `NACA` prism, `model` and `fit` rows share their own dimensions and speeds. See [measurement notes](data/SOURCES.md).

Two empirical settings control the transom and wetting. The pressure relief length grows with speed until it spans two beams. Otherwise a fast, short wetted bottom loses most of its lift. This relief applies to the steady pressure and the flow of momentum aft. A wet section still accelerates its local added mass. In the wave calculation a hull at rest fills back the hollow its weight makes. For immersion, the fraction filled is `1 / (1 + (Cv / 5)²)`, where `Cv = U / √(g B)`. The forward speed U is relative to the water. The complete slope still determines wave resistance. The trim assist looks ahead by an extra half of the available stroke time of the outboards. Manual tilt leaves that term off.

The `response` trial imposes sinusoidal heave or bow-up pitch at 4° and 0.31 m with no wave feedback. For displacement `A cos(ωt)`, the first harmonic of each reaction divided by A is `(Mω² − K) cos(ωt) + Cω sin(ωt)`. A second balance at the same pose without the oscillating velocity or history supplies the steady stiffness K. Positive phase is lag. Entries are in SI units per metre of heave or radian of pitch, with positive lift up and moment bow up. The effective coefficients include the solver's time discretisation. The `limits` trial instead frees heave and pitch, tows through the CG and measures peak-to-peak trim over seconds 6–8 and, with `--long`, seconds 14–16. Check for a swing above 2° either side of each marked speed. The separate validation rig `boat/prism-that-porpoises` varies the CG at fixed speed against Celano's fit to Day and Haag.

To reproduce the plots from a directory with the baseline CSVs, run the following commands at the repository root. The two optional trace arguments replace `lake-after.csv` and `double.csv` with the straight part of the lab replays. The `launch` example also prints the loaded centres of gravity for checking those traces.

```sh
out=target/captures/boat-6
mkdir -p "$out"
cargo build --profile play --locked -p oxel-boat --examples
target/play/examples/captive --waves > "$out/captive-after.csv"
for run in response limits planing; do target/play/examples/"$run" > "$out/$run-after.csv"; done
target/play/examples/limits --long > "$out/limits-long-after.csv"
target/play/examples/launch --rates > "$out/launch-after.csv" 2> "$out/centres.csv"
target/play/examples/launch --rates --slam > "$out/slam.csv"
uv run crates/oxel-boat/examples/captive.py "$out"
```

At 85 km/h on 2.2 MW, the changes above reduced steady pitch swing from 3.74° to 0.17°. Running draught remains 12–23% below the Savitsky prediction. Across 18 Langley tows from NACA TN 2876 the mean signed lift error fell in magnitude from −40.4% to −24.9%. The eight Celano onset cases improved from 0.97° to 0.79° RMS error. The tradeoff is that five of eleven Fridsma speed limits are bracketed within ±10%, previously seven, in both observation windows. At 110% speed the light 10° hull in figure 5 reaches only 1.96° swing. The heavy 10° hull in figure 7 already swings 3.95° at 90%. We kept the improvement in lift and Celano onset and left those two differences visible.

## Several boats on one lake

Before a simulation tick, call `boat.observe(&players, attached)` with the same player positions on the server and client. The lab uses the craft under the player's control. Camera changes have no effect. Pass `true` for a rope, even slack, or an external load. Without a call a new boat runs in full. An empty slice means no players. Coordinates on another chart do not count.

The usual game, world and scene parameter layers set the following paths under the boat.

| Path | Default | Effect |
| --- | ---: | --- |
| `distance/vary by distance` | on | Switch off to keep full detail everywhere. |
| `distance/propeller wash` | 40 m | Within this radius `Racing` runs the 3D wash. Farther out the ordinary hull hands the propeller impulse to the current and deep water. |
| `distance/open water` | 180 m | Beyond here a free stock launch can use the table. It returns to the full hull at 90% of this distance, 162 m by default. |
| `distance/distant loads` | 10 Hz | Frequency of new loads. Motion continues over every elapsed fraction of a step. |

The wash always uses the same cells and time steps. Inside the reach of
the race plus the distance from the centre to the farthest screw, all 64
tiles can stay live. Outside that distance the area kept falls with inverse
distance squared, down to four tiles per screw. Tiles furthest from the
screws pass their impulse, bubbles and foam back to the lake first. A
nearby player, a tow or disabling distance settings restores the full area.

The table holds 88 measurements from 44 towing trials in deep, still water. The commanded forward speeds range from 0 to 20 m/s in steps of 2 m/s. The full model runs at 120 Hz for six seconds straight and another six at full wheel. The last two seconds of each give mean shaft thrust, resistance from the balance of horizontal forces, heave, trim, draught, crank and shaft speed, fuel flow, heel, yaw and sway. Neutral is separate from three forward lever settings. The two screws turn opposite ways, so the other turn reflects the first. The approach to steady attitude and turn uses an estimated time constant of 0.4 s. Transients and interaction with other wakes are approximate outside the full hull radius.

The vessel keeps its position, velocity, attitude, water aboard, fuel account and momentum books through a change. On departure the local waves return to the lake. The lab lets spray fall through the distant hull while keeping contact with solid bodies, so a boat cannot stay on the full solver by running into its own spray. On approach the patch starts at the existing waterline. The draught gauge blends over a quarter second as the travelling wave forms. Lift and contact use the actual sections from the first step. Refitted or loaded hulls, flooded wells, external impulses, astern running, tilted engines, other gravity, rough water and shoals keep the full hull. A sleeping boat stays asleep.

### Reproduce the trials

The headless Lake test starts four boats eastbound and four across their tracks, initially at 13 m/s. It checks travel and records how much of each wave is under the crossing hulls. For one boat it uses the first track. The lake's focus stays fixed across comparisons. Each run warms up for 60 ticks and times 120 ticks at 60 Hz, waiting for all wash workers at both boundaries. Totals include the world step and exclude rendering, audio, input and boat construction. The guest and summed wash times overlap. Compare the wall times of whole runs with each switch. `near` runs everything, `hull` drops 3D wash, `flat` also drops the private wave patch, and `off` disables world water detail alone.

```sh
out=target/captures/boat-7
mkdir -p "$out"
cargo run --profile play --locked -p oxel-boat --example cruise > "$out/cruise.csv"
cmp "$out/cruise.csv" crates/oxel-boat/data/cruise.csv
cargo test --profile play --locked -p oxel-boat --test distance approach -- --exact --nocapture |
  sed -n 's/^.*trace,//p' > "$out/approach.csv"
for mode in profile measure; do
  echo run,count,mode,ms,guest_ms,sum_wash_ms,advance_m,crossings,sum_on_track_wave_m,strips,particles > "$out/$mode.csv"
  OXEL_FLEET=$mode cargo test --profile play --locked -p oxel-lab craft::boat::fleet::crossing_wakes -- --exact --ignored --nocapture |
    sed -n 's/^.*fleet,//p' >> "$out/$mode.csv"
done
uv run crates/oxel-boat/examples/fleet.py "$out"
```

For the wash comparison set `OXEL_FLEET=wash` on the same test. The player
is at (−5, 0, 101) beside the crossing. Every boat stays inside
40 m. Five pairs alternate between keeping the full area everywhere
(`all`) and letting the outer tiles go by distance (`shore`). The test checks
the travel, crossings and wave readings and rejects any wash solver fault.

## Rollback

At a tick boundary, keep `let saved = boat.checkpoint();` and resume with `Boat::restore(&saved)`. The same calls on `Vessel` work between substeps. These typed in-memory checkpoints preserve all simulation bits including pending exchanges, fractional wake and spray steps, engine states, and the guest's contact identity. Restore the matching world alongside the guest. The host owns its world clock and ground, external whitewater and other guests. Never register a restored copy and its original in the same world. Renderer stamps identify pictures locally and are excluded from replay comparisons. For persistent saves use the BOAT and HULL rows in `state`.
