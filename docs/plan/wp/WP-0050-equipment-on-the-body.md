---
id: WP-0050
title: Dress character bodies from equipped items at runtime
milestone: M4
lane: bodies
status: todo
depends_on: []
builder: code
reviewer: review
owns: [crates/oxel-core/src/items.rs, crates/oxel-render/**, crates/oxel-asset/**, SPEC.md, games/demo/**]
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

## Deliverables
- Equipment-to-garment mapping in `ItemDef` and `oxel-core`.
- Dynamic outfit composition in `oxel-render` mesh drawing.
- Viewmodel sleeve switching based on equipped chest armor.
- Held item bone attachment updates on equip/unequip.
- Demo equipment dressing test and headless golden comparisons.
- SPEC 5.15, 5.18, and 9.6 updates.

## Steps
- [ ] Add garment and attachment metadata to `ItemDef` in `oxel-core`.
- [ ] Implement dynamic garment activation and skin delete group masking in `oxel-render`.
- [ ] Link equipped held items to bone attachment list in snapshot extraction.
- [ ] Update viewmodel arms to reflect equipped chest sleeve garments.
- [ ] Add headless golden tests verifying visual appearance before and after equipping gear.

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
```

## Out of scope
- Cloth simulation / dynamic physics drapery (all garments are skinned to the body skeleton).

## Progress log

## Review

## Try it

## Handoff
