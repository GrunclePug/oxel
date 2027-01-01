# oxel-coat

What sticks to things: a texture over the whole surface of any object that says how much soil, snow, ice and water sits where, and what the motion of the object, rain, frost and air do to it.

## What it computes

- **A texture over any mesh (`Surface`)**: triangles become charts on a picture of 8x8-texel tiles. Each texel knows its place, normal and exact area, and its links to its neighbours lead across every seam. It also knows from which sides something can come to it in a straight line, so a roof keeps rain off and nothing gets inside. All objects of one shape share it.
- **What lies there (`Coat`)**: for each texel and material one 32-bit whole number, 24 bits of weight in steps of 10 mg/m² up to 168 kg/m² and 8 bits of packing, from which its thickness follows. Tiles exist only where something sticks. What a tile covers is in one place, and tiles that lie close together form groups, so what is far from a group passes it by at once.
- **What motion does (`Coat::step`)**: gravity, turning and shaking pull at each texel. By the laws in `oxel_soil::matter::coating` the layer holds, creeps, runs, gathers at edges, or leaves as a `Piece` with the velocity of the place where it was.
- **What the air does (`Air`, `Cloud`)**: rain, snow, spray and dust stay on the faces that come towards them. Water dries (Penman 1948), freezes and thaws with the heat of the skin below it.
- **What it dips into (`dip`, `Bed`)**: all of a thing that reaches below the surface of soil, snow or water is in contact, sides and underneath included. What comes out of the ground takes a layer along whose thickness follows from its strength, and leaves some on the next road. Water soaks it, wears it off, and leaves a film.
- **What hits it (`splash`)**: a lump of mud or snow comes down as a crowd of splats on the side that it came to, long ones where it comes in low. What does not hold goes back to whoever threw it.
- **What floats around it (`settle`)**: dust, mist and powder settle on all sides. Groups of tiles save it up and lay it down once one could see it.
- **What it weighs (`Coat::load`)**: mass, first and second moments about the origin of the object.

No object has code of its own for any of this. A wheel throws mud because it turns.

## Starting points

- `Surface::new(corners, triangles, pitch)`, then `Coat::new(surface, Base::PAINT)`.
- `Coat::put`, `take` and `spread` for whole steps of weight, `step` for time.
- In a world of `oxel-ground` one call does all of it: `Domain::wear` once a tick with where the thing is now, or `Domain::act_on` with its motion for what turns fast. Everything below is for worlds of another kind.
- `dip` before each `step`, with a `Bed` for the ground.
- `Coat::tune` with `Base` and `Habits`, the parameters of the surface and of everything that sticks. Both can be turned while the game runs.
- `oxel_scene_render::coat` draws any coated thing in the picture of `oxel-ground-render`, or only the coat over things that somebody else draws.

## Water on a mixed surface

`Surface::with_finishes` keeps the pickup's material per triangle, even where a window and its seal share one mesh. Where several triangles contribute to a texel, the largest contribution supplies its finish. A material boundary leaves the atlas and the paths across it in place. `Surface::new` keeps the coat's single configurable base.

The contact angle describes a cap's shape. The amount left after draining also depends on roughness, pinning and contact angle hysteresis. The model sets those two inputs separately. A retained gram per square metre is equivalent to a uniform micrometre of water.

