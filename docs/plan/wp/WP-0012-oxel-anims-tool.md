---
id: WP-0012
title: Generate gait cycles with oxel anims
milestone: M2
lane: m2
status: done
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
- [x] Port the generator into `oxel anims`, reading rest positions from the body.
- [x] Switch the demo to it; remove the Python; regenerate and check.
- [x] Widen the height range; SPEC and README.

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
- 2026-11-08 18:17 [runner] round 1 started for builder code-hard
- 2026-11-08 18:29 [builder claude-opus-medium] oxel anims ported with tests; demo on make anims, Python removed, goldens unchanged; height range 1.4 to 2.1 m, SPEC and README updated
- 2026-11-08 18:32 [runner] builder session ran on claude-opus-medium
- 2026-11-08 18:32 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-08 18:34 [runner] reviewer session ran on claude-opus-high
- 2026-11-08 18:34 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-08 18:34)
I found no blocking problems, so WP-0012 passes. Three minor points are listed below; none of them needs fixing before merge.

**What I ran:**
- `make lint` passed.
- `cargo test -p oxel-tool --lib anims -- --nocapture` ran 6 tests and all passed. The planted-foot speeds match the handoff: the woman's walk, run and sprint come out at 1.584, 3.460 and 5.894 m/s, and the 1.5 m rig at 1.583, 3.458 and 5.892 m/s. The 1.4 m and 2.1 m rigs are also well within 15%.
- I rendered `make preview ASSET=anim/walk` and `make preview ASSET=anim/sprint` and looked at both strips:
  - **Walk:** the heel lifts before toe-off and the arms swing against the legs.
  - **Sprint:** a strong forward lean, a high heel kick and bent elbows.
- The regenerated key values differ from the Python output by about 0.04° or 0.1 mm (for example, thigh_r at tick 0 goes from 22.11 to 22.07). So the gaits look the same, and the unchanged goldens and `docs/demo.png` are consistent with that.

**Where I found nothing:**
- **The port:** the leg IK, foot path, hip bob, elbow, angle conversion, number formatting and track order all match the Python generator. The one addition is scaling the gaits to the body's leg length; for the woman the factor is about 1.000.
- **Determinism:** every trig call goes through `libm`. The only std float maths left is `sqrt`, `to_radians` and `to_degrees`, which `clippy.toml` doesn't ban, and there are no `HashMap`s.
- **Reading rest positions:** each bone's world transform is built from its parent's, which is safe because the skeleton format guarantees a parent comes before its children (`skeleton.rs:12`).
- **Leaving out `anim/` sources during the build:** this is safe, because only animations refer to other assets as anims.
- **Height range:**
  - `HEIGHT_RANGE` and its error message are right, with tests at 1.4, 1.45 and 2.1 m.
  - 1.35 m and 2.2 m fail with the range in the message (criterion 3).
- **Makefile:**
  - `anims` is in `.PHONY`.
  - The speeds 1.6, 3.5 and 6.0 match `oxel_physics::Gaits` (`walker.rs:76-78`).
- **Docs:**
  - The SPEC changes are in 5.12, 9.6 and a new section 10 entry, as the handoff says.
  - The README change covers only this feature.
  - `Cargo.lock` gains only the `oxel-anim` dev-dependency line.
  - Nothing outside the WP file and test comments still mentions `gen_anims.py`.
- **Try it:** all three commands exist and show the work. The `anims` filter matches the module's tests.
- **Criterion 4:** `the_command_writes_the_demo_cycles_byte_for_byte` runs the command twice and compares both outputs with the committed files.

FINDING R1-F1 NON-BLOCKING crates/oxel-tool/src/anims.rs:600
  Basis: `~/code/rust/CLAUDE.md` says "Avoid `as` casts that can truncate or wrap: use `From`, `TryFrom`, or a checked method". Converting a `u32` to `usize` can't truncate on the supported 64-bit Linux targets, so this is about style, not a defect.
  Problem: `step_by(step as usize)` uses an `as` cast.
  Fix: use `usize::try_from(step)`, or take `step` as a `usize`.

