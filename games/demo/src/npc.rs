//! Scheduled village residents, driven by the same capsule and gaits as the player.
use oxel_asset::SkyData;
use oxel_character::Walker;
use oxel_core::glam::{DQuat, DVec3};
use oxel_core::{AnimState, Clip, EntityKey, Sim, Snapshot, SoundEvent};
use oxel_nav::{Config, Geometry, NavMesh, TileCoord};
use oxel_npc::{Activity, Npc, Schedule};
use oxel_physics::Physics;
use serde::{Deserialize, Serialize};

/// The village's clock, from the first visit on: its solar hour, which
/// both its sky and the residents' routines read. It runs only while the
/// player is at the village, as the yard's clock runs only in the yard.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct VillageClock {
    /// Local solar time in hours, 0 to 24.
    pub hour: f64,
}

impl VillageClock {
    /// The clock at the scene's starting hour.
    pub fn start(sky: &SkyData) -> Self {
        Self { hour: sky.hour }
    }

    /// The clock one tick on: a day lasts `day_minutes` real minutes, and
    /// a zero length stops it.
    pub fn step(self, sky: &SkyData) -> Self {
        let per_second = if sky.day_minutes > 0.0 {
            24.0 / (sky.day_minutes * 60.0)
        } else {
            0.0
        };
        Self {
            hour: (self.hour + per_second * oxel_core::TICK_DT).rem_euclid(24.0),
        }
    }
}

/// A world-space activity or bed location.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Anchor(pub DVec3);

/// The resident's saved movement, animation and footstep phase.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Resident {
    pub walker: Walker,
    pub anim: AnimState,
    /// Published foot contacts, passed back each tick.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ground: Option<oxel_core::anim_state::GroundPose>,
}

/// Probes a scheduled character's foot support after its movement and
/// animation update, for the clip tick its snapshot shows.
pub(crate) fn ground(
    walker: &mut Walker,
    physics: &mut Physics,
    previous: Option<oxel_core::anim_state::GroundPose>,
    anim: &AnimState,
    tick: oxel_core::Tick,
) -> Option<oxel_core::anim_state::GroundPose> {
    walker.probe_animation_ground(
        physics,
        previous,
        crate::sole_markers::SOLES,
        anim,
        oxel_core::Tick(tick.0 + 1),
        1.0,
    )
}

pub fn register(r: &mut oxel_core::Registry) {
    oxel_npc::register(r);
    r.component::<Resident>("Resident")
        .component::<Anchor>("ActivityAnchor");
}

/// The hall work spot and bed, in village coordinates before each
/// resident's offset.
const WORK: DVec3 = DVec3::new(44.0, 0.0, 38.0);
const BED: DVec3 = DVec3::new(54.0, 0.0, 46.0);
/// Each resident's start, and the offset of her anchors and travel point.
const RESIDENTS: [(DVec3, DVec3); 2] = [
    (DVec3::new(42.0, 0.0, 32.0), DVec3::new(-1.0, 0.0, 0.0)),
    (DVec3::new(55.0, 0.0, 36.0), DVec3::new(1.0, 0.0, 0.0)),
];

/// Measures lateness afresh from now: residents stand still while the
/// player is away, so a return mid-route is not late.
pub fn resume(sim: &mut Sim) {
    let tick = sim.tick;
    for npc in sim.world.query_mut::<&mut Npc>() {
        npc.started = tick;
    }
}

pub fn spawn(sim: &mut Sim) -> anyhow::Result<()> {
    let o = DVec3::new(2048.0, 0.0, 0.0);
    // Text recipes use local positions and stable anchor placeholders.
    let routine: Schedule = ron::from_str(include_str!("../data/daily.ron"))?;
    // Each resident has her own work spot, bed and travel point, side by
    // side, so two residents never stand in one place.
    for (start, offset) in RESIDENTS {
        let base = o + offset;
        let (_, work) = sim.spawn((Anchor(base + WORK),));
        let (_, bed) = sim.spawn((Anchor(base + BED),));
        let mut schedule = routine.clone();
        for slot in &mut schedule.slots {
            match &mut slot.activity {
                Activity::Work(key) => *key = work,
                Activity::Sleep(key) => *key = bed,
                Activity::TravelTo(p) => *p += base,
                Activity::Wander(_) => {}
            }
        }
        schedule.validate().map_err(anyhow::Error::msg)?;
        sim.spawn((
            schedule,
            Npc::default(),
            Resident {
                walker: Walker::new(crate::BODY, o + start, 0.0, 0.0, 100.0),
                anim: AnimState::new(Clip::new(
                    crate::gait_anim(oxel_character::Gait::Idle),
                    sim.tick,
                )),
                ground: None,
            },
        ));
    }
    Ok(())
}

/// Bake the actual placed geometry, so routes use the same walls and halls
/// as collision. Closed leaves split the mesh; dynamic links join their sides.
pub fn navigation(sim: &Sim) -> anyhow::Result<NavMesh> {
    navigation_from(sim, &crate::ASSETS)
}

