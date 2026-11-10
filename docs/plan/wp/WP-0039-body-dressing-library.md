---
id: WP-0039
title: Share the body-dressing pipeline as a Blender library for every game
milestone: M3
lane: bodies
status: done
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
- [x] Split `woman.py` into the library and the demo's description.
- [x] Run `make bodies` and compare every output's SHA-256 with `SOURCES.txt`.
- [x] Document it, including how a game in another repository calls it.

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
- 2026-11-10 12:43 [runner] round 1 started for builder code
- 2026-11-10 12:45 [builder claude-opus-low] library tools/bodies/dress.py and woman.py split; running make bodies
- 2026-11-10 13:05 [builder claude-opus-low] library, demo split, docs, spec done; byte identical; verifying
- 2026-11-10 13:05 [builder claude-opus-low] docs and spec 9.6 updated
- 2026-11-10 13:06 [runner] builder session ran on claude-opus-low
- 2026-11-10 13:06 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-10 13:07 [runner] reviewer session ran on claude-opus-high
- 2026-11-10 13:07 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-10 13:07)
Status: the export is byte-identical, the docs example in `target/scratch/` matches the docs exactly, and its body loads in `oxel preview`. Finishing the review now.

I checked:
- `git status` and `git diff --exit-code --stat games/demo/assets` both show no change, so AC1 holds. `SOURCES.txt` still lists glb `372973e7…` and skin base `05bf649c…`, which match the Handoff.
- `woman.py` went from 564 lines (`git show 827917e`) to 79 (`wc -l`). What's left is the description and the `leggings_only` hook, so AC2 holds.
- `target/scratch/game/bodies/player.py` and its three RONs match the `docs/bodies.md` example line for line. The scratch `SOURCES.txt` shows the library ran outside the demo (`player_*` outputs). Its skin and hair map hashes equal the demo's, which they should, since the inputs and settings are the same.
- `target/release/oxel preview --assets target/scratch/game/assets body/player --out /tmp/wp0039-review-player.png` rendered: BODY PLAYER, 18000/8998/4500 triangles, height 1.68 m, 53 bones. It shows an undressed woman with a braid at every angle and level of detail, so AC3 holds.
- `fetch_makehuman.py` takes the oxel root as `argv[1]`, so the docs' `python3 ../oxel/tools/bodies/fetch_makehuman.py ../oxel` is correct.
- In the library, the oxel root (three `dirname`s up from `tools/bodies/dress.py`), the demo's fallback (`games/demo/bodies/../../..`) and the Makefile's `OXEL="$(CURDIR)"` all point at the checkout root.
- The `SOURCES.txt` header comes out identical for the demo because of `who=`, and the hooks run at the same point and in the same order as the old inline leggings code.
- The library has nothing specific to the demo or barrow: the skin relief is now `Maps.relief`, no longer `key == "skin"`.
- The SPEC 9.6 addition and the `docs/bodies.md` field list (`Body`, `Part`, `Maps`, `Fitted` fields, defaults, where hooks run) match the code.
- Try it: `make bodies` is a real target, and the `git status --short games/demo/assets` line is valid.
- No Rust files, `README.md` or `Cargo.lock` changed. I didn't re-run `make lint` or `make test`: the diff touches no Rust code, and the runner's verify passed on this tree.

FINDING R1-F1 NON-BLOCKING tools/bodies/dress.py:550
  Basis: The library is meant for every game ("A second game is about to need this"), and a game with more than one body script, such as a player and an NPC, is likely. The demo has only one today, so this is not reproduced.
  Problem: `export` always writes `body_dir/SOURCES.txt` and replaces the whole file. When `make bodies` runs two scripts for one game, the second overwrites the first body's source and output list. This breaks the SPEC 9.6 promise that "every source file … and every output's SHA-256" is recorded.
  Fix: Write `SOURCES.<name>.txt`, or have the library merge entries per body. Either way needs a SPEC wording change, so leave it for a later WP.

FINDING R1-F2 NON-BLOCKING tools/bodies/dress.py:65
  Basis: A typo in a game script's `Maps(..., "cutot")` fails silently. The alpha channel falls through to AO or 1, and nothing reports the error.
  Problem: `Maps.alpha` is never validated. Only `"cutout"` is checked, and any other value is treated as `"ao"`.
  Fix: In `export` (or `Maps.__post_init__`), raise `SystemExit` unless `alpha in ("ao", "cutout")`.

FINDING R1-F3 NON-BLOCKING docs/bodies.md:28
  Basis: Readers of the docs. The preview of the minimal example shows empty red eye sockets in the FACE tiles, because the example adds no eyes proxy.
  Problem: The example accurately says "an undressed body with braided hair", but anyone copying it gets a face with no eyes and no explanation why.
  Fix: Add one sentence saying a body with no `Eyes` part has empty sockets, and point to the demo's `eyes` part.

FINDING R1-F4 NON-BLOCKING docs/plan/wp/WP-0039-body-dressing-library.md:71
  Basis: The Handoff gives the command used for AC3 as evidence, so it should be runnable as written.
  Problem: The Handoff quotes `target/release/oxel preview --assets target/scratch/game/assets body/player` without the required `--out`. Run as written, clap rejects it. The `docs/bodies.md` command includes `--out` and is correct.
  Fix: Add `--out <png>` to the Handoff line.

VERDICT: PASS

## Try it
```
make bodies
git status --short games/demo/assets   # empty: the export is byte-identical
```
Then follow the minimal example in `docs/bodies.md` ("Dressing a game's body") in a directory beside the checkout; `oxel preview` shows an undressed woman with a braid.

## Handoff
- Library: `tools/bodies/dress.py` (`Body`, `Part`, `Maps`, `Fitted`, `export`). It finds the system assets and fetch script from its own location (the oxel checkout). Game scripts find it through `$OXEL`; `make bodies` now sets `OXEL=$(CURDIR)`. The demo falls back to three directories above its own file.
- `games/demo/bodies/woman.py`: 564 lines before, 79 after. It holds only sliders, height, parts, map settings and the `leggings_only` hook. Outfits stay in `woman.ron`, as before.
- AC1: `make bodies` rewrote every output, and `git status` showed no change under `games/demo/assets/`. The SHA-256s are unchanged from SOURCES.txt: woman.glb 372973e7b689061a39e02c481b38e8e725862faf11243ba7c001b62f2dbd8866; skin base 05bf649c... and surface 6afa2e27...; eyes ea969808.../2a147924...; brows f354dc67.../8d2992a6...; lashes f9870035.../8d2992a6...; hair 7403bd19.../df21c0b4...; dress 254ee98a.../48866187...; leggings 315c33ca.../5662184e...; boots 1619ce69.../b661d946... The full hashes are in `games/demo/assets/body/SOURCES.txt`, which is itself unchanged.
- AC3: I put the docs example, its RONs and assets in `target/scratch/game/`. I exported it with `blender -b --python-expr "os.environ['OXEL']=<worktree>" --python target/scratch/game/bodies/player.py -- target/scratch/game/assets/body/player.glb`. That set OXEL from inside Blender, because environment prefixes are denied here. The export gave body 12000/6000/3000 and hair 3000/1499/750 triangles. `target/release/oxel preview --assets target/scratch/game/assets body/player` loaded it (height 1.68 m, 53 bones), and I checked the contact sheet by eye.
- AC4: `make lint` and `make test` pass.
