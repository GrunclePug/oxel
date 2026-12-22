//! Opt-in village encounter, preserving the ordinary demo's recorded tours.
use oxel_character::Walker;
use oxel_combat::{Damages, Health, Payload, Projectile, Swing};
use oxel_core::glam::{DQuat, DVec3};
use oxel_core::{AnimState, Clip, Dump, DumpError, EntityKey, InputFrame, Registry, Sim, Snapshot};
use oxel_nav::NavMesh;
use oxel_npc::Npc;
use oxel_npc::hostile::{Attack, Hostile, Kind, MeleeSlots, Noise, State, View};
use oxel_npc::movement::{Blocker, Context, Tuning, move_to};
use oxel_physics::{HitFilter, Physics};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Fighter {
    walker: Walker,
    anim: AnimState,
    route: Npc,
    swing: Option<Swing>,
    attack_target: Option<EntityKey>,
    noises: Vec<Noise>,
    /// Published foot contacts, passed back each tick.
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
    oxel_npc::hostile::register(r);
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
                    crate::creatures::clips(oxel_character::Gait::Idle),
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
                        crate::gait_anim(oxel_character::Gait::Idle),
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
                    gaits: oxel_character::Gaits {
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
}
