# Creature controller shape experiment

WP-0094, 2026-11-16. This is a controller experiment, not a completed creature
implementation or acceptance report. The production integration and its
regression coverage are recorded below, separately from this experiment.

Run the diagnostic explicitly:

```sh
cargo test -p oxel-physics creature_shape_options --lib -- --ignored --nocapture
```

The test sweeps lengths 0.8, 1.6 and 2.5 m and box heights 0.6 and 1.0 m,
at a fixed width of 0.4 m. Height means full bounding-box height in this
experiment, not measured shoulder height. An implementation must use the full
authored bounds, including any offset from the origin, rather than substitute
shoulder height. Width is not established as a supported range by this test.

Each candidate encloses all eight corners of the same centered rest-pose box.
For length L, height H and width W:

* Horizontal capsule: radius sqrt(W² + H²)/2, segment endpoints z = ±L/2.
* Fore/hind compound: two upright capsules at z = ±L/4, segment endpoints
  y = ±H/2, radius sqrt(W²/4 + L²/16). These cover their respective box halves.
* Upright capsule: radius sqrt(L² + W²)/2, segment endpoints y = ±H/2.
* Cylinder: radius sqrt(L² + W²)/2, half-height H/2.

The shapes start above the floor at their actual lower extent plus the 2 cm
controller skin. `lift` measures the distance between that extent and the
enclosed rest box's bottom. Ignoring this offset makes large upright capsules
start interpenetrating the floor and gives misleading movement measurements.

Each run takes 180 ticks at 60 Hz, requesting 2 m/s along -Z, with gravity and
the existing controller settings: 15 cm absolute autostep, 10 cm minimum tread,
20 cm ground snap and 2 cm skin. Separate worlds contain a flat floor, a
15 cm raised platform beginning at z = -2, and a 20° ramp. Measurements use
the collision shape's lower extent as feet. All 24 candidates cover 8/8
corners and traverse both the step and ramp. Only the cylinder additionally
asserts traversal thresholds, so this diagnostic is not the final regression
suite for the other candidates. Timings are debug-build flat-world controller
costs, include query construction, and are diagnostic, never simulation inputs.

| Shape | Lift across six sizes (m) | Flat cost (µs/tick) |
| --- | --- | --- |
| Horizontal capsule | 0.0385–0.0606 | 6.00–8.12 |
| Fore/hind compound | 0.2828–0.6562 | 9.42–11.46 |
| Upright capsule | 0.4472–1.2659 | 6.03–7.33 |
| Cylinder | 0 | 5.96–7.32 |

Cylinder results, measured with the same command:

| Length | Height | Radius | Flat z | Step y | Step z | Ramp y | Ramp z |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 0.8 | 0.6 | 0.4472 | -5.8395 | 0.1700 | -5.9994 | 1.3573 | -5.3864 |
| 0.8 | 1.0 | 0.4472 | -5.7431 | 0.1700 | -5.8697 | 1.3473 | -5.3589 |
| 1.6 | 0.6 | 0.8246 | -5.8394 | 0.1701 | -5.9624 | 1.4651 | -5.3051 |
| 1.6 | 1.0 | 0.8246 | -5.8716 | 0.1701 | -5.8256 | 1.4647 | -5.3042 |
| 2.5 | 0.6 | 1.2659 | -5.8716 | 0.1701 | -5.8703 | 1.6124 | -5.2686 |
| 2.5 | 1.0 | 1.2659 | -5.7110 | 0.1701 | -5.9679 | 1.6024 | -5.2412 |

The recommended shape is the cylinder: its circular footprint covers every
heading and the entire turning arc without inflating vertical clearance or
floating the authored feet. It conservatively rejects narrow passages: the
2.5 m example needs over 2.53 m plus skin, so it must not enter a 2 m corridor.
A smaller example can turn in that corridor. This tradeoff needs explicit
regression coverage with walls and doors before shipping.

Use a mesh per creature kind, baked from its envelope radius and full height,
with climb capped at the measured 15 cm. A shared maximum-radius mesh would
unnecessarily remove human doorways and paths for smaller creatures.

## Production integration

The selected cylinder is now used by `Walker::new_creature`. Bounds come from
every full-detail rest vertex (`CreatureEnvelope::from_body`), never shoulder
height. Radius is hypot(max(abs(min.x), abs(max.x)),
max(abs(min.z), abs(max.z))); height is max.y - min.y. Collision feet denote
the bounds bottom, and `model_origin` subtracts min.y for drawing. This covers
off-centre bodies, head and tail and every yaw angle. The circular footprint
makes turns safe without another collision sweep or shape reorientation.

The supported step height is 15 cm; larger steps are not promised. Movement
uses the original 15 cm autostep, 10 cm tread, 20 cm snap and 2 cm skin.
The production tests cover walking and running over both a 15 cm platform and
a 20 degree ramp at lengths 0.8/1.6/2.5 m and shoulder heights 0.6/1 m.
Synthetic rest heights extend 15 cm above those shoulder heights; x/z bounds
are deliberately asymmetric. Separate corner tests vary width and vertical
offset, including negative authored bottom heights.

Wall tests check all transformed rest-bound corners during movement beside
the wall and a complete 180 degree turn. Fitting bounds turn inside a 2 m
corridor; oversized bounds are stopped at its entrance. Door tests cover
open passage, closed rejection and a swinging leaf held by each supported
size. `step_door_envelopes` retains the existing hold policy for mixed shapes;
the human API remains available and shares that implementation.

Each kind uses a separate mesh configured by `Config::for_creature`: radius
plus 2 cm, full height plus 4 cm, climb 15 cm. This avoids sacrificing human
doorways to the largest creature. The shared follower uses those same circular
dimensions for avoidance. Tests follow actual `move_to` motion around a box,
checking distance to its footprint every tick and arrival across six sizes.
A second test moves two creatures and a person through crossing paths, checks
separation after each update, and requires all three to arrive.

Creature animation uses gait-selected authored idle/walk/run clips and walk
during an in-place turn. The demo helper maps the yard-wolf clips and derives
its walker from the actual built body; no existing scenario gains a creature.
Walking and active-turn serialization tests require bit-identical continuation
against rebuilt physics and repeated identical serialized traces. Default
human envelopes are absent from saves.

The existing `walking_matches_the_recorded_walk_exactly` test passed (1 passed,
96 filtered out). An earlier invocation with `--exact` selected zero tests;
that invocation is not counted as validation. The unchanged pinned test is the
existing baseline for human motion; no new self-comparison baseline was added.
It also passes after integration. No pins, scenarios, golden images or reference
dumps were edited.
