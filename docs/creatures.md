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
