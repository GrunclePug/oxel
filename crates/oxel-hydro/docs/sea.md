# oxel-hydro

Ocean and coastal wave modelling from deep-water spectra to breaking surf, boat-wake swell, and surface foam.

## What it computes

- **Dispersion and spectra (`airy`, `wind`)**: Airy and Bonneton et al. (2011) Green–Naghdi dispersion (`ALPHA = 1.159`), group velocity, JONSWAP directional seas (`airy::sea`), steady Serre–Green–Naghdi cnoidal waves (`airy::Cnoidal`), and UMWM-based wind-wave growth, breaking, and swell decay (`wind::blow`, Donelan et al. 2012; tested over 60–1200 s steps).
- **Far sea (`far`)**: one-way parabolic mild-slope wave bending (Claerbout 1976), Janssen–Battjes (2007) breaking loss with Battjes–Stive (1985) breaker index, Hedges (1976) amplitude dispersion, Ruessink et al. (2012) bound second harmonics, and Longuet-Higgins–Stewart (1962) bound long waves.
- **Surf zone and coupling (`surf`, `rim`, `lip`)**: dispersive shallow-water window (`Surf`) backed by `oxel_hydro::flow::Flow`, coupled to the far sea through an absorbing/forcing relaxation band (`Rim`) that books transferred water and momentum (`Account`), plus 1D plunging-breaker lip detachment (`Lips`; Battjes 1974, Feddersen et al. 2023–2024, Erinin et al. 2023).
- **Propagating wakes and foam (`swell`, `foam`)**: two-layer sparse 2D FFT linear wave propagation (`Swell`) at 1/15 s beats and sparse tiled surface foam / subsurface bubble transport (`Foam`; Deane–Stokes 2002, Hwang–Sletten 2008, Monahan–Zietlow 1969, Blenkinsopp 2007). Both are tested from 15 to 240 steps/s.

## Where to start

- `airy::{sea, number, group, Cnoidal}`: dispersion relations, JONSWAP wave sets, and steady cnoidal waves.
- `far::{Window, Spot, Places, Near}`: precomputed coastal wave chart and fast point/batch surface evaluation.
- `surf::Surf` and `rim::{Rim, band, strength}`: active shallow-water surf window and far-sea boundary coupling.
- `swell::{Swell, Gift, Picture}`: two-layer sparse FFT wave field for wakes and radiating swell.
- `foam::{Foam, broken, risen}`: sparse surface foam and subsurface bubble tiles.
- `wind::{Bins, calm, blow, height}`: directional wave-spectrum evolution under wind.

## Example and tests

```rust
let waves = oxel_hydro::sea::airy::sea(3., 9., 3.3, 0.3, 8., 64, 5);
let ground = |x: f64, z: f64| -60. + x / 150. + 4. * (z / 700.).sin() * (x / 900.).cos();
let window = oxel_hydro::sea::far::Window::new([500, 500], [20.; 2], &waves, ground);
let spot = window.spot(6000., 5000., 0.);
let _ = spot.at(3.);
```

- Run unit tests (`airy`, `foam`, `swell`, `wind`): `cargo test -p oxel-hydro` (add `-- --ignored` for the `cost` timing tests).
- Run the single-core cost benchmark: `cargo run --release -p oxel-hydro --example sea_cost`.

## Dependencies and limits

Uses `oxel-hydro` (`flow::Flow`, `flow::Crew`, `bubble`, `WATER_DENSITY`), `oxel-systems` (`Time`, `CELL`, `Froth`, `Location`), `num-complex`, `rayon`, and `rustfft`.

Limits stated in the code: `far::Window` uses a one-way parabolic approximation valid to about 60 degrees from the wave direction and fades waves running nearly along or away from shore (`cos < 0.25`); `swell::Swell` carries low linear waves only and damps them out in 0.1–0.6 m depth without breaking or reflecting; `lip::Lips` runs along a single 1D row with fixed volume and tip-speed ratios; `foam::Foam` synthesises eddy spreading from two curl-field scales with assumed mixing and settling constants.

## Data and sources

See [data/SOURCES.md](../data/sea/SOURCES.md) for literature citations, `data/sea/expected.json` validation targets, and the provenance and licences of `data/sea/bar.csv` (MIT, `data/sea/bar.LICENSE`) and `data/sea/shoal.csv` (BSD 2-Clause, `data/sea/shoal.LICENSE`).