/// [`navigation`] over `assets`: each prop at its base shape, before any
/// displacement, as its colliders are, so a material's look never moves a
/// route.
fn navigation_from(sim: &Sim, assets: &oxel_asset::AssetSet) -> anyhow::Result<NavMesh> {
    navigation_with_envelope(sim, assets, None)
}

pub(crate) fn creature_navigation(sim: &Sim) -> anyhow::Result<NavMesh> {
    navigation_with_envelope(
        sim,
        &crate::ASSETS,
        crate::creatures::yard_wolf(DVec3::ZERO, 0.0).and_then(|w| w.creature),
    )
}

fn navigation_with_envelope(
    sim: &Sim,
    assets: &oxel_asset::AssetSet,
    envelope: Option<oxel_physics::CreatureEnvelope>,
) -> anyhow::Result<NavMesh> {
    // Resolve the cottage's 5 cm floor separately from its underside.
    let cfg = Config {
        cell_height: 0.025,
        radius: 0.35,
        height: 1.8,
        min_height: -2.0,
        max_height: 12.0,
        ..Config::default()
    };
    let cfg = envelope.map_or_else(
        || cfg.clone(),
        |e| {
            let c = e.clearance();
            cfg.for_creature(c.radius, c.height)
        },
    );
    let mut geom = Geometry::new();
    let mut q = sim.world.query::<(&EntityKey, &crate::Prop)>();
    let mut props: Vec<_> = q.iter().collect();
    props.sort_by_key(|(k, _)| **k);
    for (_, prop) in props {
        if !(2040.0..2120.0).contains(&prop.pos.x) {
            continue;
        }
        if let Some(mesh) = assets.models[prop.model.0 as usize].base_mesh() {
            for tri in mesh.indices.as_chunks::<3>().0 {
                let p = tri.map(|i| {
                    prop.pos
                        + prop.rot
                            * DVec3::from_array(mesh.vertices[i as usize].pos.map(f64::from))
                            * f64::from(prop.scale)
                });
                geom.add_triangle(p[0], p[1], p[2], oxel_nav::Area::WALK);
            }
        }
    }
    let doors = doors(sim);
    for (_, door) in &doors {
        let rot = door.closed_rotation();
        let p = |x, y, z| door.hinge.pos + rot * DVec3::new(x, y, z);
        let w = door.leaf.x;
        let h = door.leaf.y;
        let t = door.leaf.z / 2.0;
        let v = [
            p(0.0, 0.0, -t),
            p(w, 0.0, -t),
            p(w, h, -t),
            p(0.0, h, -t),
            p(0.0, 0.0, t),
            p(w, 0.0, t),
            p(w, h, t),
            p(0.0, h, t),
        ];
        geom.add_mesh(
            &v,
            &[
                [0, 2, 1],
                [0, 3, 2],
                [4, 5, 6],
                [4, 6, 7],
                [0, 1, 5],
                [0, 5, 4],
                [3, 7, 6],
                [3, 6, 2],
                [0, 4, 7],
                [0, 7, 3],
                [1, 2, 6],
                [1, 6, 5],
            ],
            oxel_nav::Area::WALK,
        );
    }
    let mut nav = NavMesh::new(&cfg);
    nav.add_tile(oxel_nav::build_tile(
        &geom.tile_input(TileCoord::new(32, 0), &cfg),
        &cfg,
    )?);
    for (index, (_, door)) in doors.iter().enumerate() {
        nav.add_link(oxel_nav::OffMeshLink::through_door(
            door,
            u32::try_from(index)?,
        ));
        nav.sync_door(index, door);
    }
    Ok(nav)
}

fn doors(sim: &Sim) -> Vec<(EntityKey, oxel_world::Door)> {
    let mut doors: Vec<_> = sim
        .world
        .query::<(&EntityKey, &oxel_world::Door)>()
        .iter()
        .map(|(key, door)| (*key, *door))
        .collect();
    doors.sort_by_key(|(key, _)| *key);
    doors
}

fn target(sim: &Sim, activity: &Activity) -> Option<DVec3> {
    match activity {
        Activity::TravelTo(p) => Some(*p),
        Activity::Work(k) | Activity::Sleep(k) => sim
            .entity(*k)
            .and_then(|e| sim.world.get::<&Anchor>(e).ok().map(|a| a.0)),
        Activity::Wander(_) => None,
    }
}

