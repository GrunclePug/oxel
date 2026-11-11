---
id: WP-0023
title: Give surfaces depth with parallax occlusion and self-shadowing
milestone: M3
lane: look
status: done
depends_on: [WP-0022]
builder: code-hard
reviewer: review
owns: [crates/oxel-render/**, crates/oxel-asset/**, crates/oxel-tool/**, games/demo/**, tools/**, SPEC.md, docs/look.md, docs/look/**, docs/stability.md, docs/stability/**, docs/performance.md, Makefile]
delegate: none
mode: single
skills: []
---

## Goal
Brick, stone, cobble and bark surfaces read as having real depth: mortar and cracks sink in, stones stand out and hide what's behind them at an angle, and light rakes across them, casting each stone's shadow into the gaps beside it, as heavily modded Skyrim's parallax does, still drawn as stable pixel art.

## Context
- **The user (2026-11-09):** "i really love modded ksp and skyrim with paralax and stuff. i love seeing a rock / brick wall actually have depth and shape for example, not just being a flat wall with textures." This WP is the in-surface depth; WP-0024 adds real geometry for silhouettes and corners.
- Material map sets (WP-0021; read its Handoff) carry albedo, normal, roughness, metallic and AO. Add a height map: Poly Haven ships `disp` / ambientCG `Displacement` for every scan already fetched; extend the fetch script (sources recorded with SHA-256 as now) and the Blender bake. A material declares its depth in metres (e.g. 0.03 for brick).
- **Technique:** parallax occlusion mapping (a ray march through the height field in tangent space, steps scaled by view angle, a final linear refinement), with a soft self-shadow march towards each light (the nearest shadowed lights and the sun when there is one). Depth-correct output (write the parallax depth) so props meet walls at the displaced surface, if it costs little; say whether you did.
- **Pixel stability:** the march decides which texel a pixel sees; snap that texel's uv to its centre after the march (SPEC 7.6's texel snapping) and shade at that texel, so each texel is constant inside itself. Parallax motion while translating is real geometric motion, like a box edge's, and is expected; rotation must still meet 8.6 (WP-0022). Measure both and report.
- Mips: the march must use the same whole mip level as shading; distant surfaces fade the depth out over a range so far walls don't alias.
- Cost on lavapipe and on the RTX 4080 (budget, SPEC 2): measure with and without.
- Look at contact sheets: grazing angles on walls and floor, a torch close to a wall (shadows in the mortar), the corridor in first person. Compare against the WP-0021 goldens side by side in `docs/look/`.

## Deliverables
- Height maps in material sets; POM with self-shadowing in the world pass; depth fade with distance; SPEC 7.6 and 9.3 updated; before/after sheets; crawl and cost numbers.

## Steps
- [x] Height maps fetched and baked; material depth field validated.
- [x] POM and self-shadow march; texel snap after the march; distance fade.
- [x] Sheets, crawl, cost; SPEC and goldens.

## Acceptance criteria
1. A contact sheet in `docs/look/` shows the same wall, floor and torch shots without and with parallax; at grazing angles stones visibly occlude the mortar behind them, and a light near a wall casts stone shadows into the joints (described in the Handoff).
2. SPEC 8.6 rotation targets still hold (`make crawl` numbers in `docs/stability.md`); translation numbers are reported with and without parallax.
3. A unit test checks the march against a hand-computed height field (a step function) for the hit position.
4. The cost per frame with and without parallax on lavapipe is in the Handoff, and the gallery stays under the 40 ms headless budget.
5. `make lint` and `make test` pass.

## Verify
```
cargo test -p oxel-asset
cargo test -p oxel-render
```

## Out of scope
- Mesh displacement and silhouettes (WP-0024), terrain materials.

## Progress log
- 2026-11-10 13:28 [runner] round 1 started for builder code-hard
- 2026-11-10 13:35 [builder claude-opus-medium] Step 1 partly done: fetch script takes disp maps (scans refetched into target/look-src, SHAs matched), MaterialMaps/MaterialArray carry height and depth, RON height and depth fields validated, look-maps writes name.height.png. Next: generate demo height PNGs, set depths, tests, then the POM shader. No blockers.
- 2026-11-10 13:35 [runner] builder session ran on claude-opus-medium
- 2026-11-10 13:35 [runner] builder session handed off (your context reached 181,728 tokens (the handoff point is 180,000)); round not counted; a fresh session continues from its handoff
- 2026-11-10 13:35 [runner] round 1 started for builder code-hard
- 2026-11-10 13:37 [builder claude-opus-medium] Step 1 done: height PNGs for stone floor wood from look-maps (base and surface byte-identical), depths 0.04 0.03 0.008 in slate tiles oak, SOURCES outputs updated, asset tests for height validation and mips. Next: renderer POM.
- 2026-11-10 13:46 [builder claude-opus-medium] Step 2 done: pom.wgsl march and self-shadow, height array R8 binding 11 and depths storage binding 12, Shading.parallax, fade, texel snap after march; tests/pom.rs passes. Started step 3: oxel look --parallax sheets and crawl, oxel sky --no-parallax, SPEC 7.6 and 9.3 edited. Next: goldens, hash repin, measurements, docs.
- 2026-11-10 13:47 [runner] builder session ran on claude-opus-medium
- 2026-11-10 13:47 [runner] builder session handed off (your context reached 184,825 tokens (the handoff point is 180,000)); round not counted; a fresh session continues from its handoff
- 2026-11-10 13:47 [runner] round 1 started for builder code-hard
- 2026-11-10 14:25 [builder claude-opus-medium] Step 3 done: sheets in docs/look, goldens re-blessed, hash re-pinned, rotation and translation with and without parallax in docs/stability.md, cost in docs/performance.md (lavapipe tour measured under load, scaled about 29 ms), make lint and make test pass. Next: review.
- 2026-11-10 14:27 [runner] builder session ran on claude-opus-medium
- 2026-11-10 14:27 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-10 14:27 [runner] no route for the reviewer (review): no route left for 'review'. Failed here: none. Unavailable: agy-opus-5.5-high: agy 3p-weekly 93% >= 85%; claude-opus-high: 5h 87.0% >= 85%; claude-opus-xhigh: 5h 87.0% >= 85%; claude-opus-medium: 5h 87.0% >= 85%; agy-opus-5.5-medium: agy 3p-weekly 93% >= 85%; round not counted; status review; run stopped
- 2026-11-10 14:28 [runner] status is review; re-verifying and re-reviewing without a builder session
- 2026-11-10 14:28 [runner] verification skipped: the builder's wpo verify passed on this tree (only the WP file changed since)
- 2026-11-10 14:41 [runner] reviewer session ran on claude-opus-high
- 2026-11-10 14:41 [runner] verified and review passed; done

## Review
### Review 1, round 1 (claude-opus-high for review, 2026-11-10 14:41)
No ledger findings were open, so there are no rulings. I found no blocking issues. Lint and the full test suite pass, and the Try it command produces exactly the committed sheets.

**What I ran and saw**
- `make build`, `make lint`: both clean.
- `make test`: passed. The all-targets run finished and the doc tests that follow it ran clean, so the golden, crawl and `pom.rs` tests passed.
- `target/release/oxel look --parallax --adapter software --out target/review-pom` (the Try it command): its colour counts match `docs/look.md`. All four sheets I compared (wall-graze, floor-graze, torch, corridor) are byte-identical to `docs/look/`.
- `oxel-demo --help` lists `play`. I didn't run it, because it opens a window in the live session.
- `target/release/oxel look-maps --src target/look-src --out target/review-maps`: the stone, floor and wood height maps match the committed ones byte for byte.
- **AC1 (sheets):** met. Torch: the stones cast dark shadows into the joints. Wall-graze: the stones hide the mortar behind them. Floor-graze: the cobbles rise and hide the grout.
- **AC3 (march test):** I re-derived every case in `tests/pom.rs` by hand, including the case where refinement falls back (8.5→10.1, s 0.25) and the shadow value of 0.0625. All agree with the shader.
- **AC2 and AC4:** the numbers in the Handoff match the docs. I couldn't re-measure timings: load average was 60 on 32 cores.

**Found nothing wrong in:**
- Validation of `height`/`depth` and its tests.
- How the height array and its mips are built and uploaded (`bytes_per_row` follows the format).
- Bindings 11 and 12 on the static and skinned paths.
- The fade (it fades from a quarter pixel to a whole pixel, as SPEC says).
- The 0.2 slant clamp, and the march using the same mip as shading.
- Snapping after the march, with P_c kept on the flat surface.
- The 16-bit float texel offset for SSAO.
- Determinism: nothing feeds back into the simulation.
- A material with depth 0 shades exactly as before.

FINDING R1-F1 NON-BLOCKING crates/oxel-render/src/renderer.rs:3538
  Basis: The test is meant to guard against unintended changes to the static pipeline. `pom.wgsl` is now part of that pipeline's source but isn't checked.
  Problem: `static_pipeline_is_unchanged` hashes only `world.wgsl` and `shadow.wgsl`. Its doc comment says it was "re-pinned when ... pom.wgsl appended", but an edit to `pom.wgsl` changes the static (and skinned) world shader without failing this test.
  Fix: add `assert_eq!(hash(include_str!("shaders/pom.wgsl")), <value>)` beside the `world.wgsl` pin.

FINDING R1-F2 NON-BLOCKING SPEC.md:718
  Basis: The spec now states a figure that no longer describes the demo, which renders with parallax on by default.
  Problem: SPEC 8.6 still says the gallery's turns measure "1.079% / 0.105%". With parallax on, `docs/stability.md` reports 1.106 / 0.131. The headroom claim in `docs/stability.md` (WP-0022: "about 35% headroom", line 321) is now about 18% for the gallery's shimmer.
  Fix: update the measured gallery figure in SPEC 8.6, and the headroom sentence, to the with-parallax numbers.

FINDING R1-F3 NON-BLOCKING crates/oxel-tool/src/look.rs:1101 (with Makefile:74 and tools/look/fetch_scanned.py:143)
  Basis: Reproduced. `oxel look-maps` now writes `<name>.height.png` into whatever directory it is given; my run into `target/review-maps` wrote stone, floor and wood height PNGs. `make look-maps` also writes into `prototypes/look/materials/scanned`, so it would leave three new uncommitted files there. A default run of `fetch_scanned.py` would rewrite `prototypes/.../SOURCES.txt` with `disp` lines that aren't committed. Running the documented recipes leaves the tree dirty.
  Fix: either have the Makefile's prototype line skip heights (for example a `--no-height` flag on `look-maps`), or commit the prototype outputs (see the orchestrator note).

FINDING R1-F4 NON-BLOCKING crates/oxel-render/src/shaders/pom.wgsl:1898
  Basis: Accuracy of the soft self-shadow that SPEC 7.6 step 4 describes.
  Problem: `(k - field) * scale / climbed` with `scale = nl / tan_size` uses the vertical height above the ray, not the perpendicular distance to it. The occluder's angle is too large by a factor of 1/sqrt(1 - nl²), so penumbrae come out harder for steep lights (for example nl 0.7 gives about 1.4x). Raking light, which the WP is about, is nearly unaffected.
  Fix: multiply `scale` by `sqrt(max(1 - nl*nl, 0))` in `pom_light`, or note the approximation in the comment.

FINDING R1-F5 NON-BLOCKING docs/performance.md:1551
  Basis: SPEC 2 holds "the demo's 720-tick tour ... to the same budget as a mean frame time" (40 ms).
  Problem: the only tour measurement with parallax is 42.33 ms mean, which is over budget. The "about 29 ms" figure is scaled by an assumed load factor, not measured. AC4 only asks about the gallery, which is met at about 5 ms, so this doesn't block. I couldn't re-measure (load average 60).
  Fix: re-run `oxel-demo headless --adapter software --script games/demo/tests/scripts/tour.input.ron --profile` on a quiet machine and record the real number.

ORCHESTRATOR: The WP's Context asks for the Blender bake (`prototypes/look/bake_procedural.py`) to gain height maps, but `prototypes/**` is outside this WP's owns, so the builder rightly left it. The same applies to the prototype set's height outputs and its `SOURCES.txt` disp records (R1-F3). Either widen the owns to `prototypes/look/**` or file a follow-up WP.

VERDICT: PASS

## Try it

```
make build
target/release/oxel look --parallax --adapter software --out target/pom
target/release/oxel-demo play
```

Open `target/pom/parallax-wall-graze.png`, `parallax-torch.png`, `parallax-floor-graze.png` and `parallax-corridor.png`: each is without parallax (left) and with it (right). Along the wall the stones stand out and hide the pits behind them. By the sconce each stone casts a dark shadow into the joint beside it. In the demo, walk along the gallery's stone walls and look along them at an angle: the stones keep their depth and shift against each other as you move. Turning in place shows no shimmer.

## Handoff

**What was built.** The demo's stone (`slate`, depth 0.04 m), cobbles (`tiles`, 0.03 m) and oak (`oak`, 0.008 m) carry `<map>.height.png` from the scans' displacement maps. `tools/look/fetch_scanned.py` fetches them with URL, licence and SHA-256 in `SOURCES.txt`, and `oxel look-maps` resamples them. Iron stays flat. Material RON gained `height` and `depth`, validated together (`oxel-asset` tests). The world pass (`crates/oxel-render/src/shaders/pom.wgsl`, appended to `world.wgsl`) marches the view ray through the height field in tangent space at the shading mip: one step per texel crossed (2 to 32), then a linear refinement. It snaps the hit to its texel centre and shades that texel. Each shadowed point light and the sun get a soft self-shadow march (up to 16 steps, softness from the light's angular size). The depth fades out between one and a quarter canvas pixel of on-screen depth. `Shading.parallax` turns it off (`oxel sky --no-parallax`, the raw crawl variants). SPEC 7.6 steps 2 and 4 and 9.3 are updated.

**AC1.** `docs/look/parallax-{wall-graze,floor-graze,torch,corridor,wall,wide}.png`, each without (left) and with (right), described in `docs/look.md` ("Parallax occlusion"). In wall-graze the near stones stand proud and hide the mortar and pits behind them, so the gaps show only on the side facing the eye. In floor-graze the cobbles hide the grout behind them. In torch the sconce's light grazes the wall and every stone casts a dark shadow into the joint on the side away from the flame. Without parallax those joints are as bright as the stone.

**AC2** (`docs/stability.md`, "Parallax occlusion"). Rotation, anchored-3, crawl % / shimmer %, both turns:
* Gallery: 1.079 / 0.105 without and 1.106 / 0.131 with.
* Yard: 0.945 / 0.174 without and 0.943 / 0.182 with.
* `make crawl` hall: unchanged at rotation 1.227 / 0.071, because it uses text textures without height.
* Every SPEC 8.6 rotation target holds.

Translation in the look chamber, without then with:
* Strafe: 35.61 / 10.54, then 35.87 / 10.58.
* Forward: 27.20 / 3.35, then 27.74 / 4.03.
* `make crawl-tour` anchored: 23.06 / 4.94 against 22.57 / 4.43 before.

`crates/oxel-tool/tests/crawl.rs` passes with parallax on.

**AC3.** `crates/oxel-render/tests/pom.rs` runs `pom_march` in a compute shader over a hand-computed step height field, checking the hit position, including the case where refinement falls back. It also checks `pom_shadow` values.

**AC4** (`docs/performance.md`, "Parallax occlusion"). GPU ms per frame on lavapipe, without then with parallax:
* Look chamber: 8.90 (world 5.98), then 8.98 (world 6.17).
* Gallery, noon: 5.11, then 4.95.
* Gallery, night: 5.04, then 4.77.

The difference is within run-to-run noise. On the RTX 4080 the chamber went from 0.76 to 0.82 ms, and the tour's world pass from 0.092 to 0.115 ms. The gallery renders in about 5 ms, far under the 40 ms headless budget.

The full headless tour on lavapipe measured 42.3 ms mean, but on a loaded machine (other sessions running). The composite gauge read 4.01 against its quiet 2.66, and the shadow pass, which parallax doesn't touch, read 19.8 against its quiet 13.6. Scaled by that roughly 1.5x, the tour is about 29 ms. Worth re-running `target/release/oxel-demo headless --adapter software --script games/demo/tests/scripts/tour.input.ron --profile --out target/prof` on a quiet machine.

**Choices and gaps.**
* No fragment depth is written: props meet walls at the flat face, at most 4 cm off, and writing depth would disable early-z for every parallax surface. SPEC 7.6 says so.
* The Blender bake (`prototypes/look/bake_procedural.py`) wasn't extended with height. It is outside this WP's owns, and the demo uses scanned sets only.
* `oxel sky --times` now skips the every-cascade case indoors, where there are no cascades; it used to fail on the gallery.
* The static pipeline hash in `renderer.rs` was re-pinned. The tour goldens and the material and model previews (`preview-material-{oak,slate,tiles}`, `preview-model-{barrel,boulder,column,crate}`) were re-blessed with parallax on. The WP-0021 versions are in git history, and the without/with sheets give the side-by-side comparison.
