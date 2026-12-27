//! Only a person's row records where they sit. When a boat moves the
//! person's feet travel with it, out of the solver until they step off.
use super::*;
use crate::{
    Aboard, Crew,
    crew::{Grip, fall, hip},
};
use glam::DVec3;
use oxel_boat::skiff::{Loads, Orders};

const REACH: f64 = 3.65;

#[derive(Default)]
pub(super) struct Motion {
    pub orders: Orders,
    pub bail: Option<f64>,
    pub recovery: Option<Grip>,
}

impl Roster {
    pub(super) fn person(&self, seat: u8) -> Option<usize> {
        self.entries
            .iter()
            .position(|e| e.tag.owner == Some(seat) && e.tag.kind == Kind::Person)
    }

    // Remember the last place for rejoining, but only a connected
    // person's weight is aboard. Anyone else can take the empty place.
    pub(super) fn occupied(&self, e: &Entry) -> Option<Aboard> {
        let (boat, place) = e.aboard?;
        let driver = if place == 0 {
            self.entries.get(boat)?.driver
        } else {
            e.driver
        };
        (driver.is_some() && driver == e.tag.owner).then_some(Aboard { boat, place })
    }

    pub(super) fn embark(&mut self, world: &mut Domain, id: usize, seat: u8) {
        let e = &self.entries[id];
        let Actor::Feet(person) = &e.actor else {
            return;
        };
        if e.aboard.is_some() || person.lies() {
            return;
        }
        let mut nearest = REACH;
        let mut choice = None;
        for (boat, hull) in self.entries.iter().enumerate() {
            let Actor::Boat(b) = &hull.actor else {
                continue;
            };
            let Some(s) = b.skiff() else { continue };
            let pose = b.pose();
            if b.vessel.heel().abs() > 30.
                || (pose.velocity - DVec3::from(person.velocity())).length() > 3.
            {
                continue;
            }
            for place in 1..=2 {
                let berth = Aboard { boat, place };
                if self.entries.iter().any(|r| self.occupied(r) == Some(berth)) {
                    continue;
                }
                let Some(at) = s.passenger(usize::from(place - 1)) else {
                    continue;
                };
                let d = DVec3::from(pose.place(at).relative_to(person.hips())).length();
                if d < nearest {
                    nearest = d;
                    choice = Some(berth);
                }
            }
        }
        if let Some(berth) = choice {
            let saved = (berth.boat, berth.place);
            if let Some(was) = self.entries.iter().position(|r| r.aboard == Some(saved)) {
                self.disembark(was, false);
            }
            self.drop_wood(seat, world, false);
            self.entries[id].aboard = Some(saved);
            self.dirty = true;
        }
    }

    pub(super) fn disembark(&mut self, id: usize, over: bool) {
        let Some((boat, place)) = self.entries[id].aboard.take() else {
            return;
        };
        self.dirty = true;
        let [e, hull] = self
            .entries
            .get_disjoint_mut([id, boat])
            .expect("person and boat");
        let (Actor::Feet(p), Actor::Boat(b)) = (&mut e.actor, &hull.actor) else {
            unreachable!()
        };
        let seat = hip(b.skiff().expect("skiff"), place.into());
        let at = b.pose().place(seat);
        e.motion = Motion::default();
        if !over
            && let Some(deck) = self
                .decks
                .iter()
                .filter_map(|d| {
                    let q = DQuat::from_array(d.turn);
                    let local = q.inverse() * DVec3::from(at.relative_to(d.at));
                    let [low, high] = *d.boxes.first()?;
                    let to = DVec3::new(
                        local.x.clamp(low[0] + 0.3, high[0] - 0.3),
                        high[1],
                        local.z.clamp(low[2] + 0.3, high[2] - 0.3),
                    );
                    let gap = to.distance(local);
                    (gap < REACH).then(|| (gap, d.at.translated((q * to).to_array())))
                })
                .min_by(|a, b| a.0.total_cmp(&b.0))
        {
            p.relocate(deck.1, 0.);
        } else {
            fall(p, b, seat);
            if over && place == 0 {
                e.motion.recovery = Some(Grip::default());
            }
        }
    }

    pub(super) fn location(&self, id: usize, world: &Domain) -> Pose {
        let e = &self.entries[id];
        let mut pose = e.actor.pose(&self.bodies, world);
        if let Some((boat, place)) = e.aboard
            && let Actor::Boat(b) = &self.entries[boat].actor
        {
            let hull = b.pose();
            let at = hull.place(hip(b.skiff().expect("skiff"), place.into()));
            let arm = DVec3::from(at.relative_to(hull.at));
            pose.at = at.translated([0., -0.95, 0.]);
            pose.turn = hull.turn.to_array();
            pose.velocity = (hull.velocity + hull.spin.cross(arm)).to_array();
        }
        pose
    }

