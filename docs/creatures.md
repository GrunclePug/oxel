# Generated creature bodies

`make creatures` runs each `games/*/creatures/<name>.py` recipe with Blender.
The demo recipe calls `tools/creatures/generate.py` with shoulder height, body
length, neck, head, leg width and tail proportions. No downloaded files or
MPFB installation are needed. Commit the GLB and its `SOURCES-<name>.txt`
beside `assets/body/<name>.ron`. Builds use those outputs without Blender.

The generator unifies procedural volumes into a smooth surface, creates a
26-bone quadruped rig, assigns at most four exported weights per vertex,
decimates the surface to three levels and adds eyes at decreasing detail.
Material regions and flat colour materials are generated without textures.
Exported triangle order is canonicalized while preserving winding, because
Blender may enumerate the same eye triangles in a different order per process.
`make creatures-test` compares two independent exports against the committed
GLB and source record and checks the pre-change human GLB and RON hashes.

```sh
make creatures
make preview ASSET=body/yard_wolf
cargo test -p oxel-asset quadruped
cargo test -p oxel-asset --test creatures
cargo test -p oxel-render --test bodies creature_at_rest
```

The preview is written to `target/preview/body-yard_wolf.png`. The standing render
golden is `crates/oxel-render/tests/golden/creature-rest.png`.
`make creatures-golden` updates only that golden on the software adapter.
The inspected contact sheet is committed as [creature-preview.png](creature-preview.png).

## Rig contract (SPEC 9.6)

Sections 1 and 10: add a generated creature body's GLB as a binary exception,
made by a committed Blender recipe without third-party sources. Recipes live
under `creatures/`, outputs and source records under `assets/body/`, generated
by `make creatures`. Existing MakeHuman and material source rules still apply.

Section 5.15: characters can use humanoid or quadruped skinned bodies; both
use the existing renderer and animation palette pipeline.

