# Sources

Read by: **full**, **part**, **abstract** (or a search result only), or **not read** (known through the source named). Numbers in `expected.json` say "digitised" where they come from a plot.

## Propeller

| Source | Year | Used for | Read |
|---|---|---|---|
| Oosterveld and van Oossanen, [Further computer-analyzed data of the Wageningen B-screw series](https://doi.org/10.3233/ISP-1975-2225102) | 1975 | Thrust and torque polynomials, blade shapes. Three copies agree | full |
| Roddy, Hess and Faller, [Four-quadrant Wageningen series](https://web.archive.org/web/2016id_/http://www.dtic.mil/dtic/tr/fulltext/u2/a455497.pdf), NSWCCD-50-TR-2006/004 | 2006 | All directions of flow and turning. Tests of MARIN, 1984. Three misprints corrected | part |
| SVA Potsdam, [PPTC propeller VP1304](https://www.sva-potsdam.de/en/potsdam-propeller-test-case-pptc/), reports 3752 and 3753 | 2011 | A modern blade, open water and cavitation. Free to use with the name of SVA | part |
| Mitchell, Sampson and Atlar, [KCA series](https://www.marinepropulsors.com/proceedings/2013/4A.2.pdf) | 2013 | Thrust breakdown by cavitation (tests of Gawn and Burrill, 1957) | full |
| Kozlowska, [Hydrodynamic loads on marine propellers subject to ventilation](https://ntnuopen.ntnu.no/ntnu-xmlui/handle/11250/2609896), NTNU | 2019 | Thrust near the surface, how fast air comes and goes | part |
| Kozlowska, Dalheim, Savio and Steen, [JMSE 8(1) 31](https://doi.org/10.3390/jmse8010031) | 2020 | Turns until air reaches the blades | part |
| Koushan, Spence and Savio, [smp'11 FB2-2](https://www.marinepropulsors.com/proceedings/2011/FB2-2_Koushan.pdf) | 2011 | A second propeller near the surface | part |
| van Broekhoven, [thesis, TU Delft](https://repository.tudelft.nl/file/File_0c02e94a-7c35-44d3-926e-714f782e03d8) | 2025 | Thrust in slanted flow | part |
| Dubbioso, Muscari and Di Mascio, [smp'13 6B.2](https://www.marinepropulsors.com/proceedings/2013/6B.2.pdf) | 2013 | Side force in slanted flow. CFD, no measurement found | part |
| Sileo and Steen, [smp'11 TA3-4](https://www.marinepropulsors.com/proceedings/2011/TA3-4_Sileo.pdf) | 2011 | The pull to the side astern comes from the swirl on the hull | full |
| Hamill and Kee, [Predicting axial velocity profiles within a propeller jet](https://pureadmin.qub.ac.uk/ws/files/81370503/Gerard.pdf) | 2016 | Speed of the jet. Supersedes the older formulas for its core | part |
| Blaauw and van de Kaa, Erosion of bottom and banks by screw race | 1978 | Speed at the bed. Hamill and Kee find it too high near the propeller | not read, through them |
| Penna, D'Alessandro, Gaudio and Tomasicchio, [Propeller scour](https://air.unimi.it/bitstream/2434/752710/3/J.20_OE_188_2019.pdf) | 2019 | Depth of the hole, nine tests | part |
| Cui, Lam, Zhang, Sun, Robinson and Hamill, [JMSE 7(10) 339](https://doi.org/10.3390/jmse7100339), CC BY 4.0 | 2019 | Single- and twin-propeller time-series sandbed scour | part |
| Pitt and Peters, dynamic inflow | 1981 | Mass of water that moves with the disc | not read, from memory |
| Fossen, [MSS](https://github.com/cybergalactic/MSS), MIT | 2026 | Check of the B-series coefficients | part |

## Rudder, engine and turning

| Source | Year | Used for | Read |
|---|---|---|---|
| Whicker and Fehlner, [DTMB report 933](https://archive.org/details/DTIC_ADA014272) | 1958 | Lift, drag and stall of short wings, ahead and astern. Still the usual base | part |
| Kinnaman, [AD0828948](https://archive.org/details/DTIC_AD0828948) | 1968 | Stalled lift, and stall later in a jet | part |
| Liu and Hekkenberg, [Sixty years of research on ship rudders](https://repository.tudelft.nl/file/File_f1f4ad2a-81d5-4b6c-99d5-eee165dfeb73) | 2017 | Overview | full |
| Lotovskyi, Moreira and Teixeira, Ocean Engineering 342, 123111, CC BY | 2025 | KVLCC2 and its turning circle by MARIN | part |
| Yamaha, performance bulletins (Warrior V198 DC with F225, 2019, and three others) | 2011–2025 | Speed and fuel against engine speed. Yamaha calls them approximate | full |
| Yamaha, [V MAX SHO](https://yamahaoutboards.com/outboards/v-max-sho/v-max-4-2l), fact sheets of the F150 (2023) and F225 (2026), [115 to 30 hp](https://yamahaoutboards.com/outboards/115-30-hp/70-30-hp) | 2023–2026 | Size, cylinders, compression, gear and power of four outboards. The engine itself is that of `oxel_vehicle::burn` | part |
| Mercury Marine, [V12 Verado 600 hp](https://www.mercurymarine.com/en/us/v12/), and [its weight of 1260 lb](https://www.thefisherman.com/article/product-spotlight-mercury-600-verado-v12-outboard/) | 2021 | Power and weight of the strongest outboard that is sold: 447 kW and 572 kg | part |

## Hull

| Source | Year | Used for | Read |
|---|---|---|---|
| Chambliss and Boyd, [NACA TN 2876](https://ntrs.nasa.gov/citations/19930083757) | 1953 | Captive tow at fixed trim, table I | part |
| Savitsky, [Hydrodynamic Design of Planing Hulls](https://doi.org/10.5957/mt1.1964.1.4.71) | 1964 | Lift, pressure centre and wetted lengths, worked example in table 2 | part |
| Fridsma, [Rough-water performance of planing boats](https://archive.org/details/DTIC_AD0708694), Davidson R-1275 | 1969 | Drag, trim, motion in waves of 19 forms | part |
| Zarnick, [Nonlinear mathematical model of planing](https://archive.org/details/DTIC_ADA052039) | 1978 | The idea of strips that take up momentum | not read, through Garme |
| Garme, Improved time domain simulation of planing hulls in waves by correction of the near-transom lift | 2005 | Pressure that falls towards the transom | abstract; its constant 0.34 from memory |
| Zhao and Faltinsen, Water entry of two-dimensional bodies | 1993 | A steep bottom slams less hard than Wagner has it | not read, from memory |
| Wagner, impact on the surface of liquids | 1932 | Water that climbs a bottom | not read, from memory |
| Metcalf, Faul, Bumiller and Slutsky, 47-foot lifeboat series, ADA441286 | 2005 | A wide workboat | part |
| Brown and Klosinski, Davidson [R-2614](https://archive.org/details/DTIC_ADA282728) and [R-2632](https://archive.org/details/DTIC_ADA291862) | 1994 | Side force askew, inertia and damping in roll | part |
| CSS/TR-97/25, ADA351983 | 1997 | Drop tests | part |
| Kajitani et al., Cooperative experiments on the Wigley hull, ADP003037 | 1983 | Wave resistance | part |
| Michell, The wave-resistance of a ship | 1898 | The same from theory, computed here | not read |
| IIHR, [DTMB 5512 static drift](https://stern.lab.uiowa.edu/efd-data/efd-data-towing-tank/5512-static-drift) | – | Side force of a frigate | part |
| Maynord, Boat waves on Johnson Lake and Kenai River, ADA398623 | 2001 | Wake heights, and speed for a given engine | part |
| IMO, 2008 IS Code, MSC.267(85), 2.3.4 | 2008 | Roll period | part |
| ONI 226, [Allied landing craft](https://www.ibiblio.org/hyperwar/USN/ref/ONI/ONI-226/ONI-226.pdf) | 1944 | LCVP: size, weight, power | part |

## Waves and code

| Source | Version, year, licence | Used for | Read |
|---|---|---|---|
| Jeschke and Wojtan, [Generalizing shallow water simulations with dispersive surface waves](https://research-explorer.ista.ac.at/record/14240), CC BY | 2023 | Splitting waves from shallow water. The way to go when a wake must run up a beach | part |
| Tessendorf, Simulating ocean water | 2001 | Waves by Fourier transform | not read, from memory |
| [RustFFT](https://github.com/ejmahler/RustFFT) | 6.4, Apache-2.0 or MIT | The transform. Linked | docs |
| [glam](https://github.com/bitshifter/glam-rs) | 0.33, MIT or Apache-2.0 | Vectors. Linked | docs |
| Kerner, [Water interaction model for boats in video games](https://www.gamedeveloper.com/programming/water-interaction-model-for-boats-in-video-games-part-2) | 2015–2016 | What games do. Its forces are set by hand | part |
| [Crest](https://github.com/wave-harmonic/crest), MIT; [VRX](https://github.com/osrf/vrx), Apache-2.0 | 2026 | Buoyancy by samples, thrust by a set curve. Not used | metadata |
| [CCBlade.jl](https://github.com/byuflowlab/CCBlade.jl); [dynbem](https://github.com/mcroomp/dynbem), MIT, Rust | 2026 | Blade elements for air. No water, no cavitation. Not used | metadata |
| OpenProp, XROTOR | GPL-3 | Ideas only, no code read | metadata |
| [Ship-D](https://github.com/noahbagz/shipd) | 2023, no licence stated | 30,000 hulls. Not used because of the licence | metadata |

## Data files

| File | Contents | Source | Licence |
|---|---|---|---|
| `bseries_kt.csv` | 39-term Wageningen B-series thrust ($K_T$) polynomial coefficients | Oosterveld and van Oossanen (1975), [doi:10.3233/ISP-1975-2225102](https://doi.org/10.3233/ISP-1975-2225102); cross-checked against Fossen's [MSS](https://github.com/cybergalactic/MSS) | Published polynomial coefficients (no data licence stated; MSS is MIT) |
| `bseries_kq.csv` | 47-term Wageningen B-series torque ($K_Q$) polynomial coefficients | Oosterveld and van Oossanen (1975), [doi:10.3233/ISP-1975-2225102](https://doi.org/10.3233/ISP-1975-2225102); cross-checked against Fossen's [MSS](https://github.com/cybergalactic/MSS) | Published polynomial coefficients (no data licence stated; MSS is MIT) |
| `bseries_geometry.csv` | Wageningen B-series radial chord, thickness, pitch-reduction and rake table ($r/R = 0.2\text{--}1.0$) | Oosterveld and van Oossanen (1975), [doi:10.3233/ISP-1975-2225102](https://doi.org/10.3233/ISP-1975-2225102) | Published geometric table (no data licence stated) |
| `bseries_camber.csv` | Wageningen B-series blade section camber ratios and nose/tail offsets derived from the section tables ($r/R = 0.2\text{--}0.9$) | Oosterveld and van Oossanen (1975), [doi:10.3233/ISP-1975-2225102](https://doi.org/10.3233/ISP-1975-2225102) | Published geometric table (no data licence stated) |
| `fourquadrant_table.csv` | Four-quadrant $C_T^*$ and $C_Q^*$ every $5^\circ$ for 14 Wageningen B-series propellers (MARIN 1984 tests, three misprints corrected) | Roddy, Hess and Faller (2006), NSWCCD-50-TR-2006/004, [Internet Archive PDF](https://web.archive.org/web/2016id_/http://www.dtic.mil/dtic/tr/fulltext/u2/a455497.pdf) | US Government work, public release (Distribution A; 17 U.S.C. § 105) |
| `pptc_geometry.csv` | Radial blade geometry of model propeller VP1304 | SVA Potsdam (2011), [PPTC](https://www.sva-potsdam.de/en/potsdam-propeller-test-case-pptc/), Report 3752 (Barkmann / Heinke) | Free to download and use; SVA Potsdam asks to be named as the source |
| `kca514_cavitation.csv` | Cavitation breakdown $K_T$ curves of KCA 514 ($\sigma_v = 6.3$ to $0.5$), digitised from plots reproducing Gawn and Burrill (1957) | Mitchell, Sampson and Atlar (2013), smp'13, [4A.2.pdf](https://www.marinepropulsors.com/proceedings/2013/4A.2.pdf) | Conference proceedings (no data licence stated) |
| `fridsma_calm.csv` | Calm-water resistance ($R/\Delta$), trim and wetted length ($l_m/b$) of Fridsma's planing hull series, digitised from figs. 5–17 | Fridsma (1969), Davidson Lab Report R-1275, [Internet Archive (DTIC AD0708694)](https://archive.org/details/DTIC_AD0708694) | US Government-sponsored report, public release (Distribution A) |
| `fridsma_limits.csv` | Upper porpoising boundaries of the trim curves in figs. 5–8, 10–11, 13 and 16–17 | Fridsma (1969), [R-1275](https://archive.org/details/DTIC_AD0708694) | Public release, Distribution A |
| `naca_2876.csv` | 18 rows transcribed from table I, 20° deadrise | Chambliss and Boyd (1953), [TN 2876](https://ntrs.nasa.gov/citations/19930083757) | US Government work |
| `scour.csv` | Propeller sandbed scour depths: 9 equilibrium tests (A1–C3) from tables 2–3 of Penna et al. (2019); single- and twin-propeller time series (60–1800 s) digitised/derived from Cui et al. (2019) | Penna et al. (2019), [doi:10.1016/j.oceaneng.2019.106294](https://doi.org/10.1016/j.oceaneng.2019.106294) ([PDF](https://air.unimi.it/bitstream/2434/752710/3/J.20_OE_188_2019.pdf)); Cui et al. (2019), [doi:10.3390/jmse7100339](https://doi.org/10.3390/jmse7100339) | Penna et al.: publisher copyright (no data licence stated); Cui et al.: CC BY 4.0 |

### Captive measurements

The 4 × 36 inch Langley model was towed at fixed trim. The selected rows span 2°, 4° and 6° and beam speed coefficients 4.58–20.65. Wet lengths and the centre of pressure forward of the trailing edge are in beams. The table gives photographed lengths. Use its keel length times the sine of trim for the computed draught (p. 5). Agreement in keel length is therefore imposed. The chine length, lift, drag and pressure centre remain comparisons. At the highest speed coefficients Savitsky's curve is an extrapolation. The two-beam maximum relief length in the solver is an empirical choice informed by these tows. The report supplies no such constant.

The eleven Fridsma points are readings from the upper trim curves, excluding bars marking diving. Allow roughly 0.05 knot per square root of a foot and 0.2° for reading the plots. LCG is measured from the stem. For the nine-inch beam, VCG is 0.294 beam. Pitch inertia is held at its design-load value at each length (p. 4). The 2° simulated swing threshold and the ±10% speed bracket are diagnostic choices. The wake filling scale was chosen with the calm-water resistance check on figure 11.

## Not obtained

Public DTIC reports came from the Internet Archive where the primary host was unavailable. Not obtained: Molland and Turnock on rudders in a jet, the first source of the KVLCC2 tests, turning circles of small craft, a landing craft model under a free licence.
