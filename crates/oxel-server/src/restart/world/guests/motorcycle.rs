//! A seated operator and a person holding the bar are mutually exclusive.
//! A dropped connection releases both grips. The hinge and machine keep
//! whatever physical state they had at that instant.
use super::*;
use oxel_walker::motorcycle::Why;

#[derive(Clone, Copy)]
pub(super) struct Lead {
    bike: usize,
    person: usize,
    drive: oxel_vehicle::Controls,
    tap: bool,
}

/// Where somebody stands who got off a motorcycle.
pub(super) struct Exit {
    pub at: Location,
    pub yaw: f64,
    /// The side on which they have their hands on it, 1 for its left. None for its ends.
    pub side: Option<f64>,
}

impl Roster {
    pub(super) fn grasp(&mut self, seat: u8, person: usize) -> bool {
        if self.entries[person].driver != Some(seat) {
            return false;
        }
        let slot = &mut self.guides[usize::from(seat)];
        if let Some(active) = slot {
            active.tap = true;
            return true;
        }
        if self
            .entries
            .iter()
            .any(|e| matches!(&e.actor, Actor::Wood(w) if w.holder()==Some(seat)))
        {
            return false;
        }
        let Actor::Feet(p) = &self.entries[person].actor else {
            return false;
        };
        let Some(bike)=self.entries.iter().position(|e| {
            e.driver.is_none() && e.tag.owner==Some(seat) && e.tag.kind==Kind::Motorcycle &&
            matches!(&e.actor,Actor::Rig(r) if oxel_walker::motorcycle::Hold::reaches(p, r.at()))
        }) else { return false; };
        *slot = Some(Lead {
            bike,
            person,
            drive: Default::default(),
            tap: true,
        });
        true
    }

    /// The side on which somebody gets off this motorcycle, 1 for its left. None for one that
    /// lies on the ground, and for everything else.
    pub(super) fn stands(&self, bike: usize) -> Option<f64> {
        let Actor::Rig(r) = &self.entries[bike].actor else {
            return None;
        };
        let stands = r.body.stance.is_some() && !r.body.needs_lift();
        stands.then(|| r.hold.off(&r.body))
    }

    /// Where the rider of this seat gets off one that stands.
    pub(super) fn exit(&self, world: &Domain, seat: u8, bike: usize) -> Option<Exit> {
        let side = self.stands(bike)?;
        let who = self.person(seat).map(|i| &self.entries[i].actor);
        let wades = match who {
            Some(Actor::Feet(who)) => who.leads.wades,
            _ => oxel_walker::motorcycle::Leads::default().wades,
        };
        let place = self.entries[bike].actor.pose(&self.bodies, world);
        let way = glam::DQuat::from_array(place.turn) * glam::DVec3::Z;
        let heading = libm::atan2(way.x, way.z);
        let beside = oxel_walker::room::beside(world, place.at, heading, side, wades, |_| true);
        if let Some((side, at)) = beside {
            return Some(Exit {
                at,
                yaw: heading - side * std::f64::consts::FRAC_PI_2,
                side: Some(side),
            });
        }
        let at = oxel_walker::room::clear_of(world, place.at, heading, wades)?;
        let [x, _, z] = place.at.relative_to(at);
        Some(Exit {
            at,
            yaw: libm::atan2(x, z),
            side: None,
        })
    }

    /// They want to ride this one, whatever they asked before.
    pub(super) fn rides_on(&mut self, bike: usize) {
        if let Actor::Rig(r) = &mut self.entries[bike].actor {
            r.hold.rides_on();
        }
    }

    /// Nobody gets off this one here, and they read why.
    pub(super) fn keeps(&mut self, bike: usize) {
        if let Actor::Rig(r) = &mut self.entries[bike].actor {
            r.hold.keeps();
        }
    }

