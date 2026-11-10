---
id: WP-0043
title: Simulate and render dynamic seeded weather
milestone: M3
lane: world
status: todo
depends_on: [WP-0042]
builder: code-hard
reviewer: review
owns: [crates/oxel-core/src/weather.rs, crates/oxel-core/src/lib.rs, crates/oxel-core/tests/**, crates/oxel-render/**, SPEC.md, games/demo/**]
delegate: none
mode: single
skills: []
---

## Goal
Simulate seeded, deterministic weather conditions (clear, overcast, rain, fog banks, snow, ash) in the simulation, affecting sky, fog and lighting, and rendered via screen-space precipitation and atmospheric effects, recorded in state dumps.

## Context
- Follows WP-0026 (sun/sky), WP-0037 (terrain), and WP-0042 (water rendering).
- **Simulation**:
  - `oxel_core::weather`: `WeatherState` owned by `Sim`, seeded and stepped deterministically at 60 Hz.
  - Weather transitions follow a seeded Markov chain modulated by terrain biomes: `Clear`, `Overcast`, `Rain`, `Thunderstorm`, `Fog`, `Snow`, `Ash` (near volcanic regions, WP-0025).
  - Weather parameters: rain intensity (0.0 to 1.0), snow intensity, cloud coverage, fog density multiplier, and horizontal wind vector `(DVec3)`.
  - Weather state is included in snapshot `Environment` and in state dumps (SPEC 5.11) so replays match bit-for-bit.
- **Rendering**:
  - Decision: **Screen-space camera-frustum precipitation**.
  - Why: At 384x216 on the anchored canvas, individual 3D particle systems for rain drops and snowflakes would create massive overdraw and prone to pixel crawl. A screen-space rain/snow shader projected through the inverted camera matrix onto the anchored canvas evaluates falling streaks/flakes at texel centers, requires minimal memory, runs well within the 40 ms headless budget, and eliminates pixel crawl.
  - Atmosphere & Lighting effects: Cloud cover attenuates direct sun illuminance and increases atmospheric haze; fog banks lower fog end distance and raise base height (SPEC 7.8); rain increases surface wetness, darkening diffuse albedo and sharpening specular reflections.
  - Ash near volcanic regions: slow-falling embers and grey atmospheric tint.
- **Determinism**: Weather RNG is derived from `Sim.rng.fork("weather")`; visual noise functions for falling precipitation are seeded purely by tick and world-space ray angles.

## Deliverables
- `oxel_core::weather` module with weather state machine, stepping logic, and state dump support.
- Weather integration in snapshots (`Environment.weather`).
- Screen-space rain, snow and ash precipitation rendering in `oxel-render`.
- Weather-driven lighting and height fog modulation.
- Headless golden images of rainy, snowy, and foggy scenes; state dump verification.
- SPEC 5.7, 5.11, and 7.8 updates.

## Steps
- [ ] Implement `WeatherState` and deterministic transition logic in `oxel-core`.
- [ ] Register weather in snapshot extraction and state dumps.
- [ ] Implement weather rendering pass (screen-space precipitation and surface wetness).
- [ ] Connect weather parameters to sun illuminance, cloud cover, and height fog.
- [ ] Add weather test scenes and verify headless goldens and determinism.

## Acceptance criteria
1. Weather transitions predictably according to seed and tick; state dumps record weather state identically across runs.
2. Rain displays slanted falling streaks aligned with wind, darkening surfaces and casting halos around lights.
3. Snow renders falling flakes with increased ground scattering and cool atmospheric tint.
4. Fog banks dynamically reduce visibility distance according to simulated weather density.
5. Screen-space weather rendering satisfies SPEC 8.6 rotation crawl targets.
6. Headless golden tests pass on lavapipe.
7. `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-core
cargo test -p oxel-render
cargo test -p oxel-demo
```

## Out of scope
- Dynamic puddle accumulation changing terrain colliders.
- Lightning strikes causing gameplay damage (handled by combat systems).

## Progress log

## Review

## Try it

## Handoff
