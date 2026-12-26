# Sources

What was read: "in full", "in part", "abstract", "search result only", or "data used". Where a paper was not read, its number came through another source named in the same row, and `data/expected.json` does not rest on it alone. "Newer" names what replaces a source.

## Bundled data files

- `data/expected.json`: Earth relief, drainage, and invariance targets computed from external elevation grids (grids are not in this repository) and two published figures:
  - NOAA NCEI ETOPO 2022 v1 60 arc-second global relief model (NOAA NCEI, 2022, https://www.ngdc.noaa.gov/thredds/fileServer/global/ETOPO2022/60s/, DOI 10.25921/fd45-gt74, public domain / CC0-1.0).
  - Copernicus DEM GLO-30 (DLR / Airbus Defence and Space / ESA, 2021, https://copernicus-dem-30m.s3.amazonaws.com/, Copernicus DEM Licence: https://documentation.dataspace.copernicus.eu/APIs/SentinelHub/Data/DEM/resources/license/License-COPDEM-30.pdf). Produced using Copernicus WorldDEM-30 © DLR e.V. 2010–2014 and © Airbus Defence and Space GmbH 2014–2018 provided under COPERNICUS by the European Union and ESA; all rights reserved. The organisations in charge of the Copernicus programme by law or by delegation do not incur any liability for any use of the Copernicus WorldDEM-30.
  - USGS 3D Elevation Program (3DEP) 1 m and 1/3 arc-second elevation products (USGS, 2010–2025, https://prd-tnm.s3.amazonaws.com/, public domain / U.S. Government work).
  - Endorheic basin share (`globe/closed_basin_share`): Prusevich, Lammers, and Glidden (2024, https://doi.org/10.1038/s41597-023-02875-9, CC BY 4.0).
  - Global lake share (`globe/lake_share`): HydroLAKES, Messager, Lehner, Grill, Nedeva, and Schmitt (2016, https://doi.org/10.1038/ncomms13603, CC BY 4.0).

## Real ground that the model is measured against

Own measurements on these grids fill most of `data/expected.json`. The grids are not in the repository.

| Source | Year | Used for | Read | Newer |
|---|---|---|---|---|
| https://www.ngdc.noaa.gov/thredds/fileServer/global/ETOPO2022/60s/ (NOAA NCEI, ETOPO 2022 v1) | 2022 | heights of the whole globe, margins, coasts | data used, guide not read | replaces ETOPO1 (2009) |
| https://copernicus-dem-30m.s3.amazonaws.com/ (Copernicus GLO-30, ESA and Airbus) | 2021 | windows of 102 km | data used, handbook not read |  |
| https://prd-tnm.s3.amazonaws.com/ (USGS 3DEP, 1 m and 1/3 arc-second, public domain) | 2010 to 2025 | windows of 102 km and 4 km | data used |  |
| https://data.geo.admin.ch/ (swisstopo swissALTI3D, open government data, name the source) | 2019 on | pictures of the Alps | data used |  |
| https://www.gmrt.org/services/GridServer (GMRT 4.5.1) | 2026 | pictures of a drowned coast and of canyons | data used |  |
| https://noaa-nos-coastal-lidar-pds.s3.amazonaws.com/dem/NCEI_ninth_Topobathy_2014_8483/ (NOAA CUDEM 1/9 arc-second) | 2014 on | pictures of river mouths | data used |  |
| https://arxiv.org/pdf/1810.08658 (quotes the ETOPO1 curve of Eakins and Sharman 2012) | 2018 | check of land share and mean height | search extract only | ETOPO 2022 |
| https://doi.org/10.1029/2020JF006060 (Gailleton et al., concavity) | 2021 | theta 0.425 | abstract |  |
| https://doi.org/10.1126/sciadv.aaz3166 (Adams et al., climate and erosion in the Himalaya) | 2020 | steepness counts the rain on a catchment, not its area alone | title and one line of summary, the scaling from memory |  |
| https://doi.org/10.1038/s41586-019-1558-8 (Chen et al., aridity and river profiles) | 2019 | low theta in dry land | abstract |  |

## From one level to the next, and existing planets

| Source | Year | Used for | Read | Newer |
|---|---|---|---|---|
| https://cg.cs.uni-bonn.de/backend/v2/files/publications/derzapf-2011-river/pdf/derzapf_Planets_cd71999d4a.pdf | 2011 | exact river refinement on a planet | almost in full | Cortial 2020 in part |
| https://doi.org/10.1007/s00371-020-01923-4 (Cortial) | 2020 | planet amplification | abstract and secondary |  |
| https://graphicsinterface.org/wp-content/uploads/gi1993-26.pdf | 1993 | shared-edge river choice | in full | Derzapf 2011 |
| https://www.cs.purdue.edu/homes/bbenes/papers/Genevaux13ToG.pdf | 2013 | river-first terrain, timings | results |  |
| https://www.cs.purdue.edu/cgvlab/www/resources/papers/Gaillard-2019-Dendry_A_Procedural_Model_for_Dendritic_Patterns.pdf | 2019 | local dendrites, pit statistics | in full |  |
| https://github.com/mgaillard/Noise | 2019 | licence (GPL-3.0) | licence |  |
| https://doi.org/10.1145/3658200 (Schott) | 2024 | multi-scale erosion | not read, code read |  |
| https://github.com/H-Schott/MultiScaleErosion | 2023 | steps, radius, MIT licence | shaders in full |  |
| https://diglib.eg.org/bitstream/handle/10.1111/cgf14992/v43i1_05_cgf14992.pdf | 2024 | function-based ravines, breaching | results |  |
| https://blog.runevision.com/2026/03/fast-and-gorgeous-erosion-filter.html | 2026 | erosion filter, MPL-2.0 | in full | replaces the 2018 and 2023 shaders |
| https://perso.liris.cnrs.fr/eric.galin/Articles/2016-sparse-terrains.pdf | 2016 | dictionaries | in part | learned models |
| https://www.cs.purdue.edu/homes/bbenes/papers/Peytavie19CGF.pdf | 2019 | river beds | results |  |
| https://erosiv.studio/assets/geotransport/2026_siggraph_geomorphological_transport.pdf | 2026 | debris flows | in part |  |
| https://arxiv.org/abs/2610.00301 (Plate-Local) | 2026 | bounded rivers, tests | in full |  |
| https://gist.github.com/alcatrazEscapee/8bd54572c8d3fe070d1ed92704dd6aed | n.d. | river practice in Minecraft mods | in full |  |
| https://runevision.github.io/LayerProcGen/ | 2023 | layers with padding | documentation |  |
| https://arxiv.org/abs/1608.04431, https://arxiv.org/abs/1606.06204 (Barnes) | 2016/17 | exact global flow by tiles | main parts |  |
| https://www.diva-portal.org/smash/get/diva2:1868184/FULLTEXT01.pdf (Asp) | 2024 | seam measurements | main parts |  |
| https://help.world-machine.com/topic/world-machine-professional-edition-addendum/ and https://forum.world-machine.com/t/tiling-issue/2896 | n.d. | tile blending in practice | the pages named |  |
| http://3dworldgen.blogspot.com/2017/12/terrain-erosion.html | 2017 | blending makes rivers rise | in full |  |
| https://hess.copernicus.org/articles/25/5287/2021/ (Eilander, IHU) | 2021 | upscaling of flow directions | in part |  |
| https://arxiv.org/abs/2106.02991 (Kovchegov) | 2021 | Tokunaga model, target table | relevant parts |  |
| https://arxiv.org/abs/cond-mat/9808244 (Maritan) | 1998 | Hack exponent | relevant parts | Kovchegov 2021 |
| https://geodynamicsprogram.whoi.edu/wp-content/uploads/sites/14/2018/10/Perron09_75803.pdf | 2009 | valley spacing | main text and table |  |
| https://arxiv.org/abs/2512.08309 (Terrain Diffusion) | 2025/26 | learned, any order | main text, most appendices |  |
| https://huggingface.co/xandergos/terrain-diffusion-30m and .../terrain-diffusion-30m-onnx | 2026 | sizes, licence, data | model cards |  |
| https://github.com/xandergos/terrain-diffusion | 2026 | MIT licence | licence, readme |  |
| https://doi.org/10.1111/cgf.70390 (Borg) | 2026 | coarse globe by diffusion | in part |  |
| https://github.com/Arches-Team/PlanetDiffusion | 2026 | MIT licence | licence, readme |  |
| https://arxiv.org/abs/2504.07210 (MESA) | 2025 | text to terrain | in part |  |
| https://arxiv.org/abs/2505.04050 (TerraFusion) | 2025 | height and texture | in part |  |
| https://arxiv.org/abs/2409.01491 (EarthGen) | 2024 | image pyramid | in part | Genesis 2026 |
| https://arxiv.org/abs/2609.02683 (Genesis) | 2026 | image pyramid | in part |  |
| https://arxiv.org/abs/2304.09626 (StyleDEM) | 2023 | GAN speed | in part | Terrain Diffusion |
| https://arxiv.org/abs/2104.03963 (InfinityGAN) | 2021 | any-order GAN | in part | Terrain Diffusion |
| https://arxiv.org/abs/2606.00279, https://arxiv.org/abs/2609.25624 | 2026 | bitwise equality on graphics cards | in part |  |
| https://www.w3.org/TR/WGSL/#floating-point-evaluation | 2026 | float rules | section 15.7 |  |
| https://docs.rs/crate/burn-onnx/latest, https://docs.rs/crate/ort | 2026 | Rust run time | readme |  |
| https://www.usgs.gov/3d-elevation-program/about-3dep-products-services | 2026 | 3DEP terms | page |  |
| https://prd-tnm.s3.amazonaws.com/?list-type=2&prefix=StagedProducts/Elevation/S1M/ | 2026 | tile sizes | listing |  |
| https://documentation.dataspace.copernicus.eu/APIs/SentinelHub/Data/DEM/resources/license/License-COPDEM-30.pdf | n.d. | GLO-30 licence | in full |  |
| https://global-hydrodynamics.github.io/MERIT_DEM/ | 2026 | MERIT licence | page |  |
| https://www.pgc.umn.edu/guides/stereo-derived-elevation-models/pgc-dem-products-arcticdem-rema-and-earthdem/ | 2026 | ArcticDEM licence | page |  |
| https://www.worldclim.org/about.html | 2026 | WorldClim terms | page |  |
| https://www.cs.purdue.edu/cgvlab/www/resources/papers/Rajasekaran-2022-TAP-Perceived_Terrain_Realism_Metric.pdf | 2022 | PTRM | main parts |  |
| https://doi.org/10.1111/cgf.70080 (terrain descriptors, MIT code) | 2025 | list of measures | section list |  |
| https://outerra.blogspot.com/2009/02 | 2009 | Outerra detail | page, through a reader tool |  |
| https://www.asobostudio.com/files/inline-images/Designing_Terrain_System_Fuentes_Lionel.pdf | n.d. | flight simulator terrain | slides |  |
| https://www.pcgamer.com/heres-how-frontier-rebuilt-a-galaxys-worth-of-planets-for-elite-dangerous-odyssey | 2021 | Elite | page |  |
| https://www.nomanssky.com/2025/01/no-mans-sky-worlds-part-ii | 2025 | No Man's Sky | page |  |
| https://starcitizen.tools/Genesis_(Star_Engine) | n.d. | Star Citizen | fan wiki |  |
| https://kittenspaceagency.wiki.gg/wiki/Version_history | 2025 | Kitten Space Agency | community wiki |  |

## Rivers, slopes, lakes, ice, coasts and soil

| Source | Year | Used for | Read | Newer |
|---|---|---|---|---|
| https://doi.org/10.1016/j.geomorph.2012.10.008 | 2013 | O(N) implicit solver | not read (through others) | extended by Yuan 2019 |
| https://doi.org/10.1029/2018JF004867 | 2019 | equation with G | not read (through three users of it) | Hergarten 2020 for n = 1 |
| https://doi.org/10.5194/esurf-8-841-2020 | 2020 | direct sediment solve | in part |  |
| https://doi.org/10.5194/esurf-10-301-2022 | 2022 | fans, G against transport-limited | in part |  |
| https://doi.org/10.1130/G46356.1 | 2019 | G = 1.6 | search result only |  |
| https://doi.org/10.5194/esurf-9-1239-2021 | 2021 | direct steady state (Saleve) | in part | Tzathas 2024 for speed |
| https://doi.org/10.1111/cgf.15033 | 2024 | analytical erosion | abstract |  |
| https://doi.org/10.1145/3658200 | 2024 | multi-scale erosion | abstract |  |
| https://doi.org/10.1145/3592787 | 2023 | uplift authoring on GPU | abstract | Schott 2024 |
| https://doi.org/10.1111/cgf.15243 | 2024 | FastFlow | in part |  |
| https://doi.org/10.1145/3658213 | 2024 | debris flow | in part | followed by erosiv.studio 2026 (listed above) |
| https://arxiv.org/abs/1803.02977 | 2019 | parallel erosion model | in part | GPU methods |
| https://arxiv.org/abs/1511.04463 | 2014 | priority flood | in part | Cordonnier 2019 inside erosion loops |
| https://doi.org/10.5194/esurf-7-549-2019 | 2019 | depression routing | in part | none for CPU |
| https://doi.org/10.5194/esurf-2020-31 | 2020 | Fill-Spill-Merge | abstract |  |
| https://doi.org/10.5194/esurf-12-1295-2024 | 2024 | GraphFlood | in part, little |  |
| https://doi.org/10.5194/gmd-15-2063-2022 | 2022 | mountain rain in linear time | abstract |  |
| https://doi.org/10.1016/j.geomorph.2016.05.035 | 2016 | theta, n | in part (accepted text) |  |
| https://doi.org/10.5194/esurf-11-865-2023 | 2023 | global fit of K, D, n | in part |  |
| https://doi.org/10.31223/X5DS6B | 2023 | E against k_sn by rain | in part, preprint | published version not compared |
| https://doi.org/10.1016/j.apgeog.2018.10.010 | 2018 | rock index | search result only |  |
| https://doi.org/10.5194/esurf-7-459-2019 | 2019 | relief and erosion of the world | in part |  |
| https://doi.org/10.1130/G111A.1 | 2011 | erosion rates | search result only | newer 10Be collections exist |
| https://doi.org/10.1130/G30013A.1 | 2009 | slope limit | search result only |  |
| https://doi.org/10.1002/esp.3205 | 2012 | rock exposure, 37 degrees | search result only |  |
| https://doi.org/10.1002/esp.3884 | 2016 | hillslope length | in part |  |
| https://doi.org/10.1038/nature12218 | 2013 | long life of ranges | abstract |  |
| https://doi.org/10.1038/s41467-018-06210-4 | 2018 | Hack | in part |  |
| https://doi.org/10.3133/pp294B | 1957 | Hack law | not read | Sassolas-Serrayet 2018 |
| https://doi.org/10.1126/science.255.5046.826 | 1992 | mean basin length | not read (through 2018 paper) | same |
| https://doi.org/10.1002/wrcr.20440 | 2013 | width and depth | in part | satellite widths |
| https://doi.org/10.1002/esp.403 | 2002 | width and depth fit | not read (through 2013 paper) |  |
| https://doi.org/10.1029/2019GL082027 | 2019 | world width, meanders | in part |  |
| https://doi.org/10.5194/hess-18-4883-2014 | 2014 | Mississippi widths | in part |  |
| USGS Professional Paper 282-B, Leopold and Wolman | 1957 | braided line | in part | adds needed: grain, banks |
| https://doi.org/10.5194/esurf-6-583-2018 | 2018 | near-threshold beds | in part |  |
| https://doi.org/10.1002/2016GL068713 | 2016 | gravel to sand | search result only |  |
| https://doi.org/10.1038/nature22039 | 2017 | gravel wear, Ganga | in part |  |
| https://doi.org/10.1038/s41467-023-37852-8 | 2023 | channel belts | in part |  |
| https://doi.org/10.5194/esurf-10-437-2022 | 2022 | valley floors | in part |  |
| https://doi.org/10.1038/s41561-023-01238-8 | 2023 | Himalayan valley floors | in part |  |
| https://doi.org/10.5194/egusphere-2026-3145 | 2026 | valley floor law | in part, preprint | none |
| https://doi.org/10.5194/esurf-7-773-2019 | 2019 | deltas | in part |  |
| https://doi.org/10.1038/s41467-020-18531-4 | 2020 | delta area | in part |  |
| https://doi.org/10.1038/ncomms13603 | 2016 | lakes | in part | later HydroLAKES editions not checked |
| https://doi.org/10.1002/2016GL071378 | 2017 | lake volume | abstract |  |
| https://doi.org/10.1038/s41597-023-02875-9 | 2024 | endorheic share | in part |  |
| https://doi.org/10.1038/s41561-018-0265-7 | 2018 | endorheic area | search result only | 2024 data |
| https://doi.org/10.5194/esurf-9-937-2021 | 2021 | glacial stream power | in part |  |
| https://doi.org/10.5194/gmd-16-1315-2023 | 2023 | test and parameters | in part |  |
| https://doi.org/10.1029/2020GL089263 | 2021 | sliding-ice law | abstract |  |
| https://doi.org/10.1145/3592422 | 2023 | glacial terrain in graphics | in part |  |
| https://doi.org/10.1038/s41467-020-14583-8 | 2020 | erosion against sliding | in part |  |
| https://doi.org/10.1016/j.geomorph.2007.04.001 | 2007 | valley size | in part |  |
| https://etheses.whiterose.ac.uk/id/eprint/5452/ | 2014 | trough shape | in part |  |
| https://doi.org/10.1038/ncomms9028 | 2015 | how long troughs last | in part |  |
| https://doi.org/10.1016/j.earscirev.2015.10.004 | 2015 | cirques | in part |  |
| https://doi.org/10.1002/esp.3966 | 2016 | overdeepenings | abstract |  |
| https://doi.org/10.3389/feart.2025.1620747 | 2025 | Fiordland | in part | none |
| https://doi.org/10.31223/X5X664 | 2023 | fjord and estuary area | search result only | published version not checked |
| https://doi.org/10.1002/esp.4574 | 2019 | cliffs | abstract |  |
| https://doi.org/10.1038/s41598-018-24630-6 | 2018 | sandy shores | in part |  |
| https://doi.org/10.1038/s41467-023-43819-6 | 2023 | muddy shores | in part |  |
| https://doi.org/10.2112/09-1190.1 | 2011 | barriers | search result only |  |
| https://doi.org/10.3389/feart.2019.00109 | 2019 | barrier size | in part |  |
| https://doi.org/10.5194/essd-11-1515-2019 | 2019 | nearshore slope | in part |  |
| https://doi.org/10.5194/essd-14-1345-2022 | 2022 | beach slopes, Australia | in part |  |
| https://doi.org/10.1016/j.margeo.2019.106012 | 2019 | beach slope law | not read; formula from the next row |  |
| https://www.mdpi.com/2077-1312/13/1/58 | 2025 | review with the formula | in part | none |
| https://doi.org/10.5194/esurf-6-651-2018 | 2018 | cliff retreat | in part |  |
| https://doi.org/10.1016/j.margeo.2014.01.011 | 2014 | shelf and slope | search result only |  |
| https://doi.org/10.1016/j.margeo.2011.05.008 | 2011 | canyons | search result only |  |
| https://doi.org/10.1038/s41598-021-85405-0 | 2021 | shore fractal | in part |  |
| https://doi.org/10.1038/s41467-018-05743-y | 2018 | soil depth and curvature | in part |  |
| https://doi.org/10.5194/esurf-5-479-2017 | 2017 | soil production | in part |  |
| https://doi.org/10.3334/ORNLDAAC/1304 | 2016 | soil depth method | data guide in part, paper not read | Shangguan 2017 is an alternative |
| https://doi.org/10.1002/2016MS000686 | 2017 | depth to rock | search result only |  |
| https://doi.org/10.5194/soil-7-217-2021 | 2021 | SoilGrids 2.0 | in part |  |
| https://doi.org/10.1016/j.crte.2012.10.012 | 2012 | limit of soil production | abstract |  |
| https://doi.org/10.1038/s41467-026-75466-y | 2026 | dunes | in part | none |
| https://doi.org/10.1038/nature07787 | 2009 | giant dunes | search result only | disputed by Gunn 2022 |
| https://doi.org/10.1016/j.catena.2017.09.010 | 2018 | peat | search result only |  |

## Plates, sea floor, climate and other bodies

No paper here was read in full. Age against depth of the sea floor (GDH1: Stein and Stein 1992) and the crater numbers (Neukum, Ivanov and Hartmann 2001; Pike 1977) are from general knowledge and were not checked against the original papers.

| Source | Year | Used for | Read | Newer |
|---|---|---|---|---|
| https://diglib.eg.org/items/d7b74043-dcb2-4b18-b128-5ec43b73548d/full (Cortial et al., doi 10.1111/cgf.13614) | 2019 | procedural tectonic planets | abstract only (search snippet) | no replacement found; "Real-time Hyper-Amplification of Planets" adds detail only |
| https://github.com/Mindwerks/worldengine | 2015-2026 | pipeline, licence MIT | API metadata only |  |
| https://github.com/Mindwerks/plate-tectonics | 2012+ | PlaTec fork, LGPL-3.0 | API metadata only |  |
| https://github.com/davidson16807/tectonics.js | 2016-2020 | CC-BY-4.0 per metadata, last push 2020-08 | API metadata only |  |
| https://github.com/Geodels/gospl | 2023-2026 | GPL-3.0, active | API metadata only |  |
| https://www.github.com/hecubah/driftworld-tectonics | ~2020 | Cortial-inspired Unity project | search snippet only |  |
| https://github.com/MightyBOBcnc/nixis | ~2021 | spherical planet erosion/tectonics, no licence shown | snippet only |  |
| https://freddrichards.github.io/documents/papers/richards_etal_2018_jgr.pdf | 2018 | depth-age plate model, 2028 depths, 3597 heat flows | search snippet of abstract only | Richards et al. 2020 PEPI review |
| Harris et al. 2014 Marine Geology 352:4-24 (doi 10.1016/j.margeo.2014.01.011) | 2014 | seafloor shares | secondary tables at bluehabitats.org only; paper not opened |  |
| https://doi.pangaea.de/10.1594/PANGAEA.788537 ; Hartmann and Moosdorf 2012 doi 10.1029/2012GC004370 | 2012 | rock shares (64/13/7/6/10 %) | database record snippet; paper not read |  |
| https://csdms.colorado.edu/wiki/Alldata:GLiM | 2012 | GLiM description | snippet |  |
| https://arxiv.org/pdf/0903.5137 (Marchi et al., new chronology Moon/Mercury) | 2009 | alternative chronology | seen as search result only |  |
| https://arxiv.org/pdf/1407.3303 etc. (chronology for Vesta) | 2014 | Neukum coefficients quoted | snippet only |  |

From memory, no page opened:

| Source | Year | Used for | Read | Newer |
|---|---|---|---|---|
| Stein and Stein, Nature 359 (GDH1) | 1992 | depth of the sea floor with age | not read | Richards et al. 2018, not compared |
| Neukum, Ivanov and Hartmann, Space Science Reviews 96 | 2001 | number of craters with age and size | not read | Marchi et al. 2009 is an alternative |
| Pike, Lunar Science Conference 8 | 1977 | depth and rim of craters | not read | not searched |
| McGetchin, Settle and Head, Earth and Planetary Science Letters 20 | 1973 | thickness of ejecta | not read | not searched |
| Fu (Budyko curve), and temperature need of evaporation | 1981 | runoff from rain and warmth | not read | not searched |
