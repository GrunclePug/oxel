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

`draw` adds the picture of the person for [`oxel-ground-render`](../oxel-ground-render/README.md), with the models in `assets/`. Without it the crate needs neither wgpu nor the models.

## Tests

`cargo test --release -p oxel-walker`. The gait, effort and swimming are compared with published measurements by [`oxel-validation`](../oxel-validation/README.md).

## Models

The person wears the clothes of Einar by Blender Studio and a scanned rucksack, on a body from MakeHuman. The motion of the limbs is measured on 100STYLE by Ian Mason. Some of this is under CC BY 4.0, so a game that shows it has to name the authors: see [ATTRIBUTION.md](assets/ATTRIBUTION.md). `assets/build/make.sh` makes the models again.

`body.glb` is an adult reference in fitted boxer shorts on the same skeleton.
`Figure::base_body` loads just this mesh for pose checks. The normal game
loads the outdoor model and the pressure suit. For pictures from the game,
see [Replays](../../games/lab/REPLAY.md).

```sh
cargo run --profile play --locked -p oxel-walker --features draw --example figure -- target/captures/body front,three-quarter,side,back,crouch,walk --base-body
cargo run --profile play --locked -p oxel-walker --features draw --example film -- swim 8 12 --base-body
```

## Keeping dirt on the garment

The wearer, the shadows, the ray mesh and the mud layer share the same
rest points and joint weights. A panel stores corners relative to its
own bone for contact. Procedural mud grain uses the pin in garment
coordinates, so a change of panel at a seam leaves its colour unchanged.
The motion vector still comes from the actual current and previous
surfaces, including any difference in deposit thickness.

The waistband and the back of the jacket hang from the pelvis. The
front hem lifts when a raised thigh presses into it. At each knee two
layers of influence share the rotation of the shin and thigh. Shortening
pushes folds out behind the knee. The crests are laid out once on the
cloth. The shader needs no extra vertex attributes or passes.

These are pose-dependent folds. The [sheet solver](../oxel-bodies/docs/cloth.md)
models loose accessories and a jacket hem, and has no fitted trouser
pattern. Keeping the existing garment mesh also keeps the closest,
middle and far views, the garment’s collision surface and its mud maps
in the same material frame.

## Walking, running and running out of breath

In the lab, hold **Shift** for a distance run. Press twice and keep holding
to sprint. The same gesture works with the run button on a pad. A shorter
stick deflection asks for a slower pace. `Person::run_button` reads
presses between samples. The client sends the unscaled stick and the
requested `Run` mode (0 walk, 1 distance, 2 sprint). Each side applies
that pace after sampling the ground for the step. Wading needs the full
stick from the first step in mud. Trials can set `intent` directly to
ask for a given fraction of top speed.

