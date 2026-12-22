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
GLB and source record and checks that the human mesh and body definition stay unchanged.

```sh
make creatures
make preview ASSET=body/yard_wolf
make creatures-test
```

The preview is written to `target/preview/body-yard_wolf.png`. The standing render
golden is `crates/oxel-render/tests/golden/creature-rest.png`.
`make creatures-golden` updates only that golden on the software adapter.

## Rig contract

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

Run `make creature-strips` to write the idle, walk, run and lunge frame strips under `target/`.