    pub(super) fn crew(&self, e: &Entry) -> Option<Crew> {
        let Actor::Boat(b) = &e.actor else {
            return None;
        };
        Some(Crew {
            stroke: b.stroke()?,
            bail: e.motion.bail,
            recovery: e
                .driver
                .and_then(|seat| self.person(seat))
                .and_then(|i| self.entries[i].motion.recovery),
        })
    }

    pub(super) fn man_boats(&mut self) {
        for boat in 0..self.entries.len() {
            if self.entries[boat].tag.kind != Kind::Skiff {
                continue;
            }
            let mut loads = Loads::default();
            let mut orders = [Orders::default(); 2];
            if let Some(id) = self.entries[boat].driver.and_then(|seat| self.person(seat)) {
                let [r, hull] = self
                    .entries
                    .get_disjoint_mut([id, boat])
                    .expect("rower and skiff");
                if let Some(grip) = &mut r.motion.recovery
                    && let (Actor::Feet(p), Actor::Boat(b)) = (&mut r.actor, &mut hull.actor)
                {
                    if grip.pull(p, b, 0, hull.motion.orders.right, DT) {
                        r.aboard = Some((boat, 0));
                        r.motion.recovery = None;
                        self.dirty = true;
                    } else if grip.side.is_some() {
                        loads.swimmer = p.mass();
                    }
                }
            }
            for e in &self.entries {
                if let Some(a) = self.occupied(e)
                    && a.boat == boat
                    && let Actor::Feet(p) = &e.actor
                {
                    if a.place == 0 {
                        loads.rower = p.mass();
                    } else {
                        let i = usize::from(a.place - 1);
                        loads.passengers[i] = p.mass();
                        orders[i] = e.motion.orders;
                    }
                }
            }
            let e = &mut self.entries[boat];
            let Actor::Boat(b) = &mut e.actor else {
                unreachable!()
            };
            b.load_crew(Some(loads)).expect("occupied thwarts");
            b.passengers(orders);
            b.crew(e.motion.orders);
            if loads.rower == 0. {
                b.controls.throttle = 0.;
                b.controls.wheel = 0.;
            }
            e.motion.bail = (loads.rower > 0.
                && e.motion.orders.right
                && b.vessel.heel().abs() < 20.
                && b.vessel.wells[0].volume > 0.)
                .then(|| (e.motion.bail.unwrap_or_default() + DT).fract());
        }
    }

