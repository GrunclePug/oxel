---
id: WP-0050
title: Dress character bodies from equipped items at runtime
milestone: M4
lane: bodies
status: done
depends_on: []
builder: code
reviewer: review
owns: [crates/oxel-core/src/items.rs, crates/oxel-core/src/snapshot.rs, crates/oxel-core/src/lib.rs, crates/oxel-core/tests/**, crates/oxel-render/**, crates/oxel-asset/**, crates/oxel-tool/src/look.rs, crates/oxel-tool/src/preview.rs, crates/oxel-tool/src/sky.rs, SPEC.md, games/demo/**]
delegate: none
mode: single
skills: []
---

## Goal
Map equipment slots (head, chest, legs, feet, hands) to body garment proxies and held items, updating character appearance dynamically at runtime when items are equipped or unequipped, saved and restored.

## Context
- Builds on WP-0031 (items, inventories, equipment slots), WP-0035 / WP-0039 (`BodyData::dress`, garment proxies, delete groups `skin~<garments>`), and WP-0048 (NPCs).
- In WP-0035 and `docs/bodies.md`, outfits were static sets defined in the body's RON (`outfit: "travel"`) and garments were pre-baked into the body mesh with delete groups preventing skin clipping.
- In WP-0031, `Equipment<D>` allowed equipping items to named slots, but did not update rendering.
- **Dynamic Runtime Dressing**:
  - When an item with an outfit/garment tag is placed into an equipment slot, the character's drawn outfit dynamically activates the corresponding garment parts (`BodyData::dress`).
  - Tagged body faces (`skin~<garment>`) are suppressed when that garment is worn, preventing mesh interpenetration.
  - Hand-held items (weapons, tools, torches) map to attached instances on hand bones (`hand_r` / `hand_l`) using bone attachments (SPEC 5.15).
- **First Person & Third Person**:
  - In first person, equipped chest garments update the viewmodel arm sleeves (`ARMS` pass, SPEC 7.7).
  - In third person, the full body displays equipped garments.
- **Saves & Snapshots**:
  - Snapshots carry active garment masks and attached item models in `Instance.skinned`.
  - Equipped clothing restores immediately when loading a saved game.
- **Re-evaluation note (2026-11-10).** Round 1's block was real: the per-instance dressing has to travel in `Skinned` (`crates/oxel-core/src/snapshot.rs:87`), which wasn't owned. `owns` now adds `crates/oxel-core/src/snapshot.rs`, `crates/oxel-core/src/lib.rs` (re-exports), `crates/oxel-core/tests/**`, and the three oxel-tool files that build `Skinned` literals (`look.rs:391`, `preview.rs:759`, `sky.rs:163`). In those three tool files, change only what's needed to fill the new field with its "body's own outfit" default. No in-flight WP touches these paths.
  - **Snapshot shape:** add one field to `Skinned` that names the worn garments (e.g. a small fixed-size, `Copy` garment set or bitmask over the body's garment list; keep `Skinned: Copy` and allocation-free). Its default means "the body's RON outfit, as today", so every existing literal and golden stays the same. Held items go through the bone attachments SPEC 5.15 already has (`crates/oxel-render/tests/attach.rs`). Don't build a new mechanism for them.
  - **Saves don't need `crates/oxel-core/src/save.rs`.** `Equipment<D>` is already `Serialize`/`Deserialize` (`items.rs:503`), and the demo writes its own state in `Game::save`/`load` (`games/demo/src/lib.rs:529`). The demo stores the player's (and any NPC's) `Equipment` there, and `extract` derives `Skinned`'s garments from it. A loaded game then draws the same outfit with no extra code path (AC 6). Test it with a save, a load, then comparing the two snapshots (or frames).
  - The demo has no `Equipment` yet. Adding the slots, a few garment/held items (built from existing proxies in `games/demo/bodies`), and a recorded equip/unequip input sequence is part of this WP.

## Deliverables
- Equipment-to-garment mapping in `ItemDef` and `oxel-core`.
- Dynamic outfit composition in `oxel-render` mesh drawing.
- Viewmodel sleeve switching based on equipped chest armor.
- Held item bone attachment updates on equip/unequip.
- Demo equipment dressing test and headless golden comparisons.
- SPEC 5.15, 5.18, and 9.6 updates.

## Steps
- [x] Add the worn-garment field to `Skinned` (snapshot.rs) with a default that matches today's output. Update every `Skinned` literal (render tests, frame.rs, demo, the three oxel-tool files). Then check that `cargo test -p oxel-render` and the existing goldens are unchanged.
- [x] Add garment and attachment metadata to `ItemDef` in `oxel-core`.
- [x] Implement dynamic garment activation and skin delete group masking in `oxel-render`.
- [x] Give the demo `Equipment` on the player, store it in `Game::save`/`load`, and derive `Skinned`'s garments in `extract`.
- [x] Link equipped held items to bone attachment list in snapshot extraction.
- [x] Update viewmodel arms to reflect equipped chest sleeve garments.
- [x] Add headless golden tests verifying visual appearance before and after equipping gear.

## Acceptance criteria
1. Equipping a helmet, armor, or boots changes the character's visual appearance on screen in third person.
2. Equipping chest armor updates the viewmodel arm sleeves in first person.
3. No skin pokes through equipped garments during walk, run, or sprint gait cycles.
4. Equipping a weapon or tool displays the model in the character's hand bone frame.
5. Unequipping gear reverts to underlying clothing or bare skin.
6. Saves and loads preserve the exact equipped visual state.
7. `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-core
cargo test -p oxel-render
cargo test -p oxel-demo
cargo check -p oxel-tool --all-targets
```

## Out of scope
- Cloth simulation / dynamic physics drapery (all garments are skinned to the body skeleton).

## Progress log
- 2026-11-10 13:32 [runner] round 1 started for builder code
- 2026-11-10 13:33 [builder claude-opus-low] Blocked before editing: per-instance dressing must travel in the snapshot (Instance.skinned, AC 6 and the Context), but Skinned is defined in crates/oxel-core/src/snapshot.rs, which this WP does not own, and adding a garment field breaks the Skinned literals in crates/oxel-tool/src/look.rs, preview.rs and sky.rs, also not owned. Saving the state may also touch crates/oxel-core/src/save.rs. Need owns extended to crates/oxel-core/src/snapshot.rs, crates/oxel-core/src/save.rs and crates/oxel-tool/** (or approval of an alternative such as one BodyId per pre-built garment combination, which avoids snapshot changes but caps combinations). Nothing changed yet.
- 2026-11-10 13:33 [runner] builder session ran on claude-opus-low
- 2026-11-10 13:33 [runner] builder reported blocked; a re-evaluation decides whether the block is real
- 2026-11-10 13:33 [runner] re-evaluating: its builder reported itself blocked
- 2026-11-10 13:34 [runner] evaluator session ran on claude-opus-high
- 2026-11-10 13:34 [runner] re-evaluation decided revise
- 2026-11-10 13:34 [runner] round 2 started for builder code
- 2026-11-10 13:34 [runner] fresh builder session: the re-evaluation decided 'revise'
- 2026-11-10 13:34 [runner] builder session ran on claude-opus-low
- 2026-11-10 13:34 [runner] the previous builder session on claude-opus-low wrote its handoff (1,901 characters)
- 2026-11-10 13:42 [builder claude-opus-low] Step 1 done: Skinned.garments (Option of Garments bitset, None is the body outfit) added, all literals updated, oxel-render tests and goldens unchanged. Step 2 done: ItemDef garments and held, Equipment garments and held helpers. Renderer wardrobe and lazy per garment set dressings in. Next: render tests for dressing, demo equipment.
- 2026-11-10 13:42 [builder claude-opus-low] ItemDef metadata done
- 2026-11-10 13:42 [builder claude-opus-low] renderer dressing in, tests next
- 2026-11-10 13:50 [builder claude-opus-low] Steps 3 to 7 code done: renderer wardrobe dressing, demo Outfit with save and load, staff held on hand_l, arms follow garments, goldens added (oxel-render tests/dressing.rs, demo dress-*.png). Remaining: SPEC 5.15 5.18 9.6 text, README keys, Try it, make lint and full tests, wpo verify.
- 2026-11-10 13:50 [builder claude-opus-low] held items attached
- 2026-11-10 13:50 [builder claude-opus-low] arms follow garments
- 2026-11-10 13:50 [builder claude-opus-low] goldens added
- 2026-11-10 13:50 [runner] builder session ran on claude-opus-low
- 2026-11-10 13:50 [runner] builder session handed off (your context reached 180,763 tokens (the handoff point is 180,000)); round not counted; a fresh session continues from its handoff
- 2026-11-10 13:50 [runner] round 2 started for builder code
- 2026-11-10 13:51 [builder claude-opus-low] SPEC, README, Try it and Handoff written; running verify
- 2026-11-10 13:56 [builder claude-opus-low] clippy fix in demo outfit test; verify again
- 2026-11-10 14:02 [runner] builder session ran on claude-opus-low
- 2026-11-10 14:02 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-10 14:05 [runner] reviewer session ran on claude-opus-high
- 2026-11-10 14:05 [runner] verified and review passed; done

## Re-evaluation
### After round 1 (claude-opus-high, 2026-11-10 13:34)
I've revised the WP file. The builder's block was real, and nothing was built yet: the only change on the branch is to the WP file. The file was missing access to code the work can't avoid; it isn't a capability problem.

**Why it was blocked:** each character's worn garments have to travel with it in the snapshot (in `Skinned`, at `crates/oxel-core/src/snapshot.rs:87`), and the WP didn't own that file. Adding a field there also breaks the `Skinned` literals in three oxel-tool files. I checked: no WP in progress touches those paths. The only other WPs that cover them haven't started yet (WP-0023, 0024 and 0037 for oxel-tool).

**What I changed in `docs/plan/wp/WP-0050-equipment-on-the-body.md`:**
- **Owns:** added `snapshot.rs`, `oxel-core/src/lib.rs`, `oxel-core/tests/**`, and only the three tool files with `Skinned` literals: `look.rs`, `preview.rs` and `sky.rs`.
- **Re-evaluation note:**
  - The new `Skinned` field must stay `Copy`. Its default means "the body's own outfit, as today", so existing output and goldens don't change.
  - Held items use the bone attachments the spec already defines.
  - `save.rs` isn't needed. `Equipment` already serialises, and the demo saves its own state in `Game::save`/`load` (`games/demo/src/lib.rs:529`). Once the demo saves its equipment and derives the outfit from it, a load restores the look automatically.
  - The demo has no `Equipment` yet, so adding it is part of this WP.
- **Steps:** the snapshot field (with its "nothing changes" check) now comes first. I added a step for the demo's equipment and saves.
- **Verify:** added `cargo check -p oxel-tool --all-targets`.

The goal and all seven acceptance criteria are unchanged.

DECISION: revise

## Review
### Review 1, round 2 (claude-opus-high for review, 2026-11-10 14:05)
Ledger: no open findings from earlier reviews.

FINDING R1-F1 NON-BLOCKING crates/oxel-render/src/renderer.rs:2188
  Basis: This doesn't fail anything now. It costs time and GPU memory the first time each garment set is worn.
  Problem: `dress_bodies` adds each new garment set's indices to `skin_indices`, which never shrinks. Each time, it re-creates the entire body index buffer with `buffer_init` (around line 2230), so the first equip of any new set re-uploads every body's indices in that frame. The cache is keyed on the raw `u64`, so any bits above the body's garment count would build duplicate, identical dressings. Separately, each body with garments now stores every part at every level in a second copy of its vertices, alongside its built outfit. The demo has three garments, so at most 8 sets.
  Fix: Clear bits above the body's garment count before building and before the cache lookup. Write only the new range with `queue.write_buffer` into a buffer that has spare room, rather than rebuilding the whole buffer.

FINDING R1-F2 NON-BLOCKING games/demo/src/lib.rs:755
  Basis: This affects interpolation and the shadow cache in a game with several held items. The demo has only the `hand_l` slot, so it can't happen there today.
  Problem: Held attachments get the key `EntityKey(u64::MAX - n)`, where `n` is the item's position in the list of held items. If an item earlier in slot order is unequipped, the later items move up one key. A different model then takes over a key that has a previous position on record, which is a one-frame interpolation or placement mix-up. With more than one player or NPC, the keys would also collide.
  Fix: Build the key from the wearer's key and the slot index, or give each held slot its own reserved key.

FINDING R1-F3 NON-BLOCKING games/demo/src/lib.rs:740
  Basis: The first-person view doesn't match third person. The README and the Handoff both say this is intended ("shown in third person").
  Problem: In first person the body still casts its shadow (`SHADOW_ONLY`), but the staff is attached only in the third-person branch. Its shadow disappears when the player switches to first person, and it never appears in the viewmodel.
  Fix: Later, attach the held model to the shadow-only body too (so it casts a shadow only), or add it to the viewmodel.

FINDING R1-F4 NON-BLOCKING games/demo/tests/headless.rs:212
  Basis: AC 3 ("No skin pokes through equipped garments during walk, run, or sprint gait cycles") has no automated check of its own.
  Problem: The Handoff says AC 3 holds by construction. That is true: worn garments leave out their `skin~<garment>` faces in both `dress_garments` and `Wardrobe::triangles`. `outfits_dress_the_body` checks the two give the same triangles, and the pixel-equality checks in `wardrobe_sets_match_built_outfits` back it up. The walk/run/sprint goldens (`dress-390`) also show no poke-through. But nothing checks a partial set (no dress, with boots or leggings) across whole gait cycles. Only one sprint frame is a golden.
  Fix: Optionally add goldens or a pixel check at a few walk, run and sprint ticks for a partial garment set.

Where I found nothing wrong:
- **Snapshot field:** `Skinned` stays `Copy`, and `Garments` is a `u64` with no allocation. The SPEC says bit `i` is garment `i` of the body's sorted garment list; that matches `check_outfits`, which builds the list from a `BTreeSet` and caps it at `MAX_GARMENTS = 64`.
- **Default output unchanged:** `None`, and any set equal to the body's own outfit, both draw the built outfit (`GpuBody::dressing`). No existing golden PNG is modified (`git status`).
- **Shadow cache:** each dressing gets its own `first_index`, and the skinned caster signature includes it (`renderer.rs:1450`), so a garment change redraws the cached shadows.
- **Viewmodel arms (AC 2):** the arms come from the same dressing, and the demo gives the viewmodel instance the same `skinned` value, garments included.
- **Saves (AC 6):** `DemoSave.outfit` is `#[serde(default)]`, so older saves load in the travel clothes. The headless test checks that a load at ticks 230 and 390 draws the same frames.
- **Held items (AC 4):** the gait tests in `tests/outfit.rs` keep the staff within 10 cm of the hand.
- **Determinism:** I found none of the banned hash maps, clocks or float functions. `ITEMS` is a `LazyLock`, and the simulation doesn't read render state.
- **README:** the change only adds the 1–4 key bindings.
- **Try it:** I ran `make build` (it finished with exit code 0), then the Try it headless command. It wrote the requested shots, and shot 599 shows her dressed again. I also looked at the `dress-170`, `dress-230` and `dress-390` goldens and the `dressing-no-dress` and `dressing-arms-bare` goldens. The outfit changes between them, the staff is in her left hand, and I saw no skin through the leggings in the sprint frame.

VERDICT: PASS

## Try it
```
make run
# press V for third person, then 1 (dress), 2 (leggings), 3 (boots), 4 (staff in the left hand);
# press again to take each off. In first person, 1 shows the sleeves on the arms or bare arms.
target/release/oxel-demo headless --adapter software --script games/demo/tests/scripts/dress.input.ron --out /tmp/dress --shots 50,230,390,599
# compare the shots: the outfit changes between them, the staff follows the hand
```

## Handoff
All steps done. SPEC 5.15 (dressing at runtime), 5.18 (ItemDef garments and held), 9.6 (garment bit order) and the Skinned sketch updated; README lists keys 1 to 4. AC3 (no poke-through) holds by construction: worn garments delete their skin~ groups; checked visually on dress run shots, no pixel test. Held items are drawn in third person only.
