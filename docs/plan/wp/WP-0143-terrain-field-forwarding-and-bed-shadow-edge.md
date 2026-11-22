---
id: WP-0143
title: Make terrain-field wrappers unable to drop water hooks, and fix the shadow edge on submerged beds
milestone: M5
lane: water
status: todo
depends_on: [WP-0142]
builder: code-hard
reviewer: review
owns: [crates/oxel-core/**, crates/oxel-terrain/**, crates/oxel-render/**, crates/oxel-app/**, crates/oxel-tool/**, games/demo/**, SPEC.md, docs/**, README.md]
delegate: none
mode: single
skills: []
---

## Goal
A game that wraps `WorldField` in its own terrain field can't silently lose water behaviour. The hard shadow edge on river beds below sea level (Edge A) is gone in a game's scene, not only in a demo probe. This runs before anything that builds on shadows under water, such as W6's god rays and caustics.

## Context
- **Read first:**
  - WP-0142's Handoff and Review (R1-F1: Edge A was confirmed only with a synthetic probe, the fix softened a cascade edge, and a test expects shadow to fade past the overlap);
  - WP-0140's `--water-debug` modes;
  - SPEC 7.5 (shadows and sun cascades);
  - SPEC 7.11;
  - `crates/oxel-render/src/terrain.rs` (`TerrainField`);
  - `crates/oxel-app/src/terrain.rs` (`WorldField`).
- **API trap.** `TerrainField` gives default implementations for `ocean_domain`, `sea_look` and `water_geometry`, and `WorldField` overrides them. A game wraps `WorldField` in its own field, so it compiled against 0.147.0 and silently fell back to the defaults. Its frames were byte-identical to 0.146.0 until it forwarded `ocean_domain` by hand. The same thing happened with `water_geometry` and `sea_look` in W1.
  - **Required:** a wrapper must not be able to drop these by accident, now or when a later hook is added. Prefer a compile-time guarantee with no macros. Two options:
    - remove the defaults from every hook that `WorldField` overrides, so a wrapper must implement them;
    - give the trait a delegate hook, such as `fn base(&self) -> Option<&dyn TerrainField>`, which the defaults forward through.
  - Pick one, apply it to every `TerrainField` method `WorldField` overrides, and document the rule in SPEC and the trait docs.
  - The Handoff must list the migration for games.
- **Edge A, re-measured in the game on 0.147.0 with the forwarding in place** (RTX 4080, 2x, mean step on a 0 to 765 scale):
  - **What it looks like:** still a hard, straight, world-fixed line, not softened.

    | Mode | Step |
    |---|---|
    | `off` | 9.0 |
    | `no-shadows` | 1.5 |
    | `no-bed-colour` | 0.6 |
    | `no-transmission` | 1.3 |
    | `no-depth-absorption` | 31.7 |
    | `no-reflected-sky` | 26.2 |

  - **So:** WP-0142's shadow-coverage change doesn't reach the game's path, or doesn't address its cause.
  - **The game's scene, described generically:**
    - the bed is about 1.2 to 1.5 m below sea level;
    - the sun is at about 11:00 on a mid-latitude day, from behind-left of the camera;
    - the edge lies about 6 to 10 m from a third-person camera on a 3 m boom behind a 1.5 m pivot, looking down at about 0.52 rad;
    - terrain-generated river water with cool, low-scatter looks.
  - **Possible causes:**
    - the coverage change applying only to the demo's sun setup;
    - a cascade split or texel snap that lands on the bed;
    - the refracted bed sampling the shadow map at the refracted position against the opaque position;
    - a depth-bias jump between cascades for steep refracted rays.
- **Land shadows moved too.** WP-0142 extended the sun cascades' depth range below sea level. On lavapipe, 0.147.0 changed several of a game's forest and town frames in 1 to 3% of pixels, with channel steps up to about 120, mostly in tree canopies and foliage towards the horizon. Nothing looks broken, but the precision was redistributed.
  - Measure whether land shadow detail dropped on the near and mid cascades: texel density, acne and peter-panning. Use 0.146.0 for comparison, on the demo's forest, town and yard scenes.
  - Make the deeper range cost nothing visible above water, for example by extending only where terrain under water is actually in view, or by reclaiming the precision some other way.
- **Also from WP-0142's review:**
  - **R1-F1:** a test expects shadows to fade beyond the cascade overlap, which locks in a loss of shadow detail on the deep bed. Replace it with a test that shadow on the submerged bed is continuous, without fading out.
  - **R1-F3:** on a very flat beach the sea may now stop along a grid-cell line. Check it on a flat-beach fixture, and fix it if it shows.
- **Policy.**
  - Lavapipe is for correctness: goldens, dumps and replays.
  - Look and cost are judged on the RTX 4080 (SPEC 2, provisional budget).
  - The demo is authored independently.

## Deliverables
1. **The wrapper guarantee** for every `WorldField`-overridden hook, with a compile-time or test-time check that a forwarding wrapper behaves byte-identically to `WorldField`. Docs and a migration note in the Handoff.
2. **A `--water-debug` mode that tints the shadow cascade index** (and sun-shadow texel boundaries) on water and on the refracted bed, documented with the others.
3. **A demo fixture matching the game's generic Edge A scene,** at 1x and 2x, including a wrapped field. The cause found and fixed, with a test that fails on 0.147.0 and checks continuous shadow on the submerged bed.
4. **WP-0142 R1-F1's fading test replaced, and R1-F3 checked.**

## Steps
- [ ] Choose and apply the wrapper guarantee, then migrate the demo and tests.
- [ ] Add the cascade debug mode. Reproduce Edge A with a wrapped field and the game's geometry, then find and fix the cause.
- [ ] Replace the fading test, and check the flat beach.
- [ ] Look at every frame yourself, then run format, lint and workspace tests.

## Acceptance criteria
1. A wrapper of `WorldField` that forwards nothing either fails to compile, or forwards every water hook through a single delegate, so the defaults can't be silently used (test).
2. The Edge A fixture shows no shadow edge on the submerged bed at 1x or 2x. A test that fails on 0.147.0 checks it, and the cause is named.
3. Shadows on the submerged bed don't fade out beyond the cascade overlap (test).
4. Land shadow texel density on the near and mid cascades is at least 0.146.0's, with no new acne or peter-panning, measured on the demo's forest, town and yard scenes.
5. Changed goldens, dumps and spec text are named and explained.
6. `make lint`, `make test` and `make build` pass.

## Verify
```
make lint
make test
make build
```

## Out of scope
- W6 atmosphere.
- W3's look from above.

## Progress log

## Review

## Try it

## Handoff