    pub(super) fn spill(&mut self) {
        for id in 0..self.entries.len() {
            if let Some(a) = self.occupied(&self.entries[id])
                && let Actor::Boat(b) = &self.entries[a.boat].actor
                && b.vessel.heel().abs() > 70.
            {
                self.disembark(id, true);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Action, Client};
    use oxel_ground::Column;
    use std::{net::Ipv4Addr, thread};

    const LAKE: Scene = Scene {
        map: Map::Lake,
        create: || {
            Domain::new_empty(|_: [f64; 2]| Column {
                height: -4.,
                water_level: Some(0.),
                ..Default::default()
            })
        },
        fittings: || {
            use oxel_ground::systems::pieces::{Piece, Pieces};
            let top = [[-1., 0.3, -12.], [1., 0.5, 3.]];
            let deck = oxel_walker::Deck {
                boxes: vec![top],
                sides: false,
                ..Default::default()
            };
            vec![(deck, Pieces::new([Piece::block(top)]))]
        },
    };

    fn play(seat: u8, action: Option<Action>) -> Input {
        Input {
            seat: Some(seat),
            film: 2,
            map: Map::Lake,
            action,
            craft: Some(if seat == 0 { Kind::Skiff } else { Kind::Person }),
            ..Default::default()
        }
    }

    #[test]
    fn the_swimmer_can_reach_the_rail_with_contacts_enabled() -> Result<()> {
        let mut world = (LAKE.create)();
        let mut guests = Roster::new(Map::Lake, &mut world);
        guests.attach(&mut world);
        let mut helm = play(0, None);
        let mut over = false;
        for t in 0..960 {
            helm.crew.stand = (45..355).contains(&t);
            helm.crew.side = f64::from((120..355).contains(&t));
            helm.crew.right = t >= 355;
            guests.apply(&mut world, 0, helm)?;
            guests.step(&mut world);
            let row = &guests.entries[guests.person(0).unwrap()];
            over |= row.motion.recovery.is_some();
            let Actor::Boat(b) = &guests.entries[0].actor else {
                unreachable!()
            };
            if t % 60 == 0 {
                let Actor::Feet(p) = &row.actor else {
                    unreachable!()
                };
                let s = b.skiff().unwrap();
                let gap = [-1., 1.].map(|side| {
                    b.pose()
                        .place(s.rail_at(side, s.hip().z))
                        .relative_to(p.hips())
                });
                eprintln!(
                    "recovery tick {t} heel {:.1} grip {:?} gap {gap:.2?}",
                    b.vessel.heel(),
                    row.motion.recovery
                );
            }
            if over && row.aboard.is_some() {
                assert!(b.vessel.heel().abs() < 20.);
                return Ok(());
            }
        }
        panic!("capsized {over}, never climbed in");
    }

    #[test]
    fn real_loads_fill_distinct_places_and_leave_on_capsize() -> Result<()> {
        let mut world = (LAKE.create)();
        let mut guests = Roster::new(Map::Lake, &mut world);
        guests.install(&mut world, LAKE);
        guests.apply(&mut world, 0, play(0, None))?;
        let boat = guests.current(0).unwrap();
        for i in 1..=3 {
            guests.apply(&mut world, i, play(i, None))?;
            let id = guests.person(i).unwrap();
            let Actor::Feet(p) = &mut guests.entries[id].actor else {
                unreachable!()
            };
            p.relocate(Location::new(0.5, 0.5, 1.), 0.);
            p.build.mass = 53. + 10. * f64::from(i);
            guests.apply(&mut world, i, play(i, Some(Action::Enter)))?;
            assert_eq!(guests.entries[id].aboard, (i < 3).then_some((boat, i)));
        }
        guests.man_boats();
        let Actor::Boat(b) = &mut guests.entries[boat].actor else {
            unreachable!()
        };
        assert_eq!(b.body().mass, 118. + 80. + 63. + 73.);
        b.vessel.body.turn = DQuat::from_rotation_z(1.5);
        b.vessel.body.velocity.x = 2.;
        guests.spill();
        guests.man_boats();
        let Actor::Boat(b) = &guests.entries[boat].actor else {
            unreachable!()
        };
        assert_eq!(b.body().mass, 118.);
        for seat in 0..=2 {
            let person = &guests.entries[guests.person(seat).unwrap()];
            assert!(person.aboard.is_none());
            let Actor::Feet(p) = &person.actor else {
                unreachable!()
            };
            assert!((p.velocity()[0] - 2.).abs() < 1e-8);
        }
        Ok(())
    }

    #[test]
    fn an_empty_thwart_can_be_reclaimed_until_someone_else_boards() -> Result<()> {
        let mut world = (LAKE.create)();
        let mut guests = Roster::new(Map::Lake, &mut world);
        guests.install(&mut world, LAKE);
        guests.apply(&mut world, 0, play(0, None))?;
        for seat in 1..=2 {
            guests.apply(&mut world, seat, play(seat, None))?;
            let id = guests.person(seat).unwrap();
            let Actor::Feet(p) = &mut guests.entries[id].actor else {
                unreachable!()
            };
            p.relocate(Location::new(0.5, 0.5, 1.), 0.);
            guests.apply(&mut world, seat, play(seat, Some(Action::Enter)))?;
            assert_eq!(guests.view(&world)[id].aboard.unwrap().place, 1);
            if seat == 1 {
                guests.release(seat, &mut world);
                assert_eq!(guests.view(&world)[id].aboard, None);
                guests.man_boats();
                let Actor::Boat(b) = &guests.entries[0].actor else {
                    unreachable!()
                };
                assert_eq!(b.body().mass, 198.);
                guests.apply(&mut world, seat, play(seat, None))?;
                assert_eq!(guests.view(&world)[id].aboard.unwrap().place, 1);
                guests.release(seat, &mut world);
            }
        }
        guests.apply(&mut world, 1, play(1, None))?;
        assert_eq!(guests.view(&world)[guests.person(1).unwrap()].aboard, None);
        Ok(())
    }

    #[test]
    fn a_returning_helm_can_choose_to_walk() -> Result<()> {
        let mut world = (LAKE.create)();
        let mut guests = Roster::new(Map::Lake, &mut world);
        guests.install(&mut world, LAKE);
        guests.apply(&mut world, 0, play(0, None))?;
        guests.release(0, &mut world);
        let mut walk = play(0, None);
        walk.craft = Some(Kind::Person);
        guests.apply(&mut world, 0, walk)?;
        let id = guests.person(0).unwrap();
        assert_eq!(guests.entries[id].aboard, None);
        assert_eq!(guests.current(0), Some(id));
        Ok(())
    }

    #[test]
    fn a_log_shares_the_skiffs_water_without_saving_a_second_hull() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("water");
        let mut game = Game::open(&file, 5, LAKE)?;
        let mut row = play(0, None);
        row.crew.row = [true, true];
        game.apply(0, row)?;
        for _ in 0..30 {
            game.step();
        }
        game.leave(0);
        game.save(true)?;
        let saved = game.guests.view(&game.domain);
        game.apply(0, row)?;
        let mut live = Vec::with_capacity(120);
        for _ in 0..120 {
            game.step();
            live.push(game.guests.view(&game.domain));
        }
        game.saves.finish()?;
        let mut back = Game::open(&file, 5, LAKE)?;
        assert_eq!(saved, back.guests.view(&back.domain));
        back.apply(0, row)?;
        for (tick, expected) in live.into_iter().enumerate() {
            back.step();
            let restored = back.guests.view(&back.domain);
            assert_eq!(expected, restored, "diverged at tick {tick}");
            if tick == 0 {
                for kind in [Kind::Skiff, Kind::Wood, Kind::Person] {
                    assert_eq!(restored.iter().filter(|row| row.kind == kind).count(), 1);
                }
            }
        }
        back.save(true)?;
        back.saves.finish()?;
        Ok(())
    }

    #[test]
    fn two_clients_walk_board_heel_and_step_ashore() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("jetty");
        let listener = Listener::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0))?;
        let (tx, rx) = std::sync::mpsc::channel();
        let host = thread::spawn(move || {
            super::super::super::run(listener, &file, 5, LAKE, None, Some(tx))
                .inspect_err(|err| eprintln!("Lake host stopped: {err:#}"))
        });
        let (at, _) = rx.recv()?;
        let mut a = Client::connect(at)?;
        let mut b = Client::connect(at)?;
        let mut roll = 0_f64;
        let mut lift = 0_f64;
        let mut start = None;
        for tick in 0..275 {
            let action = match tick {
                1 | 175 => Some(Action::Enter),
                270 => Some(Action::Exit),
                _ => None,
            };
            let mut walk = play(1, action);
            walk.drive.throttle = f64::from((1..165).contains(&tick));
            walk.crew.stand = (195..255).contains(&tick);
            walk.crew.side = if walk.crew.stand { 0.45 } else { 0. };
            let mut helm = play(0, None);
            helm.crew.row = [(185..225).contains(&tick); 2];
            let (one, two) = thread::scope(|s| -> Result<_> {
                let other = s.spawn(|| b.exchange(walk));
                Ok((a.exchange(helm)?, other.join().expect("passenger")?))
            })?;
            assert_eq!(one.tick, two.tick);
            assert_eq!(one.guests, two.guests);
            let boat = one.mine().context("helm")?;
            let p = two.mine().context("passenger")?;
            let relative = p.pose.at.relative_to(boat.pose.at);
            let here = p.pose.at.relative_to(Location::ZERO);
            if tick % 45 == 0 || matches!(tick, 174 | 175 | 269 | 270) {
                eprintln!(
                    "tick {tick}: walker {here:.2?}, relative {relative:.2?}, aboard {:?}",
                    p.aboard
                );
            }
            assert!(boat.crew.is_some());
            if tick == 0 {
                let log = one
                    .guests
                    .iter()
                    .find(|r| r.kind == Kind::Wood)
                    .context("floating timber")?;
                let offset = log.pose.at.relative_to(boat.pose.at);
                assert!(offset[1].abs() < 0.5 && offset[2] > 3.);
            }
            assert_eq!(
                p.aboard.is_some(),
                (175..270).contains(&tick),
                "tick {tick}: {relative:?}"
            );
            if let Some(seat) = p.aboard {
                assert_eq!(seat.boat, boat.id);
                let q = DQuat::from_array(boat.pose.turn);
                let h = q.inverse() * (DVec3::from(relative) + DVec3::Y * 0.95);
                lift = lift.max(h.y - *start.get_or_insert(h.y));
                roll = roll.max((q * DVec3::Y).x.abs());
            } else {
                assert!((here[1] - 0.5).abs() < 0.18);
            }
        }
        eprintln!(
            "seat rises {lift:.3} m, heel {:.2} degrees",
            libm::asin(roll).to_degrees()
        );
        assert!(lift > 0.29 && roll > 0.04);
        for (i, client) in [a, b].iter_mut().enumerate() {
            client.exchange(Input {
                leave: true,
                ..play(i as u8, None)
            })?;
        }
        host.join().expect("host")?;
        Ok(())
    }
}
