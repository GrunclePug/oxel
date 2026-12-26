# oxel-walker

A person on the ground of [`oxel-ground`](../oxel-ground/README.md) who walks, runs, climbs, wades, swims and digs, moved by the forces at the feet and hands.

## What it computes

- Steps: a foot lands where the gait puts it, carries weight, and leaves a print. Every force on the body has its other side in the ground, a deck, the water or the air, and `Books` adds both up.
- Gait: stride and pace from speed and gravity, and the change from walking to running, so the same laws hold on the Moon.
- Limbs: how trunk, arms and the free leg get from one step to the next follows motion capture ([ATTRIBUTION.md](assets/ATTRIBUTION.md)). The feet still carry the weight.
- Balance: what the feet cannot give tips the body. Beyond a limit it falls as a body of its own with weight and contacts, lies, and gets up over hands and knees.
- Effort: metabolic power of walking by grade, load, snow depth and drag in water (Looney and others 2019), what a runner can spend beyond the power that lasts, and the pace somebody chooses for it.
- Water: drag of a wader by depth, floating, and a crawl whose arms and legs push the water.

Steps of 1/240 to 1/15 s give the same walk.

## Where to start

| Type | What for |
| --- | --- |
| `Person` | The body. `Person::new(at, yaw)`, then set `intent` and pass it to the step of the world |
| `Intent` | What the player asks for: direction, run, crouch, jump and where to look. `Intent::from_view` turns keys and a camera into one |
| `Build` | Mass, load and limits of the body |
| `Habit`, `Manner` | Numbers of the steps and of the posture, as parameters for a menu |
| `Shown` | The pose for a picture. `blend` goes between two ticks |
| `Deck` | A moving floor, such as the deck of a boat or the bed of a pickup |

From `tests/ground.rs`:

```rust
let mut world = Domain::new_box(ground, [[-1.5, -2.], [1.5, 12.]]);
let mut who = Person::new(Location::ZERO, 0.);
who.intent = Intent { go: [0., 1.], ..Intent::default() };
let at = who.at();
world.step_among(1. / 60., Default::default(), Some(at), &mut [&mut who]);
```

## Features

`draw` adds the picture of the person for [`oxel-ground-render`](../oxel-ground-render/README.md), with the two models in `assets/`. Without it the crate needs neither wgpu nor the models.

## Tests

`cargo test --release -p oxel-walker`. The gait, effort and swimming are compared with published measurements by [`oxel-validation`](../oxel-validation/README.md).

## Models

`person.glb` and `suit.glb` are put together from MakeHuman assets. Some parts are by Mindfront under CC BY 4.0, and the motion of the limbs is measured on 100STYLE by Ian Mason under CC BY 4.0, so a game that shows them has to name them: see [ATTRIBUTION.md](assets/ATTRIBUTION.md).
