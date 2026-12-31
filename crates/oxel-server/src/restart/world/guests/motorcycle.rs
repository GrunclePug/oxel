//! A seated operator and a person holding the bar are mutually exclusive.
//! A dropped connection releases both grips. The hinge and machine keep
//! whatever physical state they had at that instant.
use super::*;
use oxel_walker::motorcycle::Hold;

#[derive(Clone, Copy)]
pub(super) struct Lead {
    bike: usize,
    person: usize,
    drive: oxel_vehicle::Controls,
    hold: Hold,
    tap: bool,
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
            matches!(&e.actor,Actor::Rig(r) if glam::DVec3::from(p.hips().relative_to(r.at())).length()<2.8)
        }) else { return false; };
        *slot = Some(Lead {
            bike,
            person,
            drive: Default::default(),
            hold: Hold::default(),
            tap: true,
        });
        true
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

    pub(super) fn walk_bikes(&mut self) {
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
            p.hands = [None; 2];
            p.brace = [0.; 2];
            if from.aboard.is_some() || from.driver.is_none() || to.driver.is_some() {
                *slot = None;
                r.body.lead_bars(None);
                continue;
            }
            let at = r.at();
            handler.hold.guide(
                p,
                &mut r.body,
                at,
                handler.drive,
                std::mem::take(&mut handler.tap),
                DT,
            );
            if handler.hold.active() {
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
            && let Some(hands) = handler.hold.grips(&r.body, r.at())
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
    guests.sample_riders();
    let Actor::Rig(rig) = &mut guests.entries[machine].actor else {
        unreachable!()
    };
    rig.body
        .apply_impulse_at_point([0., 0., -2100.], rig.body.center_of_mass());
    guests.release_riders(&mut world);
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
    assert!(who.lies() && who.velocity()[2] > 15.);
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
