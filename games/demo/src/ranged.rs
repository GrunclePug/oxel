//! Opt-in archery test: hold B to draw and release to fire.

use crate::{Act, assets};
use oxel_core::glam::{DQuat, DVec3};
use oxel_core::{
    CameraState, Damages, Dump, DumpError, EntityKey, Health, InputFrame, Instance, InstanceFlags,
    Registry, Sim, Snapshot,
};
use oxel_physics::{
    Capsule, Draw, Payload, Physics, Projectile, dump_projectiles, step_projectiles,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Bow {
    draw: Draw,
    drawing: bool,
    damages: Damages,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
struct Dummy {
    feet: DVec3,
}

pub(crate) fn register(registry: &mut Registry) {
    oxel_physics::register(registry);
    registry.component::<Bow>("Bow").component::<Dummy>("Dummy");
}

pub(crate) fn step(
    sim: &mut Sim,
    physics: &mut Physics,
    input: &InputFrame<Act>,
    camera: CameraState,
    source: EntityKey,
) {
    let bow_key = sim
        .world
        .query::<(&EntityKey, &Bow)>()
        .iter()
        .next()
        .map(|(key, _)| *key);
    let bow_key = match bow_key {
        Some(key) => key,
        None if input.held(Act::Bow) => {
            sim.spawn((
                Dummy {
                    feet: DVec3::new(10.0, 0.0, 15.0),
                },
                Health::new(100),
            ));
            sim.spawn((Bow {
                draw: Draw::new(60, 12.0, 45.0),
                drawing: false,
                damages: Damages::new(),
            },))
                .1
        }
        None => {
            let mut damages = Damages::new();
            step_projectiles(sim, physics, &mut damages);
            apply_arrow_damage(sim, &mut damages);
            return;
        }
    };
    for (key, dummy) in sim.world.query::<(&EntityKey, &Dummy)>().iter() {
        physics.set_hit_capsule(
            *key,
            Capsule {
                radius: 0.3,
                height: 1.8,
            },
            dummy.feet,
        );
    }
    let entity = sim.entity(bow_key).expect("bow exists");
    let launch = {
        let mut bow = sim.world.get::<&mut Bow>(entity).expect("bow component");
        if input.held(Act::Bow) {
            bow.draw.hold();
            bow.drawing = true;
            None
        } else if bow.drawing {
            bow.drawing = false;
            let aim = DQuat::from_rotation_y(camera.yaw) * DQuat::from_rotation_x(camera.pitch);
            Some(
                bow.draw
                    .release(camera.pos, aim, DVec3::new(0.0, -0.1, -0.4)),
            )
        } else {
            None
        }
    };
    if let Some((position, velocity)) = launch {
        let mut arrow = Projectile::new(position, velocity, 600, Payload { amount: 25, tag: 1 });
        arrow.source = Some(source);
        sim.spawn((arrow,));
    }
    let mut damages = std::mem::take(
        &mut sim
            .world
            .get::<&mut Bow>(entity)
            .expect("bow component")
            .damages,
    );
    step_projectiles(sim, physics, &mut damages);
    apply_arrow_damage(sim, &mut damages);
    sim.world
        .get::<&mut Bow>(entity)
        .expect("bow component")
        .damages = damages;
}

fn apply_arrow_damage(sim: &mut Sim, damages: &mut Damages) {
    // Arrow impacts still stop on allies, but allied impacts deal no damage.
    let mut filtered = Damages::new();
    for hit in damages.pending() {
        let hostile = |key| {
            sim.entity(key)
                .is_some_and(|e| sim.world.satisfies::<&oxel_core::hostile::Hostile>(e))
        };
        if !(hostile(hit.target) && hit.source.is_some_and(hostile)) {
            filtered.push(hit.target, hit.source, hit.amount);
        }
    }
    filtered.apply(sim);
    *damages = filtered;
}

pub(crate) fn extract(sim: &Sim, out: &mut Snapshot, first_person: bool) {
    for (key, arrow) in sim.world.query::<(&EntityKey, &Projectile)>().iter() {
        out.instances.push(instance(
            *key,
            assets::model::ARROW,
            arrow.position,
            arrow.orientation,
        ));
    }
    for (key, dummy) in sim.world.query::<(&EntityKey, &Dummy)>().iter() {
        out.instances.push(instance(
            *key,
            assets::model::TARGET_DUMMY,
            dummy.feet,
            DQuat::IDENTITY,
        ));
    }
    if !first_person {
        return;
    }
    for (key, _) in sim.world.query::<(&EntityKey, &Bow)>().iter() {
        out.viewmodel.push(instance(
            *key,
            assets::model::BOW,
            DVec3::new(0.3, -0.3, -0.6),
            DQuat::IDENTITY,
        ));
    }
}

fn instance(key: EntityKey, model: oxel_asset::ModelId, pos: DVec3, rot: DQuat) -> Instance {
    Instance {
        key,
        model,
        pos,
        rot,
        scale: 1.0,
        flags: InstanceFlags::CASTS_SHADOW,
        fade: 0,
        skinned: None,
    }
}

pub(crate) fn dump(sim: &Sim, out: &mut Dump) -> Result<(), DumpError> {
    dump_projectiles(sim, out)?;
    out.component::<Bow>(sim, "Bow")?;
    out.component::<Dummy>(sim, "Dummy")?;
    out.component::<Health>(sim, "Health")
}

#[cfg(test)]
mod hostile_arrow_tests {
    use super::*;
    use oxel_core::{SimRunner, hostile::Hostile};

    #[test]
    fn hostile_arrows_spare_allies_but_player_arrows_hurt_them() {
        let mut r = SimRunner::<crate::Demo>::new(17).unwrap();
        let (_, ally) = r.sim.spawn((Hostile::new(DVec3::ZERO), Health::new(100)));
        let (_, archer) = r.sim.spawn((Hostile::new(DVec3::ZERO),));
        let mut damages = Damages::new();
        damages.push(ally, Some(archer), 10);
        apply_arrow_damage(&mut r.sim, &mut damages);
        let e = r.sim.entity(ally).unwrap();
        assert_eq!(r.sim.world.get::<&Health>(e).unwrap().current, 100);
        damages.push(ally, Some(r.game.player), 40);
        apply_arrow_damage(&mut r.sim, &mut damages);
        assert_eq!(r.sim.world.get::<&Health>(e).unwrap().current, 60);
    }
}
