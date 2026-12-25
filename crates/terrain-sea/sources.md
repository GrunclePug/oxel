# Sources

How much of each source was consulted: **F** in full or all sections that matter, **P** in part, **A** abstract, press text or search result, **R** read in a paper that quotes it, **D** data file, **N** not opened, from general knowledge. No third-party code was copied. `src/wind.rs` is written anew after the code of UMWM, whose notice is in [LICENSE-UMWM.txt](LICENSE-UMWM.txt). "Fit" and "held out" refer to [expected.json](expected.json).

## Data files

- [`data/bar.csv`](data/bar.csv) (licence in [`data/bar.LICENSE`](data/bar.LICENSE)): surface elevation time series at six wave gauges (last 20 s of 60 s) for Dingemans (1994) submerged-bar case A, copied from [DispersiveShallowWater.jl](https://github.com/NumericalMathematics/DispersiveShallowWater.jl) (Joshua Lampert and contributors, 2023–present), MIT License.
- [`data/shoal.csv`](data/shoal.csv) (licence in [`data/shoal.LICENSE`](data/shoal.LICENSE)): wave amplitude across eight sections over an elliptic shoal from Berkhoff, Booij, and Radder (1982), copied from [NHWAVE](https://github.com/JimKirby/NHWAVE) (Jim Kirby, NHWAVE Development Group, 2016), BSD 2-Clause License.
- [`expected.json`](expected.json): validation targets compiled from the published papers and design requirements listed below (workspace MIT licence; cited published figures and tables remain under their publishers' rights).

## Moving water near the shore

| Source | Year | Used for | Read |
|---|---|---|---|
| Bonneton et al., A splitting approach for the fully nonlinear and weakly dispersive Green-Naghdi model, J. Comput. Phys. 230 | 2011 | **The factor 1.159**, broken fronts as shallow water | F |
| Lannes and Marche, [A new class of fully nonlinear and weakly dispersive Green-Naghdi models](https://david-lannes.perso.math.cnrs.fr/wp-content/uploads/2019/01/marchelannesjcp.pdf) | 2015 | The same with a matrix that stays. Four solves per stage, ours needs one | F |
| Tissier et al., wave breaking in Green-Naghdi models | 2012 | When fronts start and stop | P |
| Zijlema, Stelling, Smit, [SWASH](https://swash.sourceforge.io/online_doc/swash.pdf) and its [manual](https://swash.sourceforge.io/online_doc/swashuse/swashuse.html). Code GPL, not opened | 2011 | One layer with a pressure, compared in the model. Start and stop of fronts at 0.6 and 0.3 (Smit, Zijlema, Stelling 2013, R) | F |
| de Ridder et al., [two layers with one pressure](https://repository.tudelft.nl/file/File_3896d003-a1e5-48e4-a6f0-2e79d3126705) | 2021 | Candidate. Eq. 21 has a wrong sign | F |
| Escalante, Morales, Castro, [GPU non-hydrostatic](https://arxiv.org/abs/1706.04551), and Escalante, Dumbser, Castro, [relaxed pressure](https://iris.unitn.it/retrieve/e3835195-c5fa-72ef-e053-3705fe0ad821/Hyperbolic-JSM.pdf) | 2018, 2019 | Candidate, and its cost | F |
| Guermond et al., [relaxed Serre equations](https://arxiv.org/abs/2103.01286) | 2022 | Candidate | F |
| Bacigaluppi, Ricchiuto, Bonneton, [breaking switches](https://arxiv.org/abs/1902.03021) | 2019 | Warning: switching pressure off gets worse with finer cells. Ours was tried at two sizes | P |
| Tavakkol and Lynett, [Celeris](https://arxiv.org/abs/1611.05984). New code [MIT](https://github.com/plynett/plynett.github.io), old GPL | 2017 | Candidate for a graphics card | F |
| [FUNWAVE-TVD](https://github.com/fengyanshi/FUNWAVE-TVD), Simplified BSD in the header of `main.F`, no licence file | 2016 | How it finds breakers. Data below | P |
| Perić and Abdel-Maksoud, [zones that damp](https://arxiv.org/abs/1705.06940); Perić et al., [2022](https://arxiv.org/abs/1806.10995) | 2018, 2022 | Width and strength of the band | F |
| Wang et al., [arXiv 2608.25203](https://arxiv.org/abs/2608.25203) | 2026 | Newest follow-up of Jeschke and Wojtan. Does not break either | P |

## Graphics and games

| Source | Year | Used for | Read |
|---|---|---|---|
| Jeschke and Wojtan, [Generalizing shallow water simulations with dispersive surface waves](https://research-explorer.ista.ac.at/record/14240) | 2023 | Candidate. "Cannot handle breaking effects" | F |
| Jeschke et al., [Water surface wavelets](https://pub.ista.ac.at/group_wojtan/projects/2018_Jeschke_WaterSurfaceWavelets/WaterSurfaceWavelets.pdf); Jeschke and Wojtan, [Water wave packets](https://research-explorer.ista.ac.at/record/470) | 2018, 2017 | Candidates. Good for wakes, no phase control, nothing breaks | F |
| Malan, [Horizon Forbidden West](https://advances.realtimerendering.com/s2022/SIGGRAPH2022-Advances-Water-Malan.pdf) | 2022 | Its surf is an animated profile along drawn curves | F |
| [Unreal Water](https://dev.epicgames.com/documentation/en-us/unreal-engine/simulating-waves-using-the-water-waves-asset-in-unreal-engine), [Crest](https://crest.readthedocs.io/en/stable/user/shallows-and-shorelines.html), Fluid Flux, Sea of Thieves | 2018 on | None simulates swell that breaks | A |
| Thürey, Müller-Fischer et al., [Breaking waves](https://matthias-research.github.io/pages/publications/breakingWaves.pdf); Chentanez and Müller, [height field fluids](https://matthias-research.github.io/pages/publications/hfFluid.pdf) | 2007, 2010 | Sheets thrown from a height field. Do not conserve water | F |
| Bruneton et al., [Real-time ocean](https://hal.inria.fr/inria-00443630); Dupuy and Bruneton, [whitecaps](https://liris.cnrs.fr/Documents/Liris-5812.pdf) | 2010, 2012 | Waves smaller than a pixel become roughness and cover | A, F |

## The far sea

| Source | Year | Used for | Read |
|---|---|---|---|
| Kirby, Dalrymple, Shi, [REF/DIF 1](https://csdms.colorado.edu/w/images/Refdif1v30-2002.pdf) | 2002 | One-way mild-slope equation, Hedges' speed. Eq. 5 misses an `i`. Licence not seen, code not opened | F |
| Claerbout, Fundamentals of geophysical data processing | 1976 | Fraction for the root | N |
| Collins, energy-conserving parabolic equations | 1991 | Size of a one-way wave over changing depth | N |
| Janssen and Battjes, loss of random breakers, in the [XBeach manual](https://xbeach.readthedocs.io) | 2007 | Loss. Supersedes Battjes and Janssen 1978 on steep beaches | R |
| Battjes and Stive | 1985 | `γ` from steepness | N |
| Ruessink et al., shape of waves on beaches | 2012 | Second wave: strength, turn | N |
| Longuet-Higgins and Stewart | 1962 | Long wave under groups | N |
| Hedges | 1976 | Speed of high waves | R |

## Wind

| Source | Year | Used for | Read |
|---|---|---|---|
| Donelan et al., [UMWM](https://github.com/umwm/umwm) 26.10, MIT | 2012 | **Terms and constants**, `DOCS.md` and code. Two constants changed | F |
| Schneck et al., [PlanetWaves](https://github.com/Cornell-MIT/PlanetWaves) | 2026 | The same on Titan: gravity and densities are inputs | A |
| Hwang and Wang, in [Hwang and Fan 2016](https://ams.confex.com/ams/32Hurr/webprogram/Handout/Paper293076/AMSASI2016Hurricane_HwangFanAll.pdf) | 2004 | Growth over distance and time. **Two cases fitted**, four held out. The printed law for period over time is a misprint | R |
| Hasselmann et al., [JONSWAP](https://airsea.ucsd.edu/wp-content/uploads/sites/10/2019/10/Jonswap-Hasselmann1973.pdf) | 1973 | Form of the spectrum. Scatter of field data | F |
| Young and Verhagen, [Lake George](https://icce-ojs-tamu.tdl.org/icce/article/download/5245/4923/21871) | 1996 | Full sea, shallow lake, held out | F |
| Ardhuin et al., [0809.2497](https://arxiv.org/abs/0809.2497), [0907.4240](https://arxiv.org/abs/0907.4240) | 2009, 2010 | How far swell runs, friction of air | F |
| Derakhti et al., [whitecaps](https://par.nsf.gov/servlets/purl/10546831) | 2024 | Cover. [Brumer 2017](https://eprints.whiterose.ac.uk/id/eprint/118869) has 3.5 times as much at 10 m/s. Both supersede Monahan 1980 | F |

## Breaking and the lip

| Source | Year | Used for | Read |
|---|---|---|---|
| Derakhti et al., [breaking onset](https://arxiv.org/abs/1911.06896); Mohanlal et al., [loss](https://par.nsf.gov/servlets/purl/10484002) | 2020, 2023 | Crest speed over 0.85 of the wave. Read, not taken: tiles do not know crest speed well enough | F |
| Battjes, [Surf similarity](https://icce-ojs-tamu.tdl.org/icce/article/download/2921/2586/12546) | 1974 | Spill or plunge at 0.4. Moragues 2020 (A): the number alone does not decide it | F |
| Feddersen et al., [field, 2.25 m waves](https://www.cambridge.org/core/journals/journal-of-fluid-mechanics/article/crossshore-windinduced-changes-to-fieldscale-overturning-wave-shape/4236FD21F9A9EA5AFCF6ED8966B93596), and [computed jet](https://doi.org/10.1017/jfm.2024.1012) | 2023, 2024 | Water of the lip, hollow | F |
| Erinin et al., [lab plungers](https://arxiv.org/abs/2210.01925), [drops](https://arxiv.org/abs/2210.01923) | 2023 | Speed of the tip. Number of drops | F |

## Measured tests

| Tag | Source | Year | Data from | Read |
|---|---|---|---|---|
| Synolakis | Solitary waves on 1:19.85 | 1987 | [NTHMP](https://github.com/rjleveque/nthmp-benchmark-problems), BP04. The breaking law often quoted is 20 % below its own data | D |
| Briggs | Solitary waves round an island | 1995 | the same, BP06 | D |
| Dingemans | Waves over a bar, case A | 1994 | [DispersiveShallowWater.jl](https://github.com/NumericalMathematics/DispersiveShallowWater.jl), MIT ([data/bar.csv](data/bar.csv), licence in [data/bar.LICENSE](data/bar.LICENSE)). Beji and Battjes' own series was not obtained | D |
| Berkhoff | Shoal on a slope | 1982 | [NHWAVE](https://github.com/JimKirby/NHWAVE), BSD-2 ([data/shoal.csv](data/shoal.csv), licence in [data/shoal.LICENSE](data/shoal.LICENSE)). SWASH has it mirrored | D |
| Ting and Kirby | Spilling (**fit**) and plunging on 1:35 | 1994 | Read off [1910.08982](https://arxiv.org/abs/1910.08982), [2002.00827](https://arxiv.org/abs/2002.00827). x = 0 lies 0.7 m behind the foot | D |
| Hansen and Svendsen | Shoaling and breaking on 1:34 | 1979 | [FUNWAVE benchmarks](https://github.com/fengyanshi/BENCHMARK_FUNWAVE) | D |
| Mase and Kirby | Random waves on 1:20, run 2 | 1992 | the same | D |
| Goda | [Breaker index](https://www.ancientportsantiques.com/wp-content/uploads/Documents/ENGINEERING/Maritime/BW/WaveBreaking-Goda2010.pdf), 300 tests | 2010 | read off its figures. Supersedes his law of 1970 | F |
| Visser | [Current along a beach](https://repository.tudelft.nl/file/File_45ae71ac-6c2d-4301-91a3-49b955f24d82) | 1984 | tables D | F |
| Boers | [Random waves over a bar](https://repository.tudelft.nl/file/File_f6dea5bb-397a-4c6f-b2a2-f805ca972d9c) | 1996 | read off two theses of Delft, bed from SWASH's test cases | D |
| Silvester and Lim | [Behind a breakwater](https://icce-ojs-tamu.tdl.org/icce/article/download/2517/2183/10924) | 1968 | table II, poor scan | F |
| Moraes in Battjes; Seelig and Ahrens, [report](https://www.archive.org/download/estimationofwave00seel/estimationofwave00seel_bw.pdf) | What slopes send back | 1974, 1981 | read off figure 2; tables | F |

Collected but not run: Vincent and Briggs 1989 (shoal with breaking), Stockdon 2006 (run-up on real beaches), Luth 1994 (bar, case C). Good next tests.

## Sea level, currents, sand

| Source | Year | Used for | Read |
|---|---|---|---|
| Barton et al., [global tides](https://archimer.ifremer.fr/doc/00838/94987) | 2022 | A coarse globe gets tides to 5 cm | F |
| van Rijn, [Longshore transport](https://www.leovanrijn-sediment.com/papers/Longshoretransport2013.pdf) | 2014 | Current and sand along far shores. Better than CERC, which is 2 to 10 times too high | F |
| Winyah Bay [river plume](https://egusphere.copernicus.org/preprints/2025/egusphere-2025-189) | 2025 | Speed of a front, line of foam | F |
| Rips, thesis on Egmond, NOAA pages | | 0.4 to 0.6 m/s | P |
