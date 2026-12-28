# Data and Asset Sources

Every non-code data or asset file in `crates/oxel-plants`:

- `davos.in` — `[DBH (m), height (m), first natural period (s)]` for 24 mature Norway spruce (*Picea abies*) trees near Davos, Switzerland; measured values from Table 2 (periods computed as `1 / f_1` from the published first natural frequencies) of M. J. Jonsson, A. Foetzki, M. Kalberer, T. Lundström, W. Ammann, and V. Stöckli (2007), "Natural frequencies and damping ratios of Norway spruce (*Picea abies* (L.) Karst) growing on subalpine forested slopes", *Trees* 21(5): 541–548, https://doi.org/10.1007/s00468-007-0147-x. Licence: published scientific measurements (Springer, all rights reserved; no open data licence stated in the article).
- `expected.json` — validation target table compiled for `oxel-plants` from published forestry and biomechanics papers. The tags in each entry's `source` field are listed below. Licence: MIT for the JSON file (workspace licence); cited published figures and tables remain under their respective publishers' rights.

## Tags in `expected.json`

"Full" means that all of the text used was read, "part" the tables or sections used, "abstract" the summary only, "quoted" that the number was seen in another source.

| Tag | Source | Year | Read |
|---|---|---|---|
| nicoll-2006 | Nicoll, Gardiner, Rayner and Peace, Anchorage of coniferous trees in relation to species, soil type, and rooting depth, Canadian Journal of Forest Research 36, 1871–1883, [doi](https://doi.org/10.1139/x06-072), numbers from Nicoll's [open thesis](https://era.ed.ac.uk/handle/1842/15525) | 2006 | Abstract, thesis in part |
| lundstrom-2007a | Lundström, Jonas, Stöckli and Ammann, Anchorage of mature conifers: resistive turning moment, root–soil plate geometry and root growth orientation, Tree Physiology 27, 1217–1227, [doi](https://doi.org/10.1093/treephys/27.9.1217) | 2007 | Full |
| lundstrom-2007b | Lundström, Jonsson and Kalberer, The root–soil system of Norway spruce subjected to turning moment: resistance as a function of rotation, Plant and Soil 300, 35–49, [doi](https://doi.org/10.1007/s11104-007-9386-2) | 2007 | Full |
| lundstrom-2009 | Lundström, Jonsson, Volkwein and Stoffel, Reactions and energy absorption of trees subject to rockfall: a detailed assessment using a new experimental method, Tree Physiology 29, 345–359, [doi](https://doi.org/10.1093/treephys/tpn030) | 2009 | Tables 5 to 7 |
| coutts-1986 | Coutts, Components of tree stability in Sitka spruce on peaty gley soil, Forestry 59, 173–197, [doi](https://doi.org/10.1093/forestry/59.2.173) | 1986 | Abstract, quoted by quine-1995 |
| quine-1995 | Quine, Coutts, Gardiner and Pyatt, [Forests and Wind: Management to Minimise Damage](https://cdn.forestresearch.gov.uk/1995/03/fcbu114.pdf), Forestry Commission Bulletin 114 | 1995 | Part |
| yang-2017 | Yang, Défossez, Danjon, Dupont and Fourcaud, Which root architectural elements contribute the best to anchorage of Pinus species? Insights from in silico experiments, Plant and Soil 411, 275–291, [doi](https://doi.org/10.1007/s11104-016-2992-0) | 2017 | Quoted |
| andreozzi-2025 | Andreozzi, Marrazzo, Marsiglia and others, On the uprooting stability of trees: combined loading effect on tree stability assessment, Forests 16, 1780, [doi](https://doi.org/10.3390/f16121780) | 2025 | Full |
| krisans-2021 | Krišāns, Matisons, Kitenberga and others, Wind resistance of eastern Baltic silver birch suggests its suitability for periodically waterlogged sites, Forests 12, 21, [doi](https://doi.org/10.3390/f12010021) | 2021 | Part |
| krisans-2022a | Krišāns, Matisons, Vuguls and others, Regularly planted rather than natural understory of Norway spruce contributes to the individual stability of canopy silver birch, Forests 13, 942, [doi](https://doi.org/10.3390/f13060942); Krišāns, Čakša, Matisons and others, A static pulling test is a suitable method for comparison of the loading resistance of silver birch between urban and peri-urban forests, Forests 13, 127, [doi](https://doi.org/10.3390/f13010127) | 2022 | Part |
| krisans-2022b | Krišāns, Matisons, Vuguls and others, Silver birch on dry mineral rather than on deep peat soils is more dependent on frozen conditions in terms of wind damage in the eastern Baltic region, Plants 11, 1174, [doi](https://doi.org/10.3390/plants11091174) | 2022 | Full |
| jin-2022 | Jin, Chen, Chen, Cui, Li and Huang, Impact of root distribution characteristics on the overturning resistance of Leucaena leucocephala forest in debris-flow accumulation area, Forests 13, 1862, [doi](https://doi.org/10.3390/f13111862) | 2022 | Part |
| fan-2022 | Fan, Li and Lu, Modeling the effect of high soil moisture on the wind resistance of urban trees, Forests 13, 1875, [doi](https://doi.org/10.3390/f13111875) | 2022 | Full |
| zhang-2022 | Zhang, Knappett, Leung, Ciantia, Liang and Nicoll, Centrifuge modelling of root–soil interaction of laterally loaded trees under different loading conditions, Géotechnique, [open copy](https://ora.ox.ac.uk/objects/uuid:c1fe15df-36ae-4d8f-b72d-cef696913dfb) | 2022 | Full |
| smiley-2008 | Smiley, Root pruning and stability of young willow oak, Arboriculture & Urban Forestry 34, 123–128, [doi](https://doi.org/10.48044/jauf.2008.016) | 2008 | Full |
| samarakoon-2013 | Samarakoon, Tanaka and Yagisawa, Effects of local scouring and saturation of soil due to flooding on maximum resistive bending moment for overturning Robinia pseudoacacia, Landscape and Ecological Engineering 9, 11–25, [doi](https://doi.org/10.1007/s11355-011-0169-9) | 2013 | Abstract, quoted by zhou-2024 |
| zhou-2024 | Zhou and Toda, A mechanical analysis of riparian tree destruction during the simultaneous effect of flood and storm, Journal of JSCE 12(2), 23-16058, [doi](https://doi.org/10.2208/journalofjsce.23-16058) | 2024 | Full |
| lindroos-2010 | Lindroos, Henningsson, Athanassiadis and Nordfjell, Forces required to vertically uproot tree stumps, Silva Fennica 44(4), [doi](https://doi.org/10.14214/sf.135) | 2010 | Full |
| jonsson-2007 | Jonsson and others, as for `davos.in` above | 2007 | Full |
| milne-1991 | Milne, Dynamics of swaying of Picea sitchensis, Tree Physiology 9, 383–399, [doi](https://doi.org/10.1093/treephys/9.3.383) | 1991 | Abstract |
| desalvo | Piper DeSalvo Stone, [A comparative study of sensor technologies measuring wind-tree dynamics](https://thesis.unipd.it/handle/20.500.12608/87622), thesis, University of Padua | 2024 | Part |
| jackson-2019 | Jackson, Shenkin, Moore and others, An architectural understanding of natural sway frequencies in trees, Journal of the Royal Society Interface 16, 20190116, [doi](https://doi.org/10.1098/rsif.2019.0116) | 2019 | Full |
| ef-scale | Texas Tech University, [A Recommendation for an Enhanced Fujita Scale](https://www.spc.noaa.gov/efscale/ef-ttu.pdf). Estimates of experts, not measurements | 2006 | Tables |
| braudrick-2000 | Braudrick and Grant, When do logs move in rivers?, Water Resources Research 36, 571–583, [doi](https://doi.org/10.1029/1999WR900290), with Braudrick's [thesis](https://andrewsforest.oregonstate.edu/pubs/pdf/pub2497.pdf) | 2000 | Abstract, thesis in part |
| haggblom-1982 | Häggblom, Driftwood in Svalbard as an indicator of sea ice conditions, Geografiska Annaler A 64, 81–94, [doi](https://doi.org/10.1080/04353676.1982.11880057) | 1982 | Quoted |
| repola-2008 | Repola, Biomass equations for birch in Finland, Silva Fennica 42(4), [doi](https://doi.org/10.14214/sf.236) | 2008 | Full |
| repola-2009 | Repola, Biomass equations for Scots pine and Norway spruce in Finland, Silva Fennica 43(4), [doi](https://doi.org/10.14214/sf.184) | 2009 | Full |
