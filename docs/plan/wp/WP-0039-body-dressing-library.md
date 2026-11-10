---
id: WP-0039
title: Share the body-dressing pipeline as a Blender library for every game
milestone: M3
lane: bodies
status: todo
depends_on: []
builder: code
reviewer: review
owns: [tools/bodies/**, games/demo/bodies/**, Makefile, SPEC.md, docs/bodies.md]
delegate: none
mode: single
skills: []
---

## Goal
A game dresses its own body by writing a short script that names its sliders, its MakeHuman proxies (hair, eyes, brows, lashes, garments) and its outfits. The generic export work lives in one oxel library under `tools/bodies/`, and the demo's woman is exported through it with byte-identical output.

## Context
- WP-0035 (read its Handoff, SPEC 9.6 and `docs/bodies.md`) dressed the demo's woman in `games/demo/bodies/woman.py`. That one script holds both the generic pipeline and the demo's choices. The generic parts: MPFB human creation and rig fitting, feet on the ground through the rig, `.mhclo`/`.mhmat` loading from `target/makehuman-src`, map-set writing (`write_maps`, `relief_normals`, sRGB/linear, PNG writing), `PART.lodK` naming and decimation to the triangle budget, `skin~<garments>` tagging, double-sided and `Cutout` materials, `SOURCES.txt` with every input's and output's SHA-256, and the glTF export. The demo's choices: slider values, which proxies, outfit names, colours and tweaks such as `leggings_only`.
- A second game is about to need this. barrow (`../barrow`, a separate game on oxel) will dress its own player. Under oxel's engine-or-game rule, the pipeline is engine and the choices are the game's. Today barrow could only copy 500 lines.
- Shape: a Python module (for example `tools/bodies/dress.py`) that a game's `bodies/<name>.py` imports. Find it by a path relative to the oxel checkout, passed on the command line or through an environment variable that `make bodies` sets (games live in other repositories, `../oxel`). The game script passes a plain description (a dict or small dataclasses: sliders, proxies by MakeHuman path, materials and their overrides, outfits, LOD budgets) plus hooks for game-specific mesh edits such as `leggings_only`. Say how a game outside this repository runs it (barrow's `make bodies` calls `blender -b --python bodies/player.py -- assets/body/player.glb`), and document it in `docs/bodies.md` and SPEC 9.6.
- `woman.py` becomes the demo's description plus its hooks. Its export must stay byte-identical: every output SHA-256 in `games/demo/assets/body/SOURCES.txt` is unchanged. WP-0035 showed `make bodies` is reproducible (twice, identical).
- Keep the library free of anything specific to the demo or to barrow.

## Deliverables
- The library, the demo script rewritten on it, a usage section in `docs/bodies.md` with a minimal example game script, and SPEC 9.6 updated.

## Steps
- [ ] Split `woman.py` into the library and the demo's description.
- [ ] Run `make bodies` and compare every output's SHA-256 with `SOURCES.txt`.
- [ ] Document it, including how a game in another repository calls it.

## Acceptance criteria
1. `make bodies` writes `woman.glb` and every `woman_*` map with the same SHA-256 as before (list both in the Handoff), and `git status` shows no change under `games/demo/assets/`.
2. `games/demo/bodies/woman.py` holds only the demo's choices and hooks, with no generic pipeline code (state its line count before and after).
3. `docs/bodies.md` shows a minimal game script, about 30 lines (an undressed body with one hair proxy), that works from a directory outside the oxel checkout. Running it in a scratch directory under `target/` exports a body that `oxel preview` loads.
4. `make lint` and `make test` pass.

## Verify
```
make bodies
git diff --exit-code games/demo/assets
```

## Out of scope
- New proxies, materials or outfits for the demo.
- Equipment that changes outfits at run time (already `BodyData::dress`).

## Progress log

## Review

## Try it

## Handoff
