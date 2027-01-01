# Tyre relief

- **`relief_um.bin`**: height of the lugs above the carcass in micrometres, 448 bins around and 32 across, measured from the wheel of **"Desert Performance Pickup"** by **vinish.dev** (<https://vinish.dev/free-3d-models/premium-vehicles>), licensed under **Creative Commons Attribution 4.0 International (CC BY 4.0)** (<https://creativecommons.org/licenses/by/4.0/>). The mesh itself is credited in `crates/oxel-scene-render/assets/vehicle/ATTRIBUTION.md`.

The unpacked rings below have 448 rows around the axle and 32 columns
across it. Each byte gives the fraction of lug height above the groove
floor, scaled to 255. Regenerate them from the workspace root with
`python3 tools/vehicles/treads.py` and NumPy. The open volume used in
contact and water is the mean of the gaps in that same ring.

- `all-terrain.bin` comes from `relief_um.bin` above, with the edges of the lugs adjusted to the design void volume.
- `moto-front.bin` and `moto-rear.bin` come from **Adventure Motorcycle** by **vinish.dev** ([source](https://vinish.dev/free-3d-models/motorcycles)).
- `buggy-front.bin`, `buggy-rear.bin`, `cargo.bin` and `rally.bin` come from **Desert Buggy**, **Six-Wheel Explorer** and **Rally Car** by **vinish.dev** ([source](https://vinish.dev/free-3d-models/premium-off-road-racers)).

These are derivatives of the models under
[CC BY 4.0](https://creativecommons.org/licenses/by/4.0/).
The [fleet notices](../../../oxel-scene-render/assets/vehicle/fleet/ATTRIBUTION.md)
describe the conversions. We intersected the finished wheels with planes
across the tread, kept the outer surface and subtracted the crown in
each strip.

The sedan and trailer maps reproduce the original grooves and shoulder
cuts from `tools/vehicles/sedan/wheels.py` and `tools/places/trailer.py`.
The highway, off-road, mud and chain options are original designs.