    /// Whoever got off one on that side has both hands on it until it stands by itself.
    pub(super) fn parts(&mut self, seat: u8, bike: usize, person: usize, side: f64) {
        if let Actor::Rig(r) = &mut self.entries[bike].actor {
            r.hold.steps_off(&r.body, side);
            self.guides[usize::from(seat)] = Some(Lead {
                bike,
                person,
                drive: Default::default(),
                tap: false,
            });
        }
    }

    /// They went off in something else. It falls where its stand does not hold.
    pub(super) fn drops(&mut self, bike: usize) {
        if let Actor::Rig(r) = &mut self.entries[bike].actor
            && !r.body.can_dismount()
        {
            r.hold.drops();
        }
    }

    pub(super) fn direct(&mut self, seat: u8, drive: oxel_vehicle::Controls) {
        if let Some(handler) = &mut self.guides[usize::from(seat)] {
            handler.drive = drive;
        }
    }

    pub(super) fn let_go(&mut self, seat: u8) {
        let Some(handler) = self.guides[usize::from(seat)].take() else {
            return;
        };
        if let Actor::Rig(r) = &mut self.entries[handler.bike].actor {
            r.body.lead_bars(None);
        }
        if let Actor::Feet(p) = &mut self.entries[handler.person].actor {
            p.hands = [None; 2];
            p.brace = [0.; 2];
        }
    }

    /// Why the motorcycle of this seat does not do what they want of it.
    pub fn says(&self, seat: u8) -> Option<Why> {
        if let Some(i) = self.current(seat)
            && let Actor::Feet(who) = &self.entries[i].actor
            && who.stuck()
        {
            return Some(Why::Stuck);
        }
        self.entries.iter().find_map(|e| match &e.actor {
            Actor::Rig(r) if e.tag.owner == Some(seat) => r.hold.says(),
            _ => None,
        })
    }

    /// Whether theirs of this kind lies on its side.
    pub(super) fn lies_down(&self, seat: u8, kind: Kind) -> bool {
        self.entries.iter().any(|e| {
            matches!(&e.actor, Actor::Rig(r) if r.body.needs_lift())
                && e.tag.owner == Some(seat)
                && e.tag.kind == kind
        })
    }

    /// Whoever lies there gets to their feet, whatever lies on them.
    pub(super) fn gets_up(&mut self, seat: u8, world: &Domain) {
        if let Some(i) = self.current(seat)
            && let Actor::Feet(who) = &mut self.entries[i].actor
            && who.lies()
        {
            let mut at = who.at();
            at.local[1] = world.sample(at).height;
            who.relocate(at, who.yaw());
        }
    }

    /// Bring theirs back from where nobody can pick it up. Where somebody can, they are told
    /// how.
    pub(super) fn rescue(&mut self, seat: u8, world: &mut Domain) {
        for e in &mut self.entries {
            if let Actor::Rig(r) = &mut e.actor
                && e.tag.owner == Some(seat)
                && r.body.needs_lift()
            {
                if r.lost(world) {
                    r.rescue(world);
                } else {
                    r.hold.refuse();
                }
            }
        }
    }

