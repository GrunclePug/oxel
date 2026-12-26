# Sources of `person.glb` and `suit.glb`

`build/make.sh` makes both again with Blender 5.3 and MPFB 2.0.18. The add-on is GPL and stays outside this repository. What it exports from the MakeHuman assets is CC0. The packs come from <https://static.makehumancommunity.org/assets/assetpacks.html>.

| Part | Author | Pack | Licence |
|---|---|---|---|
| Body, eyes, brows, lashes | MakeHuman team | `makehuman_system_assets` | CC0 |
| Skin "middleage slavic male with beard" | jartur69 | `skins02` | CC0 |
| Gloves `toigo_gloves_short` | MargaretToigo | `gloves01` | CC0 |
| Trousers `mindfront_male_trousers_2` | Mindfront | `pants02` | [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) |
| Boots `mindfront_shoes_biker_boots_male` | Mindfront | `shoes03` | [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) |
| Beanie `mindfront_knitted_hat_01` | Mindfront | `hats03` | [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) |
| Jacket, hood, pack, straps, shovel | this project | | |
| Pressure suit, helmet, life support | this project, over the MakeHuman body | | CC0 body |

All parts were posed, trimmed, recoloured, reduced and baked into textures of their own for each file. `suit.glb` uses the body, the gloves and the boots of the table. A game that shows either has to name Mindfront.

# Sources of `src/stride/table.rs`

`build/stride.py` measures how people hold trunk, arms and the free foot over a stride in motion capture, and keeps a few numbers for each way of going. No clip is in this repository.

| Way of going | Source | Licence |
|---|---|---|
| Slow walk, backwards, sideways | [100STYLE](https://www.ianxmason.com/100style/) by Ian Mason, style "Neutral", on the skeleton of SOMA (`seu-zuxing/100STYLE-SOMA` on Hugging Face) | [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) |
| Brisk walk, run | Clips 02_03, 09_01, 09_05, 16_15, 16_35, 35_01, 35_17 and 35_22 of the motion capture library of Carnegie Mellon University (mocap.cs.cmu.edu, funded by NSF EIA-0196217), converted by Bruce Hahne | free for any use |

A game that uses the motion has to name Ian Mason and 100STYLE.