FINDING R1-F2 NON-BLOCKING SPEC.md:934
  Basis: one claim in the new doc is broader than what the tests show.
  Problem: "its planted foot moves within 15% of its speed on any body in the 1.4 to 2.1 m range" is only tested on the woman's rig scaled uniformly to those heights, at the demo's speeds. A body with different proportions, or a much higher sprint speed, can hit the reach check in `hip_height` (`anims.rs:496`). That gives a clear error, but the cycles aren't written.
  Fix: say the check holds at the demo's speeds, or that a speed the legs can't reach is an error.

FINDING R1-F3 NON-BLOCKING crates/oxel-tool/src/anims.rs:843
  Basis: criterion 2 says "Run on a body scaled to 1.5 m (a test body)".
  Problem: the test scales the woman's skeleton, written by hand, and calls `cycles` on it. It doesn't run `oxel anims` on a scaled `body/` asset. `run` calls the same `cycles` function after looking up the body's skeleton, so the claim that "rest positions come from the body" is still shown.
  Fix: none required; optionally, a test body with an MPFB-named rig run through `run`.

ORCHESTRATOR: in the WP file, Steps 1 and 2 are still unchecked even though the handoff and the code show both are done.

VERDICT: PASS

## Try it

```
make anims && git status --short games/demo/assets/anim    # regenerates the cycles; nothing changes (byte for byte)
make preview ASSET=anim/walk && make preview ASSET=anim/sprint    # strips in target/preview/anim-*.png
cargo test -p oxel-tool --lib anims -- --nocapture    # prints planted-foot speeds for the woman and 1.4, 1.5 and 2.1 m rigs
```
Look for: the walk strip with heel-lift before toe-off and arms swinging against the legs, the sprint strip with a strong lean, high heel kick and bent elbows, as before.

## Handoff

- `oxel anims` (`crates/oxel-tool/src/anims.rs`) ports gen_anims.py: the same gait shapes, timing, arm swing and RON layout. The rest positions (right leg pivots, left arm directions) come from the body's skeleton composed to body space; the bones it needs are MPFB game-engine names, and a missing one fails with all missing names listed. Swing lift, stance centre, base and bob scale by leg length over `REFERENCE_LEG` (0.8528 m, the woman's leg length), so the woman is about 1.000x and short or tall bodies keep the same proportions. A planted foot out of reach is an error, not a NaN.
- The before behaviour was recorded from the unchanged code: the demo anims test measured the Python cycles' planted-foot speeds as walk 1.584, run 3.460, sprint 5.893 m/s. The regenerated cycles measure 1.584, 3.460, 5.894 m/s. `strides_match_the_speeds_and_cycles_loop_on_any_body` pins them within 2%, and `rest_positions_come_from_the_body` pins the Python's hard-coded H0, K0, A0, B0, UP and LO within 0.6 mm.
- Criterion 2: the woman's rig is scaled to 1.5 m (and 1.4 and 2.1 m) as a hand-written skeleton. The cycles are generated on that rig and measured with oxel-anim: 1.5 m walk 1.583, run 3.458, sprint 5.892 m/s. If the woman's rest positions were hard-coded, the scaled rig's feet would not touch its ground and the test would fail.
- Criterion 3: `HEIGHT_RANGE` is (1.4, 2.1). The body.rs tests build 1.4, 1.45 and 2.1 m bodies, and 1.35 and 2.2 m fail with the range in the message.
- Criterion 4: `make anims` (approved run WP-0012-A2) regenerated the cycles identical to an earlier debug-binary run. `the_command_writes_the_demo_cycles_byte_for_byte` runs the command twice and also checks that the committed cycles are current.
- Keys differ from the Python's by about 0.1 degree or 0.1 mm at most. `cargo test -p oxel-demo` passes, tour goldens included, so the goldens and docs/demo.png are unchanged. I looked at the walk and sprint preview strips.
- gen_anims.py was removed with approved run WP-0012-A1. oxel-anim is now a dev-dependency of oxel-tool (an engine crate, so Cargo.lock gains one line). SPEC 5.12, 9.6 and 10 (a new Gait cycles subsection) and the README are updated.
