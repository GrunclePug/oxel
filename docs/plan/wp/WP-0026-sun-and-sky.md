---
id: WP-0026
title: Light the outdoors with a sun, a physical sky and cascaded shadows
milestone: M3
lane: look
status: done
depends_on: [WP-0035]
builder: code-hard
reviewer: review
owns: [crates/oxel-render/**, crates/oxel-core/src/snapshot.rs, crates/oxel-asset/**, crates/oxel-tool/**, games/demo/**, SPEC.md, docs/look.md, docs/look/**, docs/stability.md, docs/stability/**, docs/performance.md]
delegate: none
mode: single
skills: []
---

## Goal
Outdoor scenes have a sun and a sky: a directional light with soft cascaded shadows reaching a few hundred metres, a physically based sky and aerial perspective that change with time of day (dawn, noon, dusk, night with moonlight), and sky light filling the shade, so open-world landscapes look like day, not a dark room.

## Context
- Oxel targets open worlds now (towns, mountains, forests, water). Lighting today is point lights in rooms (SPEC 7.5, cube shadows, 8 lights) plus the look path's ambient (WP-0020, WP-0021).
- **Sun:** a directional light in the snapshot (the simulation owns time of day, so it's in the dump and replays; rendering never feeds back). Cascaded shadow maps (e.g. 3-4 cascades out to ~300 m), stabilized so shadow texels don't swim: snap each cascade's projection to its texel grid and keep cascade radii fixed (the standard bounding-sphere method), soft filtering (PCF or PCSS-lite) evaluated at the texel-snapped position like the point-light shadows (SPEC 7.5 and 7.6). Parallax self-shadowing (WP-0023) takes the sun too.
- **Sky:** a physically based atmosphere (Rayleigh + Mie + ozone; e.g. Hillaire 2020's transmittance and multiple-scattering LUTs, or a precomputed Bruneton-style table built on the CPU at startup), drawn behind everything, with a sun disc, stars and a moon at night. Aerial perspective: distant terrain fades into the sky's colour by its optical depth, combined with WP-0020's height fog.
- **Sky light:** diffuse ambient from the sky (spherical harmonics or a small irradiance cube, recomputed when the sun moves enough), shadowed by SSAO; specular from a sky reflection probe for metals and wet stone.
- **Exposure:** day and night differ by orders of magnitude; an exposure from time of day (not auto-exposure from the last frame: no temporal effects) keeps both readable.
- A test scene in the demo with open ground, a few boulders, columns and a crate under the sun, and a time-of-day sweep sheet (dawn, morning, noon, dusk, night) in `docs/look/`. Terrain isn't rendered yet (later WP); a big textured ground plane is enough.
- Stability: cascade texel snapping must keep rotation crawl within SPEC 8.6 (measure on a sunlit scene).
- Indoor scenes keep working (no sun: the gallery's goldens unchanged unless the shading change is intended; say).

## Deliverables
- Sun in the snapshot with time of day; cascaded soft shadows; sky and aerial perspective; sky light; SPEC 5.7, 7, 9 (scene settings) updated; demo outdoor scene; sweep sheet; crawl and cost.

## Steps
- [x] Sun and time of day in the snapshot and scene format; cascades with snapping.
- [x] Sky LUTs, aerial perspective, sky light, exposure.
- [x] Demo scene, sheets, crawl and cost, SPEC.

## Acceptance criteria
1. The time-of-day sheet shows a blue noon sky, warm low sun at dawn and dusk with long shadows, and a dark blue moonlit night where shapes still read (described in the Handoff).
2. A unit test checks cascade projection snapping: moving the camera by less than a texel leaves the projection unchanged; by one texel it moves by exactly one.
3. Shadows from a column reach the ground at the expected place for a given sun direction (test against hand-computed geometry, or a golden).
4. The sunlit yard's rotation crawl and shimmer are measured and recorded in `docs/stability.md` beside the hall's (orchestrator, review 1: meeting SPEC 8.6's rotation targets under the physically based path is WP-0022's job, which follows this WP and now covers the yard too; do not tune for it here); cost on lavapipe and RTX 4080 in the Handoff; headless budget holds.
5. Dumps carry time of day and replay exactly; `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-render
cargo test -p oxel-core
```

## Out of scope
- Clouds and weather, terrain rendering, water, volumetric light shafts (later WPs).

## Progress log
- 2026-11-10 09:05 [runner] round 1 started for builder code-hard
- 2026-11-10 09:10 [builder claude-opus-medium] Surveyed renderer, shadows, composite, snapshot, scene format, demo, crawl tool; design settled (see handoff); no code edits yet; next: implement core Sky type and scene sky format
- 2026-11-10 09:11 [runner] builder session ran on claude-opus-medium
- 2026-11-10 09:11 [runner] builder session handed off (your context reached 193,212 tokens (the handoff point is 180,000)); round not counted; a fresh session continues from its handoff
- 2026-11-10 09:11 [runner] round 1 started for builder code-hard
- 2026-11-10 09:20 [builder claude-opus-medium] Scene sky format, Sky in the snapshot (sun, moon, pole), CPU atmosphere tables (sky.rs) and snapped cascades (sun.rs, AC2 test) done; next: sun cascade pass in shadow.rs, frame and shader wiring
- 2026-11-10 09:25 [builder claude-opus-medium] Sun cascade pass in shadow.rs (SunCascade, render_cascades, sun texture array) and look.rs sky plumbing (GpuShade SH, GpuComp sky fields, sky texture, write_sky) done and compiling; renderer.rs passes no sky yet; next: renderer wiring, world.wgsl and composite.wgsl sun and sky code
- 2026-11-10 09:25 [runner] builder session ran on claude-opus-medium
- 2026-11-10 09:25 [runner] builder session handed off (your context reached 183,692 tokens (the handoff point is 180,000)); round not counted; a fresh session continues from its handoff
- 2026-11-10 09:25 [runner] round 1 started for builder code-hard
- 2026-11-10 09:31 [builder claude-opus-medium] Renderer wiring done: held sky (one game minute steps), sun cascades with static and skinned casters, world bindings 9 and 10, world.wgsl sun term and sky light, composite sky, discs, stars, aerial perspective; indoor goldens unchanged, shader hashes repinned; next: demo meadow scene and clock
- 2026-11-10 09:34 [builder claude-opus-medium] Demo yard scene (scene/meadow.ron, chunk 16,0,0) with Travel T and Hasten H, Clock resource dumped only once visited, DemoSave clock; outdoor exposure now from the sky alone; demo compiles; next: oxel sky tool command for sheet, crawl and cost, AC3 test, docs and SPEC
- 2026-11-10 09:34 [runner] builder session ran on claude-opus-medium
- 2026-11-10 09:34 [runner] builder session handed off (your context reached 180,532 tokens (the handoff point is 180,000)); round not counted; a fresh session continues from its handoff
- 2026-11-10 09:34 [runner] round 1 started for builder code-hard
- 2026-11-10 09:47 [builder claude-opus-medium] Demo clock test (AC5), oxel sky tool (sweep sheet docs/look/sky.png, crawl with raw and surface baselines, GPU times cached and redrawn), AC3 column shadow test, threaded sky-view table, SPEC 5.7 5.12 7 9.7, docs look stability performance, README keys; next: make test result then wpo verify
- 2026-11-10 09:52 [builder claude-opus-medium] make lint and make test pass; all steps and criteria done; running wpo verify
- 2026-11-10 09:53 [runner] builder session ran on claude-opus-medium
- 2026-11-10 09:53 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-10 10:06 [runner] reviewer session ran on claude-opus-high
- 2026-11-10 10:06 [runner] review 1 requested changes: R1-F1, R1-F2
- 2026-11-10 10:06 [runner] round 2 started for builder code-hard
- 2026-11-10 10:06 [runner] continuing builder session 89b58454-4fec-40fb-8d89-ef882d74c5a4 on claude-opus-medium (177,506 tokens of context)
- 2026-11-10 10:06 [builder claude-opus-medium] Round 2: read review; no edits yet; R1-F1 fix designed (quantize drawn sky to whole game minutes so it depends on the snapshot alone); handing off
- 2026-11-10 10:07 [builder claude-opus-medium] R1-F2 vetoed (contradicts-wp, revised AC4); R1-F1 still to fix per handoff plan
- 2026-11-10 10:07 [runner] builder session ran on claude-opus-medium
- 2026-11-10 10:07 [runner] builder session handed off (your context reached 182,639 tokens (the handoff point is 180,000)); round not counted; a fresh session continues from its handoff
- 2026-11-10 10:07 [runner] round 2 started for builder code-hard
- 2026-11-10 10:11 [builder claude-opus-medium] Round 2: R1-F1 fixed (Sky::at rounds to whole minutes, renderer caches sky by equality, yard save and load screenshot test passes); R1-F3 cascade depth check in world.wgsl, hash repinned, sheet re-rendered; R1-F4 F5 doc fixes; next: re-measure yard crawl, then wpo verify
- 2026-11-10 10:11 [builder claude-opus-medium] Yard crawl re-measured after the cascade depth check: identical numbers; docs and handoff updated; running wpo verify
- 2026-11-10 10:12 [runner] builder session ran on claude-opus-medium
- 2026-11-10 10:12 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-10 10:17 [runner] reviewer session ran on claude-opus-high
- 2026-11-10 10:17 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-10 10:06)
RULINGs: none. The ledger had no open findings.

FINDING R1-F1 BLOCKING crates/oxel-render/src/renderer.rs:621
  Basis: I reproduced the defect on the real code path. It breaks SPEC.md:460, verbatim: "A game can save its whole simulation state at any tick to a file and load it back, continuing bit-identically (matching state dumps and screenshots from that tick onwards)."
  Problem: `sky_holds` and `update_sky` (renderer.rs:983) keep the last sky they drew until the clock moves `SKY_STEP` past it. So which sky gets drawn depends on the frame where this renderer first saw a sky, not on the snapshot alone. A run loaded mid-yard rebuilds its sky on a different 60-tick cycle from a straight run, so its screenshots differ even though the dumps match. Commands, with the yard script and `--adapter software`:
  - Stabilizer off, straight run of 440 ticks vs. a run loaded from `--save-at N`, comparing `shot-000440.png` with `oxel diff`:
    - N = 230: 58 pixels differ by more than 8.
    - N = 250: 72 pixels differ.
    - N = 189, 190, 191, 192, 193: the shots differ (`cmp`).
    - N = 194, the rebuild tick: byte-identical.
  - Stabilizer on, loaded at tick 12 (just after Travel, before any turn): 131 pixels differ at tick 194 (0.158%, over the 0.1% tolerance) and 144 at tick 200.
  - Every dump matched (`cmp state-000440.ron`: same).
  - Indoors the existing `save_and_load_continues_bit_identically` passes. No test covers outdoors.
  Fix: make the drawn sky depend only on the snapshot. For example, quantize the hour to whole game minutes (`floor(hour * 60) / 60`) before calling `Sky::at`, either in the game or through a `Sky` field the renderer caches on by equality. Then add a headless yard save/load screenshot test like the tour's.

FINDING R1-F2 BLOCKING docs/stability.md:201
  Basis: AC4, verbatim: "SPEC 8.6 rotation targets hold on the sunlit scene". SPEC 8.6, verbatim: "Rotation paths overall: shimmer | at most 10% of `raw`; at most 0.16%".
  Problem: The builder's own measurement on the sunlit noon turn is 0.596% shimmer, so the absolute target is missed, and the Handoff and docs say so. It is also above the 0.52% regression guard that `crates/oxel-tool/tests/crawl.rs:84` set for the hall after the physically based path. So the yard is worse than the hall's accepted state, not just "as in the hall". AC4 is not met as written.
  Fix: Bring rotation shimmer on the yard down to the target. If that isn't feasible, set status blocked and ask for a decision on the target (see the orchestrator note).

FINDING R1-F3 NON-BLOCKING crates/oxel-render/src/shaders/world.wgsl:273
  Basis: correctness of the sun's shadows under a low sun (dawn and dusk, which AC1 shows). I did not reproduce this: the fixed views in `oxel sky` look away from the affected direction.
  Problem: The world shader picks a cascade by its across/up extent only (`max(|lq.x|, |lq.y|) < 0.92 r`). But the cascade's casters are culled at `q.z <= r` (sun.rs:85) and clipped at depth `r`. With the sun 5 degrees up, ground up to about 7.36 / sin 5° ≈ 84 m down-sun of the eye falls inside the 8 m cascade's square. Casters more than about 8 m along the light are never drawn into that cascade, so shadows of objects down-sun of the player go missing in that band.
  Fix: Select a cascade only when the receiver's `lq.z` is also inside the depth range its casters cover (for example `lq.z <= k.w`). Alternatively, extend `reaches` and the projection's far depth to cover the receivers the square selects.

FINDING R1-F4 NON-BLOCKING docs/performance.md:68
  Basis: a claim in a changed doc that doesn't match the code.
  Problem: The doc says the sky is rebuilt "every tick under Hasten", and the Handoff repeats it. Hasten moves the clock 0.5 h/s, which is 1/120 h, half a game minute, per tick. `SKY_STEP` is 1/60 h, so the sky rebuilds every second tick at most. The p95 conclusion still holds: 75 rebuilds in 600 frames.
  Fix: Say "every other tick".

FINDING R1-F5 NON-BLOCKING crates/oxel-render/src/sky.rs:88
  Basis: the doc comment points at a function that doesn't exist.
  Problem: It says `view_uv` "Matches `sky_uv` in world.wgsl and composite.wgsl", but the shader function is `sky_radiance`.
  Fix: Rename the reference.

ORCHESTRATOR: If the 0.16% rotation-shimmer ceiling in SPEC 8.6 can't be met under the physically based path (the hall measures 0.434% and the look chamber up to 1.95%), the user needs to decide whether to change SPEC 8.6 or AC4. The builder can't make that change.

ORCHESTRATOR: There is a separate problem that predates this WP. The anchored canvas keeps its anchor between frames, so a save made mid-turn reloads to a different picture, which breaks SPEC.md:460. Indoors: tour script, `--save-at 262`, load, shot at tick 300 gives 25,652 pixels (30.9%) differing. With the stabilizer on, the yard loads at 194, 230 and 310 differ by 13–26% for the same reason. The existing test saves only at tick 300, where the two runs happen to line up again. This needs its own WP.

Nothing found:
- **AC1:** the sheet shows a blue noon, warm low sun with long shadows at dawn and dusk, and a readable navy moonlit night.
- **AC2:** the snapping test checks the cell, the centre and the projection.
- **AC3:** the column test checks against hand-computed geometry.
- **AC5:** the clock test passed when I ran it, and dumps match after a load.
- **Sun positions:** the elevations in docs/look.md (5, 28, 54, 5 and −33 degrees) match `Sky::at`.
- **Spec and docs:** the SPEC exposure formula, cascade sizes and bias text match the code. README and Cargo.lock are in scope, and the Try it commands exist and do what they say.
- **Commands:** `make lint` passes. `make build` passes.

I wrote scratch output only under `target/rv-*`.

VERDICT: CHANGES_REQUESTED
### Review 2, round 2 (claude-opus-high for review, 2026-11-10 10:17)
No new problems turned up: both open findings are settled and the verdict is PASS. The remaining issue predates this WP: a save loaded with the stabilizer on still differs by about 13%. It's already flagged for the orchestrator.

RULING R1-F1 RESOLVED: The drawn sky now depends only on the snapshot.
- **The fix:** `Sky::at` rounds the hour to the nearest whole game minute (`crates/oxel-core/src/snapshot.rs:299`). The renderer caches the sky by equality with the snapshot's `Sky` (`crates/oxel-render/src/renderer.rs:971-996`), and `sky_holds` and `SKY_STEP` are gone, with no references left outside the WP plans.
- **Review 1's case:** stabilizer on, loaded at tick 12. Review 1 measured 131 differing pixels at tick 194. The loaded run's shots at ticks 194, 200 and 440 are now byte-identical to the straight run's (`cmp`).
- **Hasten:** with the stabilizer off, I saved at ticks 455 and 521, where the sky rebuilds every other tick. The loaded runs' shots at 525, 560 and 600 match byte for byte.
- **Tests:** `yard_save_and_load_draws_the_same_sky` passes (27 s in release), and so does `snapshot::tests::sky_steps_by_whole_minutes`.

RULING R1-F2 VETO-ACCEPTED: The finding quoted the old AC4. The WP file's AC4 now reads: "The sunlit yard's rotation crawl and shimmer are measured and recorded in `docs/stability.md` beside the hall's (orchestrator, review 1: meeting SPEC 8.6's rotation targets under the physically based path is WP-0022's job … do not tune for it here)". Those numbers are in `docs/stability.md:187-204` beside the hall's tables, and I re-checked the derived figures:
- shimmer 0.596 / 93.14 = 0.64% of raw
- crawl 1.493 / 93.77 = 1.59% of raw
- against surface-stable shading: 8.9% of its crawl and 11.3% of its shimmer

That is the right `contradicts-wp` veto.

No new findings. What I checked:
- **R1-F3:** `world.wgsl:275` now picks a cascade only for receivers within `lq.z < 0.92 r`. Casters are kept up to `q.z <= r` (`sun.rs:85`) and the depth runs from −400 m to +r (`sun.rs:91-101`), so every selected receiver has its casters in that cascade. Nothing in reach of a receiver is left out.
- **Sheet:** a fresh `target/release/oxel sky --adapter software --out target/rv2-sky` gives a `sky.png` byte-identical to the committed `docs/look/sky.png`. AC1 still holds on the image:
  - noon has a blue sky;
  - dawn and dusk have a warm low sun and long shadows;
  - night is navy with stars, and the shapes still read.
- **Round 2 doc wording:** these claims match the code and arithmetic.
  - `docs/performance.md:68` says "every other tick under Hasten".
  - `docs/look.md:215` says "once a real second, a quarter degree". At a 24-minute day that is one game minute per real second, which is 0.25° of hour angle.
  - `SPEC.md:284` and `SPEC.md:562` describe the minute rounding and the cache by equality.
  - The doc comments at `sky.rs:88` and `sky.rs:430` now name `sky_radiance`, which exists in `composite.wgsl:75`.
- **Commands:** `make build` passes, `make lint` passes, `cargo test --release -p oxel-render --test sun` passes, and `cargo test -p oxel-core sky` passes. `oxel sky --help` shows the `--out`, `--adapter` and `--times` options that Try it uses.
- **README and Cargo.lock:** `Cargo.lock` is unchanged. `README.md` changes only for the WP's keys, feature and command.
- **Determinism:** the simulation side only adds `libm::round`. The threaded sky table is render-only, and repeated runs gave byte-identical output.

ORCHESTRATOR: Here is one more data point for review 1's note on the anchored canvas's kept anchor, which needs its own WP. With the stabilizer on, a yard run saved at tick 521 and loaded differs from the straight run by 10,556 of 82,944 pixels (12.7%) at tick 600, and by 12.9% at 525. That happens even though the camera has stood still since tick 449. With the stabilizer off, the same load is byte-identical, so the sky isn't the cause. Because of this, `yard_save_and_load_draws_the_same_sky` runs only with `--stabilize off`.

I wrote scratch output only under `target/rv2-*`.

VERDICT: PASS

## Try it

```
make build
target/release/oxel-demo play
# Press T: you are in the yard outdoors at 9:30 under a blue morning sky, the columns casting
# soft shadows. Hold H to run the clock (half a game hour a second): shadows swing and lengthen,
# the sky warms at dusk, then night falls dark blue with stars and moon shadows and the lamp
# post's warm pool. Press T again to go back to the gallery (unchanged, no sky).
target/release/oxel sky --adapter software --out target/sky
# target/sky/sky.png: the yard at dawn, morning, noon, dusk and night from two views
# (the committed copy is docs/look/sky.png); report.txt has the sun elevation per hour.
target/release/oxel sky --adapter auto --times --out target/sky-gpu
# GPU times on the real GPU, cached and with every cascade redrawn.
```

## Handoff

**What was built.** A time of day the simulation owns (`Sky` in `Environment`, `Sky::at(hour, &SkyData)` from the scene's latitude, declination and north; the demo's `Clock` resource in dumps and saves once the yard is visited). A CPU Hillaire-style atmosphere (`crates/oxel-render/src/sky.rs`: transmittance and multiple-scattering tables per haze; a 64x32 sky-view table, order-2 SH irradiance, key light colour and an exposure from the hour when the sky changes; the view table's rows are now split across scoped threads, byte-identical output). Four eye-centred, texel-snapped sun cascades (8/24/80/300 m, 512 texels; `sun.rs`, `shadow.rs`), cached by signature, with PCSS in `world.wgsl`; the key light is the moon by night. Sky light (SH diffuse plus mirror lookup), composite sky with sun and moon discs and stars, aerial perspective before height fog. `Sky::at` rounds the hour to whole game minutes and the renderer rebuilds the sky only when the snapshot's `Sky` changes, so shadows step instead of creeping and the picture depends on the snapshot alone. The demo's yard (`scene/meadow.ron`, key T; H hastens). `oxel sky` renders the sweep sheet, the crawl turns (anchored-3, surface, raw) and GPU times. SPEC 5.7, 5.12, 7.1, 7.5, 7.6, 7.8, 9.7 updated; docs/look.md, docs/stability.md and docs/performance.md have sections; README has the keys, actions, feature and command.

**AC1, the sheet** (`docs/look/sky.png`, two views, columns dawn 5.8 h / morning 8 h / noon 12.5 h / dusk 18.2 h / night 23 h): noon has a deep blue zenith paling to a hazy horizon with short shadows under the columns; dawn and dusk have the sun 5 degrees up, an orange horizon under a pale blue top, paving lit gold and column shadows tens of metres long (the low view at dawn looks into the sun disc); night is a navy sky with stars, the ground and columns cold blue-grey under the moon with moon shadows from the columns and the woman, and the lamp post's warm pool; every shape reads.

**AC2:** `sun::tests::cascades_snap_to_whole_texels` (less than a texel: projection unchanged; one texel: moves by exactly one).

**AC3:** `crates/oxel-render/tests/sun.rs`: a 4 m column under a sun at 35 and 50 degrees in the west; the hand-computed tip `4 / tan(e)` m east. Points halfway out and 0.4 m short of the tip must be below two thirds of the darkest of three lit points (0.4 m past the tip, 1.2 m beside the shadow, and on the sun's side); measured 248 against 485 at 35 degrees. A flipped or misplaced shadow fails it. It also checks 4 cascade redraws on the first frame and 0 on an identical second frame.

**AC4:** sunlit noon turn, lavapipe: anchored-3 yaw-slow 0.541 / 0.228, yaw-medium 3.451 / 1.355 (crawl % / shimmer %), 0 crawling frames without a re-anchor, 0 cascade redraws while turning. Both turns: 1.49% crawl (1.6% of raw, under the 1.6% bound), shimmer 0.596% (0.64% of raw, under the 10%-of-raw target). Recorded in docs/stability.md beside the hall's, as the revised AC4 asks (re-measured identical in round 2); the SPEC 8.6 targets are WP-0022's. The absolute 0.16% shimmer ceiling is missed, as it already is in the hall (0.434%) and the look chamber since the physically based path (docs/stability.md explains it). Cost: lavapipe 7.4 ms cached / 13.3 ms with all four cascades redrawn; RTX 4080 0.49 / 0.74 ms. Headless yard script on lavapipe: 26.1 ms mean CPU frame (budget 40). The RTX 4080 headless run has every GPU pass inside budget. Prepare's p95 (1.5 ms) is over its 0.5 ms budget only because Hasten rebuilds the sky every other tick (about 1.1 ms each); in normal play that's once a real second. Recorded in docs/performance.md.

**AC5:** `the_yard_clock_runs_dumps_and_saves` (demo lib test): Travel starts the clock at the scene's 9.5 h, it advances exactly 24/(24*60) h per real second, Hasten adds 0.5 h per second, the dump has `Clock`, a save and load gives the same dump, both continue to identical dumps, and going back indoors drops the sky. The yard script rendered twice (before and after the threading change) gave byte-identical shots and dump. The pinned palette dump and the tour goldens are unchanged (nothing new appears before Travel). `make lint` and `make test` passed (every suite ok, 0 failed).

**Indoor scenes:** unchanged. Every indoor golden passes as before. `static_pipeline_is_unchanged` was re-pinned (the world shader gained the sun and sky code, inactive without a sky; the shadow pipeline gained the cascade path), with a comment saying why.

**Round 2.** R1-F1 fixed: the held sky (`sky_holds`, `SKY_STEP`) is gone; `Sky::at` rounds the hour to the nearest minute (`snapshot::tests::sky_steps_by_whole_minutes`) and `update_sky` caches by equality. `yard_save_and_load_draws_the_same_sky` (games/demo/tests/headless.rs) saves the yard at 191 and 230 (off the minute steps, mid-run and mid-turn), loads in fresh processes and matches the straight run's shots at 300 and 440 and dump at 440 byte for byte; it runs with `--stabilize off` because the anchored canvas's kept anchor makes mid-turn loads differ anyway (the orchestrator's separate note). R1-F2 vetoed (contradicts-wp: AC4 now asks only to measure and record). R1-F3: the world shader picks a cascade only for receivers with `lq.z < 0.92 r`, inside the depth its casters cover, so a low sun's far down-sun ground falls through to a deeper cascade (shader hash re-pinned; the sheet changed in 891 of 858,880 pixels, re-rendered and committed; indoor goldens unaffected, no sky). R1-F4 and R1-F5 reworded.

**Notes for review.** Outdoors the tone map's exposure comes from the sky alone and replaces `Look.exposure` (SPEC 7.8), so the demo's indoor exposure 6 doesn't blow out the yard. The moon is lit at 0.004 of the sun (an artistic choice, documented). `Look.aerial` defaults to 12 times the physical extinction.