| Finish | Static angle | Residual g/m² upright | Basis |
| --- | ---: | ---: | --- |
| Glass | 25° | 30 | [Water adhesion tests, table 1](https://urbanphysics.net/2006_BAE_meas_accuracy_Preprint.pdf#page=18) report 24.9° and 30 ± 4 g/m² on ordinary glass. |
| Paint | 70° | 55 | [Vehicle panels, table 4](https://d-nb.info/1241532567/34#page=10) give 57° on painted aluminium. [Clear coat measurements](https://www.kruss-scientific.com/files/kruss-ar258-en.pdf#page=2) span 70–81°. Retention is an estimate near that of acrylic. |
| Plastic trim | 94° | 65 | The adhesion tests give 93.5° on PVC, with 60–70 g/m² across acrylic and PVC. Actual trim varies. |
| Exposed metal | 84° | 60 | [Stainless steel measurements](https://iopscience.iop.org/article/10.1149/2.1271702jes/pdf#page=6) give 81–87°. Retention is an estimate for clean uncoated metal. |
| Rubber | 103° | 78 | [Elastomer measurements, table 4](https://www.mdpi.com/2076-3417/7/10/1029) give 101–108° for SBR and EPDM. Retention is an estimate for rough rubber. |

A pass through water tops up the film at the actual immersed spots. Vertical withdrawal can entrain more. Repeated passes draw only the shortfall. On a large mesh, workers can read the cached heights to find contacts together. They apply the transfers in surface order so they always agree on who drew the last water from a shallow cell. A local bed can supply its grid spacing to share lookups within the same column. Without a grid, the waterline is sampled directly at contact.

The retained water is the pinned layer. Only excess water can run down a slope. The test for motion uses the tangential pull including air shear, independent of how many neighbours the texel has. Where there is loose water on soil, a meniscus up to 0.1 mm deep can also lodge between protruding grains. The pores are accounted for separately. Narrow tracks conduct the excess faster than a uniform sheet of the same mean depth. The model uses an estimated 0.48 mm track depth and the film speed from `oxel_soil::matter`. At a lower edge, the excess must fill a pendant drop before detaching.

Temperature is stored per tile. Air movement speeds vapour exchange. Sun heats exposed surfaces in proportion to their upward projected area. The game supplies an estimated local heat flux above the running engine. The model also increases evaporation at a thin wet edge, where vapour can diffuse sideways. [Measurements of drying drops](https://pubs.acs.org/doi/10.1021/acsomega.9b04310) support the direction of the effect on wettable surfaces. The estimated enhancement of up to 65% tapers on rounder drops. Immersed spots do not evaporate, run or emit drops.

A current erodes the deposited mass over the entire immersion time, including the time between checks on a resting object. Each spot sees its local relative speed, including spin. The model uses the [single-grain pickup law, equation 1](https://www.leovanrijn-sediment.com/papers/Pickup2019.pdf#page=1) for loose sand, with a critical Shields number of 0.05 and the same high-stress reduction as the stream bed. Applying the bed law to a thin coat and extending it to gravel are estimates. Dirt and mud have cohesive erosion thresholds. Each component gets a share of the exposed area proportional to its dry mass.

A fully immersed group also returns dust that had not yet made a visible deposit. A washed surface can then rest while turning. Each moving step checks all the ground and water columns covered by a sphere swept between its two positions. A missing column, a shallow edge, a new deposit or a change of finish calls for the regular checks again.

## Mud carried out of a bog

The [light truck trial, tables 1 and 2](https://library.dbca.wa.gov.au/Journals/080044/080044-08.02.pdf#page=18) gives 26 lb of air-dry soil leaving the mud, 19 lb lost within 7½ chains (151 m) and 7 lb retained at 10 chains (201 m). Of what fell, 67% fell within 1½ chains (30 m). The report estimates that moisture adds a fifth to a third of the dry weight. In a different trial, [ERDC/CERL TN-08-1, p. 1](https://weedeco.msu.montana.edu/rangewildland/Reducing_seed_dispersal/documents/ERDC-CERL_TN-08-1.pdf#page=1) gives 50 lb as common on moderately dirty vehicles and 100 lb dry as plausible. These are whole-vehicle observations. The rig uses 15–50 kg wet as an estimated range for a muddy pickup.

Incoming wet splashes can form a cake a few millimetres deep. Further impacts return the excess to the moving parcel with its water. This local thickness is an estimate calibrated on the rig. It does not limit what the tread can press into soft ground.

Use `Coat::rolling` on panels supported by wheels in contact with the road. The loose portion fractures in patches. An exponential survival curve with 33% left at 30 m has a length scale of about 27 m. Only thick, wet, fine-grained deposits can break this way. The bonded smear is an estimate. The split is sampled over the actual distance travelled during the step. Pieces take their share of the bound water when they leave. Pressed and immersed spots keep their ordinary exchange with the ground or stream. The pickup rig checks the remaining dry mass separately from water so evaporation alone cannot pass it.

## Why whole numbers

What one side loses the other gains, to the last step, in any order. A graphics card can only add to a texture in parallel in 32-bit whole numbers, and it gets the same sums as the processor. Moves smaller than a step happen by chance with the right mean, by dice that depend on nothing but the texel and the tick.

Measured with `examples/formats.rs`: 200 g/m² of dust in ten thousand parts on 10 kg/m² of mud, a film that runs around a ring for a minute, and a thousand drops on one texel in two orders.

| Weight as | Bytes | Dust that stays | Change of the total | Error of the film | Same in any order |
| --- | --- | --- | --- | --- | --- |
| 16-bit float | 2 | 0 % | 130 % | 133 % | no |
| 16-bit whole number | 2 | 90 % | none | 1.8 % | yes |
| 16-bit square root | 2 | 0 % | 2.6 % | 4.2 % | no |
| **24-bit whole number** | 3 | 100 % | none | 0.01 % | yes |
| 32-bit float | 4 | 100 % | 0.015 % | 0.01 % | no |

The fourth byte holds how tightly the material is packed, and so its thickness.

## What it costs

Milliseconds a step at 60 steps a second, with `examples/cost.rs`, eight workers and little else on the PC. Tiles take turns at 30 looks a second.

| The body of a pickup, 45 m² with texels of 2 cm | ms |
| --- | --- |
| clean, at 15 m/s | 0.07 |
| in thick dust at 15 m/s | 0.4 |
| stands in 20 mm of rain an hour | 0.3 |
| the same at 15 m/s | 1.4 |

| A wheel of 1.2 m² with texels of 1 cm | ms |
| --- | --- |
| clean, or with mud that holds | 0.0 |
| rolls through deep mud at 10 m/s | 0.5 |
| the same at 30 m/s | 0.9 |
| 14 kg/m² of mud all over, spun up to 60 rad/s | 1.9 |

## Limits

- A finite bed supplies each contact in surface order. Workers can read its cached heights together, update the films on separate objects and share the tiles of a large object.
- Objects are rigid. A person, a cloth or a tree needs a motion for each of its parts.
- A shape shelters itself. A moving component can also supply a `Shelter` in the frame of its carrier. The pickup uses the body boxes for the path from the sky to its wheels. Separate objects in the wider scene do not cast these rain shadows.
- Retention on rough or dirty finishes and the strength of dried mud are estimates. See the table above and `oxel_soil::matter::coating` for the assumptions.

## Tests

```sh
cargo test -p oxel-coat
```

`tests/surface.rs` checks the texture on boxes, drums and a spiral ramp, `tests/coat.rs` what happens to a coat, `tests/dip.rs` what comes along from the ground and from water, `tests/splash.rs` lumps that hit a thing, and `tests/published.rs` compares it with published experiments.
