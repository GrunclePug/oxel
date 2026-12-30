# Meadow and woodland floor

The forms in `tools/plants/meadow.py` are models of habits that can
occur together. The species in the last column illustrate growth habits
found on several continents. The links go to regional floras
and extension descriptions. Only the measurements and growth habits
informed the geometry. The generator builds every stem, blade and
flower in code and reuses the existing fern, moss and nettle textures.

Height is the nominal height in centimetres of one unbent model,
including flower stems. Blade width is the full width, before folding.
The tuft generator varies size around the model value. Several pinnae
or spikelets can be represented by one strip. Their spacing, colours,
proportion of flowering shoots and group sizes are estimates.

| Form | Height | Field dimensions and habit | Source |
| --- | ---: | --- | --- |
| Fescue | 60 | Rolled blades, ≤2 mm flat, culms to 90 cm | [*Festuca rubra*](https://vicflora.rbg.vic.gov.au/flora/taxon/96ad1181-51b2-44ed-8527-479f41630b95) |
| Bent | 50 | Fine open panicle, blades ≤4 mm, to 70 cm | [*Agrostis capillaris*](https://vicflora.rbg.vic.gov.au/flora/taxon/f2c8989a-4e8b-46e1-b80f-57a98c6d79fc) |
| Meadow grass | 43 | Flat blades ≤30 cm long and 4 mm wide | [*Poa pratensis*](https://vicflora.rbg.vic.gov.au/flora/taxon/2d8ead40-0bef-4f34-bf83-f3c973e170fc) |
| Hair grass | 115 | Loose panicle, blades ≤4 mm, culms to 150 cm | [*Deschampsia cespitosa*](https://vicflora.rbg.vic.gov.au/flora/taxon/dc81dd60-010c-4c38-82e6-a2e327be2c70) |
| Cocksfoot | 88 | Clustered spikelets, blades ≤12 mm, about 1 m | [*Dactylis glomerata*](https://vicflora.rbg.vic.gov.au/flora/taxon/40348658-ea95-4d41-8ba3-c054b703d8cf) |
| Timothy | 98 | Cylindrical head 4–15 cm × 5–10 mm, to 1.5 m | [*Phleum pratense*](https://vicflora.rbg.vic.gov.au/flora/taxon/f06b2181-20ad-4801-99dc-ef1b5631df54) |
| Sedge | 49 | Dark spikelets, narrow leaves 2–4.5 mm, 10–70 cm | [*Carex nigra*](https://flora-east-anglia.bsbi.org/_templates/sedgegroup_group4D.html) |
| Rush | 77 | Round stems 1.4–4.3 mm, lateral spray, 30–100 cm | [*Juncus effusus*](https://plantnet.rbgsyd.nsw.gov.au/cgi-bin/NSWfl.pl?lvl=sp&name=Juncus~effusus&page=nswfl) |
| Reed | 230 | Leaves ≤35 mm on tall canes, 15–30 cm panicles, to 6 m | [*Phragmites australis*](https://plantnet.rbgsyd.nsw.gov.au/cgi-bin/NSWfl.pl?lvl=sp&name=Phragmites~australis&page=nswfl) |
| Cattail | 192 | Broad basal leaves, brown spike, typically over 1.5 m | [*Typha latifolia*](https://plants.ces.ncsu.edu/plants/typha-latifolia/) |
| Cogon | 97 | Silky spike 7–20 cm, blades ≤15 mm, to 1 m | [*Imperata cylindrica*](https://vicflora.rbg.vic.gov.au/flora/taxon/5189158c-7d55-468e-b4ea-4eae4ff8cf28) |
| Yarrow | 63 | Divided leaves, flat white flower clusters, 10–100 cm | [*Achillea millefolium*](https://plantnet.rbgsyd.nsw.gov.au/cgi-bin/NSWfl.pl?lvl=sp&name=Achillea~millefolium&page=nswfl) |
| Ribwort plantain | 31 | Rosette with 7–20 cm leaves, short spike on a 6–50 cm stalk | [*Plantago lanceolata*](https://vicflora.rbg.vic.gov.au/flora/taxon/99cf228a-b007-4cc8-9751-16a9b81b7902) |
| Bracken | 81 | Triangular blade 20–80 cm long and at least 20 cm wide | [*Pteridium aquilinum*](https://gobotany.nativeplanttrust.org/species/pteridium/aquilinum/) |
| Ostrich fern | 112 | Vase of fronds 30–130 cm long, widest toward the top | [*Matteuccia struthiopteris*](https://gobotany.nativeplanttrust.org/species/matteuccia/struthiopteris/) |
| Sword fern | 63 | Arching, evenly divided fronds, humid understory | [*Nephrolepis exaltata*](https://plants.ces.ncsu.edu/plants/nephrolepis-exaltata/common-name/boston-fern/) |

On the coast the existing [marram](https://vicflora.rbg.vic.gov.au/flora/taxon/a53536e2-ae14-4bf1-8199-25a7a5632602)
has rolled leaves up to 6 mm across when flattened and culms to 120 cm.
The three new ferns bend and fold the existing paired leaflet pictures
from the CC0 fern scan on the floor pages. Each rachis has its own age,
turn, reach and droop. Older outer fronds hang down, the young ones
stand upright. The moss uses both the overhead and profile pictures of
the CC0 moss shoots. A disk of nearby shoots supports each raised
part of the cushion. Clefts in the actual picture let it fall to
ground level. The side shoots root in the same triangular surface.

A tuft of fine blades replaces the broad spikes on the dunes.

## Distribution

The field already supplies the shares of green, straw, fern, moss
and other cover. Within each share, use the same patch field and
individual seed at every viewing distance. Soil moisture, warmth,
shade and elevation above fresh water select the mix. For instance
reeds and cattails need a low bank away from the surf. An open
summer pasture has yarrow and plantain among the grasses. A shaded
wet bank favours ostrich fern. The hot understory has arching sword
fern. Winter favours dry tufts, and the dry layer tints blades straw.
The season applies to the whole stand.

In a dense nettle patch the model uses 270 shoots per square metre,
the summer count on a disturbed meadow in
[*Preslia* 70, 1–19](https://www.preslia.cz/archive/Preslia_70_1998_1-19.pdf#page=9).
A young shoot has six pairs of opposite serrated leaves cut from the
existing nettle scan. The [Burke Herbarium](https://burkeherbarium.org/imagecollection/taxon.php?Taxon=Urtica+dioica)
gives 7–15 cm for the leaves. Four shoots share a clump. At the bank
edge the local share raised to 0.70 sets the fraction of that density.
This exponent is an estimate from the appearance of thin fringes.
Counting shoots avoids sowing thousands of them to fill the small
area that a vertical sheet covers when viewed from above.

## Distance

One root and one removal order per culm keep a head attached to
its stalk. Alternate reed leaves, flower heads and branches share
nodes with the stem so they move together. Each coarser tuft is a
prefix of the same stems. Neighbouring narrow leaves merge in width
as they become too small to resolve.
The last tufts overlap a continuous surface representing the grass
beneath the seed heads. Its height follows the shares of grass and
straw. Snow, standing water, asphalt and disturbance suppress the
rise. Only grass catches the travelling light of a gust. The soil, water,
collision shapes and plant roots keep their physical elevation. Beds
of fallen needles and leaves keep four distinct crests even when the
folds between them fit inside a pixel.

## Grass under snow

A half-metre prairie sward can settle to 10–20 cm as snow accumulates
([The Cryosphere 10, 329–339, 2016](https://tc.copernicus.org/articles/10/329/2016/tc-10-329-2016.pdf#page=9)).
The model uses this range for old stems. Snow depth divided by the
unloaded height sets the bend. Stiffness varies between tufts. The
surviving tips turn the colour of straw. The response to a shallow dusting
and the colour transition are estimates. Tyres and bodies may bend them
farther.

On moss, snow gathers among the low shoots. The sides of the bed settle
by different amounts on the fixed grid of the clump. The high shoots
still show through, with snow remaining on their upward faces.
