//! Scheduled village residents, driven by the same capsule and gaits as the player.
use oxel_asset::SkyData;
use oxel_core::glam::{DQuat, DVec3};
use oxel_core::{Activity, AnimState, Clip, EntityKey, Npc, Schedule, Sim, Snapshot, SoundEvent};
use oxel_nav::{Config, Geometry, NavMesh, TileCoord};
use oxel_physics::{Physics, Walker};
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
}

pub fn register(r: &mut oxel_core::Registry) {
    oxel_core::npc::register(r);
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
                    crate::gait_anim(oxel_physics::Gait::Idle),
                    sim.tick,
                )),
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
    // Resolve the cottage's 5 cm floor separately from its underside.
    let cfg = Config {
        cell_height: 0.025,
        radius: 0.35,
        height: 1.8,
        min_height: -2.0,
        max_height: 12.0,
        ..Config::default()
    };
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

fn doors(sim: &Sim) -> Vec<(EntityKey, oxel_core::Door)> {
    let mut doors: Vec<_> = sim
        .world
        .query::<(&EntityKey, &oxel_core::Door)>()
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
        let mut blockers = vec![oxel_nav::npc::Blocker {
            feet: player,
            capsule: crate::BODY,
        }];
        for other in keys.iter().filter(|other| *other != key) {
            let body = sim
                .world
                .get::<&Resident>(sim.entity(*other).expect("live resident"))?
                .walker
                .body;
            blockers.push(oxel_nav::npc::Blocker {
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
            .map(|(link, (key, door))| oxel_nav::npc::KeyedDoor { key, link, door })
            .collect();
        let doors: Vec<_> = keyed.iter().map(|d| d.door).collect();
        for d in &keyed {
            nav.sync_door(d.link, &d.door);
        }
        let (footstep, action) = oxel_nav::npc::step_with_doors(
            &mut npc,
            &mut resident.walker,
            &mut resident.anim,
            &schedule,
            &mut sim.rng,
            physics,
            nav,
            &oxel_nav::npc::Context {
                tick: sim.tick,
                hour,
                player,
                blockers: &blockers,
                doors: &doors,
            },
            &oxel_nav::npc::Tuning::default(),
            &keyed,
            |_| destination,
            crate::gait_anim,
        );
        if let Some(key) = action {
            let entity = sim.entity(key).expect("door snapshot names a live door");
            sim.world.get::<&mut oxel_core::Door>(entity)?.toggle();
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
            skinned: Some(oxel_core::Skinned {
                ground: None,
                body: crate::assets::body::WOMAN,
                anim: r.anim,
                garments: None,
            }),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxel_core::{Action, InputFrame, NpcState, SimRunner, Tick};
    use oxel_nav::Filter;

    #[test]
    fn permitted_cottage_resident_opens_enters_closes_and_replays() {
        let mut r = village();
        let door_key = doors(&r.sim)[0].0;
        let key = r
            .sim
            .keys()
            .find(|k| {
                r.sim
                    .entity(*k)
                    .is_some_and(|e| r.sim.world.satisfies::<&Npc>(e))
            })
            .unwrap();
        let e = r.sim.entity(key).unwrap();
        let routine: Schedule = ron::from_str(include_str!("../data/npc-door.ron")).unwrap();
        r.sim.world.insert_one(e, routine).unwrap();
        r.sim.world.get::<&mut Resident>(e).unwrap().walker =
            Walker::new(crate::BODY, DVec3::new(2078.0, 0.0, 30.0), 0.0, 0.0, 100.0);
        let mut npc = Npc::default();
        npc.door_keys.insert(door_key);
        npc.close_doors = true;
        *r.sim.world.get::<&mut Npc>(e).unwrap() = npc;
        let mut loaded = None;
        let mut phases = [false; 3];
        for _ in 0..900 {
            r.step(&InputFrame::default()).unwrap();
            if let Some(other) = &mut loaded {
                let other: &mut SimRunner<crate::Demo> = other;
                other.step(&InputFrame::default()).unwrap();
                assert_eq!(r.dump().unwrap(), other.dump().unwrap());
            }
            let state = r.sim.world.get::<&Npc>(e).unwrap().clone();
            let door = doors(&r.sim)[0].1;
            let phase = if door.state == oxel_core::DoorState::Closing {
                Some(2)
            } else if door.state == oxel_core::DoorState::Opening {
                Some(1)
            } else if state
                .door_progress
                .as_ref()
                .is_some_and(|p| !p.crossing && !p.opened)
            {
                Some(0)
            } else {
                None
            };
            if let Some(i) = phase
                && !phases[i]
            {
                if i == 1 {
                    let feet = r.sim.world.get::<&Resident>(e).unwrap().walker.body.feet;
                    assert_eq!(
                        feet.to_array(),
                        [2077.999999999999, 0.0036999999500134384, 27.973333333317505]
                    );
                    #[cfg(feature = "client")]
                    {
                        use oxel_render::{
                            AdapterChoice, Gpu, RenderConfig, Renderer, Tolerance, check_golden,
                        };
                        let mut snapshot = r.curr().clone();
                        snapshot.viewmodel.clear();
                        snapshot.camera = crate::walk::look_at(
                            DVec3::new(2083.0, 3.5, 32.0),
                            DVec3::new(2078.0, 1.0, 26.0),
                        );
                        let gpu = Gpu::new(&AdapterChoice::Software).unwrap();
                        let mut renderer =
                            Renderer::new(&gpu, RenderConfig::default(), &crate::ASSETS).unwrap();
                        renderer.render(&gpu, &snapshot, &snapshot, 1.0);
                        let image = renderer.capture(&gpu).unwrap();
                        let golden = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                            .join("tests/golden/npc-door.png");
                        check_golden(&golden, &image, Tolerance::default()).unwrap();
                    }
                }
                phases[i] = true;
                loaded = Some(SimRunner::<crate::Demo>::load(&r.save().unwrap()).unwrap());
                assert_eq!(r.dump().unwrap(), loaded.as_ref().unwrap().dump().unwrap());
            }
        }
        assert_eq!(phases, [true; 3]);
        assert_eq!(doors(&r.sim)[0].1.state, oxel_core::DoorState::Closed);
        let feet = r.sim.world.get::<&Resident>(e).unwrap().walker.body.feet;
        assert!(
            feet.distance(DVec3::new(2078.0, 0.05, 22.0)) < 0.2,
            "{feet:?}"
        );
    }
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
    #[test]
    fn recorded_resident_positions() {
        let mut r = village();
        for _ in 0..90 {
            r.step(&InputFrame::default()).unwrap();
        }
        let positions: Vec<_> = r
            .sim
            .keys()
            .filter_map(|k| {
                let e = r.sim.entity(k)?;
                r.sim
                    .world
                    .get::<&Resident>(e)
                    .ok()
                    .map(|r| r.walker.body.feet.to_array())
            })
            .collect();
        // Captured from the demo controller before moving it into oxel-nav.
        assert_eq!(
            positions,
            vec![
                [2090.7673801107394, 0.004199999755473277, 34.302137892675916],
                [2100.5792177354892, 0.00400008873549605, 35.83110863452125],
            ]
        );
    }
    #[cfg(feature = "client")]
    #[test]
    fn scheduled_residents_match_golden() {
        use oxel_render::{AdapterChoice, Gpu, RenderConfig, Renderer, Tolerance, check_golden};
        let mut r = village();
        for _ in 0..90 {
            r.step(&InputFrame::default()).unwrap();
        }
        let mut snapshot = r.curr().clone();
        snapshot.viewmodel.clear();
        snapshot.camera =
            crate::walk::look_at(DVec3::new(2096.0, 6.0, 26.0), DVec3::new(2094.0, 0.8, 39.0));
        let gpu = Gpu::new(&AdapterChoice::Software).unwrap();
        let mut renderer = Renderer::new(&gpu, RenderConfig::default(), &crate::ASSETS).unwrap();
        renderer.render(&gpu, &snapshot, &snapshot, 1.0);
        let image = renderer.capture(&gpu).unwrap();
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/npc-work.png");
        check_golden(&path, &image, Tolerance::default()).unwrap();
    }
    #[test]
    fn residents_reach_work_and_save_mid_walk_replays_exactly() {
        let mut a = village();
        let mut b = village();
        for _ in 0..90 {
            a.step(&InputFrame::default()).unwrap();
            b.step(&InputFrame::default()).unwrap();
        }
        assert_eq!(a.dump().unwrap(), b.dump().unwrap());
        let moving: Vec<_> = a
            .sim
            .world
            .query::<(&Npc, &Resident)>()
            .iter()
            .map(|(n, r)| (n.clone(), r.clone()))
            .collect();
        assert_eq!(moving.len(), 2);
        assert!(
            moving.iter().all(|(n, r)| n.state == NpcState::Navigating
                && r.walker.gait == oxel_physics::Gait::Walk
                && r.anim.current.anim == crate::gait_anim(r.walker.gait)),
            "{moving:?}"
        );
        let mut loaded = SimRunner::<crate::Demo>::load(&a.save().unwrap()).unwrap();
        assert_eq!(a.dump().unwrap(), loaded.dump().unwrap());
        for _ in 0..1200 {
            a.step(&InputFrame::default()).unwrap();
            loaded.step(&InputFrame::default()).unwrap();
            assert_eq!(a.dump().unwrap(), loaded.dump().unwrap());
        }
        let mut feet = Vec::new();
        for (n, r) in a.sim.world.query::<(&Npc, &Resident)>().iter() {
            assert_eq!(n.state, NpcState::Interacting, "{n:?} {r:?}");
            assert!(r.walker.body.feet.distance(n.destination.unwrap()) < 0.25);
            feet.push(r.walker.body.feet);
        }
        // Each at her own spot: two capsules apart, not inside each other.
        assert!(
            feet[0].distance(feet[1]) >= 2.0 * crate::BODY.radius,
            "{feet:?}"
        );
    }

    /// Sets the village clock, as if it had run to `hour`.
    fn set_hour(r: &mut SimRunner<crate::Demo>, hour: f64) {
        r.game.village_clock = Some(VillageClock { hour });
    }

    #[test]
    fn residents_reach_their_own_beds_and_travel_points() {
        let mut r = village();
        // Sleep at 21:00, then the morning travel at 06:00.
        for (hour, slot) in [(21.0, 4), (6.0, 1)] {
            set_hour(&mut r, hour);
            for _ in 0..1800 {
                r.step(&InputFrame::default()).unwrap();
            }
            let mut feet = Vec::new();
            for (n, res) in r.sim.world.query::<(&Npc, &Resident)>().iter() {
                assert_eq!(n.slot, Some(slot), "{n:?}");
                let goal = n.destination.unwrap();
                assert!(
                    res.walker.body.feet.distance(goal) < 0.25,
                    "{hour}: {:?} not at {goal:?}",
                    res.walker.body.feet
                );
                feet.push(res.walker.body.feet);
            }
            assert!(feet[0].distance(feet[1]) >= 2.0 * crate::BODY.radius);
        }
    }

    #[test]
    fn village_clock_follows_the_scene_and_stands_still_away() {
        let mut r = village();
        // The scene's 15:30 start and 24-minute day: an hour per minute.
        let start = r.game.village_clock.unwrap().hour;
        assert!((start - 15.5).abs() < 1e-3, "{start}");
        for _ in 0..3600 {
            r.step(&InputFrame::default()).unwrap();
        }
        let hour = r.game.village_clock.unwrap().hour;
        assert!((hour - 16.5).abs() < 1e-3, "{hour}");
        // Away in the gallery the village clock and residents stand still,
        // and a return mid-route measures lateness afresh.
        let visit = 1 << crate::Act::Visit.index();
        r.step(&InputFrame::new(visit, visit, [0, 0])).unwrap();
        let away = r.game.village_clock.unwrap().hour;
        for _ in 0..900 {
            r.step(&InputFrame::default()).unwrap();
        }
        assert_eq!(r.game.village_clock.unwrap().hour, away);
        r.step(&InputFrame::new(visit, visit, [0, 0])).unwrap();
        for npc in r.sim.world.query::<&Npc>().iter() {
            assert!(r.sim.tick.0 - npc.started.0 <= 1, "{npc:?}");
        }
        assert!(r.dump().unwrap().contains("VillageClock"));
    }
    #[test]
    fn awareness_pauses_path_then_resumes_and_lateness_selects_run() {
        let mut r = village();
        let key = r
            .sim
            .world
            .query::<(&EntityKey, &Npc)>()
            .iter()
            .next()
            .unwrap()
            .0
            .to_owned();
        let e = r.sim.entity(key).unwrap();
        let resident = (*r.sim.world.get::<&Resident>(e).unwrap()).clone();
        let feet = resident.walker.body.feet;
        let forward = DVec3::new(
            -oxel_core::libm::sin(resident.walker.facing),
            0.0,
            -oxel_core::libm::cos(resident.walker.facing),
        );
        let nav = r.game.navigation.as_mut().unwrap();
        let mut sounds = Vec::new();
        step(
            &mut r.sim,
            &mut r.game.physics,
            nav,
            15.5,
            feet + forward,
            &mut sounds,
        )
        .unwrap();
        assert_eq!(r.sim.world.get::<&Npc>(e).unwrap().state, NpcState::Alarmed);
        assert!(
            r.sim
                .world
                .get::<&Resident>(e)
                .unwrap()
                .walker
                .body
                .feet
                .distance(feet)
                < 0.02
        );
        r.sim.tick = Tick(700);
        step(
            &mut r.sim,
            &mut r.game.physics,
            nav,
            15.5,
            DVec3::ZERO,
            &mut sounds,
        )
        .unwrap();
        assert_eq!(
            r.sim.world.get::<&Npc>(e).unwrap().state,
            NpcState::Navigating
        );
        let body = r.sim.world.get::<&Resident>(e).unwrap();
        assert_eq!(body.walker.gait, oxel_physics::Gait::Run);
        assert_eq!(body.anim.fade, 8);
        drop(body);
        step(
            &mut r.sim,
            &mut r.game.physics,
            nav,
            21.0,
            DVec3::ZERO,
            &mut sounds,
        )
        .unwrap();
        assert_eq!(r.sim.world.get::<&Npc>(e).unwrap().slot, Some(4));
    }

    #[test]
    fn clock_drives_all_activities_and_wander_save() {
        let mut r = village();
        for (hour, slot) in [(17.0, 3), (21.0, 4), (0.0, 0), (6.0, 1), (8.0, 2)] {
            // The clock steps before residents, so each hour is just past
            // its boundary when the routine is evaluated.
            set_hour(&mut r, hour);
            r.step(&InputFrame::default()).unwrap();
            for npc in r.sim.world.query::<&Npc>().iter() {
                assert_eq!(npc.slot, Some(slot));
                if slot == 3 {
                    assert!(npc.destination.unwrap().distance(npc.wander_origin) <= 5.0);
                }
            }
            let loaded = SimRunner::<crate::Demo>::load(&r.save().unwrap()).unwrap();
            assert_eq!(r.dump().unwrap(), loaded.dump().unwrap());
        }
    }

    #[test]
    fn routes_around_cottage_corners() {
        let mut r = village();
        let key = *r
            .sim
            .world
            .query::<(&EntityKey, &Npc)>()
            .iter()
            .next()
            .unwrap()
            .0;
        let e = r.sim.entity(key).unwrap();
        let start = DVec3::new(2072.0, 0.0, 23.0);
        let destination = DVec3::new(2084.0, 0.0, 23.0);
        r.sim
            .world
            .insert_one(
                e,
                Schedule {
                    slots: vec![oxel_core::Slot {
                        hour: 0.0,
                        activity: Activity::TravelTo(destination),
                    }],
                },
            )
            .unwrap();
        r.sim.world.get::<&mut Resident>(e).unwrap().walker =
            Walker::new(crate::BODY, start, 0.0, 0.0, 100.0);
        *r.sim.world.get::<&mut Npc>(e).unwrap() = Npc::default();
        let nav = r.game.navigation.as_mut().unwrap();
        let route = nav.path(start, destination, &Filter::walking()).unwrap();
        assert!(route.corridor.complete);
        assert!(route.waypoints.len() > 2, "must turn around the cottage");
        for _ in 0..1200 {
            step(
                &mut r.sim,
                &mut r.game.physics,
                nav,
                15.5,
                DVec3::ZERO,
                &mut Vec::new(),
            )
            .unwrap();
            r.sim.tick.0 += 1;
        }
        assert!(
            r.sim
                .world
                .get::<&Resident>(e)
                .unwrap()
                .walker
                .body
                .feet
                .distance(destination)
                < 0.25
        );
    }

    #[test]
    fn footsteps_follow_walk_and_run_clip_phases() {
        for (tick, gait, half_cycle) in [
            (1, oxel_physics::Gait::Walk, 24),
            (700, oxel_physics::Gait::Run, 20),
        ] {
            let mut r = village();
            r.sim.tick = Tick(tick);
            let nav = r.game.navigation.as_mut().unwrap();
            let mut count = 0;
            for _ in 0..50 {
                let mut sounds = Vec::new();
                step(
                    &mut r.sim,
                    &mut r.game.physics,
                    nav,
                    15.5,
                    DVec3::ZERO,
                    &mut sounds,
                )
                .unwrap();
                for event in &sounds {
                    let resident = r
                        .sim
                        .world
                        .query::<&Resident>()
                        .iter()
                        .find(|resident| resident.walker.body.feet == event.pos.unwrap())
                        .unwrap()
                        .clone();
                    assert_eq!(resident.walker.gait, gait);
                    let elapsed = r.sim.tick.0 + 1 - resident.anim.current.start.0;
                    assert!(elapsed > 0);
                    assert_eq!(elapsed % half_cycle, 0);
                    count += 1;
                }
                r.sim.tick.0 += 1;
            }
            assert!(count >= 2, "both gaits must emit footsteps");
        }
    }

    #[test]
    fn closed_door_waits_then_open_door_allows_the_same_route() {
        let mut r = village();
        let e = r.sim.world.query::<&Npc>().iter().count();
        assert_eq!(e, 2);
        let key = *r
            .sim
            .world
            .query::<(&EntityKey, &Npc)>()
            .iter()
            .next()
            .unwrap()
            .0;
        let e = r.sim.entity(key).unwrap();
        let start = DVec3::new(2078.0, 0.0, 28.0);
        let destination = DVec3::new(2078.0, 0.05, 24.0);
        r.sim
            .world
            .insert_one(
                e,
                Schedule {
                    slots: vec![oxel_core::Slot {
                        hour: 0.0,
                        activity: Activity::TravelTo(destination),
                    }],
                },
            )
            .unwrap();
        r.sim.world.get::<&mut Resident>(e).unwrap().walker =
            Walker::new(crate::BODY, start, 0.0, 0.0, 100.0);
        *r.sim.world.get::<&mut Npc>(e).unwrap() = Npc::default();
        let nav = r.game.navigation.as_mut().unwrap();
        let mut sounds = Vec::new();
        for _ in 0..180 {
            step(
                &mut r.sim,
                &mut r.game.physics,
                nav,
                15.5,
                DVec3::ZERO,
                &mut sounds,
            )
            .unwrap();
            r.sim.tick.0 += 1;
        }
        let npc = (*r.sim.world.get::<&Npc>(e).unwrap()).clone();
        assert!(npc.path.is_empty(), "closed door must refuse the route");
        assert_eq!(npc.state, NpcState::Idle);
        assert!(r.sim.world.get::<&Resident>(e).unwrap().walker.body.feet.z > 26.5);
        for (key, door) in r
            .sim
            .world
            .query::<(&EntityKey, &mut oxel_core::Door)>()
            .iter()
        {
            door.open = 1.0;
            door.state = oxel_core::DoorState::Open;
            r.game.physics.set_door(*key, door);
        }
        for _ in 0..300 {
            step(
                &mut r.sim,
                &mut r.game.physics,
                nav,
                15.5,
                DVec3::ZERO,
                &mut sounds,
            )
            .unwrap();
            r.sim.tick.0 += 1;
        }
        assert!(
            r.sim
                .world
                .get::<&Resident>(e)
                .unwrap()
                .walker
                .body
                .feet
                .distance(destination)
                < 0.25
        );
        assert!(!sounds.is_empty());
    }
}