    pub(super) fn walk_bikes(&mut self) {
        let led = self.guides.map(|g| g.map(|g| g.bike));
        // Who has let go of it has both hands free again.
        for e in &mut self.entries {
            if let Actor::Feet(p) = &mut e.actor {
                (p.hands, p.brace) = ([None; 2], [0.; 2]);
            }
        }
        for (i, e) in self.entries.iter_mut().enumerate() {
            if let Actor::Rig(r) = &mut e.actor {
                r.waits(DT);
            }
            if let Actor::Rig(r) = &mut e.actor
                && e.tag.kind == Kind::Motorcycle
                && !led.contains(&Some(i))
            {
                if e.driver.is_some() {
                    r.hold.ridden(&r.body, DT);
                } else {
                    r.hold.rest(&mut r.body, DT);
                }
            }
        }
        for slot in &mut self.guides {
            let Some(handler) = slot.as_mut() else {
                continue;
            };
            let [from, to] = self
                .entries
                .get_disjoint_mut([handler.person, handler.bike])
                .expect("distinct pedestrian and bike rows");
            let (Actor::Feet(p), Actor::Rig(r)) = (&mut from.actor, &mut to.actor) else {
                unreachable!()
            };
            if from.aboard.is_some() || from.driver.is_none() || to.driver.is_some() {
                *slot = None;
                r.body.lead_bars(None);
                continue;
            }
            let at = r.at();
            r.hold.guide(
                p,
                &mut r.body,
                at,
                handler.drive,
                std::mem::take(&mut handler.tap),
                DT,
            );
            if r.hold.active() {
                r.park.wake();
            } else {
                *slot = None;
            }
        }
    }
}
impl Roster {
    pub(super) fn handlebars(&self, id: usize, pose: &mut Pose) {
        let Some(seat) = self.entries[id].driver else {
            return;
        };
        let Some(handler) = self.guides[usize::from(seat)] else {
            return;
        };
        if handler.person == id
            && pose.hubs.is_empty()
            && let Actor::Rig(r) = &self.entries[handler.bike].actor
            && let Actor::Feet(who) = &self.entries[id].actor
            && let Some(hands) = r.hold.grips(&r.body, r.at(), who)
        {
            pose.hubs.extend(hands);
        }
    }
}

impl Roster {
    /// Only occupied motorcycles have a rider to transfer. The sample
    /// must precede the impulses that the shared contact step delivers.
    pub(super) fn sample_riders(&mut self) {
        for entry in &self.entries {
            if entry.tag.kind == Kind::Motorcycle
                && let Some(seat) = entry.driver
                && let Actor::Rig(r) = &entry.actor
            {
                self.impacts[usize::from(seat)].begin(&r.body);
            }
        }
    }

    pub(super) fn release_riders(&mut self, world: &mut Domain) {
        for id in 0..self.entries.len() {
            let e = &mut self.entries[id];
            if e.tag.kind != Kind::Motorcycle {
                continue;
            }
            let Some(seat) = e.driver else { continue };
            let Actor::Rig(bike) = &mut e.actor else {
                continue;
            };
            let impact = &mut self.impacts[usize::from(seat)];
            let Some(spill) = impact.release(bike.at(), &mut bike.body, DT) else {
                continue;
            };
            let feet = match self.person(seat) {
                Some(i) => i,
                None => self
                    .spawn(world, seat, Kind::Person)
                    .expect("a pedestrian beside a known player"),
            };
            let stains = self.entries[id].finish.map(crate::Finish::dismounted);
            self.release(seat, world);
            let person = &mut self.entries[feet];
            let Actor::Feet(who) = &mut person.actor else {
                unreachable!()
            };
            person.finish = stains;
            person.aboard = None;
            person.driver = Some(seat);
            spill.land(who);
        }
    }
}

#[test]
fn a_server_walker_pushes_only_their_own_bike_and_releases_it_on_disconnect() -> Result<()> {
    let mut world = Domain::new_empty(|_| oxel_ground::Column::default());
    let mut guests = Roster::new(Map::Grounds, &mut world);
    guests.attach(&mut world);
    let choose = |kind| Input {
        craft: Some(kind),
        ..Default::default()
    };
    guests.apply(&mut world, 0, choose(Kind::Motorcycle))?;
    let bike = guests.current(0).context("expected a motorcycle")?;
    for _ in 0..(3. / DT).ceil() as u32 {
        guests.apply(&mut world, 0, choose(Kind::Person))?;
        guests.step(&mut world);
    }
    let person = guests.person(0).context("expected a walker")?;
    assert_eq!(guests.current(0), Some(person));
    let at = guests.location(bike, &world).at;
    let units = |seconds: f64| (seconds / DT).round() as usize;
    let mut seen = 0;
    for tick in 0..units(4.) {
        let mut input = choose(Kind::Person);
        if tick == 0 {
            input.action = Some(crate::Action::Grab);
        }
        if tick >= units(1.5) {
            input.drive.throttle = 1.;
        }
        guests.apply(&mut world, 0, input)?;
        guests.step(&mut world);
        if tick < units(0.2) {
            let rows = guests.view(&world);
            let reaching = rows
                .iter()
                .find(|row| row.id == person)
                .context("walker left")?;
            assert!(
                reaching.pose.hubs.is_empty(),
                "hands still reaching at tick {tick}"
            );
        }
        if tick >= units(1.5) && tick % units(0.25) == 0 {
            let rows = guests.view(&world);
            let held = rows
                .iter()
                .find(|row| row.id == person)
                .context("walker left")?;
            assert_eq!(held.pose.hubs.len(), 2);
            seen += 1;
        }
    }
    assert!(seen > 0);
    let pushed = guests.location(bike, &world).at.relative_to(at);
    assert!(pushed[2] > 0.8, "{pushed:?}");
    assert!(!guests.grasp(1, person));
    guests.release(0, &mut world);
    assert!(guests.guides[0].is_none());
    let Actor::Feet(who) = &guests.entries[person].actor else {
        unreachable!()
    };
    assert!(who.hands.iter().all(Option::is_none));
    let Actor::Rig(rig) = &guests.entries[bike].actor else {
        unreachable!()
    };
    assert_eq!(rig.body.stand_travel(), 0.);
    Ok(())
}

