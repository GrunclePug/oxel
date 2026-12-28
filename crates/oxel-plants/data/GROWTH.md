# Tree size and development

These are the model values for a living tree in a stand, in the order
**stem height (m) / diameter (cm) / crown width (m)**. The reference
age is in years. A short stem uses its midpoint for diameter. A hazel
uses the equivalent diameter of its canes together. The last two hazel
entries describe a stool, as individual canes turn over. A palm's
stem ends at the bud. Its highest leaf extends well above that.

| Tree | 1 | 3 | 7 | 12 | 25 | 50 | Basis |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Norway spruce | 0.14/0.1/0.15 | 0.54/0.6/0.59 | 1.82/1.9/1.45 | 4.32/4.1/1.72 | 10.51/10.8/2.10 | 19.42/24.1/3.63 | A, B |
| Sitka spruce | 0.14/0.1/0.15 | 0.54/0.6/0.59 | 1.82/1.9/1.21 | 4.32/4.1/1.55 | 10.51/10.8/2.10 | 19.42/24.1/3.89 | A |
| Scots pine | 0.14/0.1/0.15 | 0.54/0.7/0.59 | 1.82/2.2/1.30 | 4.32/4.6/1.64 | 11.25/11.9/2.13 | 19.06/26.1/3.83 | A, B |
| birch | 0.21/0.2/0.23 | 0.81/0.8/0.89 | 2.73/2.4/1.74 | 6.48/4.7/1.90 | 11.48/11.1/2.77 | 16.73/22.3/4.67 | B |
| oak | 0.21/0.2/0.23 | 0.81/0.7/0.67 | 2.73/2.1/1.01 | 4.88/4.0/1.42 | 8.73/9.8/2.22 | 13.99/22.1/4.55 | A |
| hazel | 0.21/1.2/0.34 | 0.81/4.3/1.30 | 2.73/10.2/3.43 | 4.75/15.8/4.68 | 5.61/22.8/6.11 | 5.84/24.9/6.52 | C |
| coconut palm | 0.32/30.0/1.83 | 0.72/30.0/5.67 | 2.27/30.0/8.50 | 4.52/30.0/8.50 | 10.37/30.0/8.50 | 21.62/30.0/8.50 | D, E |

The equations in `species.rs` interpolate between growth stages.
They describe one site quality. Actual height, diameter and crown width
vary with soil, competition and light. The same spruce growth curve
remains in use for both spruces, with different crown coefficients.
Before breast height the diameter fit is an extrapolation. Seedling
spread is limited to 1.1 times height, or 1.6 for a hazel stool, an
envelope chosen to avoid applying an adult intercept to a germinant.
Adults in the open can grow wider and shorter.

- A. [Forest management tables, Booklet 34](https://cdn.forestresearch.gov.uk/1971/03/fcbk034.pdf),
  age, diameter and height curves by species, planting distance and yield class.
- B. [Norwegian inventory height–diameter curves](https://www.nw-fva.de/fileadmin/nwfva/publikationen/pdf/schmidt_2018_longitudinal.pdf)
  for two conifers and silver birch.
- C. [Forest Research, Restoration of neglected hazel coppice](https://cdn.forestresearch.gov.uk/2004/01/fcin056.pdf)
  and [Biological Flora of Britain and Ireland](https://doi.org/10.1111/1365-2745.14008)
  for the multi-stem habit and age of shoots.
- D. [PROSEA, Cocos nucifera](https://plantuse.plantnet.org/en/Cocos_nucifera_%28PROSEA%29),
  description and growth. A tall coconut has 7–10 leaves at one year,
  30–35 at six to seven, a 20–40 cm stem and fronds around 4.5–6 m.
- E. [Pacific Island Agroforestry, Coconut](https://www.growables.org/information/TropicalFruit/documents/CocosCoconut.pdf)
  and [Northern Arizona University, Coconut palm on the coastline](https://in.nau.edu/school-forestry/wp-content/uploads/sites/376/2012.BenCaulum.CoconutPalmOnTheCoastline.pdf#page=6).
  The young rosette grows first. Older fronds tilt and hang beneath
  the youngest ones. Typical full crown diameter is 8–9 m.

## Tall coconut

The bud begins low among overlapping leaf bases. Stem extension starts
after four years, at 0.45 m/year. Early leaf lengths and the years
between the published ages are estimates. Length follows the curved rib.
A newly opening leaf is shorter. The first leaves are entire. Widening
a forest tree in the open does not widen a coconut.

| Years | 1 | 3 | 4 | 7 | 12 | 25 | 50 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Attached fronds | 8 | 18 | 23 | 31 | 31 | 31 | 31 |
| Full length (m) | 1.10 | 3.40 | 4.55 | 5.10 | 5.10 | 5.10 | 5.10 |
| Stem diameter (cm) | 30 | 30 | 30 | 30 | 30 | 30 | 30 |

## A vehicle brushing a coconut leaf

[Measurements of coconut petioles, table 3](https://download.garuda.kemdikbud.go.id/article.php?article=1588885&title=Study+of+some+Morphological+Characters+in+Coconut+Cocos+nucifera+L+as+Effected+by+Organic+and+Inorganic+Fertilizers+Amendments+in+Sandy+Loam+Soil+of+Karachi+Pakistan&val=18015#page=6)
give widths of 6.88–7.37 cm and thicknesses of 2.41–3.27 cm.
The model uses a green stalk 70 by 30 mm at full size. At a distance
*L* from its attachment it resists bending with stiffness 3 EI / L³.
The stalk breaks at its base when the bending moment exceeds the
section modulus times the rupture stress, or the blade folds over.

Model estimates are 1.5 GPa for elastic modulus, 18 MPa for rupture,
45% of sliding speed carried by the leaf, a free angular frequency of
10 radians/s and damping that reduces the envelope by a factor of
*e* every 1/7 s. Both dimensions of a young stalk scale with length.
