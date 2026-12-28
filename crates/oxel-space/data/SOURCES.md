# Sources

The tags are those in the `source` fields of [expected.json](expected.json). `own` marks a budget or a number that is calculated here. "Full" means that all of the text used was read, "part" the sections used, "abstract" the summary only, "queried" that the numbers were asked of the service.

| Tag | Source | Year | Used for | Read |
|---|---|---|---|---|
| wgs84 | NIMA, [Department of Defense World Geodetic System 1984, TR8350.2](https://gis-lab.info/docs/nima-tr8350.2-wgs84fin.pdf) | 2000 | Ellipsoid, J2, weight at the equator and the pole. The value at 45 degrees is computed from it | Part |
| fall-2011 | Roehner, [How can one detect the rotation of the Earth "around the Moon"? Part 2: Ultra-slow fall](https://arxiv.org/abs/1112.5408), preprint | 2011 | Reich's falling balls of 1831. Its latitude for Freiberg looks wrong, so 50.9 degrees is used | Part |
| horizons | NASA JPL, [Horizons](https://ssd.jpl.nasa.gov/horizons/), DE441 | 2026 | States of the Sun, the planets and the Moon, perigees and apogees | Queried |
| celestrak | Kelso, [CelesTrak orbital elements](https://celestrak.org/NORAD/elements/) | 1999 to 2026 | ISS, LAGEOS-1 and LAGEOS-2. The turn of the planes is computed from them | Queried |
| nssdc | NASA NSSDCA, [Moon Fact Sheet](https://nssdc.gsfc.nasa.gov/planetary/factsheet/moonfact.html) | – | Sidereal month. The digits after 27.3217 are from general knowledge | Part |
| sp-4029 | Orloff, [Apollo by the Numbers](https://www.nasa.gov/wp-content/uploads/static/history/SP-4029/Apollo_18-24_Translunar_Injection.htm), NASA SP-2000-4029 | 2000 | Injection, coast and orbit insertion of Apollo 11 | Tables |
| a11-mr | NASA, [Apollo 11 Mission Report](https://www.nasa.gov/wp-content/uploads/static/apollo50th/pdf/A11_MissionReport.pdf) | 1969 | Speed changes of the descent and the injection | Part |
| humble-1995 | Humble, Henry and Larson, Space Propulsion Analysis and Design, table 2.10, as copied in [Seitzman, AE4451](https://seitzman.gatech.edu/classes/ae4451/vehicle_acceleration.pdf) | 1995 | Losses on the way to orbit | Copy of the table |
| tn-d-6846 | Bennett, [Apollo experience report: Mission planning for lunar module descent and ascent](https://ntrs.nasa.gov/citations/19720018205), NASA TN D-6846 | 1972 | Speed planned for a new landing spot and for hovering | Tables and their text |
| tn-d-6850 | Rogers, [Apollo experience report: Lunar module landing gear subsystem](https://ntrs.nasa.gov/citations/19720018253), NASA TN D-6850 | 1972 | Speeds and slopes at touchdown | Part |
| lpi-2013 | Zupp, [An Analysis and a Historical Review of the Apollo Program Lunar Module Touchdown Dynamics](https://www.lpi.usra.edu/lunar/documents/SP-2013-605.pdf), NASA SP-2013-605 | 2013 | The same, and the depth of the footpads | Part |
| shaq-2022 | Kramer, Bailey, Neuhaus, Dugan, Couch and Jackson, [Handling Qualities Assessment of Manual Lunar Landing with Display Augmentation](https://ntrs.nasa.gov/citations/20220014186), NASA | 2022 | Turning acceleration that pilots need | Part |
| idss-f | [International Docking System Standard, Interface Definition Document, revision F](https://ntrs.nasa.gov/citations/20220011643) | 2022 | Limits at docking | Part |
| mitchell-1974 | Mitchell, Houston, Carrier and Costes, [Apollo soil mechanics experiment S-200](https://ntrs.nasa.gov/citations/19740019219), NASA CR-134306 | 1974 | 776 boot prints | Part |
| hewes-1966 | Hewes, Spady and Harris, [Comparative measurements of man's walking and running gaits in earth and simulated lunar gravity](https://ntrs.nasa.gov/citations/19660019917), NASA TN D-3363 | 1966 | Walking and running at the weight on the Moon | Part |
| mmu-1982 | Lenda and Bergonz, [Capability of the manned maneuvering unit to support satellite servicing operations](https://ntrs.nasa.gov/citations/19820063384), IAF 82-30 | 1982 | Push of the jet pack | Abstract |

The integrator is DOP853 of Hairer, Nørsett and Wanner (1993), with the coefficients of [SciPy](https://github.com/scipy/scipy), whose notice is in [LICENSE-SCIPY.txt](../LICENSE-SCIPY.txt).
