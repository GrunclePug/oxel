# Dressed bodies

The [demo character](../games/demo/assets/body/woman.ron) uses MakeHuman's CC0 system assets and MPFB2's game-engine rig. The [source record](../games/demo/assets/body/SOURCES-woman.txt) lists the URL, licence and SHA-256 of each input and the SHA-256 of every output.

## Making it

Run `make bodies` with Blender and MPFB2 installed. The [fetch script](../tools/bodies/fetch_makehuman.py) downloads the pack into `.scratch/makehuman-src/` and checks its pinned SHA-256.

Blender runs the [demo recipe](../games/demo/bodies/woman.py) to build the body, fit each proxy and copy the skin weights. It generates three levels of detail and tags the skin hidden by each garment. The outputs are `body/woman.glb` and a pair of maps per part under `material/woman_<part>.{base,surface}.png`.

## Dressing a game's body

The export is a library, `tools/bodies/dress.py`; a game's `bodies/<name>.py` only describes its body and imports it. The description is a `dress.Body`: `name` (the outputs are `body/<name>.glb` and `material/<name>_<part>.{base,surface}.png`), MakeHuman macro sliders (`macros`, default `dress.DEFAULT_MACROS`, the female end), `height` in metres, the skin's `.mhmat` and its `Maps`, the `parts` (`Part(name, kind, mhclo, maps, mhmat=None, cap=None, garment=False)`, paths inside MakeHuman's system assets), the levels (`body_levels`, `part_levels`) and `hooks`: `{part: hook(ctx, part)}` for game-specific mesh edits, run on the fitted meshes before the skin is tagged (`ctx.body`, `ctx.objs[part]`, `ctx.delete[part]` the body's delete group, `ctx.zmin`/`ctx.zmax` the body's height range). `Maps(size, roughness, alpha="ao"|"cutout", relief=0.0)` sets a map set; `relief` derives normals from the albedo where the source has none. Outfits are not the script's business: they live in the body's RON. The demo's `games/demo/bodies/woman.py` is a full example, with its `leggings_only` hook.

Each export writes `assets/body/SOURCES-<name>.txt`, using `Body.name` even if an explicit `out` path has a different stem. Several bodies can share the directory without overwriting each other's source records.

The script finds oxel through `$OXEL` (the oxel checkout). The library reads the system assets from `$OXEL/.scratch/makehuman-src`. A game in its own repository, beside `../oxel`:

```
python3 ../oxel/tools/bodies/fetch_makehuman.py ../oxel
OXEL=../oxel blender -b --python-exit-code 1 --python bodies/player.py -- assets/body/player.glb
```

A minimal `bodies/player.py`, an undressed body with braided hair:

```python
import os
import sys

sys.dont_write_bytecode = True
OXEL = os.environ.get("OXEL", "../oxel")
sys.path.insert(0, os.path.join(OXEL, "tools", "bodies"))
import dress  # noqa: E402
from dress import Maps, Part  # noqa: E402

dress.export(
    dress.Body(
        name="player",
        height=1.68,
        macros=dict(dress.DEFAULT_MACROS, muscle=0.6),
        skin="skins/young_caucasian_female/young_caucasian_female.mhmat",
        skin_maps=Maps(512, 0.5, "ao", relief=6.0),
        parts=[
            Part("hair", "Hair", "hair/braid01/braid01.mhclo", Maps(512, 0.45, "cutout"), cap=3000),
        ],
    )
)
```

The game writes the RONs that name what was exported:

```ron
// assets/body/player.ron
Body(
    mesh: "player.glb",
    materials: { "skin": "player_skin", "hair": "player_hair" },
    outfits: {},
    lod: [(below_px: 90, mesh: 1), (below_px: 40, mesh: 2), (below_px: 1, cull: true)],
)
// assets/material/player_skin.ron
Material(base: "player_skin.base.png", surface: "player_skin.surface.png", skin: true)
// assets/material/player_hair.ron
Material(base: "player_hair.base.png", surface: "player_hair.surface.png", alpha: Cutout, double_sided: true)
```

and checks it with `oxel preview --assets assets body/player --out player.png`.

## Parts and outfit

| Part      | Source                                    | Material         | Notes                          |
|-----------|-------------------------------------------|------------------|--------------------------------|
| body      | MakeHuman base mesh, `young_caucasian_female` skin | `woman_skin`  | `skin: true`                    |
| eyes      | `eyes/low-poly`, `brown`                  | `woman_eyes`     |                                |
| brows     | `eyebrow001`                              | `woman_brows`    | cutout, double-sided           |
| lashes    | `eyelashes01`                             | `woman_lashes`   | cutout, double-sided           |
| hair      | `braid01`                                 | `woman_hair`     | cutout, double-sided           |
| dress     | `female_elegantsuit01` (jacket, skirt)    | `woman_dress`    | garment                        |
| leggings  | `female_sportsuit01` (lower half)         | `woman_leggings` | garment                        |
| boots     | `shoes03`                                 | `woman_boots`    | garment                        |

The outfit `travel` is `dress`, `leggings` and `boots`; `outfit: "travel"` dresses her by default. A body drawn in an outfit leaves out every body face tagged with one of its garments, so skin can't poke through where a garment covers it.

## Shading

Skin uses wrapped diffuse lighting, `(N.L + w) / (1 + w)` per channel with `w = (0.45, 0.2, 0.1)`, and 70% of the usual specular intensity. This softens highlights and lets red light reach furthest into shadow.

Hair, brows and lashes use `Cutout` map sets with an alpha threshold of 0.5. They cast solid shadows.
