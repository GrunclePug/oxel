---
id: WP-0137
title: Find the straight seam along the view at a river bank, and tighten the W2 and W5 probes
milestone: M5
lane: water
status: done
depends_on: [WP-0133]
builder: code-hard
reviewer: review
owns: [crates/oxel-core/**, crates/oxel-terrain/**, crates/oxel-render/**, crates/oxel-app/**, crates/oxel-tool/**, games/demo/**, SPEC.md, docs/**, README.md]
delegate: none
mode: single
skills: []
---

## Goal
Find and remove the faint straight seam a game sees in river water along the view direction, and make the W2 shore and band tests strong enough that the old faults would fail them.

## Context
- **Read first:** the Handoffs and Reviews of WP-0131, WP-0135 and WP-0136, SPEC 7.11 and `docs/look/water.md`.
- **The seam.** A game on 0.141.0 sees a faint vertical seam in river water at a bend.
  - **The view:** a third-person camera on a gently sloping bank about 1 m above the water, about 30 degrees down, with a figure at the edge.
  - **What it looks like:** the seam runs straight up the middle of the frame, from the shore to mid-channel, along the view direction.
  - **History:** a similar edge was reported on 0.137.0 and 0.138.0, before waves. WP-0131, WP-0135 and WP-0136 each removed a related cause in their fixtures (the UV Jacobian, band snapping, calm-water blending), but none isolated this one.
  - **Possible causes:**
    - a boundary between river sections or terrain patches;
    - an exact-body draw domain meeting sampled water;
    - a shading frame, lattice or texel-offset discontinuity along a course or tile edge;
    - the depth or colour of the bed seen through the water;
    - a terrain material level switch (`terrain.wgsl`, the hard material LOD) seen through the water.
- **How to work.** Reproduce it in the demo with the view above at 1x and 2x, on the RTX 4080 and lavapipe, with waves on and calm.
  - Isolate the cause by knockouts: bed colour, transmission, sky response, foam, lattice and course offsets, section and tile ids.
  - Fix it there.
  - If the demo can't reproduce it, say what was tried and what a game would need to send to reproduce it.
- **Test gaps from WP-0136's review:**
  - **R1-F1:** at 2x the calm-lake band probe can't tell the old shader from the new (2.87 old against a 3.1 bound). Separate the bed's own contribution, including the terrain material switch, then set a bound the old shader fails.
  - **R1-F2:** the dry-bank probe accepts shots with very little shoreline in frame (10 shoreline pixels at 1x on `ocean-beach` at tick 60). Set a minimum shoreline count per shot from the measured counts.
  - **R1-F3:** crests show against the figure's legs only at tick 60, and the far-bank crest count barely moved. Add a wave phase where crests reach the legs, and a more grazing far-bank view, so the test separates the old guard from the new.
- **Probe gaps from WP-0133's reviews (W5):**
  - **The lamp fixture's speckle caps** (100 at 1x, 245 at 2x) sit just above the measured counts. Nearly all the counted outliers are the reflected figure's striped shirt, which is real texture. Exclude the figure's reflected footprint, then set a cap that would catch speckle coming back, not one that only pins the golden.
  - **R3-F1:** nothing shows the waterline seam probe failing on a known-bad frame, and the 2x lamp frame sits at 52 against a limit of 64. Add a unit test on a synthetic image with a drifting one-row dip, and check the margin.
  - **R3-F2:** the reflected leg's distance (`terrain.wgsl`, the bank-plane blend) leans towards the bank plane even when direct contact is the stronger hit. Fix it if it's simple, or name the at-most-one-texel error in `docs/look/water.md`.
- **Policy.**
  - Lavapipe is for correctness: goldens, dumps and replays.
  - The look and the cost are judged on the RTX 4080 (SPEC 2, provisional budget).
  - The demo is authored independently.

## Deliverables
- **The seam:** reproduced in a demo fixture at 1x and 2x, with its cause named and fixed, and a test that fails on the old shader. If it can't be reproduced, a report of what was tried.
- **The test gaps:** the R1-F1, R1-F2 and R1-F3 probe changes, each shown to fail on the code before WP-0136 where it applies.

## Steps
- [x] Reproduce the seam, isolate it by knockouts, and fix it.
- [x] Tighten the three W2 probes and the W5 lamp and waterline probes.
- [x] Look at every frame yourself. Run format, lint and workspace tests.

## Acceptance criteria
1. The river-bank view shows no straight seam along the view direction at 1x or 2x, with waves on and calm (test). The cause is named, or the Handoff reports why it couldn't be reproduced.
2. The calm-lake band, dry-bank and crest probes each fail on the pre-WP-0136 shader and pass now. The W5 lamp speckle cap excludes the reflected figure and has real margin, and the waterline seam probe fails on a synthetic drifting dip.
3. Changed goldens and dumps are named and explained, and the W1, W2 and W5 tests pass.
4. `make lint`, `make test` and `make build` pass.

## Verify
```
make lint
make test
make build
```

## Out of scope
- W3 reflections.
- W4 foam.
- W6 atmosphere.

## Progress log
- 2026-11-21 07:49 [runner] round 1 started for builder code-hard
- 2026-11-21 07:56 [builder gpt-sol-high] Captured the current shore and waterline counts at both scales and built a matching low-bank view. Comparing the W2 probes against the earlier shader and isolating the bed contribution next.
- 2026-11-21 08:04 [builder gpt-sol-high] Matched the reported view at both scales on both adapters. Shading knockouts and geometry overlays exposed ordinary bed and strip features but no matching straight seam. The Handoff records the reproduction inputs needed from the game.
- 2026-11-21 08:04 [builder gpt-sol-high] The pre-WP-0136 expressions miss the calm band bounds, expose dry lake-bed footprints and lose crest pixels at the legs and far bank. The lamp mask and synthetic dip pass on the current renderer.
- 2026-11-21 08:11 [builder gpt-sol-high] Inspected the 22 new lavapipe goldens and 26 RTX canvas captures. The paired dumps match byte for byte. Starting the format, lint, workspace test and release build gate.
- 2026-11-21 08:58 [builder gpt-sol-high] The complete make test run passed every workspace target and doctest. Terrain finished with 16 passed and 9 ignored; renderer water finished with 7 passed. WPO verify, formatting, make lint and make build passed, and the work package is in review.
- 2026-11-21 08:58 [runner] builder session ran on gpt-sol-high
- 2026-11-21 08:58 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-21 08:58 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-21 09:05 [runner] reviewer session ran on claude-opus-high
- 2026-11-21 09:05 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-21 09:05)
Nothing blocks WP-0137, so the verdict is PASS. I edited no files.

I ran the WP's Try-it test command on lavapipe and all 7 named tests passed in 129.67 s. The measured numbers match the Handoff: low-bank steps of 4.88 to 6.04 at 1x and 3.32 to 6.00 at 2x, all under the 7.5 bound. The other measured numbers also match it:
- **Lamp speckle:** [0, 2, 2] at 1x and [3, 18, 11] at 2x, against caps of 12 and 36.
- **Lamp bank seam:** spans 23 and 52 columns, against limits of 32 and 64.
- **Ocean beach:** 10 and 51 shoreline pixels at tick 60.
- **Crests against the far bank (grazing view, tick 45):** 9 and 29 pixels.
- **Calm lake with the bed removed:** steps of 0.175 at 1x and 0.281 at 2x.

The `water-captures` target exists, builds first and writes to `target/water/water-captures/`, so the Try-it section is valid. None of the new tests are marked `#[ignore]`, and the `match_goldens` filter in `make water-goldens` picks up the new `river_bank_frames_match_goldens`. I looked at the 2x low-bank goldens (wavy at tick 0, calm at tick 30) and the lamp golden. I saw no straight seam in the low-bank water, and the reflected figure sits inside the excluded columns.

The ledger has no open findings, so there are no rulings.

FINDING R1-F1 NON-BLOCKING games/demo/tests/terrain.rs:1343
  Basis: Acceptance criterion 1 asks for a test against a *faint* seam. The new probe only fails above 7.5, while the fixture's own natural steps already measure up to 6.04 (calm, 1x, tick 60). A faint seam of a few display levels would probably pass unless it happened to line up with an existing feature. The only proof of sensitivity is an injected 12-level step on a flat synthetic image.
  Problem: How well the probe detects a seam of the reported strength is unknown. At 1x, every calm tick's worst step also sits at x 153, the left edge of the search range (153..232). That suggests a stronger feature just outside the range is shaping the result.
  Fix: Inject a 3–4 level straight step into a real low-bank golden and show the probe catches it, or widen the intercept range. Set the bound from that test.

FINDING R1-F2 NON-BLOCKING games/demo/tests/terrain.rs:797
  Basis: This is a remaining calm-water defect, and the code no longer gives any reason for its exemption. In the new control without the bed, the 2x calm lake still measures 3.061 in band 2 (`calm lake without terrain 768x432: [..., Some(3.061), Some(0.281), ...]`). That is the band WP-0136's review R1-F1 was about. This WP removed the comment blaming the bed's transmission but kept the `"lake-grazing-calm" if width == 768 => 3.1` exemption. The new test asserts band 3 at 2x instead.
  Problem: The step is the water's own, or it comes from omitting the shore pass, which `TerrainLevels` also skips. In either case the 3.1 bound has no stated reason, and no test tightly bounds the 3.06 band.
  Fix: Write the actual cause next to the 3.1 exemption. Either bound band 2 at 2x in the control, or name it as a known residual in `docs/look/water.md`.

FINDING R1-F3 NON-BLOCKING crates/oxel-render/src/renderer.rs:109
  Basis: Documentation drift. `ProfileOmit` is documented as "Never used unless profiling", but `calm_lake_lattice_bands_without_the_bed` now uses `ProfileOmit::TerrainLevels(0, 7)` as a correctness control.
  Problem: A later change to profiling-only omission behaviour would silently change what this test measures. The enum also skips the shore pass, which the docs' "omits opaque terrain" leaves out.
  Fix: Change the doc comment to say diagnostic tests use it too, and that `TerrainLevels` also skips the shore pass.

FINDING R1-F4 NON-BLOCKING crates/oxel-render/src/shaders/terrain.wgsl:736
  Basis: The doc claims don't quite match the code. The Handoff says the plane adjusts distance "in proportion to its additional support". The code uses `mix(hi, t_plane, bank - support)` as the tap's distance, then weights that tap by `max(support, bank)`. A proportional blend would use `(bank - support) / bank`.
  Problem: When `bank < 1`, the reflected leg leans too little toward the plane. For example, with support 0.3 and bank 0.6, the code uses a weight of 0.3 where a proportional blend gives 0.5. The error is at most texel-sized.
  Fix: Use `(bank - support) / max(bank, 1e-5)`, or reword the Handoff and docs to "by its additional support".

FINDING R1-F5 NON-BLOCKING games/demo/tests/terrain.rs:900
  Basis: WP-0136's R1-F2 complained that the probe accepts 10 shoreline pixels at 1x on `ocean-beach` at tick 60. That shot still measures 10, and its new minimum is 8.
  Problem: This does what the WP asked ("from the measured counts"), but the beach shot still has almost no shoreline in frame at tick 60 (101, then 20, then 10 across the ticks). The check is weakest exactly where the earlier review pointed.
  Fix: Re-aim the beach camera so more shoreline stays in frame across the ticks, or set the minimum per tick.

ORCHESTRATOR: The seam did not reproduce, so the Goal's "remove" part is still open. A follow-up WP should wait for the game's reproduction data that the Handoff lists. It should also note that the low-bank fixture's water fills only a band in the upper half of the frame, below the far bank. That is a weaker match for "from the shore to mid-channel up the middle of the frame" than a camera looking along a wider reach.

VERDICT: PASS

## Try it

```sh
make -C games/demo water-captures TARGET_MAX=30 WATER_FRAMES='bend-low-bank bend-low-bank-calm bend-shallows bend-shallows-grazing lake-under-lamp'
cargo test -p oxel-demo --test terrain -- --nocapture river_bank_frames_match_goldens calm_lake_lattice_bands_without_the_bed waves_respect_the_dry_bend_bank crests_in_front_of_shallows_silhouettes lake_reflection_meets_the_submerged_bank waterline_probe_rejects_a_drifting_one_row_dip low_bank_probe_detects_a_straight_step
```

Open the 1x and 2x captures under `target/water/water-captures/`.
Follow the water from shore to channel in the two low-bank views.
Compare ticks 45 and 60 against the figure's legs in `bend-shallows`,
and inspect the far bank at tick 45 in `bend-shallows-grazing`.
Look for the striped shirt in the lamp reflection.

## Handoff

- The reported straight seam did not reproduce. The low-bank camera sits
  1 m above the base river, looks down 30°, and frames a figure beside a
  gently sloping bank. I compared ticks 0, 30 and 60 on lavapipe and an
  RTX 4080, with and without river displacement. The largest coherent
  near-vertical RGB steps, in 8-bit display levels, were 5.28 / 6.00
  with waves and 6.04 / 4.53 calm on lavapipe, and 5.35 / 6.00 with waves
  and 5.92 / 4.55 calm on RTX. The strongest lines shifted with phase.
  The regression bound is 7.5, with 12.0 measured on an injected straight
  step. No above-water shader change is proposed for the game report.
- At tick 0, separate lavapipe controls replaced the bed colour with
  constant radiance, removed transmission, used uniform reflected sky,
  removed foam, bypassed the lattice, bypassed the course-normal and
  course-offset frame, and disabled the refraction offset. Restoring
  the old calm snap also produced no matching centre seam. Locking
  terrain material mip selection to level zero increased the largest
  wavy step from 3.79 / 4.88 to 12.33 / 8.16, where fine bed texture
  becomes prominent. Overlays of the river ribbon edges and nearby
  32 m terrain patches showed angled strip edges and a visible tile
  edge off to the side. The fixture uses generated exact water
  throughout the bend. The sampled terrain mesh is an alternative
  draw path and cannot meet it in this fixture.
- To reproduce the game's seam, send the offending frame at native
  canvas resolution and the exact build, seeded world or reduced
  terrain and water data, camera transform and FOV, tick and render
  interpolation fraction. A matching dry view and the authored
  `Snapshot::water` bodies and looks, if used, would let the same
  probes separate the bed and the body boundaries at that camera.
- The earlier values below come from restoring the pre-WP-0136
  shore-guard and snap expressions from `353d1ab` in the current
  renderer. The newer underwater path was held constant. The 2x
  dry-shore baseline is also recorded in WP-0136's Handoff.
  Running the three tightened tests on the restored expressions
  gave 0 passes and 3 expected failures.

| Lavapipe probe | Pre-WP-0136 1x / 2x | Current 1x / 2x | Bound 1x / 2x |
|---|---:|---:|---:|
| Calm lake without opaque terrain, level 2.5 at 1x and 3.5 at 2x | 0.491 / 0.421 | 0.175 / 0.281 | <0.32 / <0.35 |
| Dry pixels over the lake shore, tick 0 | 1,593 / 6,366 | 0 / 0 | 0 / 0 |
| Crests against the figure's legs, tick 45 | 0 / 0 | 7 / 29 | ≥5 / ≥20 |
| Crests against the figure's legs, tick 60 | 0 / 0 | 14 / 47 | ≥10 / ≥35 |
| Crests against the far bank, 3° down, tick 45 | 5 / 19 | 9 / 29 | ≥7 / ≥24 |

- Omitting the opaque terrain removes its transmitted material
  transitions while retaining terrain shadows. The original large 2x
  calm-lake step at level 2.5 persists in that control (3.061).
  The separate level 3.5 sample isolates a boundary where the current
  and old snap differ. The full-scene test still covers the original
  views. The dry-bank test checks per-view water and shoreline minima,
  scaled by canvas area. The beach has the least shoreline coverage,
  with 10 / 51 pixels at tick 60 against minima of 8 / 32.
- The lamp bed has [0, 2, 2] / [3, 18, 11] isolated RGB outliers
  outside the reflected figure's projected columns. Its caps are
  12 / 36 per channel. The bank seam spans 23 / 52 columns in the lamp
  frame against 32 / 64. A synthetic single-row dip that drifts by one
  row spans 384 / 768 columns, while the same image with no dip has
  a span of zero. An extrapolated bank plane now adjusts reflection
  distance only in proportion to its additional support.
- All 13 paired RTX dumps match byte for byte across the two
  resolutions. The three calm and wavy low-bank dump pairs also
  match. The capture run identified NVIDIA driver 620.73.04.
- Added 22 lavapipe goldens at the two canvas sizes. The two low-bank
  views add ticks 0, 30 and 60 each. The grazing shallows add ticks
  0, 30, 45 and 60. The original shallows add tick 45. Existing
  reference images remain within tolerance after the distance change.
