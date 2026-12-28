# oxel-sky

Atmospheres, sunlight and sky scattering, ground-air heat and snow exchange, near-ground wind, aerodynamic loads and entry heating, and global weather for any planet.

## What it computes

- **Atmospheric columns (`air`, `gas`, `planet`)**: hydrostatic pressure, density, temperature, speed of sound, and Sutherland viscosity from the ground to orbital altitudes for Earth (US76), Mars, Venus, Titan, or grey-radiative atmospheres (Robinson and Catling 2012).
- **Light and sky colour (`light`, `look`)**: clear-sky direct and diffuse sunlight (Lacis and Hansen 1974; Bird and Hulstrom 1981; Kasten 1966; Kasten and Czeplak 1980), downwelling infrared (Prata 1996), molecular Rayleigh scattering (He et al. 2021), ozone absorption (Serdyuchenko et al. 2014), and precomputed multiple-scattering sky radiance (`Paint`, after Hillaire 2020 and Bruneton 2008).
- **Ground, snow, and boundary layer (`ground`, `near`, `place`, `plot`, `stations`, `cover`, `lately`)**: backward-Euler heat conduction and phase change across soil/snow/ice/water slabs (snow settling from `oxel-soil`, albedo and liquid retention from FSM2), surface-layer and boundary-layer mixing (Holtslag and Boville 1993; Blackadar 1962; Brutsaert 1982), and lazy slope catch-up (`Plot`, `Stations`, `Cover`, with Green-Ampt infiltration and FAO-56 drying).
- **Wind and drifting clouds (`wind`, `pattern`, `outlook`)**: logarithmic near-ground wind with 8-wave drifting gusts (`Wind`, `Flow`), and 9-octave cloud/shower noise (`Pattern`, `Clouds`) whose coarser octaves preserve expected cover and rain.
- **Clouds as volumes of air (`billows`)**: a box of 12.8 km that drifts with the wind and repeats itself, in which air rises, cools until its vapour turns to drops, mixes, rains (Kessler 1969) and dries up. Wind without sources of air after Ogura and Phillips 1962, carried so that nothing gets lost (van Leer 1977; Easter 1993), saturation after Sommeria and Deardorff 1977, cloud tops that cool after Stevens et al. 2005. `Order` turns the weather into the air in which they grow, `Flock` lets them live on, `Gust` blows at them. `Wakes` are what engines leave in the air where it is finer than a cell: rows of puffs that widen as jets do (Fischer et al. 1979; Hoult and Weil 1972), dry up drops, and make trails where it is cold enough (Schumann 1996). `Habit` holds what can be tuned.
- **Climate** — `climate::Balance::belt` integrates sunlight over an orbit and solves the annual harmonic of a Budyko heat balance. `Belt::year` gives air temperature and Köppen–Geiger climate shares for a height and distance inland. `Winter` stores a season of snowfall and melt by height and slope for the initial ground. It shares slope directions with the live weather stations.
- **Global weather (`weather`, `passing`)**: 7-layer hydrostatic primitive equations on a cubed-sphere grid (Phillips 1957; Arakawa and Suarez 1983; Wicker and Skamarock 2002; Rhie and Chow 1983) with three-band grey radiation (Geen et al. 2016 / Vallis et al. 2018), Betts-Miller convection (Frierson 2007), clouds (Sundqvist 1989), and a slab ocean.
- **Bodies in air (`body`)**: patch-based pressure/shear forces from subsonic to free-molecular flow (`Meets`, `stopped`, `thin`), thin-wing lift and drag (`wing`), convective stagnation heating (Sutton and Graves 1971), Earth shock-layer radiation (Tauber and Sutton 1991), and low-speed heat transfer and fall speed (`touch`, `falling`).

## Normal years