#[test]
fn the_host_hands_an_ejected_seat_to_the_falling_person_once() -> Result<()> {
    let mut world = Domain::new_empty(|_| oxel_ground::Column::default());
    let mut guests = Roster::new(Map::Grounds, &mut world);
    guests.attach(&mut world);
    let ride = Input {
        craft: Some(Kind::Motorcycle),
        ..Default::default()
    };
    guests.apply(&mut world, 0, ride)?;
    let machine = guests.current(0).context("no bike")?;
    let mut dirty = crate::Finish::default();
    dirty.0[6][0] = 0x4f;
    guests.entries[machine].finish = Some(dirty);
    let Actor::Rig(rig) = &mut guests.entries[machine].actor else {
        unreachable!()
    };
    rig.body.velocity = [0., 0., 16.];
    rig.body.sync_wheels();
    // They ride along with it before it hits something.
    guests.apply(&mut world, 0, ride)?;
    guests.step(&mut world);
    let Actor::Rig(rig) = &mut guests.entries[machine].actor else {
        unreachable!()
    };
    let stops = -rig.body.velocity[2] * rig.body.mass();
    let middle = rig.body.center_of_mass();
    rig.body.apply_impulse_at_point([0., 0., stops], middle);
    // The bars stop, and their arms give way within a few steps.
    for _ in 0..(0.3 / DT) as u32 {
        if guests.person(0).is_some() {
            break;
        }
        guests.apply(&mut world, 0, ride)?;
        guests.step(&mut world);
    }
    let person = guests.person(0).context("rider vanished")?;
    assert_eq!(guests.current(0), Some(person));
    assert!(guests.entries[machine].driver.is_none());
    assert!(
        guests.entries[person]
            .finish
            .is_some_and(|f| f.0.as_flattened().contains(&0x4f)),
        "a viewer lost the rider's mud"
    );
    let Actor::Feet(who) = &guests.entries[person].actor else {
        unreachable!()
    };
    assert!(
        who.lies() && who.velocity()[2] > 0.5 * 16.,
        "{:?}",
        who.velocity()
    );
    let at = who.hips();
    let n = guests.entries.len();
    // A command sent before the crash can arrive after the host has
    // transferred the seat. It cannot reset the fall or spawn another actor.
    guests.apply(&mut world, 0, ride)?;
    guests.release_riders(&mut world);
    assert_eq!(guests.entries.len(), n);
    assert_eq!(guests.current(0), Some(person));
    let Actor::Feet(who) = &guests.entries[person].actor else {
        unreachable!()
    };
    assert_eq!(who.hips(), at);
    Ok(())
}

