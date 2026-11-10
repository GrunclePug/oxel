---
id: WP-0038
title: Draw the same frames after a load as in a straight run
milestone: M3
lane: look
status: done
depends_on: [WP-0026]
builder: code-hard
reviewer: review
owns: [crates/oxel-render/**, crates/oxel-app/**, crates/oxel-core/src/save.rs, games/demo/**, SPEC.md, docs/stability.md]
delegate: none
mode: single
skills: []
---

## Goal
A game saved at any tick and loaded again draws the same screenshots from that tick on as a run that never stopped, as SPEC section 11 already promises, even mid-turn with the stabilizer on.

## Context
- SPEC.md:448, verbatim: "A game can save its whole simulation state at any tick to a file and load it back, continuing bit-identically (matching state dumps and screenshots from that tick onwards)." The dumps do match. The screenshots don't, because render-side state carries over between frames and a loaded run starts it fresh.
- WP-0026's review 1 (read its Review section, the ORCHESTRATOR notes) reproduced this with the anchored canvas. Indoors: tour script, `--save-at 262`, load, shot at tick 300: 25,652 pixels (30.9%) differ. Outdoors with the stabilizer on: yard loads at 194, 230 and 310 differ by 13–26%. `save_and_load_continues_bit_identically` (WP-0028) saves only at tick 300, where the anchor happens to line up again, so it passes.
- WP-0026's review 2 adds a case: the camera stood still from tick 449, yet a yard run saved at tick 521 and loaded differs by 12.9% at tick 525 and 12.7% at tick 600 with the stabilizer on, and is byte-identical with it off. So the anchor stays different for as long as the camera is still, not only while turning. WP-0026's `yard_save_and_load_draws_the_same_sky` runs only with `--stabilize off` because of this: turn it on here.
- The anchor is the known case. Find every piece of render-side state that depends on earlier frames rather than on the snapshot alone, and list them in the Handoff. WP-0026 made the sky depend only on the snapshot (its R1-F1); also check shadow-slot assignment (WP-0018/0019, nearest lights), animation sampling of distant bodies (WP-0008) and any cache keyed on time.
- The approach is yours to choose; say which and why. Three directions:
  - **(a) Save the render state.** Store it in the save as an optional, versioned render section that the runner restores. Simple, but it puts renderer state in a simulation save.
  - **(b) Derive it from the snapshot.** Make each piece a function of the snapshot alone, for example an anchor derived from the camera's history-free state. This changes the stabilizer, so measure crawl before and after (`docs/stability.md`): it must not get worse.
  - **(c) Re-derive at load.** Rebuild the state at load from what the save already holds (the camera and the tick), if that reproduces the straight run's state exactly.
- SPEC.md:448 stays as written. If no approach can meet it, block with the measurements and the options rather than weakening the sentence: changing what a save promises is the owner's decision.
- WP-0022 (rotation crawl) follows this WP and changes the re-anchor rules. Keep the mechanism general enough that WP-0022 can change theta and phi without breaking it.

## Deliverables
- Render-side state that survives a load, the inventory of such state, a SPEC update describing the mechanism, and tests.

## Steps
- [x] List every frame-to-frame render state and reproduce each mismatch.
- [x] Implement the chosen approach.
- [x] Add save/load screenshot tests at awkward ticks, indoors and outdoors.

## Acceptance criteria
1. A headless test saves mid-turn with the stabilizer on (the tour at tick 262, and a yard tick between two sky rebuilds), loads in a fresh runner, and gets screenshots byte-identical to the straight run's from the load tick to at least 60 ticks later.
2. The same test with `--stabilize off` passes too.
3. The Handoff lists every frame-to-frame render state found, with how each is now made load-safe.
4. If the stabilizer changed, `docs/stability.md` shows crawl and shimmer on every SPEC 8.5 path before and after, and none is worse.
5. Dumps unchanged; `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-render
cargo test -p oxel-app
cargo test -p oxel-demo
```

## Out of scope
- Meeting SPEC 8.6's rotation targets (WP-0022).
- Windowed save paths (`$XDG_DATA_HOME`).

## Progress log
- 2026-11-10 10:28 [runner] round 1 started for builder code-hard
- 2026-11-10 10:41 [builder claude-opus-medium] Steps 1 and 2 done, step 3 tests written: render state saved in an optional render section of the save and resumed on load; shadow instances placed relative to their light so cached faces are eye independent. Render tests pass, demo load tests passed before the tick 400 case was added. Next: SPEC text, docs, full demo test run, Try it, Handoff, verify
- 2026-11-10 10:43 [builder claude-opus-medium] Full oxel-demo test run passed with the shadow change and the tick 400 tour case: headless 5 passed including tour goldens and both new load tests. Step 1 of NEXT in the handoff is done; SPEC text, Try it, Handoff and verify remain
- 2026-11-10 10:43 [runner] builder session ran on claude-opus-medium
- 2026-11-10 10:43 [runner] builder session handed off (your context reached 180,667 tokens (the handoff point is 180,000)); round not counted; a fresh session continues from its handoff
- 2026-11-10 10:43 [runner] round 1 started for builder code-hard
- 2026-11-10 10:45 [builder claude-opus-medium] SPEC 8.8 added and 5.20 updated, citations moved to 8.8, demo app core tests pass, Try it and Handoff written; running verify
- 2026-11-10 10:45 [builder claude-opus-medium] save and load screenshot tests at awkward ticks indoors and outdoors pass
- 2026-11-10 10:48 [builder claude-opus-medium] clippy fix in resume test; rerunning verify
- 2026-11-10 10:52 [runner] builder session ran on claude-opus-medium
- 2026-11-10 10:52 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-10 11:02 [runner] reviewer session ran on claude-opus-high
- 2026-11-10 11:02 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-10 11:02)
No open ledger findings to rule on. I found nothing blocking.

**What I checked, with results:**
- **Try it:** `make build` worked, and both `oxel-demo headless` runs (with `--save-at 262` and with `--load`) exited cleanly. The save's line 73 holds `render: Some((version:1,anchor:Some(...),light_grid:[...],lit:[...],shadow_slots:[...],lods:[...],bands:[((21),0)]))`. My sandbox blocked `cmp` on `/tmp` files, so I couldn't compare the two PNGs myself. The tests below cover the same comparison, byte for byte.
- **Criteria 1 and 2:** `cargo test --release -p oxel-demo --test headless -- tour_loaded_mid_turn yard_save_and_load` gave 2 passed in 64.22 s. `cargo test --release -p oxel-render --test resume` gave 1 passed. The helper `loads_against_straight` compares every shot from the load tick to load+60, plus the final dump, with the stabilizer on and off. Saves are at tour 262 and 400 and at yard 194, 230 and 521. Each load runs in a fresh process.
- **Criterion 3 (inventory):** I went through every field of `Renderer` (`renderer.rs:537-605`).
  - `attach_state` is only read through `attached_placement`, and only tests call that.
  - `place_attached` uses this frame's poses.
  - `Stabilizer` holds only `Anchor { rot }`, so `resumed` loses nothing.
  - `sun::cascade` is a pure function of basis, eye and radius.
  - `LookPath` keeps no history.
  - The shadow caches are keyed by slot signatures, and the slots are saved.
  - `select_band` and `select_lod` (`renderer.rs:2745-2777`) are fixed points of their own output, so the claim that redrawing the saved tick changes nothing holds for them.
  - I found no frame-to-frame state missing from the list.
- **Criterion 4:** the stabilizer's logic is unchanged; only the `anchor()` and `resumed()` accessors were added (`stabilize.rs:134-144`).
- **Criterion 5:** `make lint` is clean. `make test` exited 0, with every `test result` line showing `ok` and 0 failed.
- **SPEC:** the new 8.8 matches the code: `state()`, `to_ron`, `with_render`, `render_of`, `resume`, and the warning on a version mismatch. The 5.20 sentence is unchanged, and the numbering runs 8.1–8.8 in order. The WP's Deliverables ask for this SPEC change, and `SPEC.md` is in its owns.
- **Other files:** the `Cargo.lock` change (`ron`, `serde` for oxel-render) follows from `crates/oxel-render/Cargo.toml`. `README.md` and the root `Cargo.toml` are untouched.
- **Determinism:** the new state uses `BTreeMap` and `Vec` in key order, with no `HashMap`. `round_trips_exactly` checks that floats round-trip bit for bit, negative zero included. The simulation never reads the render section, and `a_render_section_rides_along` checks that rewriting the restored simulation gives the plain save back.

FINDING R1-F1 NON-BLOCKING crates/oxel-render/src/renderer.rs:1415, 1482, 1515
  Basis: performance. A shadow caster used to share one staged instance across every light and cascade (`n.get_or_insert_with`). Now `push_instance` stages a new instance for each (caster, light) pair and each (caster, cascade) pair. That is up to `MAX_SHADOWS + CASCADES` times more instances for each shadow caster, and nothing measures what it costs per frame.
  Problem: scenes with many shadow casters write a larger instance buffer every frame. The Handoff gives no `make profile` or frame-time number for this.
  Fix: record a before/after `make profile` for the tour and the yard in the Handoff, or stage only the casters that a redrawn face draws.

FINDING R1-F2 NON-BLOCKING games/demo/tests/headless.rs:104
  Basis: test gap. Two runner paths have no test: a `render` section of another version (warn, then a fresh renderer, `headless.rs:64-70`) and `--subframes` above 1 across a load. `state.rs:108` tests the version path only at the unit level.
  Problem: nothing checks that a save with a mismatched `render` version still loads and plays, or that the subframe loop draws identical frames after a load.
  Fix: add a short headless case that edits the version in a save and checks that the run loads and the dumps match, and run one `loads_against_straight` case with `--subframes 2`.

FINDING R1-F3 NON-BLOCKING crates/oxel-core/src/save.rs:9
  Basis: the edited module-doc line now runs to about 130 characters ("…render section ([`with_render`]), which the simulation never reads. Entities are written archetype by archetype in the world's"), while the lines around it wrap near 80.
  Problem: cosmetic. The paragraph was edited but not rewrapped.
  Fix: rewrap the paragraph.

VERDICT: PASS

## Try it

```
make build
target/release/oxel-demo headless --adapter software --script games/demo/tests/scripts/tour.input.ron --ticks 322 --shots 300 --save-at 262 /tmp/wp38-save.ron --out /tmp/wp38-a
target/release/oxel-demo headless --adapter software --script games/demo/tests/scripts/tour.input.ron --load /tmp/wp38-save.ron --ticks 322 --shots 300 --out /tmp/wp38-b
cmp /tmp/wp38-a/shot-000300.png /tmp/wp38-b/shot-000300.png && echo identical
grep -c render /tmp/wp38-save.ron
```

Look for: `cmp` prints nothing and `identical` appears (before this WP the tick 300 shot differed in about 30% of its pixels); the save holds a `render` section.

## Handoff

**Approach: (a), save the render state.** (b) would mean dropping every hysteresis (anchor, light grid, lit set, shadow slots, LOD, animation band), which brings popping and flicker back. (c) cannot work: the state depends on arbitrarily long history, which the camera and tick alone do not hold. The section is optional and versioned, so the simulation never reads it and old saves still load (save `FORMAT` stays 1).

**Inventory of frame-to-frame render state (criterion 3), and how each is now load-safe:**
- Stabilizer anchor (`Stabilizer`): saved (`RenderState.anchor`, the quaternion itself), restored with `Stabilizer::resumed`.
- Light grid hysteresis (`light_state`, 1/16 m held points): saved.
- Lit set (`lit_lights`, `LIGHT_HOLD`): saved.
- Shadow slot assignment (`shadow_slots`, `SHADOW_HOLD`, WP-0018/0019): saved.
- Model LOD (`lod_state`, `LOD_HYSTERESIS`): saved.
- Animation sampling band of distant bodies (`PoseCache.band`, `BAND_HYSTERESIS`, WP-0008): saved as `bands`, consulted by `resumed_bands` until the first frame rebuilds the pose cache.
- `PoseCache` joints and shadow levels: pure caches; rebuilt contents are identical.
- `attach_state`, `last`: written fresh each frame, never read back by render.
- Sky and atmosphere: already a function of the snapshot (WP-0026 R1-F1).
- Shadow face and sun cascade caches: their contents used to depend on the eye at the frame that drew them (eye-relative f32 rounding in shadow.wgsl). Casters are now placed relative to the light or cascade centre (`shadow_instance`, `rel_from_model`), so cached contents are eye independent. Cascade centre depends only on cell and basis.
- Re-drawing the save tick from saved state is idempotent: each held choice is a fixed point of its hysteresis.

**Baseline on unchanged code** (exact pixel diffs, 0 tolerance, of 82,944 px): stabilizer off, every case identical. Stabilizer on: tour load 262 differs at tick 262 by 75,803 px, 263 by 75,841, 300 by 67,298, 320 by 73,171; yard load 194: tick 194 49,769, tick 250 51,716; yard load 230: tick 230 49,111, tick 290 55,167; yard load 521: tick 521 52,180, tick 581 50,217. After the change all are byte-identical.

**Tests (criteria 1, 2):** `games/demo/tests/headless.rs`: `tour_loaded_mid_turn_draws_the_same_frames` (saves at 262 and 400) and `yard_save_and_load_draws_the_same_sky` (saves at 194, 230, 521; replaces the stabilize-off-only version), each with `--stabilize on` and `off`, comparing every shot from the load tick to +60 byte for byte plus the final dump. They fail on the old code (baseline above). `crates/oxel-render/tests/resume.rs`: 12 shadowed lights at a far origin, walking and turning with the stabilizer on, resumed through RON at frames 17, 41, 63; asserts identical images and `state()` for 12 frames, and that a fresh renderer differs. Unit tests in `state.rs` and `save.rs` (`a_render_section_rides_along`).

**Criterion 4:** the stabilizer's logic is unchanged (only an accessor and a constructor added), so `docs/stability.md` needs no new numbers. The shadow change moves caster placement only by f32 rounding; `tour_matches_goldens` and all oxel-render goldens pass. The `static_pipeline_is_unchanged` hash was re-pinned because shadow.wgsl changed.

**Criterion 5:** dumps unchanged (`save_and_load_continues_bit_identically` and the dump checks pass). Tests run: `cargo test --release -p oxel-demo` (all ok, headless 5 passed), `cargo test -p oxel-app -p oxel-core` (all ok), `cargo test --release -p oxel-render` (all ok).

**SPEC:** new 8.8 "Frame-to-frame state and saves" (inventory, mechanism, generality for WP-0022); 5.20's format bullet names the optional `render` section. SPEC.md:460 unchanged. Code citations point to 8.8.

**For WP-0022:** `RenderState` stores the anchor rotation, not the rule, so theta, phi and the re-anchor rules can change freely; bump `oxel_render::state::VERSION` only when fields change. A save with another version loads with a warning and a fresh renderer.

Windowed app does not save (out of scope).
