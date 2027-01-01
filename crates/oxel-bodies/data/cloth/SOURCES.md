# Sources

Read: **full**, **part**, **abstract** or **search result** — how much of each source was consulted. Values used are in `expected.json`, `src/cloth/sheet.rs` and `crates/oxel-validation/src/rigs/subjects/cloth`.

## Solvers and contact

| Source | Year | Used for | Read |
|---|---|---|---|
| Chen et al., [Offset Geometric Contact](https://graphics.cs.utah.edu/research/projects/ogc/Offset_Geometric_Contact-SIGGRAPH2025.pdf) | 2025 | Best published times; movement bounds. Its bound is superseded by the next | part |
| [Divide and Truncate](https://arxiv.org/abs/2604.15513) | 2026 | The plane between a pair. Its cut does not conserve momentum if ended early; ours pushes both sides | part |
| Chen et al., [Vertex Block Descent](https://arxiv.org/abs/2403.06321) | 2024 | Descent in blocks. Points as blocks superseded here by threads | part |
| Bridson, Fedkiw, Anderson, [Robust treatment of collisions](https://www.cs.ubc.ca/~rbridson/docs/cloth2002.pdf) | 2002 | Rigid zones as last resort | part |
| Bergou et al., [Quadratic bending](https://cs.columbia.edu/cg/pdfs/9_QuadBend.pdf) | 2006 | Bending of a mesh | part |
| Kim, [FEM of Baraff–Witkin cloth](https://graphics.cs.yale.edu/sites/default/files/tkim_sca2020.pdf) | 2020 | Shear | part |
| [NeDO](https://arxiv.org/abs/2612.31513), [CCFR](https://arxiv.org/abs/2607.26901), [JGS2](https://arxiv.org/abs/2506.06494), [MGPBD](https://arxiv.org/abs/2505.13390), [non-distance barrier](https://arxiv.org/abs/2403.19272) | 2024–2026 | Times of other methods; none reaches 5,000 points in 1 ms | abstract |
| [Wu et al., repulsion between vertices](https://wanghmin.github.io/publication/wu-2020-sfr/Wu-2020-SFR.pdf) | 2020 | Alternative contact, needs thick layers | abstract |
| Müller and Chentanez, [Wrinkle meshes](https://matthias-research.github.io/pages/publications/wrinkleMeshes.pdf) | 2010 | Drawing finer than the solver | abstract |

Code looked at: [Newton](https://github.com/newton-physics/newton) (Apache-2.0), [ppf-contact-solver](https://github.com/st-tech/ppf-contact-solver) (Apache-2.0, offline), [ipc-toolkit](https://github.com/ipc-sim/ipc-toolkit) (MIT), [Gaia](https://github.com/AnkaChan/Gaia) (Apache-2.0), [three-avbd](https://github.com/sbobyn/three-avbd) (MIT), [bevy_softbody](https://github.com/mate-h/bevy_softbody) (MIT), [Jolt](https://github.com/jrouwe/JoltPhysics) (MIT, no soft on soft), [PositionBasedDynamics](https://github.com/InteractiveComputerGraphics/PositionBasedDynamics) (MIT), [Codim-IPC](https://github.com/ipc-sim/Codim-IPC) (Apache-2.0), [rapier-cloth-core](https://crates.io/crates/rapier-cloth-core) (MIT, one way), [nedo-cpu](https://crates.io/crates/nedo-cpu) (Apache-2.0). Run: `rapier3d-f64` 0.36.1 only. Not usable: ARCSim (non-profit), NvCloth (NVIDIA licence), oxiphysics (BUSL), libuipc and XRTailor (CUDA).

## Shape and bending

| Source | Year | Used for | Read |
|---|---|---|---|
| Sanad, [thesis, Leeds](https://etheses.whiterose.ac.uk/5046/) | 2013 | Drape coefficients and stiffness W1, W2, W4, K1, K2 | part |
| Petrak et al., [Materials 14, 6259](https://www.mdpi.com/1996-1944/14/21/6259) | 2021 | Six more cloths | full |
| Matsudaira and Yang | 2003 | Number of folds from stiffness | abstract |
| US patent 6861093 B2, tables E and G | 2005 | Friction between yarns in bending and shear | part |
| Cerda, Mahadevan, Pasini | 2004 | Folds of a rubber sheet on a table | part |
| Chopin and Kudrolli, [2011.13370](https://arxiv.org/abs/2011.13370); Kudrolli, [1801.10456](https://arxiv.org/abs/1801.10456); Chopin, [1403.0267](https://arxiv.org/abs/1403.0267) | 2015–2022 | Twist at which a sheet buckles and touches itself | part |
| [2108.00271](https://arxiv.org/abs/2108.00271) | 2021 | When a twisted fibre loops. Kept for ropes, not used | full |
| Wang, O'Brien, Ramamoorthi, cloth data | 2011 | Stretch of a tablecloth | part |

## Friction, ropes, loads

| Source | Year | Used for | Read |
|---|---|---|---|
| Brown, ropes on a capstan | 1977 | Polyester on steel, 0.23 | part |
| Wang Yiyi, thesis, Leeds | 2016 | Cloth on itself and on metal | part |
| IMO MSC.1/Circ.1498 | 2014 | Lashing and friction of loads | full |
| Makers' tables: Dicoplan tarpaulin, lashing belts, Yale and Ravenox ropes | – | Weight, stretch, strength | part |
| Makers' tables: [Marlow Doublebraid](https://shop.marlowropes.com/content/files/datasheets/defence/datasheets%20with%20iso%2014001/new%20doublebraid%202024.pdf), [Gleistein GeminiX](https://gleistein.com/en/applications/stringing/single-product/gemini-x/) | 2024 | Weight of an 8 mm polyester cord, 48 and 42 g/m | search result |

## Wind and parachutes

| Source | Year | Used for | Read |
|---|---|---|---|
| Dou, Rips, Jacob, Mittal, [hanging sheets in wind](https://par.nsf.gov/servlets/purl/10126006) | 2020 | Tip angle and flutter, table A1. The wind law was chosen with these angles in view | part |
| Raynaud and Mulleners, [2602.06237](https://arxiv.org/abs/2602.06237) | 2026 | Paper flags: onset, frequency, reach, drag | full |
| Argentina and Mahadevan, [physics/0403001](https://arxiv.org/abs/physics/0403001) | 2004 | Air that travels along a flag | full |
| Marchand et al., [2303.00711](https://arxiv.org/abs/2303.00711) | 2024 | Drag of screens and skin friction | full |
| Knacke, [NWC TP 6575](https://archive.org/details/DTIC_ADA247666) | 1991 | Drag, width and filling of parachutes | part |
| [Recovery Systems Design Guide](https://archive.org/details/DTIC_ADA070251) | 1978 | G-12D | part |
| Mills Manufacturing, data sheets | – | T-10, G-12 | full |
| NASA [CR 20100038749](https://ntrs.nasa.gov/citations/20100038749) | 2010 | Ripstop nylon F-111; numbers read off plots | full |

## Not found

Cloth on rock, wood or bare steel; friction and bending of a tarpaulin; how wet cloth lets air through; how fast it drips; drag of loose cloth in water; the table of EN 12195-1. Hoerner, Fairthorne and Taneda are known only through the sources above. Wet cloth (cotton of 157 g/m² holds 183 to 308 g/m² of water) comes from Chau, [thesis, Hong Kong Polytechnic University](https://theses.lib.polyu.edu.hk/bitstream/200/9577/1/991022148525403411.pdf), 2017, part, and is not used yet.
