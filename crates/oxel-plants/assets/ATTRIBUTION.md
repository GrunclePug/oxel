# Sources of the pages of bark and twigs

`tools/plants` makes all of them: `fetch.sh` downloads the scans, `bark.py`, `leaves.py`, `twigs.py` (in Blender 5.3) and `pack.py` do the rest. Every source is free of rights, so nobody has to be named. The table says where each came from all the same.

| Page | Source | Author | Licence |
|---|---|---|---|
| `birch-stem`, paper on `birch-foot` | [Birch Bark 01](https://www.cgbookcase.com/textures/birch-bark-01), cgbookcase | Dorian Zgraggen | CC0 |
| scars in `birch-stem` | [Birch trunk with bark in Norrkila](https://commons.wikimedia.org/wiki/File:Birch_trunk_with_bark_in_Norrkila.jpg), Wikimedia Commons | W.carter | CC0 |
| `birch-foot` | [Tree Bark 03](https://polyhaven.com/a/tree_bark_03), Poly Haven | Rob Tuytel | CC0 |
| `spruce` | [Norway Spruce bark detail](https://commons.wikimedia.org/wiki/File:Norway_Spruce_bark_detail.jpg), Wikimedia Commons | MONGO | Public domain |
| `pine-foot` | [Pine Bark](https://polyhaven.com/a/pine_bark), Poly Haven | Dimitrios Savva | CC0 |
| `pine-stem` | [Japanese Sycamore](https://polyhaven.com/a/japanese_sycamore), Poly Haven | Charlotte Baglioni | CC0 |
| `oak` | [Bark001](https://ambientcg.com/a/Bark001), ambientCG | Lennart Demes | CC0 |
| `hazel` | [Fever Tree Bark](https://polyhaven.com/a/fever_tree_bark), Poly Haven | Dimitrios Savva | CC0 |
| `palm` | [Palm Tree Bark](https://polyhaven.com/a/palm_tree_bark), Poly Haven | Dimitrios Savva, Rico Cilliers | CC0 |
| `root` | [Trident Maple Bark](https://polyhaven.com/a/trident_maple_bark), Poly Haven | Charlotte Baglioni | CC0 |
| `torn` | [Japanese Cedar Bark](https://polyhaven.com/a/japanese_cedar_bark), Poly Haven | Charlotte Baglioni | CC0 |
| `dead` | [Rough Wood](https://polyhaven.com/a/rough_wood), Poly Haven | Rob Tuytel | CC0 |
| `soil` | [Brown Mud](https://polyhaven.com/a/brown_mud), Poly Haven | Rob Tuytel | CC0 |
| `sawn` | [TreeEnd002](https://ambientcg.com/a/TreeEnd002), ambientCG | Lennart Demes | CC0 |
| `birch-twigs` | leaves of [LeafSet014](https://ambientcg.com/a/LeafSet014) (hornbeam), cut to the outline of silver birch | Lennart Demes | CC0 |
| `oak-twigs` | leaves of [LeafSet016](https://ambientcg.com/a/LeafSet016), dry ones of [LeafSet012](https://ambientcg.com/a/LeafSet012) | Lennart Demes | CC0 |
| `hazel-twigs` | leaves of [LeafSet009](https://ambientcg.com/a/LeafSet009) | Lennart Demes | CC0 |
| `palm-twigs` | blades of [Foliage001](https://ambientcg.com/a/Foliage001) | Lennart Demes | CC0 |
| `spruce-twigs`, `pine-twigs` | needles modelled, no scan in them | this project | |

The scans were cut into patches that meet along the line where they differ least, so that they tile. They were scaled to their size in nature and recoloured to the species. The height and normals of the photographs come from their light and dark. Stems, buds, catkins and the fine roots in `soil` were modelled.

## Forest floor

`tools/plants/floor_fetch.py` downloads the scans, `floor_cut.py` cuts the leaves apart, `floor_pictures.py` and `floor_solids.py` (in Blender 5.3) draw and thin them out, and `floor_pack.py` makes `floor-1`, `floor-2` and `floor.bin`. Every source is CC0.

| What | Source | Author |
|---|---|---|
| tall and dry grass | blades and heads of [Foliage001](https://ambientcg.com/a/Foliage001), [Foliage002](https://ambientcg.com/a/Foliage002), [Foliage005](https://ambientcg.com/a/Foliage005) | Lennart Demes |
| short grass | [Grass Bermuda 01](https://polyhaven.com/a/grass_bermuda_01), [Foliage007](https://ambientcg.com/a/Foliage007) | Rico Cilliers, Lennart Demes |
| fern | fronds of [Fern 02](https://polyhaven.com/a/fern_02) as the leaflets of a lady fern | Rob Tuytel, Rico Cilliers |
| celandine, dandelion, nettle | [Celandine 01](https://polyhaven.com/a/celandine_01), [Dandelion 01](https://polyhaven.com/a/dandelion_01), [Nettle Plant](https://polyhaven.com/a/nettle_plant) | Rob Tuytel, Rico Cilliers |
| bilberry, young birch and oak | leaves of [LeafSet014](https://ambientcg.com/a/LeafSet014), [LeafSet016](https://ambientcg.com/a/LeafSet016) on twigs modelled here | Lennart Demes |
| young spruce | [Fir Sapling](https://polyhaven.com/a/fir_sapling) | Rob Tuytel, Rico Cilliers |
| moss | shoots of [Moss 01](https://polyhaven.com/a/moss_01), some thousand to a cushion | Rob Tuytel |
| dead leaves and twigs | [LeafSet009](https://ambientcg.com/a/LeafSet009), [LeafSet012](https://ambientcg.com/a/LeafSet012), [LeafSet014](https://ambientcg.com/a/LeafSet014), [StickSet001](https://ambientcg.com/a/StickSet001) | Lennart Demes |
| stones | [Rock Moss Set 02](https://polyhaven.com/a/rock_moss_set_02) | Kless Gyzen |
| stump, log, branches, bark | [Tree Stump 01](https://polyhaven.com/a/tree_stump_01), [Dead Tree Trunk 02](https://polyhaven.com/a/dead_tree_trunk_02), [Dry Branches Medium 01](https://polyhaven.com/a/dry_branches_medium_01), [Bark Debris 01](https://polyhaven.com/a/bark_debris_01) | Rob Tuytel, Jenelle van Heerden, Rico Cilliers, Greg Zaal |
| driftwood | [Dead Tree Trunk](https://polyhaven.com/a/dead_tree_trunk), [Dry Branches Medium 01](https://polyhaven.com/a/dry_branches_medium_01), bleached | Rob Tuytel, Rico Cilliers |
| marram | blades of [Foliage001](https://ambientcg.com/a/Foliage001) | Lennart Demes |
| heather, wood sorrel, needles, cones, wrack | modelled, no scan in them | this project |

Colours were changed to those of the species, and of leaves that have lain for a winter.
