---
id: WP-0008
title: Sample distant animation less often
milestone: M2
lane: m2
status: done
depends_on: [WP-0007]
builder: code-hard
reviewer: review
owns: [crates/oxel-render/**]
delegate: none
mode: single
skills: []
---

## Goal
Skinned characters far from the camera are posed less often (SPEC 7.9, M2 step 5): each is sampled in a distance band at 60, 20, 10 or 5 Hz, snapped to whole steps so it is deterministic, and a character whose sample tick has not changed reuses its joint palette, so crowds cost less CPU.

## Context
- SPEC 7.9: "The renderer samples animation in distance bands at 60, 20, 10 and 5 Hz. The sample tick is `floor(tick / step) * step`, so stepped animation is deterministic and identical between runs. Close objects get more frames, and far objects step like sprites." SPEC 5.15: sampling happens in the renderer after culling.
- The SPEC leaves the band distances open. Use, from the camera to the instance: under 8 m, 60 Hz (step 1, sampled at the fractional render tick as WP-0007 does now); 8 to 20 m, 20 Hz (step 3); 20 to 40 m, 10 Hz (step 6); beyond 40 m, 5 Hz (step 12). At 8 m a body is about 35 canvas pixels tall (WP-0003/4). Bands switch with 15% hysteresis, as mesh levels do (`select_lod` in `crates/oxel-render/src/renderer.rs`), kept per instance key.
- Stepped bands sample at whole ticks (`floor(tick / step) * step`), so they do not interpolate between snapshots: far characters step like sprites, by design.
- WP-0007 samples every skinned instance every frame (`renderer.rs`, the skinned branch near `select_lod`); this WP adds the band, the snapped tick and a per-instance cache of the last (sample tick, `Skinned`) with its palette.

## Deliverables
- Band selection by camera distance with hysteresis; the snapped sample tick; palette reuse while the sample tick and `Skinned` are unchanged.
- Tests: band choice at and around each threshold, both directions; a scene of four bodies, one per band, rendered over consecutive ticks, where each body's palette changes only on its band's steps; a palette reused on unchanged ticks (counted).

## Steps
- [x] Choose a band per skinned instance from its distance, with hysteresis.
- [x] Snap the sample tick; reuse palettes while it is unchanged.
- [x] Tests; check WP-0007's goldens.

## Acceptance criteria
1. Bands follow the distances above, with 15% hysteresis per instance key; a unit test pins the choice at each threshold coming closer and going away.
2. Over 24 consecutive ticks, a body in each band gets a new palette on exactly the ticks its step allows (every tick, every 3rd, 6th and 12th) and reuses it otherwise; a counter or test hook shows the reuse.
3. Bodies under 8 m still sample at the fractional render tick, so WP-0007's goldens (all within 8 m) are unchanged; every existing golden is unchanged.
4. Two runs give identical images; the snapped tick uses integer arithmetic.

## Verify
```
cargo test -p oxel-render
```

## Out of scope
- Mesh level selection (unchanged); the demo's player and animations (step 6); first person (step 7).

## Progress log
- 2026-11-08 16:47 [runner] round 1 started for builder code-hard
- 2026-11-08 16:52 [builder claude-opus-medium] Bands with hysteresis, snapped integer sample tick, per-key palette cache, counters and tests done; body-far golden at 12 m now 20 Hz, 24 bytes off but within tolerance, noted in Handoff
- 2026-11-08 16:52 [builder claude-opus-medium] steps 2 and 3 done
- 2026-11-08 16:52 [builder claude-opus-medium] tests pass
- 2026-11-08 16:53 [runner] builder session ran on claude-opus-medium
- 2026-11-08 16:53 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-08 16:54 [runner] reviewer session ran on claude-opus-high
- 2026-11-08 16:54 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-08 16:54)
I found no blocking issues in WP-0008. Both Try it commands exist and pass, and `make lint` is clean across the workspace. The ledger had no open findings, so there are no rulings.

**What I checked and found correct:**
- **Bands and hysteresis (criterion 1):** `select_band` at `renderer.rs:1594` uses the distances from the WP: 0, 8, 20 and 40 m, with steps of 1, 3, 6 and 12. A farther band applies as soon as the body reaches its threshold. A nearer band applies only once `distance * 1.15 < from`. That is `select_lod`'s rule turned from pixel size into distance. The band is kept per instance key in `pose_state`. The test cases sit just either side of 8, 20 and 40 m going away, and of 6.96, 17.39 and 34.78 m coming closer.
- **Snapping (criterion 4):** the snap is done in u64 as `whole_tick / step * step`. Band 0 still uses the fractional `frame.sample_tick`. `Frame::whole_tick` is `curr.tick` at alpha ≥ 1 and `prev.tick` otherwise, which `frame.rs` tests at alpha 0.999.
- **Palette reuse (criterion 2):** a palette is reused only when the tick bits and the whole `Skinned` match (it derives `PartialEq`), and the pose is a pure function of those. Reusing therefore gives exactly what re-sampling would. The cached signature keeps the shadow cache key as it was. `distant_bodies_are_posed_less_often` checks real palette changes, the snapped tick and the reuse counter on each of the 24 ticks, and that two runs give identical images.
- **Clip changes on far bodies:** if a body's `Skinned` changes partway through a step, it is re-posed at a snapped tick earlier than the new clip's start. `oxel_anim` gives time 0 and fade weight 0 before a clip starts (`lib.rs:278`, `289`), so it shows the old pose until the next step, like a sprite. That is not a bug.
- **Handoff and Try it claims:** distance is measured to the bounding-sphere centre (`renderer.rs:755`). The coming-closer thresholds and the claim that body-far at 40 samples tick 39 both check out. The demo has no skinned instances (its `skinned` fields are all `None`), so "nothing changes on screen" is true.
- **Determinism:** no `HashMap`, wall-clock time or std transcendentals in the change. Pose caches are `BTreeMap`s rebuilt each frame.

FINDING R1-F1 NON-BLOCKING crates/oxel-render/tests/bodies.rs:238
  Basis: Criterion 3 says "every existing golden is unchanged". The PNG files are unchanged and the golden test passes. But the body-far render now differs from its golden by about 24 bytes (the builder's measurement, which I did not re-run), where before it matched exactly. Per CLAUDE.md, CI's renders are the reference, so this difference uses up part of the tolerance on another lavapipe build.
  Problem: body-far's golden now shows a pose (tick 40) that the renderer no longer draws: it draws tick 39 and passes only within tolerance.
  Fix: after the orchestrator rules on criterion 3, either regenerate `body-far.png` with `make golden-ci`, or pick a tick that is a multiple of 3 so the golden matches exactly again.

FINDING R1-F2 NON-BLOCKING crates/oxel-render/src/renderer.rs:1618
  Basis: `~/code/rust/CLAUDE.md` says: "Avoid `as` casts that can truncate or wrap: use `From`, `TryFrom`, or a checked method." A u64 to f64 conversion rounds rather than wraps, and the comment explains why it is exact here, so this is minor.
  Problem: `(whole_tick.0 / step * step) as f64` is an unchecked `as` cast.
  Fix: convert with `u32::try_from(...).map(f64::from)`, or keep the cast and add an `#[expect]` saying why it is exact.

ORCHESTRATOR: Criterion 3's premise ("WP-0007's goldens (all within 8 m)") is false: `woman_at_three_distances` puts body-far 12 m away, in the 20 Hz band the Context requires. The criterion and the Context can't both hold exactly. The builder followed the band distances and kept every golden file as it was. Decide whether to accept the change within tolerance or allow body-far to be regenerated (R1-F1).

VERDICT: PASS

## Try it
```
cargo test -p oxel-render --test bodies distant_bodies_are_posed_less_often -- --nocapture
cargo test -p oxel-render --lib anim_band
```
Both pass. The first renders four women at 4, 12, 28 and 60 m over 24 ticks and checks that each gets a new palette only on its band's steps (1, 3, 6, 12) and reuses it otherwise (`FrameInfo::palettes_reused`). The demo has no crowd yet, so nothing changes on screen.

## Handoff
- `renderer.rs`: `ANIM_BANDS` (8 / 20 / 40 m, steps 1 / 3 / 6 / 12) and `BAND_HYSTERESIS` (1.15). `select_band` mirrors `select_lod`: a farther band applies at its threshold, and a nearer one only once `distance * 1.15 < threshold`, so 6.96, 17.39 and 34.78 m. Distance is measured from the camera to the body's bounding-sphere centre, as LOD size is. `sample_tick` returns the fractional render tick in band 0 and otherwise `(whole_tick / step * step) as f64`, computed in u64.
- `Frame::whole_tick` (frame.rs) is the later snapshot's tick at alpha 1 and the earlier one's before that. Stepped bands snap this tick, so between snapshots they show the last whole tick reached.
- Per-key `PoseCache { band, tick bits, Skinned, joints, signature }` in `Renderer::pose_state`. It is rebuilt each frame from the instances that are posed, as `lod_state` is. The palette is reused when the sample tick bits and the `Skinned` both match. The cached signature keeps the shadow cache key the same as before.
- Test hooks: `FrameInfo::{posed, palettes_reused}` and `Renderer::sampled_pose(key) -> (band, tick, palette)`.
- Tests: `anim_band_selection_has_hysteresis` covers every threshold going away and coming closer, plus multi-band jumps. `sample_tick_snaps_to_the_band_step` covers the snapping. `distant_bodies_are_posed_less_often` compares the actual palettes changing over 24 ticks, the reuse counter, and two runs giving identical images. `stepped_bands_snap_between_snapshots` covers fractional alpha.
- Gap in criterion 3: its premise that every WP-0007 golden is within 8 m does not hold. `body-far` puts her 12 m away, so she is now in the 20 Hz band and tick 40 samples tick 39. I measured this against the golden: before the change, every body golden was byte-identical locally, `body-far` included (checked by moving the bands out of range). After the change, `body-rest`, `raise-20/40`, `crossfade`, `near`, `mid` and `shadow` are still byte-identical, and `body-far` differs in 24 bytes, about 6 pixels, inside `Tolerance::default()`. No golden file was changed and every golden test passes. The alternative is to leave the 12 m body at 60 Hz, which would break SPEC 7.9's band distances. I did not do that.
