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
}
pub(crate) fn register(r: &mut Registry) {
    oxel_core::hostile::register(r);
    r.component::<Fighter>("Fighter");
}

/// Rebuild derived hit geometry before any combat queries, including after a load.
pub(crate) fn place_capsules(sim: &Sim, physics: &mut Physics) {
    for (key, f) in sim.world.query::<(&EntityKey, &Fighter)>().iter() {
        f.walker.body.place_hit_capsule(physics, *key);
    }
}

pub(crate) fn step(
    sim: &mut Sim,
    physics: &mut Physics,
    nav: &NavMesh,
    input: &InputFrame<crate::Act>,
    player: EntityKey,
    feet: DVec3,
) -> anyhow::Result<()> {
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
                },
            ));
        }
        if let Some(e) = sim.entity(player) {
            sim.world.insert_one(e, Health::new(100))?;
        }
    }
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
        f.walker.body.place_hit_capsule(physics, *key);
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
                    capsule: crate::BODY,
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
            &Tuning::default(),
            crate::gait_anim,
        );
        if let Some(attack) = intent.attack
            && f.swing.is_none()
        {
            let aim = feet + DVec3::Y - (f.walker.body.feet + DVec3::Y);
            f.walker.facing = oxel_core::libm::atan2(-aim.x, -aim.z);
            match attack {
                Attack::Melee(target) => {
                    f.swing = Some(Swing::new(crate::SWING_TIMING, crate::SWING_ARC));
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
        f.walker.body.place_hit_capsule(physics, key);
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
            pos: f.walker.body.feet,
            rot: DQuat::from_rotation_y(f.walker.facing),
            scale: 1.0,
            flags: oxel_core::InstanceFlags::CASTS_SHADOW,
            fade: 0,
            skinned: Some(oxel_core::Skinned {
                ground: None,
                body: crate::assets::body::WOMAN,
                anim: f.anim,
                garments: None,
            }),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxel_core::{Action, SimRunner};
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
                r.game.navigation.as_ref().unwrap(),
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
                r.game.navigation.as_ref().unwrap(),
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
