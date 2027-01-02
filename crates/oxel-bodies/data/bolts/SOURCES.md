# Data Sources for `oxel_bodies::bolts`

## Files in `data/`

- `expected.json`: validation targets compiled for `oxel_bodies::bolts` from the published standards, papers, theses, and product leaflets below (JSON file under the workspace MIT licence; cited published figures and tables remain under their publishers' rights).

## Published Sources Cited in `expected.json` and `src/`

| Source | Author(s) and Year | Used For | Link / Reference | Licence / Status |
|---|---|---|---|---|
| ISO 68-1 | ISO | Basic metric screw-thread profile (`run.play_*`) | ISO 68-1 | Published standard (formula/geometry cited) |
| ISO 965-1 & ISO 965-2:1998 | ISO (ISO 965-2: 1998) | `6H`/`6g` tolerance formulas (`src/bolts/thread.rs`) and tables 1–3 (`size.*`) | ISO 965-1 / ISO 965-2:1998 | Published standard (numeric limits cited) |
| ISO 898-1 & ISO 898-2 | ISO | Tensile stress area (`src/bolts/joint.rs`) and nut proof loads (`strip.*`) | ISO 898-1 / ISO 898-2 | Published standard (numeric values cited) |
| ISO 16047 | ISO | Torque share breakdown (`tight.share_*`) | ISO 16047 | Published standard (formula cited) |
| ISO 691 | ISO | Wrench and socket jaw opening tolerances (`src/bolts/tool.rs`) | ISO 691 | Published standard (numeric range cited) |
| ISO 1711-1:2007 | ISO, 2007 | Open-end spanner test torque, table 2 (`tool.open`) | ISO 1711-1:2007 | Published standard (numeric value cited) |
| VDI 2230 | VDI (and Wuerth bolt tables) | Thread shear section (`src/bolts/joint.rs`), yield clamp loads/torques (`tight.yield_*`), cone-seat torque balance (`wheel.pull`) | VDI 2230 | Published guideline (formulas and table values cited) |
| ASME B16.5 & ASME BPVC Sec. VIII App. 2 | ASME | Class 150 4-inch flange geometry (`flange.*`); fibre-gasket seating stress and m-factor (`src/bolts/bench.rs`, noted as from memory) | ASME B16.5 / BPVC Sec. VIII Div. 1 App. 2 | Published standard (geometry/values cited) |
| EN 1999-1-1 | CEN | Wrought aluminium Young's modulus (`src/bolts/joint.rs`) | EN 1999-1-1 | Published standard (numeric value cited) |
| Mindlin 1949 | R. D. Mindlin, 1949 | Tangential-to-normal contact stiffness ratio (`src/bolts/contact.rs`) | [10.1115/1.4009973](https://doi.org/10.1115/1.4009973) | Published paper (formula cited) |
| Sharp 1962 | E. D. Sharp, 1962 | Maximum fingertip torque on knobs (`src/bolts/tool.rs`) | MRL-TDR-62-17, Wright-Patterson AFB | Technical report (measured values cited) |
| Ohashi & Ishimura 1984 | N. Ohashi, M. Ishimura, 1984 | Measured bearing-face friction rise during plastic tightening read from fig. 4 (`src/bolts/law.rs`, `galls`) | *J. Japan Soc. Precision Eng.* 50(10), pp. 1607–1612 | Published paper (measured values read from fig. 4) |
| Mital & Channaveeraiah 1988 | A. Mital, C. Channaveeraiah, 1988 | One-arm peak wrench pull force (`src/bolts/tool.rs`, `ARM`) | [10.1016/0169-8141(88)90006-6](https://doi.org/10.1016/0169-8141(88)90006-6) | Published paper (measured value cited) |
| Wileman, Choudhury & Green 1991 | J. Wileman, M. Choudhury, I. Green, 1991 | Clamped-member stiffness fit (`src/bolts/joint.rs`, `plates`) | [10.1115/1.2912801](https://doi.org/10.1115/1.2912801) | Published paper (fitted formula cited) |
| Nicolson & Fearing 1993 | E. J. Nicolson, R. S. Fearing, 1993 | Threaded fastener insertion jamming angles, depth, and torque read from figs. 8–10 (`start.jam*`, `start.straight`) | [10.1109/ROBOT.1993.292026](https://doi.org/10.1109/ROBOT.1993.292026) | Published paper (measured values read from figs. 8–10) |
| Gilroy & Frank 1997 | M. J. Gilroy, K. H. Frank, 1997 | Tension per turn of M20 and M24 bolts from table A.4 (`stretch.*`) | CTR Research Report 7-2958-1F, Univ. of Texas at Austin | Technical report (measured values from table A.4) |
| Takaki & Fukuoka 2003 | T. Takaki, T. Fukuoka, 2003 | Flange bolt-up preload scatter read from fig. 4 (`flange.*`) and fibre gasket parameters (`src/bolts/bed.rs`) | [10.11181/hpi.41.106](https://doi.org/10.11181/hpi.41.106) | Published paper (measured values read from fig. 4) |
| Kasei 2007 | S. Kasei, 2007 | Transverse micro-slip side force (fig. 13), slip and loosening rotation (table 2), and preload loss curves (figs. 12, 14) (`shake.*`) | [10.1299/jamdsm.1.358](https://doi.org/10.1299/jamdsm.1.358) | Published paper (measured values read from figs. 12–14 & table 2) |
| Leffler 2009 | J. P. Leffler, 2009 | Preload loss of first-tightened wheel stud during assembly (`wheel.first`) | *J. Natl. Acad. Forensic Eng.*, June 2009 | Published paper (cited range) |
| Eccles 2010 | W. Eccles, 2010 | Repeated dry tightening clamp loads (table 4.2, `tight.dry`, `tight.worn`) and loosening torque under transverse slip (fig. 7.5, `shake.torque_*`) | Ph.D. thesis, Univ. of Central Lancashire | Thesis (measured values from table 4.2 & fig. 7.5) |
| Yokoyama, Izumi & Sakai 2010 | T. Yokoyama, S. Izumi, S. Sakai, 2010 | Thread tilting/axial stiffness (`src/bolts/joint.rs`, `TEETH`) | [10.1299/jmmp.4.1427](https://doi.org/10.1299/jmmp.4.1427) | Published paper (numeric stiffness cited) |
| Nishimura et al. 2013 | N. Nishimura, K. Murase, T. Hattori, T. Watanabe, 2013 | Bolt-head tilting compliance (`src/bolts/joint.rs`, `shank`) | [10.24423/engtrans.26.2013](https://doi.org/10.24423/engtrans.26.2013) | Published paper (compliance formula cited) |
| Nijgh 2016 | M. P. Nijgh, 2016 | Short-term bolt preload settling read from figs. 3–5 (`settle.*`) | Minor thesis, TU Delft | Thesis (measured values read from figs. 3–5) |
| Ince & Guden 2021 | U. İnce, M. Güden, 2021 | Cyclic transverse preload loss read from fig. 7c (`shake.ince`) and axial-load threshold citing Sauer (`shake.along`) | [10.16984/saufenbilder.765481](https://doi.org/10.16984/saufenbilder.765481) | Published paper (measured values read from fig. 7c) |
| Fukuoka 2023 | T. Fukuoka, 2023 | Electric impact-wrench clamp-load growth over blows read from fig. 5, citing Kobayashi 2014 (`driver.root_*`) | [10.5988/jime.58.724](https://doi.org/10.5988/jime.58.724) | Published paper (measured values read from fig. 5) |
| Fini et al. 2025 | S. Fini et al., 2025 | Oiled M10 torque-tension (table 4), loosening torque ratio (table 6), and breaking torque/load (`tight.fini`, `tight.undo`, `tight.break_*`) | [10.1115/PVP2025-154608](https://doi.org/10.1115/PVP2025-154608) | Published paper (measured values from tables 4 & 6) |
| ter Braack & Margolis 2026 | T. ter Braack, D. L. Margolis, 2026 | Impact-wrench blow rate under load (`driver.rate`) and anvil inertia (`src/bolts/tool.rs`) | [10.3390/machines14020213](https://doi.org/10.3390/machines14020213) | Published paper (values cited) |
| Makita DTW300 leaflet | Makita | Fastening torque vs. time curves for soft/medium/hard modes (`driver.soft_*`, `driver.medium_5`, `driver.hard_5`, `src/bolts/tool.rs`) | Makita DTW300 product leaflet | Manufacturer datasheet (values read from torque curve) |
