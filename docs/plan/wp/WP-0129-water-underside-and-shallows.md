---
id: WP-0129
title: Fix the speckled lake underside and the checkered lake shallows
milestone: M5
lane: water
status: done
depends_on: []
builder: code-hard
reviewer: review
owns: [crates/oxel-core/**, crates/oxel-terrain/**, crates/oxel-render/**, crates/oxel-app/**, crates/oxel-tool/**, games/demo/**, SPEC.md, docs/**, README.md]
delegate: none
mode: single
skills: []
---

## Goal
Remove two artifacts that are new since 0.137.0 (WP-0128) by fixing their causes, not by masking them. This is a small follow-up to the water workstream's W1, run before W2.

## Context
- Read WP-0128's Handoff and Review, `docs/look/water.md`, SPEC 7.11 and the water section of SPEC 5.17 first.
- **(a) Lake underside.** A camera under a lake, looking up at the surface, now sees per-pixel speckle and noise. Blocky checker squares of the lakebed show through.
  - Before 0.137.0 the view from below was flat but clean. Something in WP-0128 probably causes this, for example the surface now extending under the banks, the terrain-owned water, its depth or attribute handling, or the contact foam.
  - Find the cause and fix it there. The full look from below (Snell's window, total internal reflection, the waterline split) is W5. If part of (a) really belongs to W5, fix only the regression now and say exactly what is left for W5.
- **(b) Lake shallows.** In the demo's lake-shore frame, the shallow band shows a visible checker pattern; see `make -C games/demo water-captures`, `lake-shore`, at both resolutions. Find out what the checker is (contact foam on the texel lattice, a lakebed texture, a depth or attribute quantisation, or something else) and fix its cause. The shallows must stay quantised to the texel lattice and stable on the anchored canvas, but must not show a regular checker.
- **Policy.** Lavapipe is for correctness (goldens, dumps, replays). Look and cost are judged on the RTX 4080 (SPEC 2): 4.0 ms CPU and 8.0 ms GPU per frame at p95 at 2x, presenting at 2560x1440, provisional.
  - The NVIDIA driver may not match until the owner reboots. If the RTX 4080 can't be used, use the WP-0128 workaround documented in `docs/performance.md`, or say in the Handoff which captures still need the GPU.
  - The demo is authored independently of any game.

## Deliverables
- Root-cause fixes for (a) and (b), with the cause of each stated in the Handoff.
- A fixed demo frame under the lake looking up at the surface, and one looking along the lakebed, each at 1x (384x216) and 2x (768x432):
  - lavapipe goldens;
  - RTX 4080 captures through `make -C games/demo water-captures`.
- Updated lake-shore goldens and captures.

## Steps
- [x] Reproduce (a) and (b) at 1x and 2x, and find each cause. Compare against 0.136.0 where it helps.
- [x] Fix both at the cause. Add the underwater frames, and tests that would catch each artifact coming back, for example per-pixel variance under the surface and a periodicity check on the shallows.
- [x] Look at every frame yourself. Run format, lint and workspace tests.

## Acceptance criteria
1. Under the lake, looking up, there is no per-pixel speckle and no lakebed checker at 1x or 2x. A test bounds the noise, and the cause is named.
2. The lake shallows show no regular checker at 1x or 2x. A test detects the old pattern, and the cause is named.
3. Changed goldens and dumps are named and explained, and stability and crawl tests pass.
4. `make lint`, `make test` and `make build` pass.

## Verify
```
make lint TARGET_MAX=30
make test TARGET_MAX=30
make build TARGET_MAX=30
```

## Out of scope
- The full look from below (W5).
- Waves (W2).
- Light and colour (W3).
- Shore and crest foam (W4).

## Progress log
- 2026-11-20 09:09 [runner] round 1 started for builder code-hard
- 2026-11-20 09:14 [builder gpt-sol-high] Reproduced the lake artifacts at both scales before changing shaders. The shallow checker is the crossed sine foam modulation, with correlation 0.6434 and 0.6045. The underside paths clamp invalid reflected rays and let bottom caustics see reconstructed surface pixels. Checking both fixes with the fixed cameras.
- 2026-11-20 09:18 [builder gpt-sol-high] Fixed the underside caustic and reflection paths and replaced the shallow checker generator. Both regression probes and the fixed camera goldens pass at both scales. Inspected all six fixed frames on both adapters and both resolutions. Island golden regeneration and hardware timing are still running.
- 2026-11-20 09:21 [builder gpt-sol-high] Island regeneration and replay passed with the existing final dump. Reviewed the changed island frame and recorded hardware timings and all golden changes. Starting the WPO verification gate.
- 2026-11-20 09:24 [builder gpt-sol-high] The verification lint rejected std transcendentals and powi in the checker probe. Replaced them with the existing libm re-export and explicit multiplication. Waiting for the current workspace test result before rerunning the gate.
- 2026-11-20 09:26 [builder gpt-sol-high] Stopped the earlier verification run after the lint failure. Restarted the gate on the corrected source.
- 2026-11-20 10:07 [builder gpt-sol-high] The workspace run passed the lake and island tests but failed the byte pin for the static world shader. Moved the water-only mask declaration into terrain.wgsl so world.wgsl stays byte-identical. The water shader behavior and visual inputs are the same.
- 2026-11-20 10:59 [builder gpt-sol-high] Final WPO verification passed workspace lint, tests and release build, plus format and scoped lint. All fixed views were visually checked and the status is review.
- 2026-11-20 10:59 [runner] builder session ran on gpt-sol-high
- 2026-11-20 10:59 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-20 10:59 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-20 11:06 [runner] reviewer session ran on claude-opus-high
- 2026-11-20 11:06 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-20 11:06)
I found no blocking issues. All four non-blocking findings are below.

**What I checked:**
- **Both Try-it tests pass on this tree.** `cargo test -p oxel-demo --test terrain -- --nocapture continuous_water_frames_match_goldens contact_foam_follows_the_visible_bend_and_lake_bank` printed:
  - checker correlation −0.0653 at 1x and −0.0357 at 2x, over 2,860 and 22,230 pairs;
  - underside blue noise 0.777 and 0.553, with green 10..=12 where reflected rays leave the canvas;
  - zero foam gaps over 288 and 576 columns.
- **The new tests catch the old artifacts.** I ran the same new tests and frames on a scratch copy with the 0.137.0 `composite.wgsl`, `terrain.wgsl` and `water.rs`. Both tests failed:
  - `regular checker in the foam modulation`, with correlation 0.6434 at 1x;
  - `speckle inside Snell's window`, with noise 1.055 and green 1..=2.

  That matches the Handoff's baseline numbers and meets the "a test detects or bounds it" part of criteria 1 and 2.
- **Foam origin.** The origin is a multiple of 64 cells, up to 65,472, so it converts exactly through f32 to i32. The hash mask `& 65535` matches the 32,768 m wrap, so the pattern stays continuous across both the 32 m and the 32,768 m boundaries. Rivers use their ribbon `course_uv`, so setting their origin to 0 is correct.
- **Reflection guard.** The strict `abs(xy) < w` test keeps `reflected_pixel` inside `[0, size)`. `body` is `in.scatter`, so the fallback colour is the same as before.
- **New mask bit.** No other reader of the mask is affected: crawl and SSAO test only bits 0 and 1, and `world.wgsl` is unchanged.
- **Frames.** I looked at the lake-shore, lake-under and lake-bed goldens and the old and new renderer `water-underwater`. There is no checker in the shallows at either scale, and the upward view has no speckle.
- **Other files.** The README line, the Makefile `WATER_FRAMES` list, the `main.rs` dispatch and the clap `value_parser = FRAMES` all agree.

**A side effect of my check:** the scratch build shared the main `target/` and wrote over the oxel-demo, oxel-render and oxel-app artifacts. To be sure no baseline-shader build was left behind, I ran `cargo clean --workspace` (9.8 GiB removed, release binaries included). I then rebuilt and re-ran both tests on the real tree, which passed with the numbers above. Repository files are untouched: `git status` still shows the same 26 entries.

FINDING R1-F1 NON-BLOCKING SPEC.md:720
  Basis: spec drift. The SPEC's `debug_mask` row says "Bit 0: static geometry; bit 1: viewmodel", but the water pass now writes bit 2 (`terrain.wgsl:639`, `composite.wgsl:14`), and the composite depends on it to keep caustics off the water surface.
  Problem: a later pass that relies on the spec's bit list, or reuses bit 2, would bring back the caustic speckle on the underside without anyone noticing.
  Fix: add "bit 2: water surface" to the SPEC 7.1 table row. The owner should approve it, because it changes SPEC text.

FINDING R1-F2 NON-BLOCKING docs/plan/wp/WP-0129-water-underside-and-shallows.md:112
  Basis: the plain `make -C games/demo water-captures` in Try it is unlikely to select the RTX 4080 on this machine today. `/proc/driver/nvidia/version` reports 620.70.06, while `pacman -Q nvidia-utils` reports 620.73.04. I did not run the target, because it is not on my allowed list. The target `grep`s `run.txt` for "RTX 4080" and exits with "RTX 4080 was not selected" when it is missing.
  Problem: the command that works is only in the Handoff, so a reader who follows Try it as written would most likely get a failure until the owner reboots.
  Fix: also put the `WATER_RUNNER=...` form in Try it, noting it is needed while the kernel and userspace driver versions differ.

FINDING R1-F3 NON-BLOCKING crates/oxel-render/src/shaders/terrain.wgsl:586
  Basis: visual consistency, for W3 and W5.
  Problem: the fallback for rays that leave the canvas is `body * e_sky`, using the downward normal's irradiance. That is much darker than the far-water colour the composite fogs towards (`scatter * light`).
  - In the new renderer `water-underwater` golden, the region past the critical angle now steps from the reflected scene straight to near-black, with a hard boundary.
  - In `lake-under`, that region is green 10 to 12.

  This is not the speckle or checker that criterion 1 targets, but it is a new hard edge. The formula itself is not new: the old code already mixed towards it with distance.
  Fix: in W5, have the fallback converge on the composite's underwater in-scatter colour, so a reflected ray that runs into open water matches a direct one.

FINDING R1-F4 NON-BLOCKING games/demo/src/water_frames.rs:124
  Basis: a test gap.
  Problem: the `lake-under` camera pitches about 56° upward, so every ray past the critical angle leaves the canvas and only the fallback path is checked. At gentler upward angles the reflected rays land inside the canvas. The `lake-bed` frame's upper half shows that case: the lakebed's texels reflected back as high-contrast blocks. No test bounds noise there.
  Fix: leave this to W5's reflection tracing, as the Handoff says. A moderate-pitch underside frame should be added with that work.

ORCHESTRATOR: When W5 is planned, include the in-canvas reflection case from R1-F4 and the fallback colour from R1-F3 in its scope. As delivered, WP-0129 fixes the underside only for rays that leave the canvas.

VERDICT: PASS

## Try it

```sh
make -C games/demo water-captures
cargo test -p oxel-demo --test terrain continuous_water_frames_match_goldens -- --nocapture
cargo test -p oxel-demo --test terrain contact_foam_follows_the_visible_bend_and_lake_bank -- --nocapture
```

Open `target/water/water-captures/{384x216,768x432}/{lake-shore,lake-under,lake-bed}/shot-000000.png`.
The shore has a continuous contact band with irregular texture. The upward
view has a clean sky window and smooth scattering outside it where the
reflected view has no opaque sample. The lakebed view shows submerged terrain
and its in-canvas reflection.

## Handoff

- WP-0128's extended draw domains expose more of the underside. Both shading
  faults were already in 0.136.0: the underwater composite inferred bottom
  geometry from a positive reconstructed depth, so float rounding let surface
  pixels receive bottom caustics. The water pass now marks its pixels and the
  composite applies caustics to the opaque scene. Reflected rays behind the
  camera or outside the canvas were clamped to unrelated edge texels of the
  opaque scene, stretching lakebed texture across the underside. Invalid rays
  now use the scattering fallback. W5 still owns the full TIR and Snell's window
  look, reflection tracing and the waterline split.
- The shallow checker came from the multiplied orthogonal sines in the
  contact-foam modulation. The new modulation uses smoothly interpolated
  hashed half-metre cells, sampled at the existing snapped water texel and
  faded by the existing footprint. The 0.3 m contact calculation is unchanged.
  The phase wraps in integer cells, separately from the fractional pattern,
  to keep the texel grid stable across 32 m phase boundaries.
- On unchanged 0.137.0 the checker correlation was 0.6434 at 1x and 0.6045 at 2x.
  It is now −0.0653 and −0.0357 over 2,860 and 22,230 adjacent pairs. The
  allowed absolute correlation is 0.20. The bend and lake shoreline probes
  still find zero foam gaps over 288 and 576 columns.
- The upward fixture's blue-channel RMS noise fell from 1.055 to 0.777 at 1x
  and from 0.691 to 0.553 at 2x. The bounds are 0.92 and 0.62. Where rays leave
  the canvas outside Snell's window, green was 1–2 on both baseline captures
  and is now a smooth 10–12. The broad colour steps inside the window follow
  the existing snapped water texels. The lakebed view retains the in-canvas
  approximation to reflection.

With the current NVIDIA kernel and userspace mismatch, run the capture target
with the matching driver package from the local cache:

```sh
mkdir -p target/water/nvidia
bsdtar -xf /var/cache/pacman/pkg/nvidia-utils-620.70.06-1-x86_64.pkg.tar.zst \
  -C target/water/nvidia 'usr/lib/libGLX_nvidia.so*' 'usr/lib/libnvidia-*' usr/share/vulkan/icd.d/nvidia_icd.json
make -C games/demo water-captures TARGET_MAX=30 \
  WATER_RUNNER="env LD_LIBRARY_PATH=$PWD/target/water/nvidia/usr/lib VK_DRIVER_FILES=$PWD/target/water/nvidia/usr/share/vulkan/icd.d/nvidia_icd.json"
```
- Inspected all six RTX 4080 captures and lavapipe goldens at both scales.
  The capture target wrote `shot-000000.png` and `display-000000.png` under
  `target/water/water-captures/<resolution>/<frame>/`. It used matching NVIDIA
  620.70.06 libraries extracted from the local package cache into
  `target/water/nvidia/`, passed through `WATER_RUNNER`.
- RTX 4080 p95 at 2x with 2560×1440 presentation was 0.932 ms CPU and
  0.513 ms GPU at the shore, 0.921 and 0.240 ms looking up, and 1.024 and
  0.432 ms along the bed. The island measured 3.449 and 0.564 ms.
  `docs/performance.md` records both resolutions and water-pass costs.
- Water rotation stability passed with zero crawl within each anchor. Across
  all 58,433,272 considered pixels, including re-anchors, it measured 0.7001%
  crawl and 0.1073% shimmer.
- Added `water-lake-under-{384x216,768x432}` and
  `water-lake-bed-{384x216,768x432}`. The existing renderer `water-underwater`
  golden reflects the caustic and reflection fixes. The foam changes appear
  in renderer `water-coast` and `water-lake`, and in demo `exact-water-river`,
  `exact-water-river-flow`, `water-bend-bank` at both scales, `water-bend-above`
  at 2x, `water-lake-shore` at both scales and `island-0240`. The island replay
  matches its existing final dump. The four underwater fixture dumps compare
  byte for byte with the baseline.