/// A bike that lies on its side, and its owner on foot beside it.
#[cfg(test)]
fn dropped(
    ground: fn([f64; 2]) -> oxel_ground::Column,
    away: f64,
) -> Result<(Domain, Roster, usize)> {
    let mut world = Domain::new_empty(ground);
    let mut guests = Roster::new(Map::Lake, &mut world);
    guests.attach(&mut world);
    guests.apply(&mut world, 0, wants(Kind::Motorcycle))?;
    let bike = guests.current(0).context("no motorcycle")?;
    for _ in 0..(3. / DT) as u32 {
        guests.apply(&mut world, 0, wants(Kind::Person))?;
        guests.step(&mut world);
    }
    ensure!(guests.current(0) == guests.person(0), "still in the saddle");
    let Actor::Rig(rig) = &mut guests.entries[bike].actor else {
        unreachable!()
    };
    rig.body.position[2] += away;
    let at = rig.at();
    rig.body.position[1] += world.sample(at).height + 0.6 - at.local[1];
    let side = glam::DQuat::from_array(rig.body.orientation) * glam::DQuat::from_rotation_z(-1.3);
    rig.body.orientation = side.to_array();
    rig.body.side_stand(false);
    rig.body.sync_wheels();
    rig.park.wake();
    for _ in 0..(2. / DT) as u32 {
        guests.apply(&mut world, 0, wants(Kind::Person))?;
        guests.step(&mut world);
    }
    ensure!(guests.lies_down(0, Kind::Motorcycle), "it stands");
    Ok((world, guests, bike))
}

#[cfg(test)]
fn wants(kind: Kind) -> Input {
    Input {
        map: Map::Lake,
        craft: Some(kind),
        ..Default::default()
    }
}

/// Whoever asks for the saddle of a bike that lies there used to become its rider for the
/// client alone, and could neither walk nor pick it up from then on.
#[test]
fn on_a_host_a_dropped_motorcycle_is_picked_up_after_asking_for_its_saddle() -> Result<()> {
    let (mut world, mut guests, bike) = dropped(|_| oxel_ground::Column::default(), 0.)?;
    let person = guests.person(0);
    guests.apply(&mut world, 0, wants(Kind::Motorcycle))?;
    assert_eq!(
        guests.current(0),
        person,
        "somebody mounted a bike on its side"
    );
    assert_eq!(guests.says(0), Some(Why::LiftIt));
    // The key arrives while their client still asks for the saddle.
    let mut grab = wants(Kind::Motorcycle);
    grab.action = Some(crate::Action::Grab);
    guests.apply(&mut world, 0, grab)?;
    for _ in 0..(12. / DT) as u32 {
        guests.step(&mut world);
        guests.apply(&mut world, 0, wants(Kind::Person))?;
    }
    assert!(
        !guests.lies_down(0, Kind::Motorcycle),
        "it still lies there"
    );
    let Actor::Rig(rig) = &guests.entries[bike].actor else {
        unreachable!()
    };
    assert!(rig.body.up()[1] > 0.9);
    let Some(Actor::Feet(who)) = person.map(|i| &guests.entries[i].actor) else {
        unreachable!()
    };
    // They need a free hand to climb out of the water.
    assert_eq!(who.hands, [None; 2], "it stands, and they still hold it");
    Ok(())
}

/// The lab brought both of them ashore, a host told the rider to step up to it.
#[test]
fn on_a_host_a_rider_comes_ashore_with_the_motorcycle() -> Result<()> {
    let (mut world, mut guests, bike) = dropped(lake, 32.)?;
    let Some(feet) = guests.person(0) else {
        anyhow::bail!("nobody")
    };
    guests.entries[feet].driver = None;
    guests.entries[bike].driver = Some(0);
    let Actor::Rig(rig) = &mut guests.entries[bike].actor else {
        unreachable!()
    };
    rig.take(0, Keys::Owner)?;
    let mut input = wants(Kind::Motorcycle);
    input.action = Some(crate::Action::Rescue);
    input.drive.brake = true;
    guests.apply(&mut world, 0, input)?;
    let water = world.sample(guests.location(bike, &world).at).water;
    assert!(water < 0.35, "{water} m of water");
    assert_eq!(guests.current(0), Some(bike));
    Ok(())
}

