# oxel-ground

Wind-driven snow and dry-sand saltation, topographic wind sheltering, and visual drifting haze on 16x16-cell tiled ground.

## What it computes

- **Saltation laws (`law`)**: fluid and impact thresholds for loose grains (Shao & Lu 2000; Kok & Renno 2006; Bagnold 1941), snow temperature and wetting cohesion (Clifton et al. 2006; Li & Pomeroy 1997; Nishimura et al. 1998), sand moisture (Fecan et al. 1999), saltation roughness (Owen 1964), saturated flux (Martin & Kok 2017), pick-up and settling lengths (Kobayashi 1972; Andreotti et al. 2010), and blowing-snow haze extinction (`law::haze_of_snow`, Tabler 2003).
- **Topographic wind (`shape`, `Block`)**: hill speed-up (Jackson & Hunt 1975; Kroy, Sauermann & Herrmann 2002; Claudin et al. 2013) plus leeward separation sheets and wake recovery behind slopes and porous obstacles (Pena et al. 2016; Hosker 1981; Tabler 2003).
- **Adaptive tile transport (`Drift`)**: each active tile steps on its own calendar from 0.1 s to 60 s (limiting cell height change to ~1 cm per step) while conserving snow and sand mass across edges. Outer call spans from 1/240 s to 300 s produce identical results (`tests/drift/drift.rs`).
- **Drifting haze (`Drifts::show`)**: ground-hugging snow/sand streamers (Baas & Sherman 2005) and high-wind snow veil emitted as `oxel_ground::Particle` without removing ground mass.

## Starting points

- `Drifts`: attaches drift to a `oxel_ground::Domain` (`Drifts::join`, `stand`, `follow`, `remove`, `show`, `loads`, `laid`).
- `Drift`: standalone tile-calendar solver (`touch`, `rises`, `turn`, `held`) over any `Ground`.
- `Ground`: trait providing per-tile `Spot` data (`Lies`, `Stands`) and receiving snow/sand mass deltas.
- `Weather`: wind direction, 10 m gust speed samples, air density, and temperature (`Weather::steady`).
- `Block`: obstacle box (`Block::new`, `at`, `open`) for walls, fences, and parked bodies.
- `sheet::Sheet`: standalone `Ground` implementation (`sheet::Cell`) for experiments without a full world.

## Limits

- Loose-grain threshold holds for 50 um to 2 mm grains; sand flux holds up to 4x the impact threshold drag.
- Snow bonding vs. density (`law::Snow::of`) is estimated as `(density / 350)^8` because no measured table exists.
- Hill speed-up applies up to ~0.3 slope and caps drag ratio at 4x; flow under raised obstacles uses drag ratio 1.0.
- In a world, `Drifts` only simulates tiles touched by changes or obstacles (all tiles in a box) up to 360 tile steps per simulated second; `sheet::Sheet` deposits snow at a fixed 330 kg/m^3 without compaction.

## Dependencies and data

- `oxel-ground`: `Domain`, `Land`, `Cover`/`Covering`, `Location`, `Material`, `Particle`.
- `oxel-systems`: `Time`, `Span`, `Step`, `Next`, `Port`, `Io`, `Field<Air>`, `Look<Body>`, `Slot`, `Store`, `Keep`/`Tape`, `CELL`.
- `oxel-vehicle`: pickup hull and wheel constants (`rigid::*`) registered automatically by `Drifts::join`.
- No external data files; empirical constants and their citations live in `src/drift/law.rs`, `src/drift/shape.rs`, `src/drift/seen.rs`, and `src/drift/sheet.rs`.

## Tests

```sh
cargo test -p oxel-ground
```

Runs doctests, unit tests (`src/drift/system.rs`, `src/drift/things.rs`), and integration suites `drift`, `seen`, and `world` (run individually with `--test drift_drift`, `--test drift_seen`, or `--test drift_world`).