Section 9.6: `Body.rig` defaults to `Humanoid`. `Quadruped` selects body mesh
budgets of 6,000 / 3,000 / 1,500 triangles, with the existing 25% tolerance;
other parts cannot gain detail. Human budgets and height checks are unchanged.
`BodyData.height` remains the full-detail body's Y extent. A quadruped also
reports shoulder height (the highest front upper-leg joint above the lowest
foot joint in rest pose), required to be 0.6–1.0 m, and body length (the full
body mesh's Z extent, including head and tail), required to be 0.8–2.5 m.
All bones must fit the full-detail body bounds grown by 5 cm.

The stable required quadruped hierarchy is:

* `pelvis` is the root.
* `spine_01` → `spine_02` → `spine_03` descends from `pelvis`.
* `neck` → `head` → `jaw` descends from `spine_03`.
* `tail_01` → `tail_02` → `tail_03` descends from `pelvis`.
* Each leg has `upperleg_SUFFIX` → `lowerleg_SUFFIX` → `foot_SUFFIX` →
  `toe_SUFFIX`, for `fl`, `fr`, `hl`, `hr`. Front legs descend from
  `spine_03`, hind legs from `pelvis`.

Rest-space checks require shoulders above feet (+Y up), toes towards -Z,
left leg joints strictly on -X and right leg joints strictly on +X (no centreline joints), the head forward of the neck and the
front spine forward of the pelvis, and the tail behind the pelvis.
Additional bones are allowed within the same tree and mesh-fit bounds.
Missing bones and wrong parents fail with the body's file name.

Section 10: quadruped preview close-ups frame the composed rest-space `head`
bone with a 0.32 m radius. Humanoid preview framing is unchanged. Creature
bodies and clips must be excluded from humanoid sole-track baking; this
checkout does not yet contain that bake in `games/demo/build.rs`.

## Generated clips

`make anims` writes the demo wolf clips at 1.0 m/s walk and 2.5 m/s run,
alongside the unchanged human clips. `oxel anims` dispatches on the body's rig;
quadrupeds require two finite, rising speeds and use body-prefixed filenames.
The walk is a four-beat lateral sequence (hind left, front left, hind right,
front right). The run is a diagonal trot, chosen for symmetric support without
needing a gallop's spinal flexion. Both solve each leg from its own rest pivots,
centering toe travel below the hip and articulating the paw for reach. The
pelvis stays 3 cm below idle; smaller bodies also pitch the chest slightly
through the existing spine joint. No bones are stretched. Speeds outside leg reach fail.
Idle breathes through the chest, counteracting the shoulder displacement to
hold the feet still. Its 180-tick breath accompanies a small 45-tick head and
tail sway. The sway uses atan(1.5 sin(phase))/1.5, reducing its excursion near
the turning points while capping its derivative at the plain sine speed.
Head excursion is about 0.98 degrees, with tail excursions 1.97–3.28 degrees.

The non-looping 48-tick lunge springs forward visually and returns to rest.
Its RON contains exactly one `strike` event at tick 18, validated at build
time and exposed through `AnimData.events` and the generated
`anim::events::YARD_WOLF_LUNGE` constant. The header and public generator constant
`oxel_tool::anims::CREATURE_STRIKE_TICK` retain the same timing. See
[animation events](animation-events.md) for queries, endpoints and loops. No simulation
movement is derived from the rendered root displacement.

`make creature-strips` renders the four frame strips on lavapipe:
[idle](creature-idle.png), [walk](creature-walk.png),
[run](creature-run.png), [lunge](creature-lunge.png).
All four strips were inspected: idle keeps its stance, the walk alternates
the four legs, the trot pairs diagonals, and the lunge lifts and advances the
body with a lowered head and opening jaw before settling back to its first
pose at tick 48. Front and side views keep the body in frame.

The gait test samples each toe eight times per tick at shoulder-height / total
body-length pairs 0.6 / 0.8 m, the demo 0.745 / 2.034 m, and 1.0 / 2.5 m.
Interior stance excludes one tick at each transition, remains within 1 mm of
ground, and covers at least 25% of the cycle. The expanded contact test includes
every pair of samples within 3 mm of ground, including touchdown and toe-off.
Toe lift begins during the final stance keys while horizontal velocity stays
constant. The swing retains that tangent across contact key intervals before
its Hermite return. Both checks use composed runtime poses, including key
interpolation, rather than the analytic target alone.

WP-0098 measurements (maximum error over all four feet, in m/s):

| Shoulder height / body length | Walk error | Trot error | Minimum ankle reach margin |
| --- | --- | --- | --- |
| 0.6 / 0.8 m | 0.1456 | 0.2974 | 0.001657 m |
| Demo | 0.1368 | 0.2027 | 0.074271 m |
| 1.0 / 2.5 m | 0.1313 | 0.2142 | 0.045108 m |

Limits are 0.15 m/s for walk and 0.375 m/s for trot. Expanded contact covers
64.3–64.6% of walk and 43.8–45.0% of trot; idle remains fully planted.
The tightest transition is the smallest trot hind-left at tick 14 (hind-right
at 29): composed ankle approximately (-0.15, 0.07133, -0.10112) m, foot
orientation -127.93 degrees in the Y/Z plane, toe clearance 0.01018 m.
Reach margins and composed ankle/foot/toe diagnostics sample the entire cycle
at eight samples per tick, including both transitions. Pelvis height is checked
against unchanged idle at the same sample rate.

An independent crossfade test exercises all 16 ordered clip pairs at eight
phases of each clip, including same-clip pairs with different phases, with
both clocks advancing. Each pair has its own bound: 1.5 times the larger
single-tick composed-joint step of its two clips, measured at eight starting
samples per tick. Both 8- and 12-tick fades include their first and final steps.
Largest fade steps across all pairs are 0.11779 / 0.11668 / 0.12052 m for
smallest / demo / largest. Every pair passes its own bound.

Known tight points retained from WP-0098: the smallest walk contact error is
0.1456 m/s against 0.15 m/s (0.0044 m/s spare); the largest rig run-to-run
fade ratio is 1.493 against 1.5 (0.007 spare); the smallest trot hind-leg
reach margin is 1.657 mm. Idle-only changes leave these margins unchanged.

WP-0103: a plain 45-tick sine failed the smallest idle-to-idle 8-tick fade
at 2.852 mm against a 2.163 mm bound (reference step 1.442 mm).
The reduced-excursion easing passes all 16 ordered pairs at both fade lengths
and all three sizes. Smallest idle-to-idle steps are 1.81 / 1.41 mm for
8 / 12 ticks, against the same 2.16 mm bound and 1.44 mm reference step.
The rejected normalized easing had increased the reference to 3.42 mm;
this revision preserves the plain sine reference instead. The analytic
speed cap is the plain 45-tick sine derivative; tests allow 0.01 degrees
for serialized angle rounding. Recorded old 20-tick peak steps were
0.46 / 0.93 / 1.24 / 1.55 degrees for head and the three tail bones;
tests independently require every new peak to stay below these values.
No crossfade phase is excluded, and neither fade clocks nor bounds changed.

Before the correction, the independent smallest idle-to-idle 8-tick fade
measured 0.00258942 m against its 0.00055611 m bound. The original contact
test failed with 3.19007 m/s error on the smallest trot. These regressions
are covered independently so a contact failure cannot hide a fade failure.
Cycle endpoint keys match exactly; the lunge returns
to the skeleton rest pose and has a forward head displacement at strike.

Human animation SHA-256 baselines, recorded before changing the generator:

```text
idle   81647bc1dc751fa65a82d3e35d4a8d65f86eb6db92f6251261f59a581e7f1ad5
walk   ad9e61a13902b2c012d5b9ded8a3fd32c94cecc5b95564ae3e390950b1444b56
run    fff425cad9b5e7d59b122af7942bcb25c53c68fc92226ac0e45731b66fe01098
sprint 14258f08914041c86dcaee9ce1ebb51da1b117e8295b12999cc81b31f164c108
```

The command tests regenerate both bodies twice and compare their bytes to the
committed clips. Human files retain these baseline hashes.