/// Level ground, and slopes that rise or fall to its left. Two are too steep for the stand.
#[cfg(test)]
const BANKS: [fn([f64; 2]) -> oxel_ground::Column; 5] = [
    |_| oxel_ground::Column::default(),
    |[x, _]| oxel_ground::Column {
        height: 0.1 * x,
        ..Default::default()
    },
    |[x, _]| oxel_ground::Column {
        height: 0.35 * x,
        ..Default::default()
    },
    |[x, _]| oxel_ground::Column {
        height: -0.14 * x,
        ..Default::default()
    },
    |[x, _]| oxel_ground::Column {
        height: -0.25 * x,
        ..Default::default()
    },
];

/// Where the stand did not hold they sat in the saddle for good, and nothing said why.
#[test]
fn on_a_host_a_rider_gets_off_on_any_slope() -> Result<()> {
    for (i, land) in BANKS.into_iter().enumerate() {
        let (mut world, mut guests, bike) = dropped(land, 0.)?;
        let feet = guests.person(0).context("nobody")?;
        guests.entries[feet].driver = None;
        guests.entries[bike].driver = Some(0);
        let Actor::Rig(rig) = &mut guests.entries[bike].actor else {
            unreachable!()
        };
        rig.body.orientation = [0., 0., 0., 1.];
        let at = rig.at();
        rig.body.position[1] += world.sample(at).height + 0.86 - at.local[1];
        (rig.body.velocity, rig.body.angular_velocity) = ([0.; 3], [0.; 3]);
        rig.body.fallen = false;
        rig.body.sync_wheels();
        rig.hold = Default::default();
        rig.take(0, Keys::Owner)?;
        let (mut off, mut down, mut fell) = (None, false, false);
        for tick in 0..(20. / DT) as u32 {
            let time = f64::from(tick) * DT - 1.;
            let kind = if time < 0. {
                Kind::Motorcycle
            } else {
                Kind::Person
            };
            guests.apply(&mut world, 0, wants(kind))?;
            guests.step(&mut world);
            if guests.current(0) != Some(bike) && off.is_none() {
                off = Some(time);
                fell = guests.lies_down(0, Kind::Motorcycle);
            }
            down |= guests.says(0) == Some(Why::LaysDown);
        }
        let off = off.context("still in the saddle")?;
        let lies = guests.lies_down(0, Kind::Motorcycle);
        eprintln!("HOST OFF {i}: after {off:.1} s, lies {lies}, says so {down}, fell {fell}");
        assert!(off < 4., "{off:.1} s in the saddle on bank {i}");
        assert!(!lies || i == 2 || i == 4, "it lies on bank {i}");
        // One that fell with them in the saddle they did not lay down.
        assert_eq!(down || fell, lies, "bank {i}");
    }
    Ok(())
}

