---
id: WP-0146
title: Remove the straight cut in Snell's window next to a rising bank
milestone: M5
lane: water
status: todo
depends_on: [WP-0145]
builder: code-hard
reviewer: review
owns: [crates/oxel-render/**, crates/oxel-app/**, games/demo/**, SPEC.md, docs/**, README.md]
delegate: none
mode: single
skills: []
---

## Goal
Seen from just under the water, Snell's window keeps a smooth arc and shows the refracted bank and sky. That must hold where a bank rises beside the eye inside the window. This runs before W6.

## Context
- **Read first:**
  - the Handoffs and Reviews of WP-0133 (the W5 reflection and refraction trace), WP-0135 and WP-0136 (the shore height guard and pass), and WP-0141 and WP-0144 (the bank fill and contact gating);
  - SPEC 7.11 and `docs/look/water.md`.
- **What a game sees on 0.150.0** (RTX 4080, 1x and 2x).
  - **Setup:** a third-person camera about 8 cm under a river surface, pitched up 0.7 rad. The near bank rises to the left about 2 to 4 m away. A figure stands 3 m ahead with her head at the surface.
  - **The cut:** a dark wedge with a straight edge runs from the frame's top-left corner to about 40% across, roughly 150 px down at 2x.
    - It lies where the near bank is seen through the window, with the bank's tree tops along its edge.
    - It renders flat and untextured, the same colour as the total-internal-reflection region outside the window.
    - Against 0.148.0, WP-0144 changed 345 pixels, none of them in the cut. So the figure gating doesn't touch it.
- **Knockouts on this view** (2x):

  | Mode | Window's left edge |
  |---|---|
  | `off` | straight cut |
  | `no-depth-absorption` | straight cut, the rest brighter |
  | `no-reflection-trace` | smooth arc, with sky and bank trees right to the top-left |
  | `no-shore-height` | smooth arc |
  | `domain` | all river ribbon overhead, wedge included |

  So it's an interaction between the shore height guard and the W5 reflection or refraction trace (or the bank fill), in the refracted window near a bank that rises above the drawn surface. A likely mechanism is that refracted rays which hit the bank above the surface are classified as dry, or rejected by the shore height test, so they fall back to the total-internal-reflection or scatter colour. Confirm or replace this by measurement.
- **Policy.** Lavapipe is for correctness: goldens, dumps and replays. Look and cost are judged on the RTX 4080 (SPEC 2, provisional budget). The demo is authored independently.

## Deliverables
- A demo fixture with the eye a few cm under a river or lake surface, pitched up about 0.7 rad, with a bank rising beside the eye inside the window 2 to 4 m away and a figure ahead. At 1x and 2x, with lavapipe goldens and RTX 4080 captures.
- The cause named and fixed, with a test that fails on 0.150.0. The window's edge must be a smooth arc, and the refracted bank must be textured, not flat.
- Run the knockouts on the fixture and compare against the table above.

## Steps
- [ ] Reproduce the cut in the demo and confirm the knockout pattern.
- [ ] Fix it at its cause, and add the test.
- [ ] Look at the frames at 1x and 2x, then run format, lint and workspace tests.

## Acceptance criteria
1. With a bank rising beside the eye inside the window, Snell's window keeps a smooth arc, and the bank shows refracted and textured at 1x and 2x. A test that fails on 0.150.0 checks this.
2. The W5, WP-0141 and WP-0144 tests still pass. Changed goldens are named and explained.
3. `make lint`, `make test` and `make build` pass.

## Verify
```
make lint
make test
make build
```

## Out of scope
- W6.
- Sun shadows (WP-0145).

## Progress log

## Review

## Try it

## Handoff