pub fn step(
    sim: &mut Sim,
    physics: &mut Physics,
    nav: &mut NavMesh,
    hour: f64,
    player: DVec3,
    sounds: &mut Vec<SoundEvent>,
) -> anyhow::Result<()> {
    let doors: Vec<_> = doors(sim).into_iter().map(|(_, d)| d).collect();
    for (index, door) in doors.iter().enumerate() {
        nav.sync_door(index, door);
    }
    let keys: Vec<_> = sim
        .keys()
        .filter(|k| {
            sim.entity(*k)
                .is_some_and(|e| sim.world.satisfies::<&Npc>(e))
        })
        .collect();
    for key in &keys {
        let e = sim.entity(*key).expect("collected live resident");
        let mut npc = (*sim.world.get::<&Npc>(e)?).clone();
        let mut resident = (*sim.world.get::<&Resident>(e)?).clone();
        let schedule = (*sim.world.get::<&Schedule>(e)?).clone();
        let mut blockers = vec![oxel_npc::movement::Blocker {
            feet: player,
            capsule: crate::BODY,
        }];
        for other in keys.iter().filter(|other| *other != key) {
            let body = sim
                .world
                .get::<&Resident>(sim.entity(*other).expect("live resident"))?
                .walker
                .body;
            blockers.push(oxel_npc::movement::Blocker {
                feet: body.feet,
                capsule: body.capsule,
            });
        }
        let destination = schedule
            .at(hour)
            .and_then(|slot| target(sim, &schedule.slots[slot].activity));
        let keyed: Vec<_> = self::doors(sim)
            .into_iter()
            .enumerate()
            .map(|(link, (key, door))| oxel_npc::movement::KeyedDoor { key, link, door })
            .collect();
        let doors: Vec<_> = keyed.iter().map(|d| d.door).collect();
        for d in &keyed {
            nav.sync_door(d.link, &d.door);
        }
        let (footstep, action) = oxel_npc::movement::step_with_doors(
            &mut npc,
            &mut resident.walker,
            &mut resident.anim,
            &schedule,
            &mut sim.rng,
            physics,
            nav,
            &oxel_npc::movement::Context {
                tick: sim.tick,
                hour,
                player,
                blockers: &blockers,
                doors: &doors,
            },
            &oxel_npc::movement::Tuning::default(),
            &keyed,
            |_| destination,
            crate::gait_anim,
        );
        resident.ground = ground(
            &mut resident.walker,
            physics,
            resident.ground,
            &resident.anim,
            sim.tick,
        );
        if let Some(key) = action {
            let entity = sim.entity(key).expect("door snapshot names a live door");
            sim.world.get::<&mut oxel_world::Door>(entity)?.toggle();
        }
        if footstep {
            sounds.push(SoundEvent::at(
                crate::sound::STEP,
                resident.walker.body.feet,
            ));
        }
        *sim.world.get::<&mut Npc>(e)? = npc;
        *sim.world.get::<&mut Resident>(e)? = resident;
    }
    Ok(())
}

pub fn extract(sim: &Sim, out: &mut Snapshot) {
    for (key, r) in sim.world.query::<(&EntityKey, &Resident)>().iter() {
        out.instances.push(oxel_core::Instance {
            key: *key,
            model: oxel_asset::ModelId(0),
            pos: r.walker.body.feet,
            rot: DQuat::from_rotation_y(r.walker.facing),
            scale: 1.0,
            flags: oxel_core::InstanceFlags::CASTS_SHADOW,
            fade: 0,
            skinned: Some(
                oxel_core::Skinned::new(crate::assets::body::WOMAN, r.anim).with_ground(r.ground),
            ),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxel_core::{Action, InputFrame, SimRunner};

    fn village() -> SimRunner<crate::Demo> {
        let mut r = SimRunner::<crate::Demo>::new(17).expect("demo");
        let visit = 1 << crate::Act::Visit.index();
        r.step(&InputFrame::new(visit, visit, [0, 0]))
            .expect("visit");
        r
    }
    /// Displacement is render only: the village navmesh is the same with
    /// every material's displacement turned off, though the village's props
    /// are drawn displaced.
    #[test]
    fn displacement_never_moves_the_village_navmesh() {
        let flat: Vec<(String, String)> = crate::assets::SOURCES
            .iter()
            .map(|&(name, text)| {
                if !(name.starts_with("material/") && text.contains("height:")) {
                    return (name.to_string(), text.to_string());
                }
                let mut lines: Vec<&str> = text
                    .lines()
                    .filter(|l| !l.trim_start().starts_with("displace:"))
                    .collect();
                let at = lines
                    .iter()
                    .position(|l| l.trim_start().starts_with("height:"))
                    .expect("a height map's material names it on a line of its own");
                lines.insert(at + 1, "    displace: 0.0,");
                (name.to_string(), lines.join("\n"))
            })
            .collect();
        let sources: Vec<(&str, &str)> =
            flat.iter().map(|(n, t)| (n.as_str(), t.as_str())).collect();
        let flat = oxel_asset::AssetSet::build_with(&sources, crate::assets::BINARIES)
            .expect("the demo assets build without displacement");
        let r = village();
        let drawn_differently = r
            .sim
            .world
            .query::<&crate::Prop>()
            .iter()
            .filter(|p| (2040.0..2120.0).contains(&p.pos.x))
            .any(|p| {
                let m = p.model.0 as usize;
                crate::ASSETS.models[m].lods[0].mesh != flat.models[m].lods[0].mesh
            });
        assert!(drawn_differently, "some village prop is drawn displaced");
        let displaced = navigation_from(&r.sim, &crate::ASSETS).expect("navmesh");
        let base = navigation_from(&r.sim, &flat).expect("navmesh");
        assert_eq!(format!("{displaced:?}"), format!("{base:?}"));
    }
}