/// The host put them down on the side they prefer, be it into a crate or into a lake.
#[test]
fn on_a_host_a_rider_gets_off_where_there_is_room() -> Result<()> {
    use oxel_bodies::{Pose as Place, Shape, Solid};
    let quay = |[x, _]: [f64; 2]| oxel_ground::Column {
        height: if x > 0.5 { -2.5 } else { 0. },
        water_level: Some(-0.2),
        ..Default::default()
    };
    type Land = fn([f64; 2]) -> oxel_ground::Column;
    let lands: [(&str, Land); 2] = [
        ("crate", |_| oxel_ground::Column::default()),
        ("lake", quay),
    ];
    for (what, land) in lands {
        let mut world = Domain::new_empty(land);
        let mut guests = Roster::new(Map::Lake, &mut world);
        guests.attach(&mut world);
        guests.apply(&mut world, 0, wants(Kind::Motorcycle))?;
        let bike = guests.current(0).context("no motorcycle")?;
        let Actor::Rig(rig) = &mut guests.entries[bike].actor else {
            unreachable!()
        };
        let [x, y, z] = rig.at().relative_to(Location::new(0., 0.86, 0.));
        let p = &mut rig.body.position;
        *p = [p[0] - x, p[1] - y, p[2] - z];
        rig.body.orientation = [0., 0., 0., 1.];
        rig.body.sync_wheels();
        if what == "crate" {
            let solid = Solid::new(Shape::cuboid([0.5, 1., 1.5]), 500.);
            let at = Location::new(1.25, 1., 0.);
            guests.bodies.add(&mut world, solid, Place::at(at));
        }
        for tick in 0..(5. / DT) as u32 {
            let rides = f64::from(tick) * DT < 1.;
            let kind = if rides {
                Kind::Motorcycle
            } else {
                Kind::Person
            };
            guests.apply(&mut world, 0, wants(kind))?;
            guests.step(&mut world);
        }
        let person = guests.person(0).context("nobody")?;
        ensure!(
            guests.current(0) == Some(person),
            "{what}: still in the saddle"
        );
        let [x, ..] = guests
            .location(person, &world)
            .at
            .relative_to(Location::ZERO);
        assert!(x < -0.3, "{what}: they stand {x} m to the left");
        assert!(!guests.lies_down(0, Kind::Motorcycle), "{what}: it lies");
    }
    Ok(())
}

/// In a narrow bay they get off over the tail, and in a closed one they stay in the saddle and read
/// why. They were put into one of the crates.
#[test]
fn on_a_host_nobody_gets_off_into_a_crate() -> Result<()> {
    use oxel_bodies::{Pose as Place, Shape, Solid};
    for closed in [false, true] {
        let mut world = Domain::new_empty(|_| oxel_ground::Column::default());
        let mut guests = Roster::new(Map::Lake, &mut world);
        guests.attach(&mut world);
        guests.apply(&mut world, 0, wants(Kind::Motorcycle))?;
        let bike = guests.current(0).context("no motorcycle")?;
        let Actor::Rig(rig) = &mut guests.entries[bike].actor else {
            unreachable!()
        };
        let [x, y, z] = rig.at().relative_to(Location::new(0., 0.86, 0.));
        let p = &mut rig.body.position;
        *p = [p[0] - x, p[1] - y, p[2] - z];
        rig.body.orientation = [0., 0., 0., 1.];
        rig.body.sync_wheels();
        // The ones at the ends leave no gap at the corners.
        let mut walls = vec![
            ([1.35, 1., 0.], [0.75, 1., 1.5]),
            ([-1.35, 1., 0.], [0.75, 1., 1.5]),
        ];
        if closed {
            walls.extend([2.3, -2.3].map(|z| ([0., 1., z], [2.1, 1., 0.8])));
        }
        for (at, half) in &walls {
            let solid = Solid::new(Shape::cuboid(*half), 5000.);
            guests.bodies.add(
                &mut world,
                solid,
                Place::at(Location::new(at[0], at[1], at[2])),
            );
        }
        let mut said = None;
        for tick in 0..(5. / DT) as u32 {
            let kind = if f64::from(tick) * DT < 1. {
                Kind::Motorcycle
            } else {
                Kind::Person
            };
            guests.apply(&mut world, 0, wants(kind))?;
            guests.step(&mut world);
            said = said.or(guests.says(0));
        }
        let rides = guests.current(0) == Some(bike);
        assert_eq!(rides, closed, "closed: {closed}");
        assert_eq!(said == Some(Why::NoRoom), closed, "they read {said:?}");
        if closed {
            // The answer is to that wish only. They ride on and may ask again at once.
            guests.apply(&mut world, 0, wants(Kind::Motorcycle))?;
            assert_eq!(guests.says(0), None);
            continue;
        }
        let person = guests.person(0).context("nobody")?;
        let at = guests.location(person, &world).at;
        let [x, _, z] = at.relative_to(Location::ZERO);
        assert!(x.abs() < 0.3 && z.abs() > 1.3, "they stand at {x}, {z}");
    }
    Ok(())
}

