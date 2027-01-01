# What the fixture hall measures

The [catalogue](../crates/oxel-validation/src/scenes.rs) contains 23 experiments.
The wheel and flange workbenches are also playable. The mint trace is the
response of the running scene. Amber can be a measured series, an analytical
estimate, a limit, or a gauge. A limit drawn across a time interval is a benchmark
for that interval. Its horizontal extent does not imply a measured history.
The board interpolates between points of a single increasing reference curve
only. A signed gap means
simulation minus reference in the units on the vertical axis.

These readings use elapsed seconds at 60 Hz. Each run starts afresh.
The [scene checks](../crates/oxel-validation/tests/scenes/scenes.rs) also
exercise 30 and 144 Hz. The [specific guards](GUARDS.md#hall-guards) cover
the quantities that need more than a completed run. For the experiments
with reference data, see the [source notes](../crates/oxel-validation/data/scenes/SOURCES.md)
and the [companion rigs](../crates/oxel-validation/src/rigs/subjects).
The table distinguishes direct measurements from similarity scaling,
design inputs, fitted laws and predictions. The experiment takes the stated
inputs. Comparison curves never set body positions or velocities.

| Fixture | Input and live computation | Reference and scope | Result and limits |
| --- | --- | --- | --- |
| Ball into water | Release a 7.056 kg, 0.30 m diameter rigid sphere from rest, 149.37 mm above equilibrium. Body and free surface exchange forces in a 13 × 8.44 m, 0.90 m deep tank. | [Kramer et al. 2021](https://doi.org/10.3390/en14020269), 0.5 diameter drop, run 1. The two aluminium shells meet at the equator. The top is matte black as in §2.1. Compare the equator with the ring at the measured second positive crest. The chart covers all six seconds. | At 1.602 s, 50.0 versus 55.0 mm. At 6 s, -14.6 versus -0.15 mm. Mean absolute error 6.7 mm over the sampled record. The coarse water grid and reflecting boundaries do not reproduce the laboratory wave absorption. |
| Ball into sand | Release 850 kg of concrete from rest 5 m over a 2 m loose sand layer. Gravity, collision and soil deformation give the penetration. | [Calvetti and di Prisco 2012](https://doi.org/10.1680/geot.9.P.036), fig. 8. A single drop gave 0.35 m. | Final depth 331 mm. The ring marks the centre height at that depth. The rig allows 0.05 m for the scatter of the fit. |
| Pipe flange | The impact driver selects each successive M16 nut. The lower ring rides on the pipe, loses support on release and hits the braces by contact. | ASME B16.5 4-inch Class 150 lap-joint dimensions with metric fasteners substituted. Compare travel to the brace geometry and time through the interval from 5 to 30 cm to gravity at the measured entry speed. | 379.8 mm to the stop, expected 379.8 mm. Transit 170 ms, ideal 172 ms. Pipe friction and contact with remaining bolts can delay the fall. This checks mechanics with no measured release time. |
| Tarpaulin in a storm | A 480 g/m² canvas, one corner untied, responds to wind rising from 3 to 46 m/s in 16 s. The peak speed is in the [category 2 range](https://www.nhc.noaa.gov/aboutsshws.php). Ties tear on the solver's filtered force. A broken tie contributes its final load once. | [Monarflex IcoScaff Clear data sheet](https://monarflex.com.au/wp-content/uploads/2019/04/Data-Sheet-IcoScaff-Clear-1.pdf), p. 1, 300 N eyelet pull-out rating used as a design input. | 9 torn eyelets. Peak sampled load 302.0 N. The reference sheet is lighter and has eyelets at 100 mm spacing. The hall uses canvas with 800 mm spacing. There is no measured failure sequence for this arrangement. The number of torn ties changes with folding and contact. At 144 Hz eight tore, one fewer than at 30 and 60 Hz. |
| Puff in wind | Release a single dust puff 2 m up in a 6.5 m/s wind at that height. Interpolate scatter where its centre crosses each station. | Smith and Hay 1961 in [Slade 1968](https://digital.library.unt.edu/ark:/67531/metadc1031834/), table 4.22. Ten spore releases gave crosswind standard deviations of 4.2, 8.9 and 13.8 m. | Predicted 4.03, 7.74, 11.08 m at 100, 200 and 300 m. This tests dispersion of a puff as a whole. |
| Motorcycle lean | The playable bike steers and balances in the displayed road domain. Use the velocity and yaw rate of its rigid body to compute equilibrium lean. | Cossalter, *Motorcycle Dynamics*, 2nd ed., ch. 1, 2006. Steady roll satisfies tan(φ) = vω/g. | Final roll 35.1°, ideal 31.9°. Transients and tyre width shift the roll away from the ideal line. |
| Print under new snow | Press a tread and a pad with 20 mm deep grooves at 249 mm centres into soil. Add 255 mm of snow and remove it with the excavation tool. Read soil height separately from the snow surface. | [Filhol and Sturm 2019](https://doi.org/10.1017/jog.2018.104), fig. 7d. Compare the fraction of the original relief still visible. The laboratory series uses 77 mm as the original height. The buried tread has a separate conservation check. | At 117 mm of new snow, 0.444 versus 0.364. At 255 mm, 0.264 versus 0.253. The first reading exceeds the upper bound of 0.429. The programmed snowfall is accelerated. It does not model hours of drifting between deposits. |
| Wheel in sand | A weighted all-terrain tyre runs in loose sand. Motors target 1 m/s and 60% slip based on nominal radius. Find the lowest point across each section after passage. | [Ravichandran 2024](https://vtechworks.lib.vt.edu/server/api/core/bitstreams/6d40e5b2-91f7-4fc3-a215-8130728905ca/content), figs. 6.4–6.7. Held-out slip, diameter scale 0.88/0.785 and corresponding load scaling. | Mean rut 44.9 versus 43.7 mm. The measured rut is 39 mm before scaling. The 20% case helped fit the soil model. |
| Column of sand | Let a cylinder of radius and height 1.4 m collapse on a hard base. Read the edge along one radius where sand exceeds 5 mm. | [Lube et al. 2004](https://doi.org/10.1017/S0022112004009036), eqs. 4–5. The runout fit at aspect ratio 1 is 2.24 initial radii. | Final radius 3.00 versus 3.14 m. Grid resolution and the selected depth threshold affect the reported edge. |
| Waves on a beach | Drive two lanes with the same cnoidal wave. A crate rides over mobile sand in the front lane. In the smooth lane, take the crest minus trough of the phase-averaged surface along the centreline. | [Ting and Kirby 1994](https://bpb-us-w2.wpmucdn.com/sites.udel.edu/dist/0/7241/files/2018/03/CACR-94-20-zltfg2.pdf#page=13), figs. 3–4. Smooth 1 in 35 beach, 0.60 m wide. Froude length scale 2.8125. Laboratory wave heights were 94, 75.7, 57.2 and 39.5 mm. | After 29 complete waves in the mean, largest gap 27.9 mm at 22.50 m. Both records use 200 phases. The flume averaged 102 waves. The hall shows the first six waves individually while the tank fills, then accumulates a mean and updates the graph and gauge frames after each complete wave. |
| Wheel in snow | A weighted tyre rolls through 150 mm of 200 kg/m³ snow. Read the post-pass rut behind the wheel. | [Richmond 1995](https://coldregionsresearch.tpub.com/CR95_07/CR95_070009.htm), CRREL Report 95-7, table 1, HMMWV first axle. Set load from 101.8 kPa over 0.35 × 0.30 m. | Mean rut 77.8 versus 80 mm. A single tyre represents one wheel path of the first axle. |
| Plate on loam | Apply a pressure ramp through the ground contact API over 15 × 30 cm. A massless indicator follows the surface. Plot sinkage at equal pressure, including the one-second hold. | [Rashidi et al. 2012](https://www.idosi.org/mejsr/mejsr12(10)12/9.pdf), table 6. Loam at 1460 kg/m³ and 6% water by mass. | At 240 kPa, 47 versus 49 mm. At 436 kPa, 58 versus 104 mm. Too stiff at high load. This tests a pressure footprint. It does not test inertia or bending of a plate. |
| Bolted joints | Apply motor torque to two sliding through-sockets. Hex contact turns the M12 nuts. Thread flanks, seats, shanks and the metal or rubber interfaces carry force. Shake, reverse the motor, and let the same bodies fall into the tray and onto the floor. | [Fastener source notes](../crates/oxel-bodies/data/bolts/SOURCES.md), ISO metric geometry and VDI 2230 torque balance. Junker 1969 motivates transverse shaking. | Rubber joint, 20.52 versus 20.53 kN under the wrench. At 22 s, 14.34 kN. A 10× enlargement is for display. The law shares friction inputs with the simulation. The post-shake loss is a prediction, without a measured shaker trace. |
| Strapped crate | The pickup accelerates and brakes twice from 12 m/s with a 200 kg crate. Elastic webbing exerts equal and opposite forces. The operator removes it at rest before the second run. | MariTerm 2008, *Practical Tests with Timber Deck Cargoes*, §4, friction 0.43–0.48. EN 12195-1:2010 eq. 10 with 0.46 friction and a chosen 1.1 g braking load instead of the standard truck case. | Maximum movement 6 mm with the strap, 651 mm without. The zero-slip criterion applies only while strapped. |
| Dam runs over | Admit flow behind a 1.125 m sand dike. Start the clock at overflow, follow the moving crest and compare 32 s of erosion. | [Schmocker 2011](https://ethz.ch/content/dam/ethz/special-interest/baug/vaw/vaw-dam/documents/das-institut/mitteilungen/2010-2019/218.pdf#page=113), test 52, fig. 5.16. Scale heights by 1.125/0.205 and time by its square root. | At 11.71 s, 0.822 versus 1.043 m. At 32 s, 0.492 versus 0.675 m. The crest erodes too fast. Froude scaling alone cannot match grain transport. Bed-load diameter is 0.25 mm here and 2 mm in the experiment. The critical depth ratio is 0.25 here and 0.27 in the flume. |
| Boat runs ashore | Drive the landing craft up a sand beach, coast with engines off for three seconds and reverse. Read support from sand impulse and buoyancy loss from displaced volume, both averaged with the same 0.33 s time constant. | Archimedes' law gives the static weight share 1 − ρV/m at rest. This is a force balance, without a measured beaching trajectory. | At 13.95 s, the sand supports 93.3%, static estimate 93.6%. At 144 Hz those shares are 88.3% and 87.1%. Vertical acceleration, thrust and hydrodynamic forces matter while moving. |
| Stone into a pond | Drop stone and wood into 350 mm of water above mud. Time the first 1 mm positive excursion at a pole 1.4 m from the stone's centre. | Ideal fall from 1.5 m plus propagation from the near edge at √(gh). A finite splash has neither a fixed source point nor a sharp front. | First rise at 0.960 s, ideal 1.174 s. Later peaks include the wood and wall reflections. |
| Winched tree | A powered cable loads a spruce until its roots give way. Record moment against lean while resisting the pull. | [Lundström et al. 2007](https://doi.org/10.1093/treephys/27.8.1163). The 43.7 ± 11 coefficient multiplies diameter squared times height. | Peak 26.17 kN·m at 9.6°, estimate 20.98 ± 5.28 kN·m. The band concerns peak resistance. The root law uses related field data, so this is a consistency check. |
| Raft under sail | Wind loads a cloth sail attached to a floating raft. The drive falls after 14 s and the raft coasts. | Hoerner, *Fluid-Dynamic Drag* (1965). Balance an air plate with coefficient 1.17 against a submerged box with coefficient 0.95. | At 14 s, 0.879 versus 0.959 m/s. This ideal terminal speed applies only to steady wind. |
| Snow, slush, mud | Condition the same column through 0, 36 and 132 hours of thaw. A driven wheel crosses these three initial states in sequence. | VTI meddelande 911A, snow traction. The expected pull/load range of 0.20–0.33 only covers the first strip. | Mean pull/load 0.224, 0.273, 0.174 over 0.5–1.2, 2–3 and 4.2–5.2 m. The two later strips illustrate changes in grip without an independent measured curve. |
| Wheel in mud | On clay at 12 kN and 20% target slip at the loaded radius, subtract tyre compression from the hub drop while loaded. | [Turnage 1972](https://archive.org/details/DTIC_AD0751750), WES TR 3-666 report 8. Sinkage range of 5.5–12% of unloaded diameter. | Mean loaded sinkage 27.7 mm versus 48.4–105.6 mm. Low sinkage is a miss. A post-pass rut is a different quantity. |
| Dam break in a flume | A 150 mm head breaks onto an 18 mm wet floor at 2.22× length scale. Split steps at each scaled shutter time and keep both plotted profiles until the next one. | [Jánosi et al. 2004](https://doi.org/10.1007/s00348-004-0804-4), digitised photographs. Compare at the original points with time scaled by the square root of length. | Last profile at 0.791 s, mean absolute error 15.8 mm. An instant opening and depth-averaged model cannot resolve the curling wave. |
| Dam break on a box | Release 550 mm of water against a 161 mm obstacle. Four frames show the measurements. The double bar is the gauge 1 m from the gate. | [Kleefsman et al. 2005](https://doi.org/10.1016/j.jcp.2004.12.007), MARIN tank, gauge H2. | Peak 0.364 m at 1.95 s versus 0.333 m at 1.80 s. Mean absolute error 16.8 mm. Footprint rounded to three cells by one. The trace uses the experimental clock, without fitting a delay. |
| Wheel workbench | A player chooses fingers, a spanner or driver. Actual tool contact, thread friction and the conical seat determine preload and wheel position. | ISO thread geometry, a measured wrench response and the [fastener checks](../crates/oxel-bodies/data/bolts/SOURCES.md). | The gauges report clamp force, peak sampled socket torque and centre offset. This is an interactive bench with no prescribed result. |
| Flange workbench | The same tools act on a gasketed joint. With the last nut clear, the ring may slide on the pipe and settle on its supports. | The flange geometry and contact checks are shared with Pipe flange. | The third gauge reports the lowest gasket stress in MPa. It gives no pressure-vessel or sealing certification. |

## What actually runs

The [lab](../games/lab/src/craft/exhibit.rs) passes the elapsed time and
the displayed world straight to the selected experiment. The experiment
chooses initial conditions, apparatus, controls and instruments. There is
no playback of reference positions. These runs use stock settings with
the loads, surfaces and boundary conditions stated above. They exercise
different parts of the game.

- The two ball drops and the pond use `oxel-bodies` in an `oxel-ground`
  domain. The column, plate, tread, puff, both dam breaks and overtopping
  read the domain itself. The plate is a pressure footprint, and the snow
  experiment uses the deposit and excavation tools. See [the cases](../crates/oxel-validation/src/scenes/cases.rs).
- The three [wheel bins](../crates/oxel-validation/src/scenes/soil_bin.rs)
  and the thaw strips use one pickup tyre on a weighted carriage. Speed
  controls apply bounded force and torque. The strapped crate uses the
  whole pickup. The [motorcycle](../crates/oxel-validation/src/scenes/bike.rs)
  and [landing craft](../crates/oxel-validation/src/scenes/shore.rs) use
  the playable vehicles and the ground under them.
- The [beach](../crates/oxel-validation/src/scenes/beach.rs) drives waves
  at the boundary. The sail and tarp use `oxel_bodies::cloth` coupled to the
  world. The [winch](../crates/oxel-validation/src/scenes/winched.rs) pulls
  a tree in `oxel-plants`.

## How to read the mechanisms

The powered sockets of Bolted joints, the nuts and both plates stay in one
contact solver through release, flight and landing. A change of motor
direction is an input. Torque reaches a nut only through its flats.
Disconnecting a socket leaves its nut untightened. The solver also has
to reproduce thread pitch and the gravitational acceleration of the nut
once clear. The rig tests change torque and friction separately.

In Pipe flange and the two interactive benches, the playable workbench
couples the fastener solver to the world's free rigid bodies. A part past
the final thread enters the world with its current position, orientation,
linear velocity and spin. A hand still on a nut can draw it clear with
a bounded grip. A dropped part can collide with the terrain, bench and
other parts. The hand motion between the rack and the joint is a tool
command. The fastener motion is computed from contact.

The amber circle on each workbench shows the selected nut. Read the
wheel diagram face on and the flange diagram from above, with the worker
at the bottom. A dot fills in proportion to the bolt tension divided by
the lower of the axial yield load and the nut's stripping load. A red dot
means the tension exceeds that comparison load. Bending and twisting can
also damage a fastener.
