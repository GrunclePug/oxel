---
id: WP-0141
title: Fix waterline head contact and direct underwater extinction (flat fog moved to WP-0142)
milestone: M5
lane: water
status: done
depends_on: [WP-0140]
builder: code-hard
reviewer: review
owns: [crates/oxel-core/**, crates/oxel-render/**, crates/oxel-app/**, crates/oxel-tool/**, games/demo/**, SPEC.md, docs/**, README.md]
delegate: none
mode: single
skills: []
---

## Goal
Just under a wavy surface, at every wave phase, the direct view is in water and is fogged by the real distance to what it sees: the bed and a figure a few metres away stay visible through the murk. Where a figure meets the surface, there is no duplicate silhouette and no artifact. This follows up W5 (WP-0133) and WP-0139.

## Context
- **Read first:** the Handoffs and Reviews of WP-0133 and WP-0139, especially WP-0139 R1-F1 to R1-F5, plus SPEC 7.11 and `docs/look/water.md`.
- **What a game sees on 0.145.0** (RTX 4080, 1x and 2x):
  - **The view:** a camera about 8 cm under a lake with default chop, level, with a shadowed point light under the water and a figure 3 m away. The bed is about 1.5 m down.
  - **What WP-0139 fixed:** the lower half no longer renders as air.
  - **What's wrong now:** at two of three wave phases, the lower half is a flat, opaque dark green, the colour of maximum fog.
    - At one phase, everything of the figure below the surface is hidden. Only her head shows at the waterline.
    - At the other, she and the bed have vanished.
  - **The control:** at the third phase it is right: a murky bed with her body fogged but visible.
  - **Likely cause:** the direct view's fog distance or transmittance uses the far plane or the surface instead of the opaque hit below the waterline, at some phases. Confirm or replace this by measurement.
  - **Related review finding:** WP-0139 R1-F1 showed its fix only for an eye just outside a pool's footprint. The in-lake case never showed the fault in its fixture.
- **What a game sees looking up at 40 degrees:**
  - **Good:** Snell's window.
  - **What WP-0139 changed:** the head streaks are gone.
  - **What's wrong now:** where the figure's head and shoulders meet the surface, there is a dark, grainy duplicate silhouette above the shoulders and a small bluish blob at the head, at 1x and 2x.
  - **Related review findings:** WP-0139 R1-F3 (the head probe stops 10 rows above the head) and R1-F4 (the head fix uses fixed metre distances tuned to one fixture).
- **Also from WP-0139's review:**
  - **R1-F2:** no per-pixel medium test on the demo lake fixture.
  - **R1-F5:** with the eye just outside a body, the shading treats it as inside.
- **Policy.**
  - Lavapipe is for correctness: goldens, dumps and replays.
  - The look and the cost are judged on the RTX 4080 (SPEC 2, provisional budget).
  - The demo is authored independently.

**Re-evaluation note (2026-11-21).** Round one ran the phase probe on
0.146.0 and found no medium or distance errors on its lake-only shelf. The
dark strip it found at the trough was on the underside and remained with
depth absorption disabled. The 1 m head capture still shows a break in the
refracted bank even though the contact pixel count passes.

1. Start with a reproduction spike on the actual 0.145.0 commit
   (`bfb8a3f`). Port only the independent fixture and measurements for the
   baseline. Compare the same snapshots in ordinary shading at 1x and 2x.
   If the five saved phases pass, sample the intervening ticks and try
   additional level viewpoints about 8 cm below the base, including a
   shallow shelf with near-plane crossings. Check generated lake domains
   and authored lake bodies through their normal render paths.
2. For any dark region, record the surface and underside masks, signed
   near-plane depth, preserved opaque distance and colour, final distance,
   and the transmittance or fallback actually used. Use those comparisons
   to distinguish a nearby opaque hit with excess extinction from missing
   geometry or a surface trace miss. Report baseline failures for both
   checks in criterion 1. If the spike still cannot reproduce them, record
   the inputs and results, then request the failing and control frames
   from a deterministic game replay or the camera, tick, and water-domain
   parameters needed to reconstruct them. Keep game code and assets out
   of the demo.
3. Finish the head contact separately. Use the reflection and transmission
   knockouts and the figure-free control to isolate the remaining bank
   break at 1 m. Measure the contact defect itself across all three
   distances and both scales. Verify the resulting frames and rerun the
   workspace checks. The previous `make test` stopped with exit 143.

**Re-evaluation note (2026-11-21).** Round two's exact 0.145.0 sweep
found zero medium disagreements on the RTX 4080 and lavapipe. The
swimmer and bed stayed visible, including at the trough. The dark band
there is drawn by the underside pass. The shifted fixture independently
reproduced a direct extinction error where a 2.41 m hit used a 6.21 m
path. The head probe found 174 and 688 missing bank pixels at 1 m on
0.145.0 and zero after the fix, with zero at 3 and 6 m at both scales.
The final workspace test log records 981 passed, 0 failed and 84 ignored.

- **First, “Fix waterline head contact and direct underwater extinction.”**
  Depends on WP-0140. Carry the round-two patch, including the phase-sweep
  guards and goldens, into independent review. Own the touched renderer
  sources and water tests under `crates/oxel-render/`, the capture target,
  fixture source and water tests and goldens under `games/demo/`,
  `docs/look/water.md`, `docs/performance.md`, `README.md` and the package's
  plan file. Include the grazing-triangle and pool-edge regressions, the
  contact checks at all six distance and scale combinations, and existing
  criteria 2 through 4. Use the saved baseline and candidate measurements
  for review and run the WPO verification gate before integration.
- **Second, “Reproduce and fix the shallow-lake blackout and medium mismatch.”**
  Depends on the first package and inherits criterion 1 in full, including
  both failures on 0.145.0. Own the water rendering code in
  `crates/oxel-render/`, the independent water fixtures, tests and goldens
  under `games/demo/`, `docs/look/water.md` and the package's plan file.
  Hold this package for a deterministic replay with failing and control
  frames, or the camera pose and FOV, simulation ticks, and water domain
  and optical settings for both frames. Use those inputs first on
  `bfb8a3f`, then on the integrated fix. Keep game code and assets out of
  the demo. Retain criteria 3 and 4 for any follow-up renderer changes.

The coordinator can send the first package to review from the current
checkout. Use `review` for both packages. Order WP-0138 after the first
package for its profiling work. Serialize the follow-up after any
overlapping renderer or demo work, including WP-0138 and WP-0142 if they
are still queued. WP-0139's fix covered a camera outside a pool footprint.
The follow-up targets the in-lake blackout from the game report.

## Deliverables
1. **The phase sweep fixture.** A camera about 8 cm under a lake with default chop, level, with a shadowed point light under the water and a figure 3 m away over a bed about 1.5 m down. At 1x and 2x, across at least five wave phases, including those where the eye's column is in a trough and on a crest.
   - Lavapipe goldens and RTX 4080 captures.
   - Show it failing on 0.145.0.
2. **Per-pixel tests on that fixture, at every phase:**
   - the medium agrees between the direct view and the surface pass;
   - below the waterline, the direct view's transmittance uses the opaque hit's distance. A figure and bed within a few metres stay visible, so no flat maximum-fog region where opaque geometry is near.
3. **A head-at-surface fixture.** Looking up at about 40 degrees, the probe covers the contact itself. The contact handling scales with distance and size rather than fixed metres, and works for a head at 1, 3 and 6 m. No duplicate silhouette, blob or streaks at 1x or 2x.
4. **R1-F5:** the eye just outside a body uses the correct medium for shading, or the remaining error is measured and documented.
5. **Root causes named** in the Handoff.

## Steps
- [ ] Reproduce both at 1x and 2x on the RTX 4080 and lavapipe, and find each cause.
- [ ] Fix them, and add the fixtures and tests.
- [x] Look at every frame yourself, then run format, lint and workspace tests.

## Acceptance criteria
**Coordinator rescope (2026-11-21), in place of the proposed split.** The game traced the flat fog with `--water-debug domain`. At failing phases, the lower half is the continuous ocean seen from above: an extra opaque sheet at sea level just under an eye that is inside a river whose bed is below sea level. That is WP-0142's inland-ocean bug, and WP-0142 now owns the blackout and its reproduction. This WP keeps the reproduced fixes and goes to independent review:
- head contact;
- direct underwater extinction (a 2.41 m hit fogged as 6.21 m);
- the pool edge;
- the grazing-triangle regression.

1. On the phase-sweep fixture, at every phase, no pixel shows flat maximum fog where opaque geometry is within a few metres below the waterline, and the medium agrees per pixel. Both are tested as regression guards; they need not fail on 0.145.0, because the blackout needs the inland ocean (WP-0142). The extinction and grazing-triangle tests fail on 0.145.0.
2. The head contact shows no duplicate silhouette, blob or streaks at 1, 3 and 6 m, at 1x and 2x, with a probe that covers the contact.
3. W5's and WP-0139's fixtures and tests still pass, and changed goldens are named and explained.
4. `make lint`, `make test` and `make build` pass.

## Verify
```
make lint
make test
make build
```

## Out of scope
- W6's atmosphere.
- W3's look from above.

## Progress log
- 2026-11-21 18:14 [runner] round 1 started for builder code-hard
- 2026-11-21 18:17 [builder gpt-sol-high] Added the default-chop shallow lake camera and three fixed-distance head cameras. Baseline capture build is running while I set up the per-pixel measurements.
- 2026-11-21 18:21 [builder gpt-sol-high] RTX baseline captured both canvas sizes. The first shallow shelf intersects a river, so the phase camera now selects a lake-only shelf. Disabling refraction removes the small 1 m head blob and reveals the separate reflected swimmer.
- 2026-11-21 18:26 [builder gpt-sol-high] The lake-only shelf renders the direct figure at every initial sample. The new opaque-hit comparison reports zero errors at those five samples once radial distance is used. The pool-edge depth regression passes. The original 1 m streak probe caught a regression in the first projected-contact band, so I am checking a wider band.
- 2026-11-21 18:28 [builder gpt-sol-high] At the trough the remaining dark strip is drawn by the underside reflection pass. The domain mask covers the strip, and disabling depth absorption leaves it in place. The opaque swimmer and bed remain visible on the baseline RTX captures.
- 2026-11-21 18:40 [builder gpt-sol-high] The unchanged renderer passed the five-phase probe at both scales with zero medium or transmittance disagreements. The head probe recorded 286/1175, 126/597 and 28/36 stray pixels on the baseline. The latest measured candidate reduced those to 237/948, 49/245 and 0/0. The older swimmer-head streak test measured 7/27.
- 2026-11-21 18:44 [builder gpt-sol-high] Scoped the steep support fade to the interface after a broader version roughened the pool reflection. The scoped version passes all 11 renderer water tests and keeps its existing underwater golden. Format and lint pass. Continuing demo goldens and RTX captures.
- 2026-11-21 18:52 [builder gpt-sol-high] Inspected the final 16 lavapipe and 16 RTX frames. All 16 RTX state dumps match the baseline. The head probe passes its thresholds at each distance, with a small break in the refracted bank still visible at 1 m. Release build and RTX captures completed, and all 11 renderer water tests passed.
- 2026-11-21 18:58 [builder gpt-sol-high] Blocked on a scene or deterministic replay of the reported blackout. The unchanged renderer passed the independent five-phase test at both sizes. The final demo and renderer water probes, W5 continuous frames, bank seam, frozen rotation, lint, build, captures and doctests passed. The 1 m refracted bank still has a small break. Workspace make test was terminated with exit 143.
- 2026-11-21 18:59 [runner] builder session ran on gpt-sol-high
- 2026-11-21 18:59 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-21 18:59 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-21 19:03 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-21 19:03 [runner] re-evaluation decided revise
- 2026-11-21 19:03 [runner] round 2 started for builder code-hard
- 2026-11-21 19:09 [builder gpt-sol-high] Captured the exact 0.145.0 commit on lavapipe and RTX 4080 at both sizes with the independent fixture. The head control shows that the broken bank is in transmission and disappears when the figure is removed. Measuring the baseline optical buffers and testing background recovery.
- 2026-11-21 19:16 [builder gpt-sol-high] Completed the exact baseline sweep on both adapters across 172 ticks per path and size, with generated and authored lakes. All near-plane medium checks agreed and no nearby direct hit reached maximum fog. At the shifted viewpoint the worst sampled snap used 6.21 m for a 2.41 m hit. The wide lateral refraction search distorted the bank, so I am testing the preserved terrain behind the silhouette.
- 2026-11-21 19:26 [builder gpt-sol-high] The final head probe sees zero bank holes at all six distance and scale pairs. The depth-backed contact validation also removed the 3 m shoulder streaks. All 16 RTX dumps match the exact baseline and the RTX profiles meet budget. Workspace verification is running with the inspected goldens.
- 2026-11-21 19:32 [builder gpt-sol-high] Final format check, lint, release build, and six focused demo regressions passed. The shifted opaque-hit regression fails on 0.145.0 as intended. The earlier W5 run found expected golden differences and the final W5 run is checking their replacements while workspace testing is in locomotion.
- 2026-11-21 19:43 [builder gpt-sol-high] The final W5 continuous frames and submerged-bank seam passed, all 11 final renderer water tests passed, and workspace doctests passed. Workspace all-targets has passed the previously interrupted stair correction and headless replay suites and is continuing through the island tests.
- 2026-11-21 19:58 [builder gpt-sol-high] The workspace run passed the stair goldens and replay suite and has reached terrain tests. The grazing-triangle and head-contact regressions also pass in the workspace run. The full rerun after the final diagnostic-only guard adjustment is working through stair replay with no failures reported yet.
- 2026-11-21 20:12 [builder gpt-sol-high] The first full test run passed the terrain suite and renderer water suite. It is now in the tool crawl checks. The final rerun has passed the frozen wave and focused underwater tests in the workspace and is finishing its terrain sweep.
- 2026-11-21 20:23 [builder gpt-sol-high] The final make test TARGET_MAX=30 completed with exit 0, including all workspace targets and doctests. Format, lint, build, and inspection of both adapters at both scales are complete.
- 2026-11-21 20:23 [builder gpt-sol-high] Blocked on acceptance criterion 1. The exact 0.145.0 sweep found the grazing-triangle distance regression but no full-view blackout or baseline medium disagreement. Please supply a deterministic replay with failing and control frames, or the camera pose and FOV, simulation ticks, and affected water domain and optical settings.
- 2026-11-21 20:23 [runner] builder session ran on gpt-sol-high
- 2026-11-21 20:23 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-21 20:23 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-21 20:27 [runner] evaluator session ran on gpt-sol-xhigh
- 2026-11-21 20:27 [runner] re-evaluation decided split
- 2026-11-21 20:27 [runner] re-evaluation proposes splitting the WP; the orchestrator drafts the new WPs
- 2026-11-22 00:22 [runner] status is review; re-verifying and re-reviewing without a builder session
- 2026-11-22 00:22 [runner] check scope: 2 changed package(s) and 2 dependent(s) of 11: oxel-app, oxel-demo, oxel-render, oxel-tool
- 2026-11-22 00:23 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-22 00:40 [runner] reviewer session ran on claude-opus-high
- 2026-11-22 00:40 [runner] verified and review passed; done

## Re-evaluation
### After round 1 (gpt-sol-xhigh, 2026-11-21 19:03)
I revised WP-0141 to start with a reproduction on the exact 0.145.0 commit. Round one’s 0.146.0 lake sweep passed both per-pixel checks, and the trough’s dark strip persisted with depth absorption disabled. The next round will measure the opaque hit, medium, and surface trace before changing the renderer. [Re-evaluation note](/home/grunclepug/code/.worktrees/oxel/t3-c9ae2a1d-9974e56f71d25ac7/docs/plan/wp/WP-0141-underwater-transmittance-and-head-contact.md:43)

The 1 m refracted-bank break and full workspace verification remain open. The previous `make test` exited 143. All acceptance criteria remain in place, and the WP diff passed `git diff --check`.

DECISION: revise
### After round 2 (gpt-sol-xhigh, 2026-11-21 20:27)
The exact 0.145.0 sweep kept the swimmer and bed visible and found zero medium mismatches on lavapipe and the RTX 4080. It reproduced a separate extinction error where a 2.41 m hit was fogged at 6.21 m. The head-contact fix also reduced missing bank pixels at 1 m from 174 at 1× and 688 at 2× to zero at both scales.

1. **Send the reproduced fixes to independent review.** Carry forward the head-contact, extinction and pool-edge fixes with their tests and goldens. The workspace log records 981 passed, 0 failed and 84 ignored.
2. **Hold the reported blackout and medium mismatch for reproduction.** Keep criterion 1 in full. Resume with a deterministic replay containing failing and control frames, or with the camera pose and FOV, ticks, and water settings for those frames.

I recorded the proposed ownership and dependency order in the WP. `git diff --check` passed. WPO lint reported zero errors and one similarity warning for WP-0139. [Re-evaluation note](/home/grunclepug/code/.worktrees/oxel/t3-c9ae2a1d-9974e56f71d25ac7/docs/plan/wp/WP-0141-underwater-transmittance-and-head-contact.md:72)

DECISION: split

## Review
### Review 1, round 2 (claude-opus-high for review, 2026-11-22 00:40)
No open ledger findings.

FINDING R1-F1 NON-BLOCKING crates/oxel-render/src/shaders/terrain.wgsl:1062
  Basis: This is a correctness risk in the new terrain-layer fill. It is inferred from the code and not reproduced. When nothing hides the bank, layer 1 holds the same terrain as layer 0, so `bank.coverage == hit.coverage = c` and `bank.light == hit.light`. The result becomes `sky + (L - sky)·c·(2 - c)` instead of `sky + (L - sky)·c`. Any partly covered pixel is affected: the bank-to-sky edge inside Snell's window, the canvas-edge fade and the end-of-range fade.
  Problem: The fill runs whenever `backdrop` is on, which is any upward view with a model in it, not only when a figure hides the bank. An unrelated model entering the view makes the bank's rim inside Snell's window more opaque. `check_head_contact` cannot see this, because its figure-free control has no models, so `backdrop` is off there, and it only probes within ±0.27·scale of the head.
  Fix: Run the fill only when `hit.occluded` is set, or add only the extra coverage, `max(bank.coverage - hit.coverage, 0)`. Add a test comparing one upward view with and without a model that does not cover the bank, outside the head probe.

FINDING R1-F2 NON-BLOCKING crates/oxel-render/src/shaders/composite.wgsl:860
  Basis: SPEC 7.6 step 2: "Lighting, shadows and fog are all evaluated at `P_c`, so they're constant across each texel and can't crawl inside it." Underwater extinction replaces air fog (SPEC 7.11). Direct hits now use the per-pixel radial `dist` instead of `length(center)`, so the fog changes across a texel. Air fog (`apply_air`) still uses `length(center)`. The WP's deliverable 2 asks for "the opaque hit's distance", so I am not raising this as blocking.
  Problem: This fixes the grazing triangle (6.21 m against 2.41 m) but gives up texel-constant fog everywhere. The effect is tiny at the demo lake's absorption of 0.14 but grows with stronger absorption, and nothing measures it, because the rotation metrics use the buffer from before fog.
  Fix: Keep the texel centre, but limit how far its distance can be from the ray hit, for example `clamp(length(center), dist - k, dist + k)` with `k` one texel's world footprint. That still fixes the grazing case.

FINDING R1-F3 NON-BLOCKING crates/oxel-render/src/renderer.rs:2614
  Basis: This risks a visible pop under slow camera motion. It is inferred from the code and not reproduced. `backdrop` needs the anchor's forward vector to point up and at least one model draw. The reflected contact rule at terrain.wgsl:973 widens to `smoothstep(0.32, 0.50, eye_elevation)` (about 19° to 30°) only when `backdrop` is on. Total internal reflection at those elevations is visible at level or slightly downward pitch, so the handling can switch when pitch crosses 0° or a model enters or leaves the view.
  Problem: In the same underside view, the reflection at the contact can change between consecutive frames.
  Fix: Gate `backdrop` on the eye being under or near water, without the pitch test, or document the switch and measure it at pitch ±1° in the head fixture.

ORCHESTRATOR: If R1-F2 stays as it is, SPEC 7.6 and 7.11 should record that direct underwater extinction uses the ray-hit distance, not `P_c`. The WP owns SPEC.md, but a spec change needs the owner's approval.

What I checked and found no problems with:
- **Try it:** all commands exist.
  - The terrain tests and the render test pass: 3 passed in `--release`, plus `pool_edge_gate_keeps_the_eyes_actual_depth`.
  - The printed numbers match the Handoff: 36/166, 9/64 and 0/0 changed water pixels, 0 missing bank pixels at every distance and scale, and `[0, 0]` errors at every phase, with near-plane depths from 0.023 to 0.120 m.
  - The Makefile's `--ticks 105` does capture tick 105, because headless runs `start..=ticks`.
- **Measurements and docs:**
  - The 16 final RTX state dumps match the 0.145.0 dumps byte for byte.
  - The four profile files agree with the `docs/performance.md` table.
  - Every claim I traced in `docs/look/water.md` and the README line matches the code.
  - `git diff --check` is clean, and Cargo.lock is unchanged.
- **Removing `water_depth = depth` for nearby bodies:** every place that reads it clamps with `max(depth, 0)` or only uses it as a fallback. The near-plane point is always inside the 0.5 m height map, so I found no regression.
- **Opaque pass split:** the depth load and store are correct, the layer copy goes to `origin.z = 1`, and the composite and near-height bindings use the single-layer views.
- **Images I looked at:**
  - Head goldens at 1 m and 3 m, and the RTX 1 m capture: no duplicate silhouette, blob or bank break. A few isolated specks remain, within the probe limits.
  - Old and new `lake-under-oblique` and `lake-swimmer-head`: the changes match the explanations given.
  - Phase-sweep frames at ticks 30 and 80: the swimmer and bed are visible. The dark band at tick 80 is the underside, which WP-0142 owns.
- **Criteria 1 to 4:** met under the coordinator's rescope. I did not re-run the claim that the extinction test fails on 0.145.0 (`bfb8a3f`).

VERDICT: PASS

## Try it

```sh
cargo test --release -p oxel-demo --test terrain -- --nocapture lake_phase_sweep_uses_opaque_distance direct_water_uses_the_hit_on_a_grazing_triangle lake_phase_sweep_frames_match_goldens head_contact_frames_match_goldens near_surface_frames_match_goldens
cargo test -p oxel-render --test water pool_edge_gate_keeps_the_eyes_actual_depth
make -C games/demo water-captures TARGET_MAX=30 WATER_FRAMES='lake-phase-sweep lake-head-1m lake-head-3m lake-head-6m'
```

Open `target/water/water-captures/` at both canvas sizes. Follow the
directly seen swimmer and bed through the five phases. In the upward views,
compare the rim of Snell's window and the water directly around the head
and shoulders at all three distances.

## Handoff

### Exact 0.145.0 reproduction

Built `bfb8a3f` from an archive with only the independent demo cameras
ported. Ordinary renders at 384×216 and 768×432 on both lavapipe and the
RTX 4080 keep the swimmer and bed visible at ticks 0, 30, 60, 80 and 105.
The eye's x/y/z is (833.987511, 256.310259, 753.431097), yaw is −π, pitch
is 0 and vertical FOV is 60°. The base is at y = 256.390259. The fixture
uses default lake chop, the demo lake palette, and a shadowed point
lamp. It places the swimmer 3 m ahead over a 1.3–1.7 m shelf.

The instrumented baseline kept ordinary colour and recorded near-plane
medium, optical path and green transmittance. It compared the five
saved phases and all 101 intervening ticks, plus ticks 0 through 105
in steps of five at three shifted cameras. The XZ shifts in metres
were (0.71, 0.53), (−1.19, 0.87), and (1.44, −1.31). Each sweep ran
through the generated lake domain and an authored rectangle at the
same level with the same optical settings. There were zero medium
disagreements over about 284.9 million classified pixels on the two
adapters. Nearby direct hits (0.06–6 m) contributed about 82.9 million
samples. None had green transmittance below 0.420, including phases
where the near plane crossed the interface.

Two measured effects explain local dark areas.

- At the trough (tick 80, RTX 2x pixel (100, 180)), the final mask was 13
  (surface, underside, and static). The signed near-plane depth was
  +2.4 cm. The preserved hit was 3.43 m with RGB (129, 112, 100). The
  final hit was the underside at 0.79 m with RGB (7, 25, 22), and the
  eye leg's green transmittance was 0.90. Removing absorption in the
  prior knockout still left the band, consistent with the reflected
  branch missing the nearby bank and using scattering.
- At the first shifted camera (tick 50, RTX 2x pixel (500, 253)), the
  near-plane depth was +12.2 cm, the opaque and final hits were both
  2.41 m and the surface/underside bits were clear. The old composite
  fogged the snapped lighting point at 6.21 m, giving green
  transmittance 0.420 instead of 0.714. The preserved RGB was (13, 11,
  11) and the final RGB (7, 19, 16). The excess is isolated to a grazing
  triangle near the swimmer in this fixture.
  The independent ACES regression fails on 0.145.0 and passes with
  radial hit distance.

The exact baseline captures are in `target/wp-0141-round2/v01450/`.
The instrumented runs are logged under `target/wp-0141-v01450-phase-*.log`
and the detailed pixels under `target/wp-0141-v01450-focus-auto.log`.
The reported whole-view blackout and the required pre-change medium
failure still need a deterministic game replay with the failing and
control frames, or camera pose and FOV, simulation tick, and the
affected water domain and optical settings. The demo contains only
its independent scene.

### Fixes

- Direct extinction uses the opaque radial hit. The underside keeps its
  texel-centred eye leg. The nearby-body gate still supplies optics to
  rays entering a pool but the eye depth comes from the eye's own column.
  The pool-edge regression compares level rays entering the same pool from
  eyes on either side of its boundary.
- At the head, unsupported depth crossings accepted foreground contact
  taps and stretched them along projected rays. A depth and footprint
  check scaled to the eye leg rejects those taps. The transmission
  knockout removed the break in the bank. The reflection knockout
  removed the narrow bright streaks. Removing the figure restored the
  transmitted bank because the opaque canvas could then see it.
- The opaque pass now preserves the terrain layer for upward water views.
  A refracted ray fills incomplete coverage from the same ray through the
  terrain layer when foreground geometry hides the bank. The reflection
  trace also uses the layer's depth to identify foreground contact taps
  without tightening the bank's coverage test.

### Contact and capture results

The probe includes the head at the interface and the adjoining transmitted
bank. It compares the ordinary frame with the same view without the figure
and counts any water pixel with an RGB change of at least four levels.
The bank probe separately counts sky where the figure-free frame shows bank.

| Distance | 0.145.0 changed water pixels, 1x / 2x | Final changed water pixels, 1x / 2x | 0.145.0 missing bank, 1x / 2x | Final missing bank, 1x / 2x |
|---|---:|---:|---:|---:|
| 1 m | 286 / 1,175 | 36 / 166 | 174 / 688 | 0 / 0 |
| 3 m | 126 / 597 | 9 / 64 | 0 / 0 | 0 / 0 |
| 6 m | 28 / 36 | 0 / 0 | 0 / 0 | 0 / 0 |

Added ten `water-lake-phase-sweep-*` and six `water-lake-head-*` goldens.
Both `water-lake-swimmer-head-*` goldens recover the bank at the contact.
Both `water-lake-under-oblique-*` goldens show the recovered bank and reduced
foreground reflection. Both `water-lake-grazing-*` goldens remove stray
reflected taps near the top of the frame. The legacy head streak check
counted 7 and 28 pixels at 1x and 2x, within its 16 and 64 limits.

Inspected the lavapipe and RTX 4080 captures at both scales. The 16 final
RTX state dumps match the 0.145.0 captures byte for byte. Final captures
are in `target/wp-0141-round2/rtx-final/water-captures/`. The 180-tick RTX
profiles are in `target/wp-0141-round2/profile/` and recorded in
`docs/performance.md`. All four measured runs meet the provisional CPU
and GPU p95 budgets.

`make fmt-check`, `make lint TARGET_MAX=30`, `make build TARGET_MAX=30`,
and `make test TARGET_MAX=30` passed. The final workspace run included
all targets and doctests. All six focused demo tests and all 11 renderer
water tests passed.
The saved phases had zero errors over 1,007,613 surface samples and
518,850 nearby opaque samples, with a near-plane crossing at the trough.
The final W5 continuous frames and submerged-bank seam tests passed with
the refreshed goldens. The baseline grazing-triangle regression failed
with green level 33 where the radial path predicts about 28.
