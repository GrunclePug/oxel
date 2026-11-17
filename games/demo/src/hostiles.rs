//! Opt-in village encounter, preserving the ordinary demo's recorded tours.
use oxel_core::glam::{DQuat, DVec3};
use oxel_core::hostile::{Attack, Hostile, Kind, MeleeSlots, Noise, State, View};
use oxel_core::{
    AnimState, Clip, Damages, Dump, DumpError, EntityKey, Health, InputFrame, Npc, Registry, Sim,
    Snapshot,
};
use oxel_nav::{
    NavMesh,
    npc::{Blocker, Context, Tuning, move_to},
};
use oxel_physics::{HitFilter, Payload, Physics, Projectile, Swing, Walker};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Fighter {
    walker: Walker,
    anim: AnimState,
    route: Npc,
    swing: Option<Swing>,
    attack_target: Option<EntityKey>,
    noises: Vec<Noise>,
    /// Published foot contacts, passed back each tick (SPEC 5.15).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ground: Option<oxel_core::anim_state::GroundPose>,
}
fn place_hit(f: &Fighter, physics: &mut Physics, key: EntityKey) {
    if f.walker.creature.is_some() {
        crate::creatures::place_hits(&f.walker, physics, key);
    } else {
        f.walker.body.place_hit_capsule(physics, key);
    }
}
pub(crate) fn has_creature(sim: &Sim) -> bool {
    sim.world
        .query::<&Fighter>()
        .iter()
        .any(|f| f.walker.creature.is_some())
}
pub(crate) fn envelopes(sim: &Sim) -> Vec<(oxel_physics::Envelope, DVec3)> {
    sim.world
        .query::<&Fighter>()
        .iter()
        .map(|f| f.walker.envelope())
        .collect()
}
pub(crate) fn register(r: &mut Registry) {
    oxel_core::hostile::register(r);
    r.component::<Fighter>("Fighter");
}

/// Rebuild derived hit geometry before any combat queries, including after a load.
pub(crate) fn place_capsules(sim: &Sim, physics: &mut Physics) {
    for (key, f) in sim.world.query::<(&EntityKey, &Fighter)>().iter() {
        place_hit(f, physics, *key);
    }
}

pub(crate) fn spawn(
    sim: &mut Sim,
    nav: &NavMesh,
    input: &InputFrame<crate::Act>,
    player: EntityKey,
    feet: DVec3,
) -> anyhow::Result<()> {
    if input.pressed(crate::Act::Creature) && sim.world.query::<&Hostile>().iter().next().is_none()
    {
        let home = feet + DVec3::new(0.0, 0.0, -4.0);
        sim.spawn((
            Hostile::new(home),
            Kind::parse("creature", include_str!("../data/creature.ron"))
                .map_err(anyhow::Error::msg)?,
            Health::new(100),
            Fighter {
                walker: crate::creatures::yard_wolf(home, std::f64::consts::PI)
                    .expect("validated creature bounds"),
                anim: AnimState::new(Clip::new(
                    crate::creatures::clips(oxel_physics::Gait::Idle),
                    sim.tick,
                )),
                route: Npc::default(),
                swing: None,
                attack_target: None,
                noises: Vec::new(),
                ground: None,
            },
        ));
        if let Some(e) = sim.entity(player) {
            sim.world.insert_one(e, Health::new(100))?;
        }
    }
    if input.pressed(crate::Act::Hostiles) && sim.world.query::<&Hostile>().iter().next().is_none()
    {
        for (offset, text) in [
            (
                DVec3::new(-6.0, 0.0, -10.0),
                include_str!("../data/melee.ron"),
            ),
            (
                DVec3::new(2.0, 0.0, -4.0),
                include_str!("../data/archer.ron"),
            ),
        ] {
            let home = nav
                .nearest(
                    feet + offset,
                    DVec3::splat(4.0),
                    &oxel_nav::Filter::walking(),
                )
                .map(|(_, p)| p)
                .unwrap_or(feet + offset);
            sim.spawn((
                Hostile::new(home),
                Kind::parse("hostile", text).map_err(anyhow::Error::msg)?,
                Health::new(100),
                Fighter {
                    walker: Walker::new(crate::BODY, home, std::f64::consts::PI, 0.0, 100.0),
                    anim: AnimState::new(Clip::new(
                        crate::gait_anim(oxel_physics::Gait::Idle),
                        sim.tick,
                    )),
                    route: Npc::default(),
                    swing: None,
                    attack_target: None,
                    noises: Vec::new(),
                    ground: None,
                },
            ));
        }
        if let Some(e) = sim.entity(player) {
            sim.world.insert_one(e, Health::new(100))?;
        }
    }
    Ok(())
}

