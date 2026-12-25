# terrain-sky

Atmospheres, sunlight and sky scattering, ground-air heat and snow exchange, near-ground wind, aerodynamic loads and entry heating, and global weather for any planet.

## What it computes

- **Atmospheric columns (`air`, `gas`, `planet`)**: hydrostatic pressure, density, temperature, speed of sound, and Sutherland viscosity from the ground to orbital altitudes for Earth (US76), Mars, Venus, Titan, or grey-radiative atmospheres (Robinson and Catling 2012).
- **Light and sky colour (`light`, `look`)**: clear-sky direct and diffuse sunlight (Lacis and Hansen 1974; Bird and Hulstrom 1981; Kasten 1966; Kasten and Czeplak 1980), downwelling infrared (Prata 1996), molecular Rayleigh scattering (He et al. 2021), ozone absorption (Serdyuchenko et al. 2014), and precomputed multiple-scattering sky radiance (`Paint`, after Hillaire 2020 and Bruneton 2008).
- **Ground, snow, and boundary layer (`ground`, `near`, `place`, `plot`, `stations`, `cover`, `lately`)**: backward-Euler heat conduction and phase change across soil/snow/ice/water slabs (snow settling from `terrain-soil`, albedo and liquid retention from FSM2), surface-layer and boundary-layer mixing (Holtslag and Boville 1993; Blackadar 1962; Brutsaert 1982), and lazy slope catch-up (`Plot`, `Stations`, `Cover`, with Green-Ampt infiltration and FAO-56 drying).
- **Wind and drifting clouds (`wind`, `pattern`, `outlook`)**: logarithmic near-ground wind with 8-wave drifting gusts (`Wind`, `Flow`), and 9-octave cloud/shower noise (`Pattern`, `Clouds`) whose coarser octaves preserve expected cover and rain.
- **Global weather (`weather`, `passing`)**: 7-layer hydrostatic primitive equations on a cubed-sphere grid (Phillips 1957; Arakawa and Suarez 1983; Wicker and Skamarock 2002; Rhie and Chow 1983) with three-band grey radiation (Geen et al. 2016 / Vallis et al. 2018), Betts-Miller convection (Frierson 2007), clouds (Sundqvist 1989), and a slab ocean.
- **Bodies in air (`body`)**: patch-based pressure/shear forces from subsonic to free-molecular flow (`Meets`, `stopped`, `thin`), thin-wing lift and drag (`wing`), convective stagnation heating (Sutton and Graves 1971), Earth shock-layer radiation (Tauber and Sutton 1991), and low-speed heat transfer and fall speed (`touch`, `falling`).

## Time steps and limits

- `Ground::step` holds from 1 s to hours (checked 1 s vs 300 s, and 16 s vs steps growing to 3 h).
- `Near` holds from 15 to 120 s (at 240 s strong wind over rough land swings 13 deg per step; `Sky::step` splits longer steps at 120 s). `Above` updates in 16 s stretches (shorter when accelerated) and does not implement save/load (`Keep::keep` panics).
- `Weather::step` splits steps longer than 1800 s; tested from 900 to 3600 s (below 900 s unmeasured; clouds fitted at 1800 s). Default grid cells are ~420 km (`n = 24`); lows spin up after about two weeks and the first winter is cold.
- `Paint` omits atmospheric refraction (sunset is 2 minutes early) and holds to 8 degrees below the horizon. `body::nose_light` is for Earth air only (10–16 km/s, nose radius 0.3–3 m). `Wind` caps speed at 50 m/s and roughness to `1e-5..=0.5` m, and omits gusts shorter than 58 m.

## Starting points

- `Planet` and `Profile::of` (`planet`, `air`) — planetary parameters and dry air column at any altitude.
- `Sky` and `Spell` (`place`) — local day/night air, ground, clouds, precipitation, and light.
- `Weather` and `passing::over` (`weather`, `passing`) — global circulation and background coupling to a local `Sky`.
- `Above` and `above::add` (`above`) — connects a `Sky` to a `terrain-systems` `Graph` and writes `ports.air`.
- `Paint` (`look`) — sky radiance and solar transmittance tables built from a `Veil`.
- `body::Meets` (`body`) — aerodynamic forces and moments on surface patches.

## Running tests and examples

- Unit tests: `cargo test -p terrain-sky` (add `-- --ignored` for the long `held_suarez_climate` test).
- Examples: `day`, `shower`, `colours`, `cost`, `climate`, `seasons` — e.g. `cargo run -p terrain-sky --example day`.

## Dependencies and data

- Workspace crates: `terrain-systems` (`Air`, `Field`, `Graph`, `Location`, `Ports`, `Time`, `Keep`/`Tape`) and `terrain-soil` (snow settling, grain growth, opacity, and soil hydraulic laws). External: `rayon`.
- All measurement tables, generated seasonal states, and literature references are documented in [data/sources.md](data/sources.md).
