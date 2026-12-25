# Sources of `terrain-burn`

Read by: **full**, **part**, **abstract**, **search text** (only what a search page showed), or **memory** (textbook knowledge, not looked up). Numbers marked ✓ were verified directly in the primary source. The tag is the one in `expected.json`. Data file provenance and third-party licences are in [NOTICE.md](NOTICE.md).

## Burning

| Tag | Source | Version, year, licence | Used for | Read |
|---|---|---|---|---|
| cea | [NASA CEA](https://github.com/nasa/cea), on PyPI as `cea` | 3.3.4, 2026, Apache-2.0 | 320 reference points, and the coefficients of 20 gases from `data/thermo.inp` ✓ | run |
| – | Gordon and McBride, Computer Program for Calculation of Complex Chemical Equilibrium Compositions, NASA RP-1311 | 1994 | The method: least free energy, Newton on the logarithms | part |
| – | [Cantera](https://cantera.org) | 3.2.0, 2025, BSD-3 | Second opinion on three points: 3 to 4 K from CEA, 310 to 390 µs a point ✓ | run |
| – | [RocketCEA](https://github.com/sonofeft/RocketCEA) | GPL-3 | Not used because of its licence | page |
| nist | [NIST WebBook, fluids](https://webbook.nist.gov/chemistry/fluid/) | 2026, public data | Vapour pressure and density of methane and oxygen ✓ | full |

## Engines

| Tag | Source | Year | Used for | Read |
|---|---|---|---|---|
| rs25 | [RS-25 data sheet](https://www.l3harris.com/sites/default/files/2023-07/AJRD-LHX_RS-25_SpecSheet_CMYK_061423_APPROVED.pdf) | 2023 | Thrust at sea level and in a vacuum (link may be unavailable). Its area ratio of 77.5 belongs to the old throat; 69 fits the pressure and flow it names ✓ | full |
| ssme-overview | [SSME overview, JSC-19041](https://www.ibiblio.org/apollo/Shuttle/Reference/SSME%20Overview.pdf) | 1980s | Runs full at sea level, order of the valves | part |
| – | [SSME part 3](http://mail.enginehistory.org/Rockets/SSME/SSME3.pdf) | 2000s | 25 % at 2 s, full near 4 s | full |
| rcs-2010 | [445 N oxygen and methane thruster](https://ntrs.nasa.gov/citations/20100040703) | 2010 | Impulse at two area ratios ✓ | part |
| ascent-2010 | [24.5 kN oxygen and methane engine](https://ntrs.nasa.gov/citations/20100033741) | 2010 | 344 s at 129 to 1, start within 0.5 s wanted ✓ | part |
| – | Morpheus: [1](https://ntrs.nasa.gov/citations/20110014012), [2](https://ntrs.nasa.gov/citations/20140006051), [3](https://ntrs.nasa.gov/citations/20170006927) | 2011–17 | Chugging when the injector loses little pressure. Throttled 4 to 1 | part |
| dps16 | [Apollo 16 descent engine](https://ntrs.nasa.gov/citations/19740024177) | 1974 | Flow, pressure, impulse, starts, stops, throttling ✓ | part |
| as504 | [Saturn V flight report AS-504](https://www.ibiblio.org/apollo/Documents/lvfea-AS504-Apollo9.pdf) | 1969 | J-2: thrust, flows, time to full thrust ✓ | part |
| s4b-506 | [Acceptance firing of S-IVB-506N, Douglas SM-47462](https://ntrs.nasa.gov/citations/19700025070), tables 4-3 and 6-8 | 1968 | J-2: when each valve moves | tables |
| rl10 | [RL10A-3-3A modelling project, TM-107318](https://ntrs.nasa.gov/citations/19970010379), [history](https://ntrs.nasa.gov/citations/20150008246) | 1997, 2015 | Nine start times, pressure, area ratio, impulse | search text, part |
| cece-2010 | [Deep throttling of RL10](https://ntrs.nasa.gov/citations/20100032918) | 2010 | Chugging below 17 and 13 % ✓ | part |
| raptor | [Raptor](https://en.wikipedia.org/wiki/SpaceX_Raptor) | 2026 | Claims by the maker, no test report | page |
| – | Settling: [1](https://ntrs.nasa.gov/citations/19780021464), [2](https://ntrs.nasa.gov/citations/19670003851) | 1978, 1967 | Liquid stays at the outlet above a Bond number of about 10 | part |

## Nozzle and separation

| Tag | Source | Year | Used for | Read |
|---|---|---|---|---|
| – | [Stark, thesis](https://elib.dlr.de/69234/) | 2010 | The flow leaves the wall at 1/Mach of the outside pressure ✓ | part |
| morrisette-1978 | [Morrisette and Goldberg, TP-1207](https://ntrs.nasa.gov/citations/19780022611) | 1978 | Measured pressures at separation, to check the line above ✓ | part |
| – | Schmucker, [TM X-64890](https://ntrs.nasa.gov/citations/19750003989), [TM-77396](https://ntrs.nasa.gov/citations/19840011402) | 1974, 1984 | Older formula. **Superseded** by Stark, who fits more engines | part |
| – | Summerfield's rule of 0.4 | 1951 | **Superseded**; TP-1207 calls it inadequate | through TP-1207 |

## Exhaust and ground

| Tag | Source | Year | Used for | Read |
|---|---|---|---|---|
| metzger-2024b | Metzger, Erosion of the lunar soil by rocket exhaust, [part 1](https://arxiv.org/abs/2403.18583), [part 2](https://arxiv.org/abs/2403.18584) | 2024 | The law of erosion, cohesion with depth, 11 to 26 t under Apollo 16 ✓ | full |
| – | [Lane and Metzger](https://arxiv.org/abs/1503.00154) | 2015 | 2.6 t for the same landing. **Superseded** by the above | part |
| – | Metzger and others: [1](https://arxiv.org/abs/2104.05198), [2](https://arxiv.org/abs/2104.05195), [3](https://arxiv.org/abs/2104.10038) | 2021 | Angle and speed of the dust. Published values of the shear differ by more than 1000 | part |
| – | Roberts, in [Hutton](https://ntrs.nasa.gov/citations/19690015515) and [Morris](http://cfpl.ae.utexas.edu/wp-content/uploads/2010/07/AMorrisRGD2010_Plume.pdf) | 1963 | Spread of exhaust in a vacuum: used. His law of erosion: **superseded** by Metzger | through both |
| hutton-1968 | [Hutton, Mars surface soil erosion](https://ntrs.nasa.gov/citations/19690015515) | 1968 | 558 Pa under a lander. Computed as if in a vacuum ✓, so **superseded** for Mars by mehta-2011 | part |
| mehta-2011 | [Mehta and others](https://ntrs.nasa.gov/citations/20110014613) | 2011 | Measured pressure under a jet in thin air ✓ | part |
| morris-2010 | [Morris and others](http://cfpl.ae.utexas.edu/wp-content/uploads/2010/07/AMorrisRGD2010_Plume.pdf) | 2010 | Dust at 1,700 m/s ✓ | full |
| rahimi-2020 | Rahimi and Myong, Acta Astronautica | 2020 | The same case, 1,640 m/s | part |
| scalpss-2025 | [Blue Ghost landing](https://www.nasa.gov/general/nasa-cameras-on-blue-ghost-capture-first-of-its-kind-moon-landing-footage/) | 2025 | First dust at 15 m ✓ | full |
| scalpss-2026 | [AIAA 2026-1311](https://doi.org/10.2514/6.2026-1311) | 2026 | First dust at 18 m | abstract |
| chandrayaan | [Chandrayaan-3 ejecta halo](https://doi.org/10.1007/s12524-023-01774-1) | 2023 | 2.06 t | abstract |
| change5-2022 | Chang'e 5 erosion, Aerospace 9, 358 | 2022 | 336 kg | abstract |
| change5-2023 | Chang'e 5 erosion, Acta Astronautica | 2023 | 441 kg, 1.2 cm | abstract |
| – | Ashkenas and Sherman, quoted in [astro-ph/0701854](https://arxiv.org/abs/astro-ph/0701854) | 1966 | Where the shock ends the free exhaust | through it |
| – | [Lau, Morris and Fisher](https://doi.org/10.1017/S0022112079001750) | 1979 | Length of a jet's core. Stated for Mach 0.3 to 1.4, used beyond | search text |
| banks-1963 | Banks and Chandrasekhara, J. Fluid Mech. 15 | 1963 | Hollow that a jet blows into water, `DENTS` | search text |
| cheslak-1969 | Cheslak, Nicholls and Sichel, Cavities formed on liquid surfaces by impinging gaseous jets, J. Fluid Mech. 36 | 1969 | The water outside a hollow stands higher, and the hollow holds the push of the jet | search text |
| – | Homann; Fay and Riddell | 1936, 1958 | Shear and heat where a flow meets a wall | memory |
| – | Clifton and others, snow lifted by wind | 2006 | Threshold of 0.09 to 0.57 Pa. **Superseded** in the game by the law of `terrain-soil` for snow | search text |

## Jets on ground

| Tag | Source | Version, year | Used for | Read |
|---|---|---|---|---|
| donahue-2005 | [Donahue, Metzger and Immer](https://arxiv.org/abs/2104.05176) | 2005 | `craters.tsv`: depth in quartz sand against time, from their law a ln(bt + 1) | full |
| metzger-2009 | [Metzger and others](https://arxiv.org/abs/0905.4851), figures 2 and 3 | 2009 | `craters.tsv`: depth ±0.15 cm and width ±0.25 cm for three sands, read off the plots | full |
| sonar-2024 | [Sonar and Katsuragi](https://arxiv.org/abs/2409.04988), figure 3b | 2024 | `craters.tsv`: steady depth in glass beads, ±1 to 3 mm, read off the plot | full |
| haehnel-2008 | [Haehnel and Dade](https://web.archive.org/web/2020/https://apps.dtic.mil/dtic/tr/fulltext/u2/a505857.pdf), figures 3 and 5 | 2008 | Rate of erosion under a jet 154 widths away. Fit of `TAKES` | full |
| alexander-1966 | [Alexander, Roberds and Scott, NAS9-4825](https://ntrs.nasa.gov/citations/19660026653), figures 14 to 16 | 1966 | Craters of 20 to 130 L under cold nitrogen at Mach 2.8. Volume follows from depth and radius. The grain of the sand is not given. Fit of `TAKES`, `LETS_GO`, `RISES` and `STANDS` | parts |
| hrycak-1970 | [Hrycak and others, NASA TN D-5690](https://ntrs.nasa.gov/citations/19700011262), figure 14 | 1970 | Pressure on a plate | full |
| phares-2000 | [Phares, Smedley and Flagan](https://authors.library.caltech.edu/records/spw2r-3pe55) | 2000 | Shear on a smooth plate; quotes Beltaos and Rajaratnam (1974) | full |
| donaldson-1967 | [Donaldson, Snedeker and Margolis](https://web.archive.org/web/2022id_/https://apps.dtic.mil/sti/pdfs/AD0656592.pdf), figures 5.1 and 5.2 | 1967 | Heat between a jet of air and a plate | parts |
| liu-2020 | [Liu, Zhang and Liu, Metalurgija 59, 299](https://hrcak.srce.hr/file/344172) | 2020 | Hollow in water, and where it starts to spray | full |
| shao-2000 | Shao and Lu, J. Geophys. Res. 105, 22437 | 2000 | Shear at which wind moves sand | memory |
| owen-1964 | Owen, J. Fluid Mech. 20, 225 | 1964 | Grains take the shear beyond the threshold from the wind | memory |
| schmucker-1974 | [NASA TM X-64890](https://ntrs.nasa.gov/citations/19750003989), tables A-4 to A-11 | 1974 | Where the exhaust leaves the wall of nine nozzles | tables |
| resistojet-1989 | [NASA TM-102118](https://ntrs.nasa.gov/citations/19890015912), table III | 1989 | Thrust of cold nitrogen | full |
| fakel-1997 | [NASA TM-113127](https://ntrs.nasa.gov/citations/19970034741), tables I and II | 1997 | Thrust of cold nitrogen | full |

## Walls and light

| Tag | Source | Version, year | Used for | Read |
|---|---|---|---|---|
| norum-1982 | [Norum and Seiner, NASA TM-84521](https://ntrs.nasa.gov/citations/19820025274), appendix A | 1982 | Length of shock cells and where the last is seen, unheated air at 2.7 to 7.7 times the outside pressure. Fit of `CELL` and `CELLS` | tables |
| hecht-2019 | [Hecht and others, SAND2019-9998](https://www.osti.gov/servlets/purl/1763216) | 2019 | Visible length of a burning jet, 23 with a scatter of 15 to 30, after Schefer and others. Measured on hydrogen, used for all exhaust that still burns | section 3.3 |
| – | Bartz, Jet Propulsion 27, 49 | 1957 | Heat from the gas into the wall | through NASA CR-62615 |
| tp-1999 | [NASA TP-1999-208522](https://ntrs.nasa.gov/search?q=TP-1999-208522), table VI | 1999 | Heat into a bell at 50 to 975 times the throat, hydrogen at 146 bar. Fit of `GROWN` | table |
| plug-1994 | [NASA, plug nozzle at 41 bar](https://ntrs.nasa.gov/citations/19940008097) | 1994 | 54 MW/m² into a ring-shaped throat | part |
| – | Main engine of the Space Shuttle, 160 MW/m² at 205 bar | – | Check of the law of Bartz. No primary source was found | second hand |
| – | Bureau of Mines, RI 5707 | 1959 | A flame of hydrogen 0.4 m wide gives 1 % of the light of a black body | part |

No measurement of the colour or brightness of an exhaust was found. `flame.rs` marks its three guesses.

## Cylinders

| Tag | Source | Version, year, licence | Used for | Read |
|---|---|---|---|---|
| epa-lv3 | [EPA tests of a GM 4.3 L V6](https://www.epa.gov/sites/default/files/2018-12/2014-chevrolet-4-3l-ecotec-lv3-engine-tier-2-fuel-test-data-package-10-25-18.zip) and [the paper](https://19january2021snapshot.epa.gov/sites/static/files/2016-10/documents/2016-01-0662-fuel-eff-map-2014-6cyl-gm-eco-tec-4.3l-eng-cyl-deac.pdf) | 2016–18, US government data | 109 points: the fit ✓ | full |
| gove-1928 | [Gove, NACA TR-295](https://ntrs.nasa.gov/citations/19930091364), figure 3 | 1928 | Power of a Liberty 12 in flight up to 12,000 ft, held out | figure |
| epa-mazda | [EPA tests of a Mazda 2.5 L](https://www.epa.gov/system/files/other-files/2023-09/2018-mazda-2.5l-skyactiv-g-engine-tier2-fuel-test-data-package-dated-08-14-23.zip) | 2023, US government data | 443 points: torque held out, heat to the walls fitted ✓ | full |
| – | Shayler and others, SAE | 1997 | Cold oil rubs more: viscosity to the power 0.24 | memory |
| – | Rated power and torque: GM 4.3 L 285 hp at 5300 and 305 lb ft at 3900 rev/min, GM 5.3 L 355 hp at 5600 and 383 lb ft at 4100, Mazda 2.5 L 187 hp at 6000 and 186 lb ft at 4000 | makers' figures | Fit of `CHOKES` at the power of both GM engines, the rest held out | GM through the press, Mazda from memory |
| epa-6l80 | [EPA test of a GM 6L80 gearbox](https://www.epa.gov/sites/default/files/2018-12/2014-chevrolet-6l80-transmission-test-data-package-12-13-18.zip) | 2018, US government data | Converter from speed ratio 0.55 to 0.95, ratios of second to sixth gear, loss of the gears, idle in gear held out. First and reverse gear are second hand | binned from raw data |
| edmunds-2013 | [Edmunds, track test of a 2014 Silverado 5.3 L](https://web.archive.org/web/2020/https://www.edmunds.com/car-reviews/track-tests/2014-chevrolet-silverado-1500-z71-lt-track-tested.html) | 2013 | Standing start, 2361 kg, held out beyond 30 mph. Drag of 1.25 m² and rolling at 1 % of the weight are guesses | full |
| epa-cars | [EPA, test cars of 2012](https://www.epa.gov/sites/default/files/2016-07/12tstcar.csv) and 2016 | 2012, 2016, US government data | What holds five pickups back from 22 to 100 mph: the fit of the drag and of `TYRE_LOSS` in `terrain-vehicle` ✓ | full |
| colorado-2017 | [Car and Driver, 2017 Chevrolet Colorado V6 with four driven wheels](https://autos.yahoo.com/2017-chevrolet-colorado-v-6-232000937.html) | 2017 | 0 to 60 and 100 mph, governor at 100 mph, 2038 kg ✓. The Colorado of 2015 took 7.1 s to 60 mph and a Toyota Tacoma 7.9 s | full |
| yamaha-f115 | [Yamaha F115 on a 5.7 m boat](https://yamahaoutboards.com/getmedia/1830d050-4995-42b3-b573-30724ba78257/pb_stg_186cc_f115xb_2016-12-02_occ) | 2016 | Fuel over revs of a real boat: what it burns at 6000 rev/min gives the mixture of outboards with the throttle open, the rest is held out, and so is a Yamaha F225 in `boat/outboard-at-sea` | full |
| – | [engine-sim](https://github.com/ange-yaghi/engine-sim) | MIT | Shows that sound can come from the pulses in the exhaust. Nothing taken | part |
| – | [FASTSim](https://github.com/NatLabRockies/fastsim) | Apache-2.0 | Uses a map per engine. Nothing taken | part |
| – | [OpenWAM](https://github.com/CMT-UPV/OpenWAM), Speed Dreams | GPL | Read for ideas only: waves in pipes, and a torque curve | part |
