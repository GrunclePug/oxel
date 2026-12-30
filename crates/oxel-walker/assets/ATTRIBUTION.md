# Sources of `person.glb`, `body.glb`, `suit.glb` and `detail/`

`build/make.sh` makes all of it again with Blender 5.3 and MPFB 2.0.18. The add-on is GPL and stays outside this repository. What it exports from the MakeHuman assets is CC0. The packs come from <https://static.makehumancommunity.org/assets/assetpacks.html>.

A game that shows the person has to name these:

- Einar Rig (CC-BY) Blender Foundation | studio.blender.org
- "Backpack (photogrammetry)" by Smallpoly, CC BY 4.0
- Mindfront, CC BY 4.0, for the boots of the pressure suit

## The person

| Part | Author | Source | Licence |
|---|---|---|---|
| Jacket, jersey, trousers, boots, gloves, hands, hat, and the weaves in `detail/` but for leather and skin | Blender Studio | [Einar](https://studio.blender.org/characters/einar/v1/), from the film "Charge" | [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) |
| Rucksack | Smallpoly | [Backpack (photogrammetry)](https://sketchfab.com/3d-models/backpack-photogrammetry-d4b6b11d41ea401e98384401df735c12) | [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) |
| Body, head and neck, eye and brow guides | MakeHuman team | `makehuman_system_assets` | CC0 |
| Skin "middleage slavic male with beard" | jartur69 | `skins02` | CC0 |
| Eyes, lashes, brows, beard and hair, fitted shorts, straps of the rucksack, shovel, leather and skin in `detail/` | this project | | |

What was changed:

- **Einar.** Only the clothes and the hand, taken out of his rig with the arm down and fitted to other bones. The jacket and the trousers are the wearer's right half and its mirror image, because his left arm is a robot's. The tyres, the tape, the satchel and the tools are gone. The materials were baked into one texture, washed of most stains and dyed in other colours. Fewer triangles.
- **Rucksack.** Without its stand and its straps, closed, flatter, with fewer triangles and a texture of its own.
- **MakeHuman.** The two models share a shaped jaw and the same 51 joints. The reference body has close-cropped hair and opaque boxer shorts. The covered skin is omitted from the exported mesh and textures.

## The pressure suit

| Part | Author | Source | Licence |
|---|---|---|---|
| Body under the suit | MakeHuman team | `makehuman_system_assets` | CC0 |
| Gloves `toigo_gloves_short` | MargaretToigo | `gloves01` | CC0 |
| Boots `mindfront_shoes_biker_boots_male` | Mindfront | `shoes03` | [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) |
| Suit, helmet, life support | this project | | |

All parts were posed, trimmed, recoloured, reduced and baked into textures of their own.

# Sources of `src/stride/table.rs`

`build/stride.py` measures how people hold trunk, arms and the free foot over a stride in motion capture, and keeps a few numbers for each way of going. No clip is in this repository.

| Way of going | Source | Licence |
|---|---|---|
| Slow walk, backwards, sideways | [100STYLE](https://www.ianxmason.com/100style/) by Ian Mason, style "Neutral", on the skeleton of SOMA (`seu-zuxing/100STYLE-SOMA` on Hugging Face) | [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) |
| Brisk walk, run | Clips 02_03, 09_01, 09_05, 16_15, 16_35, 35_01, 35_17 and 35_22 of the motion capture library of Carnegie Mellon University (mocap.cs.cmu.edu, funded by NSF EIA-0196217), converted by Bruce Hahne | free for any use |

A game that uses the motion has to name Ian Mason and 100STYLE.