| Effort on level ground | Reference | Default in boots |
| --- | --- | --- |
| Walking | [35 outdoor studies](https://pubmed.ncbi.nlm.nih.gov/33030707/) report 1.31 m/s at usual pace, 1.47 at medium and 1.72 at fast pace | Brisk walk around 1.5 m/s |
| Jogging | [Active men without athletic training](https://www.jstage.jst.go.jp/article/jjpehss/53/1/53_a530102/_pdf) jogged at 2.47 m/s with 0.96 m steps | Around 2.4 m/s with a part press or when tired |
| Running for distance | [Mass race results](https://runrepeat.com/state-of-running) give men 7:04, 5:51, 5:40 and 6:43 per km for 5 km, 10 km, a half and a marathon respectively | Start around 2.8 m/s (10 km/h) and ease off over minutes |
| Sprinting | The same [non-athletes](https://www.jstage.jst.go.jp/article/jjpehss/53/1/53_a530102/_pdf) reached 7.58 m/s at 35–45 m in a 55 m sprint. [Repeated-sprint studies](https://doi.org/10.1007/s40279-023-01853-w) use maximal efforts of up to 10 s | Peak 5.8 m/s for a few seconds, then progressively slower |

The race fields differ. A greater share of beginners in short races can
make their average slower than the half-marathon field. These numbers set
the scale of the controls. The defaults describe one ordinary adult in
outdoor gear. They are choices for the game.

A [three-minute all-out run](https://pubmed.ncbi.nlm.nih.gov/22422309/)
separates critical speed (CS) and a finite distance above it (D′). Both
vary with [training](https://pubmed.ncbi.nlm.nih.gov/32086601/). On firm
level ground the running cost is 3.6 J/kg per metre, making the defaults
CS = (11.34 − 1.44) / 3.6 = 2.75 m/s and D′ = 396 / 3.6 = 110 m.
A second at 5.8 m/s uses 3.05 m. Uphill work, a pack, mud on the clothes,
soft ground, water and a headwind all compete for that same power.

The game tapers the excess power after the first fifth of D′. Below CS
the reserve recovers exponentially, with a 110 s time constant at rest
and slower recovery in motion. A separate fatigue term builds over
roughly 18 minutes at CS, much more slowly for a jog. That choice reflects
the [limited duration of runs even at CS and workload-dependent recovery](https://doi.org/10.1007/s40279-026-02410-x).
Breathing follows recent work. Fatigue drops the head and shoulders and
reduces knee lift even after a sprint ends.

[Force and timing measurements on 47 runners](https://doi.org/10.3389/fphys.2021.686259)
give about 162 to 193 steps/min and 0.93 to 1.56 m per step from 2.5 to
5 m/s. Contact shortens and flight increases. Most runners retain their
foot strike category. The boot comes down flatter with speed. The chest
leans farther and [the arms drive more strongly](https://www.jstage.jst.go.jp/article/jcoaching/9/1/9_49/_article/-char/en).
The extent of the nod and the effect of [fatigue on posture](https://pubmed.ncbi.nlm.nih.gov/38752790/)
are estimates.

## Starts, stops and turns

[Force-plate trials](tests/intent.rs) sample both halves of each sole and the pose at 30, 60 and 144 Hz. From rest, pressure shifts backwards and towards the foot that will swing. It then crosses to the supporting foot. The boots stay put while the body already accelerates. This follows the [measured order of the pressure shifts](https://doi.org/10.1113/jphysiol.1991.sp018616). The short period on both feet is a choice for direct control. The player supplies the decision to move, so there is no extra reaction time.

A runner looks over one shoulder and turns the chest before the hips. Even a small stick oscillation across 180° must keep that choice. [Walking turns](https://doi.org/10.1007/s00221-013-3466-8) give the order of motion. [Short cuts](https://doi.org/10.3389/fspor.2020.594567) give about three braking contacts including the plant. In a [cued stop](https://doi.org/10.55860/6dzjdy36), feet landed 0.41 m ahead of the centre of mass and it dropped about 0.13 m. The rig uses hip height as a proxy.

| Trial | Measured in people | What the test times |
| --- | --- | --- |
| [20 m sprint](https://doi.org/10.7717/peerj.5937) | 3.67 ± 0.18 s | From rest with the group's 6.55 N/kg drive and 8.26 m/s limit |
| [Stop from 5.31 m/s](https://doi.org/10.5114/jhk/189659) | 1.01 ± 0.09 s over 3.03 ± 0.41 m | From release to under 0.15 m/s |
| [Modified 505](https://doi.org/10.3389/fspor.2023.1212414) | 0.92 ± 0.11 s over 2.66 ± 0.16 m, then 0.76 ± 0.07 s over 2.14 ± 0.18 m, then 5 m back in 1.34 ± 0.11 s | From 0.2 to 4.49 m/s, then to zero along the approach, then back past the exit |

The 505 participants knew the line and pulled a 3 kg tether. In the game the player can reverse anywhere, without a tether. The test uses a wider range for those phases. Separate checks time the default build from the key press until it reaches 50% and 90% of the requested speed. A stop removes those fractions of the entry velocity. A reversal has to reach them in the new direction.

A protective step is different from choosing to walk. The direction of the shove matters even when there is no input. [Waist pulls](https://doi.org/10.1152/jn.00974.2002) show how speed shortens the distance needed to trigger a step. In [platform trials, table 1](https://www.sciencedirect.com/science/article/pii/S0531556524000664), younger participants recovered laterally with a 0.41 ± 0.07 m step lasting 0.18 ± 0.02 s. The test uses a different stimulus, an impulse at the hips. It checks the choice of foot, the scale of the step and the return to rest. A light nudge leaves both feet down. A severe blow still knocks a person over.