The climate takes times in seconds from the orbit’s epoch and distances in metres. Its default transport and heat capacities are fitted to the Earth. The global mean follows the fourth root of absorbed light plus greenhouse warming. The latitude correction uses linear outgoing radiation, a fixed pattern of cloud and polar reflection and transport proportional to the temperature difference. Changing solar flux by the inverse square of distance changes the mean and the seasons. There is no ice feedback or regional circulation. The seasonal air model averages over rotations. For the airless Moon, `climate::airless` instead estimates the instantaneous surface temperature with a small heat reservoir that depends on day length.

Precipitation is uniform through the year. The annual temperature wave has one cold interval. Its duration determines snowfall, with a rain–snow boundary of 1 °C [from Jennings et al.](https://doi.org/10.1038/s41467-018-03629-7). During the warm interval the model adds positive degree days to absorbed sunlight divided by the heat of fusion [after Pellicciotti et al.](https://doi.org/10.3189/172756505781829124). Snow that fell after the thaw is always present. The local wind correction estimates deposition, without moving mass between neighbouring columns. The seasonal budget counts one year at most.

## Time steps and limits

- `Ground::step` holds from 1 s to hours (checked 1 s vs 300 s, and 16 s vs steps growing to 3 h).
- `Near` holds from 15 to 120 s (at 240 s strong wind over rough land swings 13 deg per step; `Sky::step` splits longer steps at 120 s). `Above` updates in 16 s stretches (shorter when accelerated) and does not implement save/load (`Keep::keep` panics).
- `Billows::step` splits steps longer than 20 s, and carries fast wind in up to 12 parts of one; tested from 2 to 60 s, within 12 % of the water of a cloud. Cells are 100 m wide, so smaller shapes are left to whoever draws them. Drops do not freeze.
- `Weather::step` splits steps longer than 1800 s; tested from 900 to 3600 s (below 900 s unmeasured; clouds fitted at 1800 s). Default grid cells are ~420 km (`n = 24`); lows spin up after about two weeks and the first winter is cold.
- `Paint` omits atmospheric refraction (sunset is 2 minutes early) and holds to 8 degrees below the horizon. `body::nose_light` is for Earth air only (10–16 km/s, nose radius 0.3–3 m). `Wind` caps speed at 50 m/s and roughness to `1e-5..=0.5` m, and omits gusts shorter than 58 m.

## Starting points

- `Planet` and `Profile::of` (`planet`, `air`) — planetary parameters and dry air column at any altitude.
- `Sky` and `Spell` (`place`) — local day/night air, ground, clouds, precipitation, and light.
- `Weather` and `passing::over` (`weather`, `passing`) — global circulation and background coupling to a local `Sky`.
- `billows::Flock` (`billows`) — the clouds of `Clouds::order` from one moment to the next, on threads of its own.
- `Above` and `above::add` (`above`) — connects a `Sky` to a `oxel-systems` `Graph` and writes `ports.air`.
- `Paint` (`look`) — sky radiance and solar transmittance tables built from a `Veil`.
- `body::Meets` (`body`) — aerodynamic forces and moments on surface patches.

## Running tests and examples

- Unit tests: `cargo test -p oxel-sky` (add `-- --ignored` for the long `held_suarez_climate` test).
- The trade winds of BOMEX (Siebesma et al. 2003) as a long test: `cargo test -p oxel-sky the_trades -- --ignored`.
- Examples: `billows` (clouds in any weather, with numbers and pictures), `day`, `shower`, `colours`, `cost`, `climate`, `seasons` — e.g. `cargo run -p oxel-sky --example day`.

## Dependencies and data

- Workspace crates: `oxel-systems` (`Air`, `Field`, `Graph`, `Location`, `Ports`, `Time`, `Keep`/`Tape`) and `oxel-soil` (snow settling, grain growth, opacity, and soil hydraulic laws). External: `rayon`, `rustfft`.
- All measurement tables, generated seasonal states, and literature references are documented in [data/SOURCES.md](data/SOURCES.md).
