# Dressed bodies

The demo's woman (`games/demo/assets/body/woman.ron`) is a MakeHuman body in MPFB2's game-engine rig, with textured skin, eyes, brows, lashes, hair and an outfit. Every part comes from MakeHuman's CC0 system assets pack; `games/demo/assets/body/SOURCES-woman.txt` lists each file used with its URL, licence and SHA-256, and the SHA-256 of every output. The format is SPEC 9.6; the shading is SPEC 7.6.

## Making it

```
make bodies
```

runs `tools/bodies/fetch_makehuman.py` (downloads the pack into `target/`, checks its pinned SHA-256) and then `games/demo/bodies/woman.py` in Blender with MPFB2. The script builds the body from its slider values, fits each proxy (`.mhclo`) to it, gives every part the body's weights, decimates each part to three levels, tags the body faces in each garment's delete group `skin~<garments>`, packs each part's maps into a map set (`material/woman_<part>.{base,surface}.png`) and exports `body/woman.glb`.

The export is reproducible: two runs of `make bodies` on 2026-11-10 wrote byte-identical `woman.glb` and map PNGs (every output SHA-256 in `SOURCES-woman.txt` unchanged, glb `372973e7...`). The rig is unchanged from the undressed body (53 joints, every rest transform equal).

## Dressing a game's body

The export is a library, `tools/bodies/dress.py`; a game's `bodies/<name>.py` only describes its body and imports it. The description is a `dress.Body`: `name` (the outputs are `body/<name>.glb` and `material/<name>_<part>.{base,surface}.png`), MakeHuman macro sliders (`macros`, default `dress.DEFAULT_MACROS`, the female end), `height` in metres, the skin's `.mhmat` and its `Maps`, the `parts` (`Part(name, kind, mhclo, maps, mhmat=None, cap=None, garment=False)`, paths inside MakeHuman's system assets), the levels (`body_levels`, `part_levels`) and `hooks`: `{part: hook(ctx, part)}` for game-specific mesh edits, run on the fitted meshes before the skin is tagged (`ctx.body`, `ctx.objs[part]`, `ctx.delete[part]` the body's delete group, `ctx.zmin`/`ctx.zmax` the body's height range). `Maps(size, roughness, alpha="ao"|"cutout", relief=0.0)` sets a map set; `relief` derives normals from the albedo where the source has none. Outfits are not the script's business: they live in the body's RON. The demo's `games/demo/bodies/woman.py` is a full example, with its `leggings_only` hook.

Each export writes `assets/body/SOURCES-<name>.txt`, using `Body.name` even if an explicit `out` path has a different stem. Several bodies can share the directory without overwriting each other's source records.

The script finds oxel through `$OXEL` (the oxel checkout). The library reads the system assets from `$OXEL/target/makehuman-src`. A game in its own repository, beside `../oxel`:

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

Skin uses a wrapped diffuse, `(N.L + w) / (1 + w)` per channel with `w = (0.45, 0.2, 0.1)`, and 0.7 of the usual specular. Light reaches past the terminator, furthest in red, as light scattered under skin does, and the highlight is softer, so at a few pixels per face she reads as skin, not plastic. A pre-integrated lookup texture was not used: at 384x216 it would not differ visibly from the wrap. Hair, brows and lashes are `Cutout` map sets: their base alpha is coverage, cut at 0.5, with no blending. Hair has no anisotropic highlight. Their shadows are solid (SPEC 7.5).

## Previews

`make preview ASSET=body/woman`: four sides at two elevations, the levels at their switch distances, and face close-ups from the front, three-quarter and side.

![body](bodies/body-woman.png)

Walk, run and sprint strips (`make preview ASSET=anim/walk` and so on), front and side. No skin shows through the clothes at the hips, knees, shoulders or elbows in any frame; the leggings' white side stripe is the garment's own texture.

![walk](bodies/anim-walk.png)
![run](bodies/anim-run.png)
![sprint](bodies/anim-sprint.png)

In the demo tour, third person and first person (the viewmodel arm wears the sleeve):

![third person](bodies/tour-third-person.png)
![first person](bodies/tour-first-person.png)

## Budgets

| Level | Undressed body | Dressed (all parts) |
|-------|----------------|---------------------|
| 0     | about 12,000   | 20,648              |
| 1     | about 6,000    | 10,198              |
| 2     | about 3,000    | 5,121               |

The hair's 3,000 triangles count twice: its back faces are copies made at load.

The demo tour on lavapipe (`oxel-demo headless --adapter software --script games/demo/tests/scripts/tour.input.ron --profile`, 720 ticks, 384x216), against the 40 ms headless budget (SPEC 2):

| Stage        | Undressed mean (ms) | Dressed mean (ms) |
|--------------|---------------------|-------------------|
| prepare      | 0.18                | 0.49              |
| gpu shadows  | 11.41               | 15.66             |
| gpu world    | 10.89               | 13.32             |
| cpu frame    | 24.81               | 31.94             |

The tour stays under budget (31.9 ms mean, p95 40.8 ms). The extra cost is the body's shadow level, posed on the CPU (`prepare`) and drawn into the shadow faces it reaches. The tour's state dumps are unchanged.