/// Whatever holds them down, the key that puts a vehicle down gets them out.
#[test]
fn on_a_host_whoever_lies_under_a_motorcycle_gets_out_by_key() -> Result<()> {
    // Nobody is told to lift one that stands, so the client goes on asking for its saddle.
    for stands in [false, true] {
        let (mut world, mut guests, bike) = dropped(|_| oxel_ground::Column::default(), 0.)?;
        let person = guests.person(0).context("nobody")?;
        let under = guests.location(bike, &world).at;
        if stands {
            let Actor::Rig(rig) = &mut guests.entries[bike].actor else {
                unreachable!()
            };
            rig.body.orientation = [0., 0., 0., 1.];
            rig.body.position[1] += 0.86 - rig.at().local[1];
            (rig.body.velocity, rig.body.angular_velocity) = ([0.; 3], [0.; 3]);
            rig.body.fallen = false;
            rig.body.side_stand(true);
            rig.body.sync_wheels();
        }
        let Actor::Feet(who) = &mut guests.entries[person].actor else {
            unreachable!()
        };
        let lies = glam::DQuat::from_rotation_x(-1.5).to_array();
        let aside = if stands { 1.6 } else { 0.2 };
        who.release(
            under.translated([aside, 0.1, 0.]),
            0.,
            [0.; 3],
            lies,
            [0.; 3],
        );
        for tick in 0..(3. / DT) as u32 {
            // The client of a rider who was thrown off asks for the saddle a little longer, and
            // still does when they press the key.
            let asks = tick <= 30;
            let mut input = wants(if asks { Kind::Motorcycle } else { Kind::Person });
            input.action = (tick == 30).then_some(crate::Action::Rescue);
            guests.apply(&mut world, 0, input)?;
            guests.step(&mut world);
            assert_eq!(
                guests.lies_down(0, Kind::Motorcycle),
                !stands,
                "stands {stands}, tick {tick}: the bike"
            );
            let Actor::Feet(who) = &guests.entries[person].actor else {
                unreachable!()
            };
            assert!(
                tick >= 30 || who.lies(),
                "stands {stands}: the saddle put them on their feet"
            );
            assert!(
                tick != 30 || !who.lies(),
                "stands {stands}: the key did nothing"
            );
        }
        let Actor::Feet(who) = &guests.entries[person].actor else {
            unreachable!()
        };
        assert!(!who.lies(), "stands {stands}: they still lie there");
    }
    Ok(())
}

/// Dry beyond 4 m, and 3 m deep from 20 m on.
#[cfg(test)]
fn lake([_, z]: [f64; 2]) -> oxel_ground::Column {
    oxel_ground::Column {
        height: (-0.2 * (z - 5.)).clamp(-3., 0.5),
        water_level: Some(0.),
        ..Default::default()
    }
}

/// Both ways: the key that puts a vehicle down, and the one that asks for its saddle.
#[test]
fn on_a_host_a_motorcycle_comes_out_of_deep_water() -> Result<()> {
    for saddle in [false, true] {
        let (mut world, mut guests, bike) = dropped(lake, 32.)?;
        let at = guests.location(bike, &world).at;
        assert!(world.sample(at).water > 2.5, "it is not deep there");
        let mut input = wants(if saddle {
            Kind::Motorcycle
        } else {
            Kind::Person
        });
        if !saddle {
            input.action = Some(crate::Action::Rescue);
        }
        // Who gets on there holds it on the bank.
        input.drive.brake = saddle;
        guests.apply(&mut world, 0, input)?;
        input.action = None;
        assert_eq!(guests.current(0) == Some(bike), saddle);
        for _ in 0..(2. / DT) as u32 {
            guests.step(&mut world);
            guests.apply(&mut world, 0, input)?;
        }
        // Both hubs are clear of it.
        let water = world.sample(guests.location(bike, &world).at).water;
        assert!(water < 0.35, "saddle {saddle}: {water} m of water");
        assert!(
            !guests.lies_down(0, Kind::Motorcycle),
            "it lies on the bank"
        );
    }
    Ok(())
}
