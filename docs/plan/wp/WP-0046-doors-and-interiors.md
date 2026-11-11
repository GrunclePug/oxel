---
id: WP-0046
title: Add doors and interior spaces with separate environments
milestone: M4
lane: life
status: done
depends_on: [WP-0032, WP-0045]
builder: code-hard
reviewer: review
owns: [crates/oxel-core/src/door.rs, crates/oxel-core/src/interior.rs, crates/oxel-core/src/lib.rs, crates/oxel-core/tests/**, crates/oxel-physics/**, crates/oxel-nav/**, crates/oxel-render/**, SPEC.md, games/demo/**, crates/oxel-core/src/snapshot.rs]
delegate: none
mode: single
skills: []
---

## Goal
Provide door entities that open and close (affecting collision, navmesh connectivity, and saves) and interior spaces (cells or streamed rooms) entered through doors, featuring distinct localized lighting, fog, and environmental parameters.

## Context
- Builds on WP-0028/0045 (saving), WP-0032 (`oxel-nav` navmeshes), and rendering passes.
- **Doors**:
  - `Door` component: `state` (`Closed`, `Opening`, `Open`, `Closing`), `hinge` (axis and angle), `swing_speed`, `auto_close` timer.
  - Physics: Door has a kinematic collider that swings with the door angle; closed door blocks characters; open door allows passage.
  - Navmesh integration: Doors act as dynamic off-mesh connections or enabled/disabled navmesh links (from WP-0032). When closed, link is blocked; when open, link is traversable for NPC pathfinding.
  - Interaction: Action button (E) triggers toggle when player is within interaction range.
  - Determinism & Saves: Door angle and state are fully serialized in saves and dumps.
- **Interiors**:
  - Interior spaces: A building interior can be a seamless streamed volume within the chunk or an isolated realm/cell entered via a load/transition volume.
  - Localized environment: An interior space specifies an `EnvironmentOverride`: indoor ambient lighting, indoor fog (`start`, `end`, `color`), disabling exterior sky/sun lighting (`Environment.sky = None`), and custom exposure scale.
  - Smooth transition: As the player crosses the doorway threshold, environment parameters smoothly interpolate over a short threshold distance or fade transition.

## Deliverables
- `Door` component, kinematic physics swinging, and interaction in `oxel-core` and `oxel-physics`.
- Dynamic navmesh connection toggling in `oxel-nav`.
- `InteriorSpace` component and environmental transition system.
- Demo scene with a building, operable front door, and distinct interior lighting.
- Deterministic state dump and headless screenshot tests.
- SPEC updates.

## Steps
- [x] Implement `Door` component, kinematic hinge rotation, and interaction logic.
- [x] Connect door open/closed state to `oxel-nav` dynamic path connectivity.
- [x] Implement `Interior` volume triggers with environment overrides (ambient, fog, sky exclusion).
- [x] Add door and interior state to serialization registry (save/load) and dumps.
- [x] Build demo house with door and interior; verify with automated tests.

## Acceptance criteria
1. Interacting with a door smoothly swings it between open and closed positions.
2. A closed door halts player movement and prevents navmesh paths from traversing the doorway; an open door allows pathfinding and walking through.
3. Entering an interior space switches lighting from outdoor sun/sky to indoor ambient and localized point lights without visual artifacts.
4. Saving while a door is halfway open restores the exact door angle and state upon loading.
5. Dumps record door state and interior occupancy; `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-core
cargo test -p oxel-physics
cargo test -p oxel-nav
cargo test -p oxel-demo
```

## Out of scope
- Locked doors requiring keys/lockpicking (game-specific logic, built on top of door state).

## Progress log
- 2026-11-10 18:08 [runner] round 1 started for builder code-hard
- 2026-11-10 18:17 [builder claude-opus-medium] Door component (oxel-core door.rs) with eased swing, toggle, auto-close and nearest-door lookup; physics leaf collider that swings and holds when a character is in the way; tests pass. Next: nav link toggling
- 2026-11-10 18:17 [builder claude-opus-medium] NavMesh link enable/disable, OffMeshLink::through_door and NavMesh::sync_door with a house test (closed blocks, open passes). Next: interiors
- 2026-11-10 18:19 [builder claude-opus-medium] Interior module (oxel-core interior.rs) with doorway blend, Indoors::at, environment mixing and light scale; tests pass. Village scene and door model written but not yet wired into the demo or built. Next: demo village.rs integration
- 2026-11-10 18:20 [runner] builder session ran on claude-opus-medium
- 2026-11-10 18:20 [runner] builder session handed off (your context reached 187,449 tokens (the handoff point is 180,000)); round not counted; a fresh session continues from its handoff
- 2026-11-10 18:20 [runner] round 1 started for builder code-hard
- 2026-11-10 18:41 [builder claude-opus-medium] Demo village (village.rs, Visit G, Use E) with door, cottage interior, threshold environment, save and dump; core save test; headless village goldens and mid-swing load; SPEC 5.22 and README. All demo tests and clippy pass
- 2026-11-10 18:41 [builder claude-opus-medium] Door and interior in save registry and dumps
- 2026-11-10 18:41 [builder claude-opus-medium] Demo house verified by unit, integration and headless golden tests
- 2026-11-10 18:49 [runner] builder session ran on claude-opus-medium
- 2026-11-10 18:49 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-10 19:08 [runner] reviewer session ran on claude-opus-high
- 2026-11-10 19:08 [runner] review 1 requested changes: R1-F1
- 2026-11-10 19:08 [runner] round 2 started for builder code-hard
- 2026-11-10 19:08 [runner] continuing builder session eca65769-c1db-43a9-81bc-19710d4f87ec on claude-opus-medium (159,074 tokens of context)
- 2026-11-10 19:10 [builder claude-opus-medium] Round 2: designed fix for R1-F1 (continuous sky fade via Sky.daylight and renderer exposure blend); no edits made yet; handing off
- 2026-11-10 19:10 [runner] builder session ran on claude-opus-medium
- 2026-11-10 19:10 [runner] builder session handed off (your context reached 183,154 tokens (the handoff point is 180,000)); round not counted; a fresh session continues from its handoff
- 2026-11-10 19:10 [runner] round 2 started for builder code-hard
- 2026-11-10 19:21 [builder claude-opus-medium] Round 2: R1-F1 fixed with Sky.daylight fade and renderer exposure blend, new crossing test, village goldens re-blessed, SPEC 5.22 updated
- 2026-11-10 19:28 [runner] builder session ran on claude-opus-medium
- 2026-11-10 19:28 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-10 19:35 [runner] reviewer session ran on claude-opus-high
- 2026-11-10 19:35 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-10 19:08)
The change is not ready: one blocking finding, because the lighting switch at the cottage's doorway is a one-frame cut. `make lint` is clean and `make test` passed.

**What I ran**
- **`make lint`**: clean.
- **`make test`**: passed. I captured only the last 60 lines of output, and the exit code I saw is the pipe's, not make's. The doc tests ran, and make only reaches them after `cargo test --workspace --all-targets` succeeds.
- **`Cargo.lock`**: unchanged.
- **`README.md`**: the only changes are the new G and E keys and the new `Visit` and `Use` actions, which is within the rule.
- **Try it**: the headless command exists and runs. I ran it with the debug binary, the same flags and extra `--dumps` and `--shots`; the release binary wasn't built.
- **SPEC 5.22 against the code**: I checked each claim and found them accurate. The swing never turns more than 1.5 times its average step in a tick. `step_door` holds the leaf back with the 2 cm clearance. The planner skips disabled links (`mesh.rs` `steps`). The door leaves move with `recenter`.

**Where I found nothing**
- The door swing, toggle, auto-close and nearest-door code.
- The physics leaf hold-back, and the nav link enable/disable (`enabled` is always pushed alongside `links`, so the index is safe).
- Saves and dumps: door leaves are rebuilt in key order on load, and `Indoors` is recomputed at load.
- Visit and Travel ordering, determinism, and the `Indoors` tie-break.

FINDING R1-F1 BLOCKING crates/oxel-core/src/interior.rs:189
  Basis: Acceptance criterion 3, "Entering an interior space switches lighting from outdoor sun/sky to indoor ambient and localized point lights without visual artifacts." The WP's Context asks for the same: "Smooth transition: As the player crosses the doorway threshold, environment parameters smoothly interpolate over a short threshold distance or fade transition." I reproduced it on the real path: `target/debug/oxel-demo headless --adapter software --script games/demo/tests/scripts/village.input.ron --shots 432,434,436,437,438,439,440,442`, with dumps at 400–470 to find where her feet cross the threshold (weight 0.54 at tick 435, 0.44 at 440).
  Problem:
  - **Before the crossing:** in shots 432–437 she stands in the open doorway looking out. The sunlit green draws as dark, unlit brown ground under a flat grey wall, because indoor rules apply (no sky, no sun, indoor fog). The golden `village-420.png` shows the same frame.
  - **At the crossing:** between ticks 437 and 438 the whole picture cuts in one frame to a blue sky over bright, sunlit paving. That is a full-screen pop, not a smooth switch.
  - **Why it cuts:** from weight 0.5 inward, `Indoors::environment` sets `sky: None`. The renderer then also swaps its exposure source from the sky to `Look` (`oxel-render/src/look.rs:371-381`).
  - **Already acknowledged:** the WP handoff and SPEC 5.22 both call the cut unavoidable. The criterion and the Context still ask for no artifacts and a smooth change.
  Fix: Make the switch continuous across the doorway band. Options include blending the renderer's exposure between the sky's and `Look`'s by a weight (`oxel-render` is in owns), fading the sky's light out across the inner half of the band instead of dropping it, or adding an exposure or interior-weight field to `Environment` if the owns are widened.

FINDING R1-F2 NON-BLOCKING docs/plan/wp/WP-0046-doors-and-interiors.md:443
  Basis: Try it should describe what a reader will actually see.
  Problem: It says the `Indoors` resource in `state-000200.ron` names "the cottage's interior". The resource holds only the entity key (`interior: Some((35))`) and the weight. The name "cottage" appears only in the `InteriorSpace` component.
  Fix: Say that `Indoors` gives the cottage's entity key, and that its name is in the `InteriorSpace` entry.

FINDING R1-F3 NON-BLOCKING crates/oxel-core/src/interior.rs:114
  Basis: The doc comment promises the weight "never jumps where it can be seen".
  Problem: The band's vertical limits (`off.y < -blend || off.y > d.height + blend`) are hard edges. If a room is taller than the doorway's height plus `blend`, a camera near the doorway wall but above the band jumps from the doorway weight to the box's 1. The cottage can't reach this (the band runs to y 3.25 and the room ends at 3.0), so this is latent only.
  Fix: Ease the vertical edge with a smoothstep, the same way `beside` is eased.

ORCHESTRATOR: R1-F1 may need `crates/oxel-core/src/snapshot.rs` (an exposure or interior-weight field on `Environment`) added to the WP's owns, if the builder can't remove the cut with `oxel-render` and `interior.rs` alone. The handoff names this missing field as the reason the step can't be avoided.

VERDICT: CHANGES_REQUESTED
### Review 2, round 2 (claude-opus-high for review, 2026-11-10 19:35)
The R1-F1 fix holds: the sky now fades smoothly at the doorway. There are no new blocking findings, so the verdict is PASS.

**What I ran**
- **Village test:** `cargo test -p oxel-demo --test headless village -- --nocapture` passed. Its largest step from one frame to the next was 3.20 at tick 426, the same as the builder's number.
- **Every frame of the script:** I rendered the whole village script (`headless --adapter software --shot-every 1 --dump-every 1`) and read her weight inside the room from each tick's dump.
  - I compared consecutive frames with `oxel diff` (the share of pixels that change by more than 8) across both crossings: walking in (ticks 185–201) and walking out (394–424 and 450–460).
  - No frame jumps across the whole screen. The share peaks at 50% at 187→188 on the way in and 40% at 406→409 on the way out. Ordinary walking alone gives 25–30%, and I looked at the frames around both peaks to confirm they are gradual fades.
  - I looked at frames 184/187/189/192 (walking in) and 400/406/410/416/437/438 (walking out). The daylight glare in the doorway turns into the open sky a little more each frame, and 437→438 (where review 1 found the cut) now look nearly the same.
- **Renderer tests:** `cargo test -p oxel-render` passed. The WP's Verify list doesn't include it, though round 2 changed `sky.rs`, `renderer.rs` and `composite.wgsl`, so I ran it myself. The existing goldens are unchanged.
- **`make lint`:** clean.
- **`Cargo.lock`:** unchanged.

**Code checked, nothing found**
- **Exposure blend:** `SkyLight::dimmed` reaches the `Look`'s exposure exactly at daylight 0, and that is what `look.rs:371` uses once the sky is `None`.
- **Shading:** the world and terrain shaders add the sky's light on top of the `hemi` ambient, so a sky at daylight 0 shades the same as no sky.
- **Sky cache:** the cache compares the sky with daylight set to 1, so fading doesn't rebuild the light every tick. `sky_drawn` is reset on every rebuild and whenever the sky is `None`.
- **Saves and dumps:** `Sky` has no serde derives, so the new `daylight` field can't change a save or a dump.
- **Shader fix:** the `optical_depth` early return gives the same value as before for every finite input.
- **Tests:** the interior unit test now walks the whole doorway band.
- **Try it:** the commands exist, and the text matches what I rendered, including the R1-F2 wording.

RULING R1-F1 RESOLVED: I reproduced the old cut on the real path (frames 437→438) and it is gone. Across every frame of the walk in and the walk out, no consecutive pair differs over the whole screen; the change is a gradual fade over about 40 ticks on the way out (400→440). The sky is dropped only at weight 1, where its daylight is already 0, and the exposure is blended continuously (`sky.rs:435`, `renderer.rs:1186-1203`). Criterion 3's "without visual artifacts" holds for the doorway crossing.

FINDING R2-F1 NON-BLOCKING games/demo/tests/headless.rs:216
  Basis: The test is meant to guard against a step in the doorway, but it only checks part of the band.
  Problem: The window `425..=450` covers her feet weight from about 0.73 down to 0.25. In that range daylight only goes from about 0.65 to 1. The steepest part of the daylight fade (weight around 0.75) and the moment the sky is dropped at weight 1 (around tick 400) fall outside it. If a later change brings back a step there (for example, `None` and daylight 0 drawing differently), this test won't catch it. The walk in (ticks 170–195) isn't checked at all. My full render shows no step today.
  Fix: Widen the window to about 395..=460, or add a second window over the walk in (about 170..=200), keeping the mean-step threshold.

FINDING R2-F2 NON-BLOCKING SPEC.md:254
  Basis: Spec drift. SPEC 5.7 lists the snapshot boundary types field by field.
  Problem: `Sky` now has `pub daylight: f32` (`snapshot.rs:322`), but the struct listed in 5.7 still ends at `haze`. Section 5.22 mentions `Sky::daylight`, but 5.7 doesn't.
  Fix: Add a `daylight` line to the `Sky` listing in 5.7, for example `// share of the sky's light reaching the view, 1 outdoors (5.22)`.

FINDING R2-F3 NON-BLOCKING SPEC.md:640
  Basis: Spec drift.
  Problem: The Tone map bullet still says that outdoors the sky's exposure "replaces `Look.exposure`". Inside a doorway band, the renderer now blends the two by `daylight`.
  Fix: Add a clause pointing to 5.22: inside a doorway band, exposure moves from the sky's toward `Look.exposure` by `Sky::daylight`.

FINDING R2-F4 NON-BLOCKING crates/oxel-render/src/sky.rs:451
  Basis: This is the same kind of step R1-F1 was about, though it isn't visible today.
  Problem: `dimmed` scales everything except `extinction`. At daylight near 0, the haze over distance still dims faraway outdoor surfaces through the doorway (it blends them toward a sky colour of 0). Once the sky is dropped at weight 1, that dimming stops. In the cottage the step is too small to see (frames 399→401 differ by less than plain walking does), but a long view out of a doorway could show it.
  Fix: Scale the haze by daylight too (for example, `extinction: self.extinction * d`), so it fades out with the rest of the sky's light.

VERDICT: PASS

## Try it

```sh
make build
target/release/oxel-demo play
# Press G to go to the village. Walk up the path (W) into the cottage's
# closed front door: it stops you. Press E: the door swings in over half a
# second. Walk in: the sky and sun go and the room is lit by its hearth and
# hanging lamp; turn round (mouse) and the doorway shows bright daylight
# glare. Walk out and the afternoon sky is back. Press E inside to close it.
# G again returns to the gallery; T from the village goes on to the yard.

target/release/oxel-demo headless --adapter software \
    --script games/demo/tests/scripts/village.input.ron \
    --shots 15,145,200,300,420,430,435,438,442,470 --dumps 200,480 --out out/village
# out/village/shot-000145.png: the door mid-swing; shot-000200.png: the room;
# shots 420 to 442: walking out over the threshold, the daylight fades up
# frame by frame (no cut). state-000200.ron: a "Door" entity with state: Open,
# an "Indoors" resource giving the cottage's entity key and her weight inside
# it, and the name "cottage" in that entity's "InteriorSpace" entry.
```

## Handoff

Done: steps 1 to 5, every acceptance criterion.

- Criterion 1: `oxel-core` door.rs (eased swing, `a_door_swings_open_smoothly_and_stops`) and the demo test `the_front_door_opens_into_the_cottage` (Use opens it, no tick turns it more than 6 degrees, Open at 90 after 30 ticks).
- Criterion 2: the demo tests `the_front_door_opens_into_the_cottage` (closed door stops her at the leaf's outer face, z 26.54) and `a_closed_door_stops_her_from_inside_too`; `oxel-physics` door tests; `oxel-nav` house test (closed door refuses the path, open one carries it). Pre-WP behaviour pinned: none needed, every criterion is new behaviour.
- Criterion 3: `Indoors::environment` and the demo test (sky None, the cottage's ambient inside; sky back outside); goldens `village-*.png` show the outside (015), mid-swing (145), the room (200), glare out of the doorway (300), the threshold (420) and out again (470). I looked at every shot. Round 2 (R1-F1): the headless test now renders every frame 425 to 450 as her eye crosses the threshold and asserts no frame differs from the one before by a mean of 4 or more per channel. With the fix the largest step is 3.20 (tick 426, camera motion); with the round 1 switch restored (sky dropped at weight 0.5) it fails at tick 438 with 43.60. I looked at shots 420 to 446 frame by frame: the warm glare thins and the sky brightens steadily.
- `oxel-core` `the_environment_moves_from_outdoor_to_indoor` walks 2.5 m through the band with and without outdoor fog and checks ambient, lamp scale, daylight and fog closeness move by small monotone steps, the sky never returns once dropped, and the room's environment is whole at the end.
- Criterion 4: `crates/oxel-core/tests/door.rs` (half-open door through Registry, identical door and dumps for 150 ticks), the demo test `a_half_open_door_saves_and_loads_exactly`, and headless `village_door_and_interior_match_goldens_and_load` loading a mid-swing save at 140 into the same frames for 60 ticks.
- Criterion 5: dumps carry `Door`, `InteriorSpace`, `Village` and `Indoors` once the village is visited (never before, so tour and yard dumps and `tests/pinned/tour-720-palette.ron` are unchanged). `cargo clippy --workspace --all-targets --locked -D warnings` is clean; `cargo test -p oxel-demo` passed in full (tour goldens included, despite the door model shifting later ModelIds).

Design points for review:
- Exposure: `Environment` has no exposure field (adding one would break `Environment` literals in `oxel-tool`, outside owns), so `EnvironmentOverride::exposure` scales ambient, fog colour and the game's lamps (`Indoors::light`). The village uses exposure 1.
- The threshold (round 2, R1-F1): `Sky` gains `daylight` (snapshot.rs; `Sky::at` sets 1; Sky is not serialized, so dumps and saves are unchanged). `Indoors::environment` eases the ambient over the outer half of the band, then over the inner half fades `daylight` from 1 to 0 and brings the fog in from 10 km to the room's (by reciprocal distances); the sky is dropped only at weight 1. The renderer (`SkyLight::dimmed` in sky.rs, `update_sky` in renderer.rs) caches the light on the undimmed sky, scales view, sky light, sun, moon and stars by daylight, moves exposure geometrically from the sky's to the `Look`'s, and re-uploads the sky table only when daylight changes. At daylight 1 it returns the light unchanged, so every other golden is bit-identical (`cargo test -p oxel-render` passes unchanged).
- Shader fix found on the way: `optical_depth` in composite.wgsl computed `exp(falloff * (base - dir.y * start))` before checking that the ray reaches the fog; with a far start this overflowed to infinity times a zero length, a NaN that drew one frame black. It now returns 0 short of the fog start, which is the same value as before for every finite case.
- R1-F3 (non-blocking) left as is: easing the vertical band edge would put a weight jump at the box face for a camera above the doorway, so it trades one latent edge for another.
- The dark patch on the ground in the outdoor first-person shots is her own sun shadow. It looks the same in the existing yard, so it is renderer behaviour from before this WP.
- The demo does not run a navmesh, so nav connectivity is tested in `oxel-nav` only.
