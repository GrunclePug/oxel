//! Stop after a mixed cut, start a second process from its durable root,
//! and compare each following tick against the uninterrupted simulation.
pub mod cadence;
mod parking;
pub(crate) mod store;
mod things;
pub mod world;
use things::Things;

use crate::{
    rig::{Car, DT},
    rollback::road::Track,
    save::Saves,
    strip,
};
use anyhow::{Context, Result, ensure};
use oxel_boat::Boat;
use oxel_bodies::state::Loose;
use oxel_chunks::{Commit, WorldStore};
use oxel_ground::{
    Domain, Ground, Guest, Location,
    systems::{
        ground::Surface,
        params::{Order, Value},
        state,
    },
};
use oxel_vehicle::Controls;
use oxel_walker::Person;
pub(crate) use parking::Rig;
use parking::{Concrete, Keys};
use serde::{Deserialize, Serialize};
use std::{io::Write, path::Path, process::Command, sync::Arc};
use store::*;

const HZ: u32 = 60;
const AFTER: u32 = 120;
const PAYLOAD_KG: f64 = 400.;

struct Lake;
impl Ground for Lake {
    fn sample(&self, _: f64, _: f64) -> Surface {
        Surface {
            height: -8.,
            water_depth: 8.,
            ..Surface::default()
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Clock {
    tick: u32,
    keys: Keys,
    vehicles: usize,
    muddy: usize,
    things: usize,
    crossing: bool,
}

struct Crossing {
    boat: Boat,
    freight_kg: f64,
    person: Person,
}

impl Crossing {
    fn new() -> Result<Self> {
        let at = Location::at_cell(-1000, 400);
        let mut boat = Boat::landing_craft(at, 0.);
        // Secured freight at the hull centre. Include it in the solver mass
        // once and retain the amount separately for unloading.
        let light = boat.vessel.body.mass;
        let mass = boat.tuning().hull.mass + PAYLOAD_KG;
        let set = Order::Set("hull/mass without engines".into(), Value::Number(mass));
        ensure!(set.obey(&mut boat).is_empty(), "could not load the boat");
        boat.place(at, 0.);
        ensure!(
            (boat.vessel.body.mass - light - PAYLOAD_KG).abs() < 1e-8,
            "cargo mass"
        );
        boat.controls.throttle = 0.55;
        let mut person = Person::new(Location::at_cell(-512, 0), 0.);
        person.intent.go = [0., 1.];
        Ok(Self {
            boat,
            freight_kg: PAYLOAD_KG,
            person,
        })
    }

    fn step(&mut self) {
        self.boat.meet(&mut Lake, self.boat.at(), DT);
        self.person
            .meet(&mut Concrete, Location::at_cell(-512, 0), DT);
    }
}

struct World {
    clock: Clock,
    rigs: Vec<Rig>,
    generated: Track,
    lanes: Vec<Track>,
    crossing: Option<Crossing>,
    things: Option<Things>,
}

// Keep the excavation clear of the wheel paths.
const PIT: [f64; 2] = [2.2, 1.];

fn lane(dig: bool) -> Result<Track> {
    // Straight, independent strips of the same mud. The second point
    // reserves enough forward travel for the driving measurement.
    let mut world = Domain::new_empty(strip::bed());
    // A brush refines the contact sheets. Grade the flat reference at
    // the same pitch so only the excavated columns differ from it.
    world.brush(
        Location::new(PIT[0], 0., PIT[1]),
        oxel_ground::Brush {
            tool: if dig {
                oxel_ground::Tool::Excavate
            } else {
                oxel_ground::Tool::Grade
            },
            radius: 0.42,
            strength: 1.,
            ..Default::default()
        },
        DT,
    );
    Track::capture(&world, &[Car::new(0, 0., 0.), Car::new(1, 0., 46.)])
}

impl World {
    fn driving(count: usize) -> Result<Self> {
        let generated = lane(false)?;
        let mut rigs = Vec::new();
        for id in 0..count {
            let mut rig = Rig::new(id);
            rig.take(id as u64, Keys::Owner)?;
            rig.drive(
                id as u64,
                Controls {
                    throttle: 0.36 + id as f64 * 0.025,
                    ..Controls::default()
                },
            )?;
            rigs.push(rig);
        }
        Ok(Self {
            clock: Clock {
                tick: 0,
                keys: Keys::Owner,
                vehicles: count,
                muddy: count,
                things: 0,
                crossing: false,
            },
            rigs,
            lanes: vec![generated.clone(); count],
            generated,
            crossing: None,
            things: None,
        })
    }

    fn step(&mut self) {
        for (i, rig) in self.rigs.iter_mut().enumerate() {
            if let Some(track) = self.lanes.get_mut(i) {
                rig.step(&mut track.road::<true>(Location::ZERO));
            } else {
                rig.step(&mut Concrete);
            }
        }
        if let Some(crossing) = &mut self.crossing {
            crossing.step();
        }
        if let Some(things) = &mut self.things {
            things.step();
        }
        self.clock.tick += 1;
    }

    fn rows(&self) -> Result<Rows> {
        let mut rows = Rows::default();
        rows.0
            .insert((CLOCK, 0), state::encode(*b"TIME", 1, &self.clock)?);
        for (i, rig) in self.rigs.iter().enumerate() {
            rows.0.insert((RIG, i), rig.encode()?);
        }
        for (i, track) in self.lanes.iter().enumerate() {
            rows.0.insert((SOIL, i), track.encode(&self.generated)?);
        }
        if let Some(c) = &self.crossing {
            let boat = oxel_boat::state::encode(&c.boat)?;
            rows.0.insert(
                (BOAT, 0),
                state::encode(*b"LOAD", 1, &(c.freight_kg, boat))?,
            );
            rows.0
                .insert((PERSON, 0), oxel_walker::state::encode(&c.person)?);
        }
        if let Some(things) = &self.things {
            things.save(&mut rows, self.clock.things)?;
        }
        Ok(rows)
    }

    fn load(db: &WorldStore, at: Commit) -> Result<Self> {
        // Resolve every row at this root, even if a save completes meanwhile.
        let row = |kind, id| read(db, at, kind, id);
        let clock: Clock = state::decode(*b"TIME", 1, &row(CLOCK, 0)?)?;
        ensure!(clock.muddy <= clock.vehicles, "missing vehicles");
        let generated = lane(false)?;
        let mut rigs = vec![];
        let mut lanes = vec![];
        let mut things = (clock.things > 0).then(Things::new);
        for i in 0..clock.vehicles {
            rigs.push(Rig::decode(&row(RIG, i)?)?);
        }
        for i in 0..clock.muddy {
            lanes.push(Track::decode(&row(SOIL, i)?, &generated)?);
        }
        if let Some(things) = &mut things {
            for i in 0..clock.things {
                things.add(Loose::decode(&row(THING, i)?)?)?;
            }
        }
        let crossing = if clock.crossing {
            let (freight_kg, boat): (f64, Vec<u8>) = state::decode(*b"LOAD", 1, &row(BOAT, 0)?)?;
            Some(Crossing {
                boat: oxel_boat::state::decode(&boat)?,
                freight_kg,
                person: oxel_walker::state::decode(&row(PERSON, 0)?)?,
            })
        } else {
            None
        };
        Ok(Self {
            clock,
            rigs,
            generated,
            lanes,
            crossing,
            things,
        })
    }

    fn trace(mut self) -> Result<Vec<u8>> {
        let mut trace = vec![];
        let crossing = self.crossing.as_ref().context("missing crossing")?;
        ensure!(
            self.rigs.len() == 8 && self.rigs[7].park.asleep() && crossing.freight_kg == PAYLOAD_KG
        );
        ensure!(self.things.as_ref().context("missing crate")?.awake() == 1);
        let [x, z] = PIT;
        let original = self.generated.road::<true>(Location::ZERO).height(x, z);
        let dug = self.lanes[0].road::<true>(Location::ZERO).height(x, z);
        ensure!(
            dug < original - 0.005,
            "missing excavation: {original} -> {dug}"
        );
        let start = (
            self.rigs[0].body.position,
            crossing.boat.at(),
            crossing.person.at(),
        );
        for tick in 0..=AFTER {
            if tick > 0 {
                self.step();
            }
            trace.extend(self.rows()?.fingerprint());
        }
        let c = self.crossing.context("missing crossing")?;
        ensure!(
            start.0 != self.rigs[0].body.position
                && start.1 != c.boat.at()
                && start.2 != c.person.at()
        );
        ensure!(self.rigs[7].park.asleep());
        // Probe the actual switch after the comparison, in both processes.
        ensure!(
            self.rigs[7].take(81, self.clock.keys).is_ok()
                == matches!(self.clock.keys, Keys::SharedWhenParked)
        );
        Ok(trace)
    }
}

pub fn resume(path: &Path) -> Result<()> {
    let db = open(path)?;
    let world = World::load(&db, db.head()?)?;
    std::io::stdout().lock().write_all(&world.trace()?)?;
    Ok(())
}

pub fn proof(shared: bool) -> Result<()> {
    let root = tempfile::tempdir()?;
    let file = root.path().join("world");
    let mut world = World::driving(7)?;
    world.lanes[0] = lane(true)?;
    if shared {
        world.clock.keys = Keys::SharedWhenParked;
    }
    world.rigs.push(Rig::parked(7)?);
    world.clock.vehicles = 8;
    world.crossing = Some(Crossing::new()?);
    world.clock.crossing = true;
    let mut things = Things::new();
    things.drop_crate();
    world.things = Some(things);
    world.clock.things = 1;
    let db = Arc::new(open(&file)?);
    let mut saves = Saves::new(db.clone())?;
    let mut old = Rows::default();
    for sec in 1..=2 {
        for _ in 0..HZ {
            world.step();
        }
        let rows = world.rows()?;
        let sent = rows.queue(&old, sec * 1000, &mut saves);
        ensure!(sent[RIG as usize] > 0 && sent[SOIL as usize] > 0);
        if sec == 2 {
            ensure!(old.0[&(RIG, 7)] == rows.0[&(RIG, 7)]);
        }
        old = rows;
        saves.tick(sec * 1000);
    }
    let (head, written) = saves.finish()?;
    ensure!(head.version == 2 && db.head()? == head);
    let previous = db.at(1)?.context("missing first cut")?;
    ensure!(head.parent == previous.root && previous.root != head.root);
    for kind in [RIG, SOIL, BOAT, PERSON, THING] {
        ensure!(
            read(&db, previous, kind, 0)? != read(&db, head, kind, 0)?,
            "unchanged quantity {kind}"
        );
    }
    drop(db);
    let child = Command::new(std::env::current_exe()?)
        .arg("--resume")
        .arg(&file)
        .output()?;
    ensure!(
        child.status.success(),
        "resume failed: {}",
        String::from_utf8_lossy(&child.stderr)
    );
    let reference = world.trace()?;
    ensure!(reference.len() == child.stdout.len(), "short trace");
    for (i, (a, b)) in reference
        .as_chunks::<32>()
        .0
        .iter()
        .zip(child.stdout.as_chunks::<32>().0)
        .enumerate()
    {
        ensure!(a == b, "different state at tick +{i}");
    }
    println!(
        "restart: commit {}, 8 pickups (1 asleep), {PAYLOAD_KG} kg aboard, 1 walker, 1 falling crate, soil, ruts and a dug hole, cut and {AFTER} ticks byte-identical, {written:?}",
        head.version
    );
    Ok(())
}

// The prediction strips press soil but do not exchange it with the tyre.
// Also measure a rig on the native ground with all four tread arrays.
fn muddy_tyres(drivers: usize) -> Result<()> {
    let root = tempfile::tempdir()?;
    let db = Arc::new(open(&root.path().join("treads"))?);
    let cars = (0..drivers)
        .map(|id| {
            let offset = (2 * id + 1) as f64 - drivers as f64;
            let mut car = Car::new(id, offset * 16. * oxel_ground::CELL, 0.);
            car.controls = Controls {
                throttle: 0.65,
                tyre: oxel_vehicle::TyreKind::Mud,
                ..Controls::default()
            };
            car
        })
        .collect();
    let mut patch = crate::rig::Patch::new(cars, Location::ZERO);
    let mut old = Rows::default();
    for sec in 0..=4 {
        if sec > 0 {
            for _ in 0..HZ {
                patch.step();
            }
        }
        let mut rows = Rows::default();
        let mut tyres = 0;
        let mut len = 0;
        for (id, car) in patch.cars.iter().enumerate() {
            tyres += car
                .coats
                .iter()
                .filter(|w| w.coat.revision() != 0 && w.coat.kg() > 0.)
                .count();
            let bytes = Rig::driving_car(id, car)?;
            len += bytes.len();
            let restored = Rig::decode(&bytes)?;
            ensure!(restored.encode()? == bytes);
            for (before, after) in car.coats.iter().zip(&restored.coats) {
                ensure!(
                    before.coat.by_stuff() == after.coat.by_stuff(),
                    "tyre coat mass changed across save"
                );
            }
            rows.0.insert((RIG, id), bytes);
        }
        ensure!(sec == 0 || tyres == 4 * drivers, "no coat exchange");
        let mut saves = Saves::new(db.clone())?;
        let sent = rows.queue(&old, sec * 1000, &mut saves);
        let (cut, w) = saves.finish()?;
        ensure!(sent[RIG as usize] == w.payload);
        ensure!(read(&db, cut, RIG, 0)? == rows.0[&(RIG, 0)]);
        println!("native {drivers} second {sec}: {tyres} dirty tyres, rigs {len} B, {w:?}");
        old = rows;
    }
    Ok(())
}

pub fn sizes() -> Result<()> {
    for drivers in [1, 8] {
        muddy_tyres(drivers)?;
        let root = tempfile::tempdir()?;
        let db = Arc::new(open(&root.path().join("drive"))?);
        let mut world = World::driving(drivers)?;
        let mut old = Rows::default();
        for sec in 0..=4 {
            if sec != 0 {
                for _ in 0..HZ {
                    world.step();
                }
            }
            let rows = world.rows()?;
            let mut saves = Saves::new(db.clone())?;
            let sent = rows.queue(&old, sec * 1000, &mut saves);
            let (_, w) = saves.finish()?;
            ensure!(sent.iter().sum::<usize>() == w.payload);
            println!(
                "drive {drivers} second {sec}: rigs {} soil {} total {} staged {}",
                sent[RIG as usize], sent[SOIL as usize], w.payload, w.staged
            );
            old = rows;
        }
        ensure!(world.rigs.iter().all(|r| r.body.position[2] > 0.));
    }
    let root = tempfile::tempdir()?;
    let file = root.path().join("town");
    let db = Arc::new(open(&file)?);
    let mut world = World::driving(0)?;
    let mut parked = Rig::parked(0)?;
    for i in 0..1000 {
        parked.relocate_parked(i);
        world.rigs.push(Rig::decode(&parked.encode()?)?);
    }
    world.things = Some(Things::town(10_000)?);
    world.clock.vehicles = world.rigs.len();
    world.clock.things = 10_000;
    let rows = world.rows()?;
    let mut saves = Saves::new(db.clone())?;
    let n = rows.queue(&Rows::default(), 0, &mut saves);
    let (head, w) = saves.finish()?;
    println!(
        "town: first parked {} B, raw 1000 rigs {} B, raw 10000 loose {} B, packed 1000 rigs {} B, packed 10000 loose {} B, {w:?}",
        rows.0[&(RIG, 0)].len(),
        rows.0
            .iter()
            .filter(|((k, _), _)| *k == RIG)
            .map(|(_, r)| r.len())
            .sum::<usize>(),
        rows.0
            .iter()
            .filter(|((k, _), _)| *k == THING)
            .map(|(_, r)| r.len())
            .sum::<usize>(),
        n[RIG as usize],
        n[THING as usize]
    );
    drop(db);
    let db = Arc::new(open(&file)?);
    let mut loaded = World::load(&db, db.head()?)?;
    ensure!(loaded.things.as_ref().context("missing town")?.awake() == 0);
    let after = loaded.rows()?;
    ensure!(rows.0 == after.0 && loaded.rigs.iter().all(|r| r.park.asleep()));
    let mut saves = Saves::new(db.clone())?;
    after.queue(&rows, 1000, &mut saves);
    let (same, w) = saves.finish()?;
    ensure!(same == head && w.bands == 0);
    println!("unchanged: {w:?}");
    loaded.rigs[23].take(23, loaded.clock.keys)?;
    loaded.rigs[23].drive(
        23,
        Controls {
            throttle: 0.4,
            ..Controls::default()
        },
    )?;
    for _ in 0..HZ {
        loaded.step();
    }
    let mut saves = Saves::new(db.clone())?;
    let changed = loaded.rows()?;
    let n = changed.queue(&after, 2000, &mut saves);
    let (new, w) = saves.finish()?;
    ensure!(new.parent == head.root && n[THING as usize] == 0 && n[RIG as usize] > 0);
    ensure!(
        changed
            .0
            .iter()
            .filter(|(key, data)| after.0.get(key) != Some(data))
            .count()
            == 2
    );
    println!(
        "one driver returns: rigs {} B, loose {} B, {w:?}",
        n[RIG as usize], n[THING as usize]
    );
    Ok(())
}

#[test]
fn coats_survive_save_with_exact_mass_on_wheels_hull_person_and_trunk() -> Result<()> {
    use oxel_bodies::{Bodies, Pose, Shape, Solid};
    use oxel_coat::{Base, Coat, Stuff, Surface, shapes::Mesh};

    // 1. Drive a pickup on native mud so all four wheel coats pick up real mud,
    // save through Rig::encode -> WorldStore -> Rig::decode and check exact mass.
    let mut car = Car::new(0, 0., 0.);
    car.controls = Controls {
        throttle: 0.65,
        tyre: oxel_vehicle::TyreKind::Mud,
        ..Controls::default()
    };
    let mut patch = crate::rig::Patch::new(vec![car], Location::ZERO);
    for _ in 0..(2 * HZ) {
        patch.step();
    }
    let muddy = &patch.cars[0];
    let wheel_before: Vec<[f64; oxel_coat::STUFFS]> =
        muddy.coats.iter().map(|w| w.coat.by_stuff()).collect();
    let total_wheel_kg: f64 = muddy.coats.iter().map(|w| w.coat.kg()).sum();
    ensure!(total_wheel_kg > 0.01, "muddy tyres picked up no mud");
    let raw = Rig::driving_car(0, muddy)?;
    let restored = Rig::decode(&raw)?;
    ensure!(restored.coats.len() == muddy.coats.len());
    for (i, (before, after)) in wheel_before.iter().zip(&restored.coats).enumerate() {
        ensure!(
            *before == after.coat.by_stuff(),
            "wheel {i} mass by material drifted across save"
        );
        ensure!(
            (before.iter().sum::<f64>() - after.coat.kg()).abs() < 1e-12,
            "wheel {i} total kg drifted across save"
        );
        ensure!(
            (restored.body.wheels[i].coating_kg - muddy.body.wheels[i].coating_kg).abs() < 1e-12,
            "wheel {i} physics coat load drifted across save"
        );
    }

    // 2. Hull, person boots and fallen trunk coats (mud, water wetness, soot, sear)
    // plus loose-body physics coat load all round-trip exactly.
    let make = |mesh: Mesh, base: Base| -> Result<(Arc<Surface>, Coat)> {
        let surface = Arc::new(Surface::new(&mesh.corners, &mesh.triangles, 0.04));
        let mut coat = Coat::new(surface.clone(), base);
        coat.spread(Stuff::Mud, 3.0, 0.55, |p| p[1] <= 0.1);
        coat.spread(Stuff::Water, 1.0, 1., |p| p[1] <= 0.1);
        coat.spread(Stuff::Soot, 0.05, 0.5, |p| p[2] < 0.);
        coat.sear(|p, _| if p[0] > 0. { 1400. } else { 0. }, 90.);
        Ok((surface, coat))
    };
    for (label, mesh, base) in [
        ("hull", Mesh::block([1.2, 0.5, 3.0], 0.2), Base::PAINT),
        ("boot", Mesh::block([0.12, 0.14, 0.28], 0.05), Base::RUBBER),
        ("trunk", Mesh::drum(0.16, 2.0, 0.06), Base::PAINT),
    ] {
        let (surface, mut coat) = make(mesh, base)?;
        let before = coat.by_stuff();
        let before_load = coat.load();
        let bytes = oxel_coat::state::encode(&coat)?;
        let mut after = oxel_coat::state::decode(&bytes, surface, base)?;
        ensure!(after.by_stuff() == before, "{label} coat mass mismatch");
        ensure!(after.load() == before_load, "{label} coat load mismatch");
        ensure!(
            oxel_coat::state::encode(&after)? == bytes,
            "{label} re-encode mismatch"
        );
    }

    // 3. Loose trunk body carries its coat mass/COM/inertia through oxel-bodies state.
    let mut world = Domain::new_box(|_: [f64; 2]| Default::default(), [[-5.; 2], [5.; 2]]);
    let bodies = Bodies::join(&mut world);
    let solid = Solid::new(
        Shape::Cylinder {
            radius: 0.16,
            half: 1.0,
        },
        600.,
    );
    let slot = bodies.add(&mut world, solid, Pose::at(Location::new(0., 1., 0.)));
    bodies.weigh(
        &mut world,
        slot,
        8.5,
        [0.4, -0.2, 0.1],
        [0.3, 0.5, 0.4, 0., 0., 0.],
    );
    let saved = oxel_bodies::state::encode(&bodies, &world, slot)?;
    let mut world2 = Domain::new_box(|_: [f64; 2]| Default::default(), [[-5.; 2], [5.; 2]]);
    let bodies2 = Bodies::join(&mut world2);
    let slot2 = Loose::decode(&saved)?.restore(&bodies2, &mut world2)?;
    let resaved = oxel_bodies::state::encode(&bodies2, &world2, slot2)?;
    ensure!(saved == resaved, "coated loose body changed across save");
    Ok(())
}
