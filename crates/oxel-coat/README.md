# oxel-coat

What sticks to things: a texture over the whole surface of any object that says how much soil, snow, ice and water sits where, and what the motion of the object, rain, frost and air do to it.

## What it computes

- **A texture over any mesh (`Surface`)**: triangles become charts on a picture of 8x8-texel tiles. Each texel knows its place, normal and exact area, and its links to its neighbours lead across every seam. All objects of one shape share it.
- **What lies there (`Coat`)**: for each texel and material one 32-bit whole number, 24 bits of weight in steps of 10 mg/m² up to 168 kg/m² and 8 bits of packing, from which its thickness follows. Tiles exist only where something sticks.
- **What motion does (`Coat::step`)**: gravity, turning and shaking pull at each texel. By the laws in `oxel_matter::coating` the layer holds, creeps, runs, gathers at edges, or leaves as a `Piece` with the velocity of the place where it was.
- **What the air does (`Air`, `Cloud`)**: rain, snow, spray and dust stay on the faces that come towards them. Water dries (Penman 1948), freezes and thaws with the heat of the skin below it.
- **What it weighs (`Coat::load`)**: mass, first and second moments about the origin of the object.

No object has code of its own for any of this. A wheel throws mud because it turns.

## Starting points

- `Surface::new(corners, triangles, pitch)`, then `Coat::new(surface, Base::PAINT)`.
- `Coat::put`, `take` and `spread` for whole steps of weight, `step` for time.
- `draw::Coats` (feature `draw`): any coated thing in the picture of `oxel-ground-render`.

## Why whole numbers

What one side loses the other gains, to the last step, in any order. A graphics card can only add to a texture in parallel in 32-bit whole numbers, and it gets the same sums as the processor. Moves smaller than a step happen by chance with the right mean, by dice that depend on nothing but the texel and the tick.

Measured with `examples/formats.rs`: 200 g/m² of dust in ten thousand parts on 10 kg/m² of mud, a film that runs around a ring for a minute, and a thousand drops on one texel in two orders.

| Weight as | Bytes | Dust that stays | Change of the total | Error of the film | Same in any order |
| --- | --- | --- | --- | --- | --- |
| 16-bit float | 2 | 0 % | 130 % | 133 % | no |
| 16-bit whole number | 2 | 90 % | none | 1.8 % | yes |
| 16-bit square root | 2 | 0 % | 2.6 % | 4.2 % | no |
| **24-bit whole number** | 3 | 100 % | none | 0.01 % | yes |
| 32-bit float | 4 | 100 % | 0.015 % | 0.01 % | no |

The fourth byte holds how tightly the material is packed, and so its thickness.

## Limits

- One thread, and a tile with everything on it in motion is slow: a fully muddy drum of 0.6 m² takes milliseconds a step. What holds still costs next to nothing.
- Objects are rigid. A person, a cloth or a tree needs a motion for each of its parts.
- No texel knows what is above it, so a roof does not yet keep rain off.
- Nobody has measured how mud holds on paint, how dried mud holds on metal or rubber, or at which speed mud leaves a wheel. `oxel_matter::coating` says where a number is an estimate.

## Tests

```sh
cargo test -p oxel-coat
```

`tests/surface.rs` checks the texture on boxes, drums and a spiral ramp, `tests/coat.rs` what happens to a coat, and `tests/published.rs` compares it with published experiments.
