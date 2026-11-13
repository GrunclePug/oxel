---
id: WP-0073
title: Let a game hold or turn off the weather
milestone: M3
lane: world
status: todo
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
- [ ] Add the mode and hook; make `Off` and `Hold` step deterministically.
- [ ] Make the renderer treat `Off` as no weather.
- [ ] Tests; SPEC.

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

## Progress log