pub(crate) fn step(
    sim: &mut Sim,
    physics: &mut Physics,
    meshes: (&NavMesh, Option<&NavMesh>),
    input: &InputFrame<crate::Act>,
    player: EntityKey,
    feet: DVec3,
) -> anyhow::Result<()> {
    let keys: Vec<_> = sim
        .keys()
        .filter(|k| {
            sim.entity(*k)
                .is_some_and(|e| sim.world.satisfies::<&Hostile>(e))
        })
        .collect();
    if keys.is_empty() {
        return Ok(());
    }
    physics.set_hit_capsule(player, crate::BODY, feet);
    let mut slots = MeleeSlots::default();
    for (key, f) in sim.world.query::<(&EntityKey, &Fighter)>().iter() {
        place_hit(f, physics, *key);
        if f.swing.is_some()
            && let Some(target) = f.attack_target
        {
            slots.active(target);
        }
    }
    let target_alive = sim
        .entity(player)
        .and_then(|e| sim.world.get::<&Health>(e).ok().map(|h| h.alive()))
        .unwrap_or(false);
    let mut damages = Damages::new();
    for key in keys {
        let e = sim.entity(key).expect("collected fighter");
        let mut h = (*sim.world.get::<&Hostile>(e)?).clone();
        let kind = (*sim.world.get::<&Kind>(e)?).clone();
        let mut f = (*sim.world.get::<&Fighter>(e)?).clone();
        let health = *sim.world.get::<&Health>(e)?;
        let eyes = f.walker.body.feet + DVec3::Y;
        let noise = Noise {
            position: feet,
            loudness: 1.0,
            tick: sim.tick,
        };
        if input.held(crate::Act::Forward)
            || input.held(crate::Act::Back)
            || input.held(crate::Act::Left)
            || input.held(crate::Act::Right)
            || input.pressed(crate::Act::Swing)
        {
            f.noises.push(noise);
        }
        f.noises
            .retain(|n| sim.tick.0.saturating_sub(n.tick.0) <= kind.senses.cadence);
        h.perceive(
            &kind.senses,
            &View {
                tick: sim.tick,
                key,
                eyes,
                forward: DQuat::from_rotation_y(f.walker.facing) * DVec3::NEG_Z,
                target: target_alive.then_some((player, feet + DVec3::Y)),
            },
            &f.noises,
            |a, b| {
                physics
                    .ray_cast(
                        a,
                        (b - a).normalize_or_zero(),
                        a.distance(b),
                        HitFilter::WORLD,
                    )
                    .is_none()
            },
        );
        let intent = h.think(&kind, sim.tick, f.walker.body.feet, health, &mut slots);
        let blockers: Vec<_> = std::iter::once(Blocker {
            feet,
            capsule: crate::BODY,
        })
        .chain(
            sim.world
                .query::<(&EntityKey, &Fighter)>()
                .iter()
                .filter(|(k, _)| **k != key)
                .map(|(_, f)| Blocker {
                    feet: f.walker.body.feet,
                    capsule: f.walker.body.capsule,
                }),
        )
        .collect();
        let context = Context {
            tick: sim.tick,
            hour: 0.0,
            player: feet,
            blockers: &blockers,
            doors: &[],
        };
        let creature = f.walker.creature.is_some();
        let nav = if creature {
            meshes
                .1
                .expect("creature navigation is built after spawning")
        } else {
            meshes.0
        };
        let attack_anim = f.swing.as_ref().map(|_| f.anim);
        let attack_facing = f.walker.facing;
        move_to(
            if f.swing.is_some() || h.state == State::Dead {
                None
            } else {
                intent.destination
            },
            &mut f.route,
            &mut f.walker,
            &mut f.anim,
            &mut sim.rng,
            physics,
            nav,
            &context,
            &if creature {
                Tuning {
                    gaits: oxel_physics::Gaits {
                        walk: 1.0,
                        run: 2.5,
                        ..Default::default()
                    },
                    ..Default::default()
                }
            } else {
                Tuning::default()
            },
            if creature {
                crate::creatures::clips
            } else {
                crate::gait_anim
            },
        );
        if creature && let Some(anim) = attack_anim {
            f.anim = anim;
            f.walker.facing = attack_facing;
        }
        if let Some(attack) = intent.attack
            && f.swing.is_none()
        {
            let aim = feet + DVec3::Y - (f.walker.body.feet + DVec3::Y);
            f.walker.facing = oxel_core::libm::atan2(-aim.x, -aim.z);
            match attack {
                Attack::Melee(target) => {
                    f.swing = Some(if creature {
                        crate::creatures::lunge()
                    } else {
                        Swing::new(crate::SWING_TIMING, crate::SWING_ARC)
                    });
                    if creature {
                        f.anim
                            .play(Clip::new(crate::assets::anim::YARD_WOLF_LUNGE, sim.tick), 0);
                    }
                    f.attack_target = Some(target);
                }
                Attack::Ranged(_) => {
                    let mut arrow = Projectile::new(
                        f.walker.body.feet + DVec3::Y,
                        aim.normalize_or_zero() * 25.0,
                        180,
                        Payload { amount: 10, tag: 2 },
                    );
                    arrow.source = Some(key);
                    arrow.gravity_scale = 0.0;
                    sim.spawn((arrow,));
                }
            }
        }
        if !health.alive() {
            f.swing = None;
        }
        if let Some(swing) = &mut f.swing {
            for hit in swing.step(physics, key, f.walker.body.feet, f.walker.facing) {
                if sim
                    .entity(hit.target)
                    .is_some_and(|e| sim.world.satisfies::<&Hostile>(e))
                {
                    continue;
                }
                damages.push(hit.target, Some(key), 10);
            }
            if swing.finished() {
                f.swing = None;
                f.attack_target = None;
            }
        }
        if !creature {
            f.ground = crate::npc::ground(&mut f.walker, physics, f.ground, &f.anim, sim.tick);
        }
        place_hit(&f, physics, key);
        *sim.world.get::<&mut Hostile>(e)? = h;
        *sim.world.get::<&mut Fighter>(e)? = f;
    }
    damages.apply(sim);
    Ok(())
}
pub(crate) fn dump(sim: &Sim, out: &mut Dump) -> Result<(), DumpError> {
    out.component::<Hostile>(sim, "Hostile")?;
    out.component::<Kind>(sim, "HostileKind")?;
    out.component::<Fighter>(sim, "Fighter")
}
pub(crate) fn extract(sim: &Sim, out: &mut Snapshot) {
    for (key, f) in sim.world.query::<(&EntityKey, &Fighter)>().iter() {
        out.instances.push(oxel_core::Instance {
            key: *key,
            model: oxel_asset::ModelId(0),
            pos: f
                .walker
                .creature
                .map_or(f.walker.body.feet, |c| c.model_origin(f.walker.body.feet)),
            rot: DQuat::from_rotation_y(f.walker.facing),
            scale: 1.0,
            flags: oxel_core::InstanceFlags::CASTS_SHADOW,
            fade: 0,
            skinned: Some(
                oxel_core::Skinned::new(
                    if f.walker.creature.is_some() {
                        crate::assets::body::YARD_WOLF
                    } else {
                        crate::assets::body::WOMAN
                    },
                    f.anim,
                )
                .with_ground(f.ground),
            ),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxel_core::{Action, SimRunner};
    #[test]
    fn creature_encounter_continues_and_pins() {
        let script: oxel_core::InputScript<crate::Act> =
            ron::from_str(include_str!("../tests/scripts/creature.input.ron")).unwrap();
        let frames = script.compile().unwrap();
        let mut r = SimRunner::<crate::Demo>::new(script.seed).unwrap();
        let mut saved_chase = false;
        let mut saved_lunge = false;
        let mut saved_flee = false;
        for (tick, input) in frames.iter().enumerate() {
            r.step(input).unwrap();
            let mut checkpoint = false;
            for (h, f, health) in r.sim.world.query::<(&Hostile, &Fighter, &Health)>().iter() {
                let pin = match tick {
                    100 => Some(DVec3::new(
                        2078.0002092663926,
                        0.02009999973817357,
                        37.19132951525647,
                    )),
                    200 => Some(DVec3::new(
                        2076.4564684160755,
                        0.01999988551654116,
                        39.99842535177014,
                    )),
                    350 => Some(DVec3::new(
                        2075.700815741906,
                        0.019999999706572128,
                        39.55727454307238,
                    )),
                    499 => Some(DVec3::new(
                        2070.3392801013692,
                        0.019999999621210122,
                        36.42720451944622,
                    )),
                    _ => None,
                };
                if let Some(pin) = pin {
                    assert!(f.walker.body.feet.distance(pin) < 1e-9, "tick {tick}");
                }
                if tick == 350 {
                    assert_eq!(health.current, 50);
                }
                if h.state == State::Chase && !saved_chase {
                    saved_chase = true;
                    checkpoint = true;
                }
                if f.swing.as_ref().is_some_and(|s| s.elapsed == 20) && !saved_lunge {
                    saved_lunge = true;
                    checkpoint = true;
                }
                if h.state == State::Flee && !saved_flee {
                    saved_flee = true;
                    checkpoint = true;
                }
            }
            if checkpoint {
                let save = r.save().unwrap();
                let mut a = SimRunner::<crate::Demo>::load(&save).unwrap();
                let mut b = SimRunner::<crate::Demo>::new(script.seed).unwrap();
                for prior in frames.iter().take(tick + 1) {
                    b.step(prior).unwrap();
                }
                assert_eq!(r.dump().unwrap(), a.dump().unwrap());
                for next in frames.iter().skip(tick + 1).take(30) {
                    a.step(next).unwrap();
                    b.step(next).unwrap();
                    assert_eq!(a.dump().unwrap(), b.dump().unwrap());
                }
            }
        }
        assert!(
            saved_chase && saved_lunge && saved_flee,
            "chase {saved_chase}, lunge {saved_lunge}, flee {saved_flee}"
        );
        let player = r.sim.entity(r.game.player).unwrap();
        assert_eq!(r.sim.world.get::<&Health>(player).unwrap().current, 80);
    }
    fn frame(press: &[crate::Act]) -> InputFrame<crate::Act> {
        InputFrame::new(
            0,
            press.iter().fold(0, |bits, a| bits | (1 << a.index())),
            [0, 0],
        )
    }
    #[test]
    fn hostile_melee_reaches_ally_without_damage() {
        let mut r = SimRunner::<crate::Demo>::new(17).unwrap();
        r.step(&frame(&[crate::Act::Visit])).unwrap();
        r.step(&frame(&[crate::Act::Hostiles])).unwrap();
        let keys: Vec<_> = r
            .sim
            .world
            .query::<(&EntityKey, &Fighter)>()
            .iter()
            .map(|(k, _)| *k)
            .collect();
        let origin = DVec3::new(2078.0, 0.0, 32.0);
        let attacker = r.sim.entity(keys[0]).unwrap();
        let ally = r.sim.entity(keys[1]).unwrap();
        {
            let mut f = r.sim.world.get::<&mut Fighter>(attacker).unwrap();
            f.walker.body.feet = origin;
            f.walker.facing = 0.0;
            let mut swing = Swing::new(crate::SWING_TIMING, crate::SWING_ARC);
            swing.elapsed = swing.timing.startup;
            f.swing = Some(swing);
        }
        r.sim
            .world
            .get::<&mut Fighter>(ally)
            .unwrap()
            .walker
            .body
            .feet = origin + DVec3::new(0.0, 0.0, 0.7);
        place_capsules(&r.sim, &mut r.game.physics);
        // Probe each slice with the pose used by the real swing.
        let mut probe = r
            .sim
            .world
            .get::<&Fighter>(attacker)
            .unwrap()
            .swing
            .clone()
            .unwrap();
        let mut reached = false;
        for _ in 0..crate::SWING_TIMING.active {
            step(
                &mut r.sim,
                &mut r.game.physics,
                (r.game.navigation.as_ref().unwrap(), None),
                &frame(&[]),
                r.game.player,
                origin + DVec3::new(0.0, 0.0, -4.0),
            )
            .unwrap();
            let f = r.sim.world.get::<&Fighter>(attacker).unwrap();
            reached |= probe
                .step(
                    &mut r.game.physics,
                    keys[0],
                    f.walker.body.feet,
                    f.walker.facing,
                )
                .iter()
                .any(|h| h.target == keys[1]);
        }
        assert!(reached);
        assert_eq!(r.sim.world.get::<&Health>(ally).unwrap().current, 100);
    }

    #[test]
    fn creature_press_after_human_hostiles_preserves_navigation_and_save() {
        let mut straight = SimRunner::<crate::Demo>::new(17).unwrap();
        straight.step(&frame(&[crate::Act::Visit])).unwrap();
        straight.step(&frame(&[crate::Act::Hostiles])).unwrap();
        straight.step(&frame(&[crate::Act::Creature])).unwrap();
        assert!(!has_creature(&straight.sim));
        assert!(straight.game.creature_navigation.is_none());
        assert_eq!(straight.sim.world.query::<&Hostile>().iter().count(), 2);
        for _ in 3..50 {
            straight.step(&frame(&[])).unwrap();
        }
        let mut loaded = SimRunner::<crate::Demo>::load(&straight.save().unwrap()).unwrap();
        assert_eq!(straight.dump().unwrap(), loaded.dump().unwrap());
        for tick in 50..150 {
            straight.step(&frame(&[])).unwrap();
            loaded.step(&frame(&[])).unwrap();
            assert_eq!(
                straight.dump().unwrap(),
                loaded.dump().unwrap(),
                "tick {tick}"
            );
        }
    }

    #[test]
    fn active_player_swing_save_replays_exactly() {
        let script: oxel_core::InputScript<crate::Act> =
            ron::from_str(include_str!("../tests/scripts/hostiles.input.ron")).unwrap();
        let frames = script.compile().unwrap();
        let mut straight = SimRunner::<crate::Demo>::new(script.seed).unwrap();
        for input in &frames[..290] {
            straight.step(input).unwrap();
        }
        let mut loaded = SimRunner::<crate::Demo>::load(&straight.save().unwrap()).unwrap();
        for (tick, input) in frames.iter().enumerate().take(350).skip(290) {
            straight.step(input).unwrap();
            loaded.step(input).unwrap();
            assert_eq!(
                straight.dump().unwrap(),
                loaded.dump().unwrap(),
                "tick {tick}"
            );
        }
    }
    #[test]
    fn encounter_save_replay_and_transitions() {
        let mut r = SimRunner::<crate::Demo>::new(17).unwrap();
        r.step(&frame(&[crate::Act::Visit])).unwrap();
        r.step(&frame(&[crate::Act::Hostiles])).unwrap();
        r.step(&frame(&[crate::Act::Swing])).unwrap();
        for _ in 0..400 {
            r.step(&frame(&[])).unwrap();
        }
        let saved = r.save().unwrap();
        let mut loaded = SimRunner::<crate::Demo>::load(&saved).unwrap();
        assert_eq!(r.dump().unwrap(), loaded.dump().unwrap());
        for _ in 0..120 {
            r.step(&frame(&[])).unwrap();
            loaded.step(&frame(&[])).unwrap();
            assert_eq!(r.dump().unwrap(), loaded.dump().unwrap());
        }
        for (h, k) in r.sim.world.query::<(&Hostile, &Kind)>().iter() {
            println!("range={} transitions={:?}", k.ranged_range, h.transitions);
            assert!(h.transitions.iter().any(|t| t.state == State::Attack));
        }
    }
    #[test]
    #[expect(
        clippy::disallowed_methods,
        reason = "profiling only; elapsed time is printed and never affects simulation"
    )]
    fn fifty_hostiles_think_cost() {
        let mut r = SimRunner::<crate::Demo>::new(17).unwrap();
        r.step(&frame(&[crate::Act::Visit])).unwrap();
        r.step(&frame(&[crate::Act::Hostiles])).unwrap();
        let template = r
            .sim
            .world
            .query::<&Fighter>()
            .iter()
            .next()
            .unwrap()
            .clone();
        let old: Vec<_> = r
            .sim
            .world
            .query::<(&EntityKey, &Hostile)>()
            .iter()
            .map(|(k, _)| *k)
            .collect();
        for key in old {
            r.sim.despawn(key);
            r.game.physics.remove_hit_capsule(key);
        }
        let feet = DVec3::new(2078.0, 0.0, 32.0);
        for i in 0..50 {
            let home = if i == 0 {
                feet + DVec3::new(0.0, 0.0, 0.7)
            } else {
                DVec3::new(
                    2048.0 + 22.0 + f64::from(i % 10) * 1.8,
                    0.0,
                    28.0 + f64::from(i / 10) * 2.0,
                )
            };
            let mut fighter = template.clone();
            let toward_player = feet - home;
            let yaw = (-toward_player.x).atan2(-toward_player.z);
            fighter.walker = Walker::new(crate::BODY, home, yaw, 0.0, 100.0);
            r.sim.spawn((
                Hostile::new(home),
                Kind::parse("melee", include_str!("../data/melee.ron")).unwrap(),
                Health::new(100),
                fighter,
            ));
        }
        let load = std::fs::read_to_string("/proc/loadavg").unwrap();
        let start = std::time::Instant::now();
        for tick in 0..600 {
            r.sim.tick = oxel_core::Tick(tick);
            let player = r.sim.entity(r.game.player).unwrap();
            *r.sim.world.get::<&mut Health>(player).unwrap() = Health::new(100);
            step(
                &mut r.sim,
                &mut r.game.physics,
                (r.game.navigation.as_ref().unwrap(), None),
                &frame(&[]),
                r.game.player,
                feet,
            )
            .unwrap();
        }
        println!(
            "50 village fighters, 600 ticks including raycasts, navigation, avoidance and melee: {:?}; loadavg {}",
            start.elapsed(),
            load.trim()
        );
        assert_eq!(r.sim.world.query::<&Hostile>().iter().count(), 50);
        let mut attackers = 0;
        for hostile in r.sim.world.query::<&Hostile>().iter() {
            assert!(!hostile.transitions.is_empty(), "fighter never left Idle");
            if hostile.transitions.iter().any(|t| t.state == State::Attack) {
                attackers += 1;
            }
        }
        assert!(attackers > 0, "no fighter executed melee combat");
        println!("50 fighters engaged; {attackers} reached Attack");
    }
    #[test]
    fn recorded_fight_hurts_retreats_and_goes_home() {
        let script: oxel_core::InputScript<crate::Act> =
            ron::from_str(include_str!("../tests/scripts/hostiles.input.ron")).unwrap();
        let mut r = SimRunner::<crate::Demo>::new(script.seed).unwrap();
        for (tick, input) in script.compile().unwrap().into_iter().enumerate() {
            r.step(&input).unwrap();
            for (k, f, health) in r.sim.world.query::<(&Kind, &Fighter, &Health)>().iter() {
                if k.melee_range > 0.0 {
                    assert_eq!(
                        health.current,
                        if tick < 290 { 100 } else { 60 },
                        "tick {tick}"
                    );
                    // Pin positions either side of the cottage corner, in world coordinates.
                    if tick == 150 {
                        assert!(
                            (f.walker.body.feet
                                - DVec3::new(
                                    2072.82090536924,
                                    0.020099997643545312,
                                    25.940104817044872
                                ))
                            .length()
                                < 1e-9
                        );
                    }
                    if tick == 200 {
                        assert!(
                            (f.walker.body.feet
                                - DVec3::new(
                                    2074.436186635204,
                                    0.02000000000000009,
                                    28.259840138537378
                                ))
                            .length()
                                < 1e-9
                        );
                    }
                }
            }
        }
        for (h, k, health) in r.sim.world.query::<(&Hostile, &Kind, &Health)>().iter() {
            println!(
                "scripted range={} health={} transitions={:?}",
                k.ranged_range, health.current, h.transitions
            );
            if k.melee_range > 0.0 {
                assert_eq!(health.current, 60);
                assert_eq!(
                    h.transitions
                        .iter()
                        .map(|t| (t.tick.0, t.state))
                        .collect::<Vec<_>>(),
                    [
                        (82, State::Alert),
                        (142, State::Chase),
                        (284, State::Attack),
                        (290, State::Flee),
                        (802, State::Home)
                    ]
                );
                for state in [State::Chase, State::Attack, State::Flee, State::Home] {
                    assert!(
                        h.transitions.iter().any(|t| t.state == state),
                        "missing {state:?}"
                    );
                }
            }
        }
        let player = r.game.player(&r.sim).unwrap();
        let e = r.sim.entity(r.game.player).unwrap();
        assert!(r.sim.world.get::<&Health>(e).unwrap().current < 100);
        assert!(player.walker.body.feet.z > 70.0);
    }
}

#[cfg(test)]
mod slope_tests {
    use super::*;
    use crate::npc::slope;
    use oxel_core::{Action, Tick};

    type Frame = (Walker, Option<oxel_core::anim_state::GroundPose>, f64);

    /// Spawns the encounter on the incline and lets it close in on a still
    /// player, optionally saving and restoring every fighter at `save`.
    fn encounter(save: Option<u64>) -> Vec<Vec<Frame>> {
        let (mut physics, nav) = slope::world();
        let mut sim = Sim::new(17);
        let (_, player) = sim.spawn((Health::new(100),));
        let feet = DVec3::new(16.0, slope::height(22.0), 22.0);
        let hostiles = 1 << crate::Act::Hostiles.index();
        let mut out = Vec::new();
        for tick in 0..360 {
            if save == Some(tick) {
                let keys: Vec<_> = sim
                    .world
                    .query::<(&EntityKey, &Fighter)>()
                    .iter()
                    .map(|(k, _)| *k)
                    .collect();
                for key in keys {
                    let e = sim.entity(key).expect("live fighter");
                    let mut state = oxel_core::save::GameState::default();
                    state
                        .put("fighter", &*sim.world.get::<&Fighter>(e).unwrap())
                        .unwrap();
                    state
                        .put("hostile", &*sim.world.get::<&Hostile>(e).unwrap())
                        .unwrap();
                    *sim.world.get::<&mut Fighter>(e).unwrap() = state.get("fighter").unwrap();
                    *sim.world.get::<&mut Hostile>(e).unwrap() = state.get("hostile").unwrap();
                }
            }
            let input = if tick == 0 {
                InputFrame::new(hostiles, hostiles, [0, 0])
            } else {
                InputFrame::default()
            };
            spawn(&mut sim, &nav, &input, player, feet).unwrap();
            step(&mut sim, &mut physics, (&nav, None), &input, player, feet).unwrap();
            sim.tick = Tick(sim.tick.0 + 1);
            let mut fighters: Vec<_> = sim
                .world
                .query::<(&EntityKey, &Fighter)>()
                .iter()
                .map(|(k, f)| (*k, f.clone()))
                .collect();
            fighters.sort_by_key(|(k, _)| *k);
            out.push(
                fighters
                    .into_iter()
                    .map(|(_, f)| {
                        let error = slope::planted_error(
                            &mut physics,
                            &f.walker,
                            &f.anim,
                            f.ground.as_ref(),
                            tick + 1,
                        );
                        (f.walker, f.ground, error)
                    })
                    .collect(),
            );
        }
        out
    }

    #[test]
    fn hostiles_on_a_slope_keep_planted_soles_and_save_mid_walk() {
        let run = encounter(None);
        let first = &run[1];
        let last = run.last().unwrap();
        assert_eq!(first.len(), 2, "both hostiles spawn on the incline");
        let walked = first
            .iter()
            .zip(last)
            .map(|(a, b)| a.0.body.feet.distance(b.0.body.feet))
            .fold(0.0, f64::max);
        assert!(
            walked > 4.0,
            "a hostile walked across the incline: {walked}"
        );
        assert!(
            run.iter().flatten().filter(|f| f.1.is_some()).count() > 300,
            "hostiles publish ground contacts on the incline"
        );
        let worst = run
            .iter()
            .skip(30)
            .flatten()
            .map(|f| f.2)
            .fold(0.0, f64::max);
        println!("hostile slope planted sole error maximum {worst:.6} m");
        assert!(worst <= 0.03, "planted sole error {worst}");
        let resumed = encounter(Some(120));
        for (tick, (a, b)) in run.iter().zip(&resumed).enumerate() {
            let a: Vec<_> = a.iter().map(|f| (f.0, f.1)).collect();
            let b: Vec<_> = b.iter().map(|f| (f.0, f.1)).collect();
            assert_eq!(a, b, "saved hostile continuation at {tick}");
        }
    }
}
