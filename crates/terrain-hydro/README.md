# terrain-hydro

Shallow-water flow, per-column hydrology, rigid-body immersion, tyre splash and spray flight, and bubble/entry laws in SI units (metres, seconds, kg/m³).

## What it computes

- **Shallow-water flow (`flow::Flow`, `face`, `occupied_face`)**: finite-volume solver on multi-resolution 16x16 chunks with Audusse hydrostatic reconstruction, HLL/Einfeldt-Toro fluxes, Ritter dry fronts, Ferguson (2007) / log-law bed drag, Rutherford (1981) transverse cargo mixing, sub-cell terrain relief (`Relief`), and optional Serre-Green-Naghdi dispersive waves (`waves = true`, Bonneton et al. 2011; breaking per Kennedy et al. 2000 and Tissier et al. 2012). Adaptive chunk steps span 1/3840 s to 1/15 s.
- **Column hydrology (`Column`, `advance_column`, `exchange_column`)**: Green-Ampt infiltration and percolation, van Rijn (1984, 2019) and Ferguson-Church (2004) sediment suspension/settling, and snow-pack thermal and compaction coupling.
- **Immersion, splash, and spray (`immerse`, `immerse_tread`, `part_water`, `Spray`, `Sheet`, `Wake`)**: 6-DOF cylinder and tread coupling (`WaterDomain`, `SplashDomain`) using SPH-fitted smooth-cylinder drag/entry tables (`cylinder_law`, Slatter & Maltby 1968 high-Froude limit), Theodorsen-Regier (1944) rotating-drum shear, Radovich (2010) drop spectra, Squire / Villermaux-Clanet / Kooij (2018) sheet breakup, Gunn-Kinzer / Atlas / Schiller-Naumann drop flight, and continuous sphere-box panel impact (`Spray::hit_box`).
- **Submerged drag, air entry, bubbles, and scour (`Form`, `Entry`, `bubble`, `silt`)**: Wieselsberger (1922) drag tables, Bergmann et al. (2009) cavity entrainment, Tomiyama / Wellek / Hinze / Deane-Stokes bubble laws, and wheel-wash scour.
- **Step range**: step-size invariance is tested across 15-240 Hz (`entry`, `contact`) and 30-240 Hz (`flight`); `Flow` adapts per chunk between 1/15 s and 1/3840 s.

## Starting points

- `flow::Flow`: multi-resolution shallow-water domain (`new`, `set`, `advance`, `get`, `volume`).
- `Column` and `advance_column`: per-column water, pore-water, sediment, and snow state and local source update.
- `immerse` / `immerse_tread` and `part_water`: cylinder/tyre hydrodynamic reaction and bow/side splash launch over a `WaterDomain` / `SplashDomain`.
- `face` and `occupied_face`: pairwise Riemann flux and hydrostatic body pressure/moment.
- `Spray`: airborne drop-cohort integrator (`step`, `hit_box`).
- `Form` and `Entry`: submerged form drag and water-entry air/splash estimates.

## Tests

Run all unit and integration tests with `cargo test -p terrain-hydro`, or target a suite by name (`column`, `contact`, `extremes`, `face`, `flight`, `flow`, `impact`, `mixing`, `press`, `scour`), e.g. `cargo test -p terrain-hydro --test flow`.

## Dependencies and data

- Uses `terrain-soil` (soil layers, grading, pore conductivity/suction, snow compaction) and `terrain-systems` (discrete `Time`, `Ladder`, and multi-rate `Agenda` scheduler).
- Contains no external data files. Embedded lookup tables in `src/` come from Radovich (2010) via ANL/ESD/13-1 (`diameter_pairs.rs`, `tread_data.rs`), Wieselsberger (1922) NACA TN 121 (`submerged.rs`), and transient SPH trajectories of a 0.28 m smooth cylinder (`rig_data.rs`).

## Limits

- `Flow` clamps cell speeds to 15 m/s, and bodies do not yet feel dispersive wave pressure when `waves` is enabled.
- `Spray::step` models still air at 20 °C with no wind or evaporation; `cylinder_law` has no measured spin shear.
- `bubble` assumes contaminated water; `Entry` assumes sharp edges (smooth wet bodies below ~7 m/s are excluded) and uses assumed low-Froude cutoffs and throw fractions.
- `Column` uses provisional soil-texture grading and glacier-channel roughness for snow/ice.
