# Anderson Creek relief and seasonal cover

## Ground control

The bare-earth surface is a derivative of the U.S. Geological Survey
[3DEP 1 m project DEM](https://data.usgs.gov/datacatalog/data/USGS%3A77ae0551-c61e-4979-aedd-d797abdcde0e)
and [3DEP 1 arc-second regional DEM](https://data.usgs.gov/datacatalog/data/USGS%3A35f9c4d4-b113-4c8d-8691-47c428c29a5b).
The five GeoTIFF URLs and SHA-256 digests are in `manifest.json`. The
[McKenzie project tile metadata](https://prd-tnm.s3.amazonaws.com/StagedProducts/Elevation/1m/Projects/OR_McKenzieRiver_2021_B21/metadata/USGS_1M_10_x57y491_OR_McKenzieRiver_2021_B21.xml)
dates acquisition to 4–6 July 2021 and publication to 23 April 2022.
The four regional tiles are n44w122, n44w123, n45w122 and n45w123.
The 1 m raster covers a 10,012 by 10,012 m square. It has already been
processed as bare ground. It does not describe individual gravel clasts,
overhanging rock, snow depth, current flow or submerged channel bathymetry.

World +X points east, +Z points north and +Y points up. At world (0, 16.2)
the map anchor is E 576885.5 m, N 4902061.5 m, NAD83 / UTM 10N
(EPSG 26910). Subtract 636.25 m NAVD88 from each elevation. The anchor
is inside the Anderson Creek catchment. The survey transect at world
X = 7.9453125 m has its own local stage. The creek workbook supplies no
transformation from the wading tape to this LiDAR grid or NAVD88.
The location of the gravel trial, raised road, sill and placement of the
measured cross section within this catchment are design choices. The
wading transect in `src/divide/alluvium.rs` comes from the
[Anderson Creek surveys](https://www.hydroshare.org/resource/51bbc4e748b04656b0d61ee4187eb5bc/)
(Hempel & Lewis, 2018, Oregon State University, CC BY 4.0;
`Anderson_Discharge.xlsx`, sheet `052314`, with other survey dates kept
independent). See `LICENSE.md` for full attribution.

## What runs

At each pitch the signed little-endian 16-bit height array is followed by
a byte per post of flow convergence. X advances fastest, then Z from
south to north. All levels are centred at the same physical anchor.
The regional mosaic starts in NAD83 geographic coordinates (EPSG 4269).
The builder uses the project raster at native sampling and area means at
4 and 16 m. Where the project raster ends, the regional mosaic comes in
over a 96 m margin. Regional resampling is bilinear below 64 m and an area
mean at 64 and 256 m. Every row in the table is an error against the
resampled input before runtime interpolation.

| Pitch in m | Posts per side | Half span in m | RMS coding error in mm | Peak error in mm |
|---:|---:|---:|---:|---:|
| 1 | 769 | 384 | 1.444 | 2.50 |
| 4 | 641 | 1,280 | 3.566 | 6.25 |
| 16 | 513 | 4,096 | 14.442 | 25 |
| 64 | 513 | 16,384 | 21.634 | 37.5 |
| 256 | 513 | 65,536 | 36.082 | 62.5 |

These errors bound digital encoding only. Absolute accuracy, unresolved
features, temporal change and the enlarged support of distant triangles
are separate sources of error. `src/divide/survey.rs` uses tensor cubic
interpolation for the ground and its gradients, blending levels from
85.5% to 98.5% of each radius. That gradient includes the derivative
of the blend. At the last level the signed-address procedural relief
takes over. Neither the survey nor the physics repeats at that radius.

Pit filling applies only to drainage routing. We use the sorted
[Priority-Flood](https://arxiv.org/abs/1511.04463) frontier. Each source
post contributes one unit of area. It routes to all lower neighbours
in proportion to gradient times contour width. The diagonal coefficient
is one half the cardinal value for equal drop. Flats follow the predecessor
recorded during the fill. The sum over all boundary outlets must match
the input post count. The stored logarithm has range 0 to 16 and uses
contributing cells divided by local slope with a minimum slope of 0.01.
As in [Sørensen et al.](https://hess.copernicus.org/articles/10/101/2006/),
routing and slope definitions matter. This dimensionless relative wetness
index helps sort local material. Hydraulic fluxes use the evolving stocks.

## One-metre hillslope fields

`field.py` starts at the decoded metre data. It keeps the central 561 by
561 posts so a 100 m horizon has full support on every side. The four
interleaved byte lanes in `field.bin` use the ranges in `field.json`.
There are no albedos or camera-dependent terms.

1. Following [Nobre et al.](https://www.sciencedirect.com/science/article/pii/S0022169411002599),
   trace the steepest descending D8 route or the flat predecessor to
   the first post with at least 1,024 m² of contributing area or to a
   boundary outlet. Store the square root of the vertical difference
   in metres over 0–6, then square each decoded value before interpolating.
   The channel threshold is an assumed drainage scale. A mapped channel
   is a potential flow path, not a permanent pond.
2. Subtract each of three square neighbourhood means from the source
   height. Radii of 3, 12 and 48 m give RMS departures of 0.0882, 0.3331
   and 1.7342 m. Divide by these values and combine with weights 0.40,
   0.35 and 0.25. The signed result separates toes and swales from crests.
3. Measure the maximum slope angle along 13 upwind rays from 235° to 295°
   at 5° intervals. Average their angles in radians. This follows the
   [Winstral, Elder and Davis shelter method](https://journals.ametsoc.org/view/journals/hydr/3/5/1525-7541_2002_003_0524_ssmowr_2_0_co_2.xml).
   The 265° wind comes from their Colorado example. It is a controlled
   forcing assumption for this valley.
4. Sum positive incidence on the local slope at eleven solar hour angles,
   one hour apart about noon. Mask rays obscured by terrain. Divide by
   the directly lit horizontal dose. We use latitude 44.2677354° and a
   selected declination of −8°. Cloud, diffuse radiation, vegetation,
   longwave exchange and distance beyond 100 m do not enter this index.

Bilinear sampling fades to the regional slope proxy over radii 220–278 m.
The survey supplies relief. The lab places it in the Colorado Rockies
at the latitude and height in `season::SITE`. The starting date and
location are shared with the live sky. Annual precipitation of 650 mm,
uniform storms and a distance inland of 1,200 km are assumptions.

The orbital year of `oxel_sky::climate` supplies snow and melt at 50 m
height intervals and 25 slope directions. The local solar ratio divided
by the open-plane estimate approximates horizon shade. The shelter angle
and relative height weight snowfall before melt. Beyond the field, the
slope towards the west measures exposure and the height above chords
between neighbouring posts distinguishes ribs from hollows. The lab
supplies canopy cover for interception and shade. The slope loses snow
from a rise of one in two to one in one.

The end of a patch tapers over the relief of the ground. Snow density,
the wind and shade coefficients and the taper are assumptions. No local
snow survey calibrates them. This sets only the initial ice mass.
Subsequent thaw, runoff, contact and transport follow the same physical
columns used for the mesh. Exposure contrasts are sensitivity tests.
Gauge and layer residuals are measured separately in `tests/divide/landform.rs`.

## The track

`route.py` lays the track out on the smoothed metre data. In rows of 4 m
it finds the line that climbs, tilts and bends least, from the ford up the
valley and from the start the other way, 288 m each. The steepest grade is
0.15, the tightest bend 15 m, as on narrow forest roads. `route.bin` holds
X of the middle and the height of the edges for each 8 m of Z, as f32.
The grade lies 0.10 m above the smoothed ground. Crown, ditches and banks
are parameters in `src/divide/track.rs`. It writes the file again, always the same:

```sh
python3 -I -B route.py
```

## Reproduction

From this directory, verify the shipped bytes with Python 3.11 or later.
Regular Rust builds embed the files and need no Python or network.

```sh
python3 -I -B build.py
python3 -I -B field.py
```

For a full comparison use Python with NumPy and rasterio. The original
environment used NumPy 2.5.5, rasterio 1.5.2 and GDAL 3.12.2. Choose an
external directory for the large, untracked files. `--download` only
fetches missing source files. Remove this flag to verify existing ones.
The source hashes guard against changes to the USGS current URLs.
Append `--write` to the first command and replace `--rebuild` with
`--write` in the second only for deliberate regeneration.

```sh
python3 -I -B build.py --sources "$HOME/.cache/oxel-usgs" --download
python3 -I -B field.py --rebuild
```

See `LICENSE.md` for USGS credit and limitations.
