---
id: WP-0012
title: Generate gait cycles with oxel anims
milestone: M2
lane: m2
status: todo
depends_on: [WP-0010]
builder: code-hard
reviewer: review
owns: [crates/oxel-tool/**, crates/oxel-asset/src/body.rs, SPEC.md, Makefile, README.md, games/demo/anims/**, games/demo/assets/anim/**, games/demo/tests/**, docs/demo.png]
delegate: none
mode: single
skills: []
---

## Goal
`oxel anims` writes a skinned body's idle, walk, run and sprint cycles as text animations with strides matched to given gait speeds, for any MPFB-rigged body, so every game (barrow first) gets its player's movement animations from the engine; and bodies from 1.4 to 2.1 m pass the build, so barrow's petite player fits.

## Context
- The demo's cycles come from `games/demo/anims/gen_anims.py` (WP-0010; `make anims`): planar (y, z) two-bone leg IK, the ball of a planted foot moving back at the gait's speed, keys as offsets from rest about the body's axes (SPEC 9.6). It hard-codes the woman's rest positions (`H0`, `K0`, `A0`, `B0`, `PELVIS_Y`) and MPFB's game-engine bone names.
- The tool reads them from the body instead (`oxel_asset::BodyData` and its skeleton: rest transforms composed to body space), so a shorter or longer body gets cycles fitted to its legs. Bone names stay MPFB's game-engine names (`pelvis`, `thigh_*`, `calf_*`, `foot_*`, `ball_*`, `spine_*`, `upperarm_*`, ...); a body missing them gets a clear error.
- Usage to aim for: `oxel anims --assets <game>/assets body/<name> --speeds 1.6,3.5,6.0 --out <game>/assets/anim` (walk, run, sprint m/s), writing `idle.ron`, `walk.ron`, `run.ron`, `sprint.ron` on `skeleton/<name>`. Port the generator's motion faithfully (same gait shapes, timing and arm swing).
- The demo switches to the tool: `make anims` runs `oxel anims` for the demo, and the Python generator goes. Check strips with `oxel preview anim/<name>` (WP-0011, which this WP only uses). The woman's regenerated cycles may differ slightly from the Python's (exact rest positions instead of rounded ones): keep `games/demo/tests/anims.rs` (loops, strides within 15%) passing, rewrite the tour goldens and `docs/demo.png` (tour frame 539, scaled 3x) only if they change, and look at them.
- Height: SPEC 9.6 and `HEIGHT_RANGE` in `body.rs` become 1.4 to 2.1 m (the user's decision, for petite characters); document `oxel anims` in SPEC 10 next to `oxel preview`.

## Deliverables
- `oxel anims` in oxel-tool, with unit tests (rest positions read from a body; strides; loops; a body without the needed bones fails clearly).
- The demo on the tool (`make anims`), the Python generator removed, goldens and `docs/demo.png` updated if changed.
- `HEIGHT_RANGE` 1.4 to 2.1 m with its test; SPEC 9.6 and 10 and the README updated.

## Steps
- [ ] Port the generator into `oxel anims`, reading rest positions from the body.
- [ ] Switch the demo to it; remove the Python; regenerate and check.
- [ ] Widen the height range; SPEC and README.

## Acceptance criteria
1. `oxel anims` writes the four cycles for the demo's woman; each loops seamlessly and its stride is within 15% of its speed (the demo's `anims` test), and the strips from `oxel preview anim/<name>` show the same gaits as before.
2. Run on a body scaled to 1.5 m (a test body), the cycles' strides still match their speeds within 15%, which shows the rest positions come from the body.
3. A body of 1.45 m builds; one of 1.35 m or 2.2 m fails with the range in the message.
4. `make anims` regenerates the demo's cycles byte for byte when run twice; `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-tool
cargo test -p oxel-demo
cargo test -p oxel-asset
```

## Out of scope
- New gaits (strafe, backward), blending tools, first-person arms (WP-0013).

## Progress log

## Review

## Try it

## Handoff
