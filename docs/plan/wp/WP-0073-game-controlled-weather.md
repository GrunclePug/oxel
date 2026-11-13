---
id: WP-0073
title: Let a game hold or turn off the weather
milestone: M3
lane: world
status: done
depends_on: [WP-0043]
builder: code
reviewer: review
owns: [crates/oxel-core/src/weather.rs, crates/oxel-core/src/game.rs, crates/oxel-core/src/sim.rs, crates/oxel-core/src/save.rs, crates/oxel-core/src/lib.rs, crates/oxel-core/tests/**, crates/oxel-render/src/**, crates/oxel-render/tests/**, SPEC.md, docs/**, games/demo/**]
delegate: none
mode: single
skills: []
---

## Goal
A game decides whether the seeded weather runs. It can leave it dynamic (today's behaviour, still the default), hold it at one regime, or turn it off so the sky, light and fog are exactly what they were before weather existed. It can change its choice while running, and the look eases across the change instead of jumping.

## Context
- SPEC weather (WP-0043, oxel 0.69.0): `Environment` (around line 260), 5.11 State dumps, 5.20 weather persistence, and 7.8's **Weather** bullet (the renderer's use of `Environment.weather`). `SimRunner` steps `Sim.weather` once per tick using `Game::weather_climate`, and extraction always copies its conditions into `Environment.weather`. A game can steer only the climate (cold, humid, volcanic), so it can't keep the weather still. Even `WeatherKind::Clear` carries `cloud: 0.1`, which dims the sun relative to a pre-weather render.
- A game found this when it moved to 0.70.0 (reported 2026-11-13). Its world turned to fog and rain mid-test: up to 82% of pixels changed in an outdoor golden, and five headless, two save and one foliage golden failed. Its owner hasn't decided yet when weather arrives in that game, so the game needs to keep its current look until then.
- **The fix.** Add one `Game` hook with a default, for example `fn weather_mode(&self, sim: &Sim) -> WeatherMode` where `WeatherMode` is `Dynamic(WeatherClimate)`, `Hold(WeatherKind)` or `Off`. Folding today's `weather_climate` into it is fine if that's cleaner; say which in the Handoff. `Off` gives a neutral `Environment.weather` that the renderer treats as no weather at all: no cloud dimming, no haze, no fog change, no wet surfaces, no particles. `Hold` keeps that regime's conditions and stops new regime draws.
- **Determinism and saves.** The weather RNG stream must not depend on the mode in a way that breaks replay: the same mode sequence on the same seed gives the same dump. Holding or turning off weather and then going back to `Dynamic` resumes with a normal five-second transition. Saves already keep the whole process; check whether the mode needs saving (it shouldn't if the game derives it from its own state) and say so.
- **Dumps.** The `weather` resource stays in dumps under every mode, so a game re-blesses its dumps once for the new line and nothing else.

## Deliverables
- `WeatherMode` (or equivalent) and the `Game` hook in `oxel-core`, renderer handling of `Off`, tests, and the SPEC weather text above. Demo unchanged (it keeps dynamic weather).

## Steps
- [x] Add the mode and hook; make `Off` and `Hold` step deterministically.
- [x] Make the renderer treat `Off` as no weather.
- [x] Tests; SPEC.

## Acceptance criteria
1. Unit tests: `Hold(k)` keeps the conditions at `k` for 10 simulated minutes with no regime change, and `Off` keeps them neutral. Switching `Off` or `Hold` back to `Dynamic` eases over the normal transition with no step larger than a normal transition's, and two runs with the same seed and mode sequence give identical dumps.
2. A render test shows that an outdoor scene with weather `Off` matches the same scene rendered with weather taken out of the shading (pixel-identical, or within the renderer's existing golden tolerance, with the tolerance named).
3. The default stays `Dynamic` with the default climate: the demo's goldens and dumps are unchanged.
4. A save made under `Hold` or `Off` loads and continues bit for bit.
5. `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-core
cargo test -p oxel-render
make lint
make test
make build
```

## Out of scope
- Any game's weather choices or content, scripted weather events, and per-region weather beyond the existing climate.

## Try it

```sh
cargo test -p oxel-core weather::tests
cargo test -p oxel-render --test weather added_fog_fades_continuously_from_clear
```

Expect controlled regimes to remain fixed for ten minutes, resume with five-second transitions, and Off pixels to match the existing outdoor Clear baseline with zero tolerance.

## Handoff

Retained `weather_climate` for compatibility; the new default `weather_mode` delegates to it. Controlled modes ease to their target over 300 ticks and pause RNG draws. Returning to Dynamic draws a regime using the retained independent RNG. The last applied control is serialized so loading a controlled transition does not restart it; the requested mode remains game-derived. Dynamic omits the new field, preserving existing dump serialization and the original step algorithm. Demo code and fixtures are unchanged.

Renderer formulas already make zero cloud and precipitation, unit fog density and zero wind inert. Existing Clear also has zero shading contribution (the renderer subtracts its 0.1 cloud before attenuation). The render regression compares Off against that unchanged baseline with exact pixel equality. No renderer formula change was needed.

## Progress log
- 2026-11-13 01:50 [runner] round 1 started for builder code
- 2026-11-13 01:51 [builder gpt-sol-medium] Added compatible weather_mode hook and deterministic controlled transitions with serialized control state; tests and specification next
- 2026-11-13 01:52 [builder gpt-sol-medium] Added controlled-mode duration replay serialization and default compatibility tests plus exact outdoor Off comparison; documented mode semantics and save state
- 2026-11-13 01:52 [builder gpt-sol-medium] Implementation tests specification and handoff ready for verification
- 2026-11-13 01:52 [runner] builder session ran on gpt-sol-medium
- 2026-11-13 01:52 [runner] builder session ended short of review (status in_progress); round not counted; its session is continued
- 2026-11-13 01:52 [runner] round 1 started for builder code
- 2026-11-13 01:53 [builder gpt-sol-medium] Checked prior implementation and simulation wiring; running required verification
- 2026-11-13 01:56 [builder gpt-sol-medium] Expanded controlled mode tests to every regime and a mid-transition serialization round trip; first verification hit SIGSEGV in renderer lighting tests; retrying
- 2026-11-13 01:56 [builder gpt-sol-medium] Verification reached renderer tests but shadows executable was removed before launch; Makefile sweep cleans workspace builds above 6 GiB; rerunning verification after the earlier focused test has settled
- 2026-11-13 02:01 [runner] builder session ran on gpt-sol-medium
- 2026-11-13 02:01 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-13 02:01 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-13 02:04 [runner] reviewer session ran on claude-opus-high
- 2026-11-13 02:06 [runner] status is review; re-verifying and re-reviewing without a builder session
- 2026-11-13 02:06 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-13 02:06 [runner] independent review: routes of gpt models are left out (the builder's)
- 2026-11-13 02:08 [runner] reviewer session ran on claude-opus-high
- 2026-11-13 02:08 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-13 02:08)
No blocking findings. WP-0073 passes review 1.

The two "Try it" commands exist and pass:
- `cargo test -p oxel-core weather::tests`: 5 passed, including `controlled_modes_hold_resume_and_serialize_exactly` and `default_mode_preserves_original_process_and_dump_schema`.
- `cargo test -p oxel-render --test weather added_fog_fades_continuously_from_clear`: 1 passed.

**Criteria and docs, checked against the code:**
- **Renderer handling of `Off`:** cloud is applied as `((cloud-0.1)/0.9).clamp(0,1)` (`crates/oxel-render/src/renderer.rs:1500`), so Clear's 0.1 and Off's 0.0 both leave the sun and haze untouched. Fog density 1.0 never triggers the fog branch. Rain, snow and ash at 0 zero out the wetness, scatter and particle terms (`look.rs:332`, `look.rs:404`, `look.rs:432`, `look.rs:454`, `composite.wgsl:383`). The render fixture is outdoors with `daylight` 1.0. So "no renderer change needed" and the SPEC 7.8 sentence are both true, and criterion 2 is met with zero tolerance.
- **Criterion 3:** the default path calls the unchanged `step` and is checked equal to it for 36,000 ticks. `control` is left out of the serialization when it is `None`, so the demo's dumps don't change.
- **Criterion 4:** saves serialize the whole `WeatherState` through `ron` (`save.rs:176`, `save.rs:491`, `save.rs:589`). That is the same serde path the unit test round-trips mid-transition (tick 120) and after holding.
- **SPEC 5.11 and the save-persistence text:** both match `step_mode`. Hold and Off ease over 300 ticks and make no RNG draws. Going back to Dynamic sets `remaining = 0` and draws a new regime.
- **Determinism:** no banned types or transcendental functions, and the RNG is untouched while a mode is controlled (the test asserts this).

FINDING R1-F1 NON-BLOCKING crates/oxel-core/src/weather.rs:377
  Basis: Context says "`Hold` keeps that regime's conditions". `for_kind` always gives zero wind, so `Hold(Rain)` and `Hold(Thunderstorm)` ease the wind to 0 and the precipitation falls straight down. A dynamic thunderstorm draws wind up to ±12 m/s, so a held one looks different from the real regime.
  Problem: Hold drops the regime's wind, and neither the SPEC nor the doc comment says so.
  Fix: keep `self.target.wind` (or the current wind) when holding a precipitation regime, or document that Hold is windless.

FINDING R1-F2 NON-BLOCKING crates/oxel-core/src/weather.rs:275
  Basis: test gap for criteria 1 and 4. Every test drives `WeatherState` directly. None goes through `SimRunner` with a `Game` that overrides `weather_mode`, and none saves and reloads through `SimRunner::save`/`load` under Hold or Off. The serde path is the same today, so the behaviour holds, but the hook wiring in `game.rs:177` and the full save round trip are not covered.
  Fix: add a `crates/oxel-core/tests/save.rs` case with a game that returns Hold or Off. Save mid-transition, load, step on, and compare dumps.

FINDING R1-F3 NON-BLOCKING crates/oxel-render/tests/weather.rs:481
  Basis: criterion 2 says "rendered with weather taken out of the shading". The test compares against the Clear render, which is only weather-free because of the `-0.1` cloud offset. If that offset or Clear's values change, the test stops proving what criterion 2 asks while still passing.
  Problem: the reference is indirect, and nothing pins Clear's shading to neutral.
  Fix: keep it as is, or add a note or assert tying the test to the `cloud - 0.1` threshold in `renderer.rs:1500`.

VERDICT: PASS
