//! The lab owns the people. Only their loads and efforts go into the boat.
use super::{Boat, Ground, Helm, Key, Location, Orders, poses};
use oxel_boat::skiff::Loads;
use oxel_server::crew::{Grip, fall, hip};
use oxel_walker::{Intent, Person, skeleton::Pose};

#[derive(Default)]
pub(super) struct Crew {
    people: [Option<Rider>; 3],
    pub(super) bailing: Option<f64>,
}

struct Rider {
    who: Person,
    swimming: bool,
    grip: Grip,
    leading: oxel_walker::water::Leading,
}

impl Rider {
    fn new() -> Self {
        Self {
            who: Person::new(Location::ZERO, 0.),
            swimming: false,
            grip: Grip::default(),
            leading: Default::default(),
        }
    }

    fn swim(&mut self, boat: &mut Boat, i: usize, helm: &Helm, dt: f64) {
        let p = &mut self.who;
        let c = helm.controls;
        p.intent = if i == 0 {
            Intent::from_view(c.throttle, c.steer, helm.look)
        } else {
            Intent::default()
        };
        self.swimming = !self.grip.pull(p, boat, i, helm.held.has(Key::B), dt);
    }
}

impl Crew {
    pub(super) fn exchange(&mut self, who: &mut Person, entering: bool) {
        let rider = self.people[0].get_or_insert_with(Rider::new);
        let (at, yaw) = (who.at(), who.yaw());
        std::mem::swap(&mut rider.who, who);
        if entering {
            rider.swimming = rider.who.swims();
            rider.who.decks.clear();
        } else if !rider.swimming {
            who.decks.clear();
            who.relocate(at, yaw);
        }
    }

    pub(super) fn weigh(&self, boat: &mut Boat) {
        let seat = |i: usize| {
            self.people[i]
                .as_ref()
                .filter(|r| !r.swimming)
                .map_or(0., |r| r.who.mass())
        };
        let loads = Loads {
            rower: seat(0),
            passengers: [seat(1), seat(2)],
            swimmer: self.people[0]
                .as_ref()
                .filter(|r| r.grip.side.is_some())
                .map_or(0., |r| r.who.mass()),
        };
        boat.load_crew(Some(loads)).expect("skiff crew");
    }

    pub(super) fn steer(&mut self, boat: &mut Boat, helm: Option<&Helm>, dt: f64) -> bool {
        let idle = Helm::default();
        let h = helm.unwrap_or(&idle);
        if helm.is_none() {
            self.people[0] = None;
        } else if !self.people[0].get_or_insert_with(Rider::new).swimming
            && boat.vessel.heel().abs() < 30.
        {
            for (seat, key) in self.people[1..].iter_mut().zip([Key::N, Key::Y]) {
                if h.tapped.has(key) && seat.as_ref().is_none_or(|p| !p.swimming) {
                    *seat = seat.is_none().then(Rider::new);
                }
            }
        }
        for (i, person) in self.people.iter_mut().enumerate() {
            if let Some(r) = person
                && r.swimming
            {
                r.swim(boat, i, h, dt);
            }
        }
        self.weigh(boat);
        boat.crew(Orders {
            row: [h.held.has(Key::J), h.held.has(Key::K)],
            stand: h.held.has(Key::I),
            side: if h.held.has(Key::U) || h.held.has(Key::O) {
                f64::from(h.held.has(Key::U)) - f64::from(h.held.has(Key::O))
            } else {
                h.lean
            },
            right: h.held.has(Key::B),
        });
        let seated = self.people[0].as_ref().is_some_and(|r| !r.swimming);
        self.bailing = (seated
            && h.held.has(Key::B)
            && boat.vessel.heel().abs() < 20.
            && boat.vessel.wells[0].volume > 0.)
            .then(|| (self.bailing.unwrap_or_default() + dt).fract());
        seated
    }

    pub(super) fn meet(
        &mut self,
        boat: &mut Boat,
        ground: &mut dyn Ground,
        origin: Location,
        dt: f64,
    ) {
        let over = boat.vessel.heel().abs() > 70.;
        for (i, person) in self.people.iter_mut().enumerate() {
            let Some(r) = person else { continue };
            if over && !r.swimming {
                r.who.decks.clear();
                fall(&mut r.who, boat, hip(boat.skiff().expect("skiff"), i));
                // The hull already moved through this tick. Start free
                // integration at this pose on the next tick.
                r.swimming = true;
            } else if r.swimming {
                r.who.meet(ground, origin, dt);
            }
            let entering = if r.swimming {
                r.who.tumbles().map(|_| r.who.shown().pose())
            } else if boat.vessel.heel().abs() > 28. {
                Some(if i == 0 {
                    poses::row(boat)
                } else {
                    poses::passenger(boat, hip(boat.skiff().expect("skiff"), i))
                })
            } else {
                None
            };
            if let Some(pose) = entering {
                r.leading.meet(&pose, ground, origin, dt, r.who.prints + i);
            } else {
                r.leading = Default::default();
            }
        }
        self.weigh(boat);
    }

    pub(super) fn swimmers(&mut self) -> impl Iterator<Item = &mut Person> {
        self.people
            .iter_mut()
            .flatten()
            .filter(|r| r.swimming)
            .map(|r| &mut r.who)
    }

    pub(super) fn swimmer(&self) -> Option<&Person> {
        self.people[0]
            .as_ref()
            .filter(|r| r.swimming)
            .map(|r| &r.who)
    }

    pub(super) fn supports(&self, hold: &mut dyn FnMut(Location)) {
        for r in self.people.iter().flatten().filter(|r| r.swimming) {
            hold(r.who.at());
        }
    }

    pub(super) fn poses(&self, boat: &Boat) -> Vec<Pose> {
        self.people
            .iter()
            .enumerate()
            .filter_map(|(i, p)| {
                let r = p.as_ref()?;
                Some(if let Some(side) = r.grip.side {
                    poses::hang(boat, side, r.who.hips(), r.grip.climb, i.checked_sub(1))
                } else if r.swimming {
                    r.who.shown().pose()
                } else if i == 0 {
                    self.bailing
                        .map_or_else(|| poses::row(boat), |p| super::bail::scoop(boat, p))
                } else {
                    poses::passenger(boat, hip(boat.skiff().expect("skiff"), i))
                })
            })
            .collect()
    }
}

/// Keep network articulation separate from local prediction. Both
/// cameras draw the same thwarts, oars and hands from the host sample.
pub(super) struct Shared {
    pub model: Boat,
    pub bail: Option<f64>,
    places: [bool; 3],
    hang: Option<(Location, f64, f64)>,
}

impl Shared {
    pub fn new(boat: &Boat) -> Self {
        Self {
            model: boat.clone(),
            bail: None,
            places: [false; 3],
            hang: None,
        }
    }

    pub fn follow(
        &mut self,
        boat: &Boat,
        crew: oxel_server::Crew,
        places: [bool; 3],
        swimmer: Option<Location>,
    ) {
        let pose = boat.pose();
        let shift = pose.at.relative_to(self.model.pose().at);
        let body = &mut self.model.vessel.body;
        body.at += glam::DVec3::from(shift);
        body.turn = pose.turn;
        body.velocity = pose.velocity;
        self.model.show_stroke(crew.stroke);
        self.bail = crew.bail;
        self.places = places;
        self.hang = crew
            .recovery
            .and_then(|g| Some((swimmer?, g.side?, g.climb)));
    }

    pub fn poses(&self) -> Vec<Pose> {
        let b = &self.model;
        let mut shown = Vec::new();
        if let Some((hips, side, climb)) = self.hang {
            shown.push(poses::hang(b, side, hips, climb, None));
        } else if self.places[0] {
            shown.push(
                self.bail
                    .map_or_else(|| poses::row(b), |p| super::bail::scoop(b, p)),
            );
        }
        for (i, &here) in self.places.iter().enumerate().skip(1) {
            if here {
                shown.push(poses::passenger(b, hip(b.skiff().expect("skiff"), i)));
            }
        }
        shown
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::craft::boat::skiff;
    use glam::DQuat;

    #[test]
    fn each_swimmer_receives_their_own_blow() {
        use super::super::{Launch, Mover, Push};
        let mut launch = Launch::with(skiff());
        let crew = launch.crew.as_mut().unwrap();
        for i in [0, 2] {
            let mut rider = Rider::new();
            rider.swimming = true;
            rider.who.relocate(Location::new(i as f64, 0., 0.), 0.);
            crew.people[i] = Some(rider);
        }
        let bodies = launch.solid();
        assert_eq!(bodies.len(), 3);
        launch.shove(
            2,
            Push {
                six: [8., 0., 0., 0., 0., 0.],
                ..Default::default()
            },
        );
        let after = launch.solid();
        assert_eq!(after[0].0.twist, bodies[0].0.twist);
        assert_eq!(after[1].0.twist, bodies[1].0.twist);
        assert_eq!(after[2].0.twist[0], 0.1);
    }

    #[test]
    fn a_swimmer_must_reach_the_rail_before_the_boat_turns() {
        let mut boat = skiff();
        boat.vessel.body.turn = DQuat::from_rotation_z(2.9);
        let mut crew = Crew::default();
        let helm = Helm {
            held: [Key::B, Key::J].into_iter().collect(),
            ..Helm::default()
        };
        let mut rider = Rider::new();
        rider.swimming = true;
        rider.who.relocate(Location::new(8., -1., 0.), 0.);
        crew.people[0] = Some(rider);
        let dt = 1. / 60.;
        assert!(!crew.steer(&mut boat, Some(&helm), dt));
        assert_eq!(boat.body().mass, 118.);
        let swimmer = crew.swimmer().unwrap();
        assert!(swimmer.intent.go[0] < -0.9);
        assert!(crew.people[0].as_ref().unwrap().grip.side.is_none());
        let mut free = boat.clone();
        free.crew(Orders::default());
        for b in [&mut boat, &mut free] {
            b.vessel.step(&oxel_boat::body::Sea::default(), dt);
        }
        assert_eq!(boat.body().spin, free.body().spin);
    }

    #[test]
    fn passengers_keep_climbing_when_the_helm_is_vacant() {
        let mut boat = skiff();
        let mut crew = Crew::default();
        let mut passenger = Rider::new();
        passenger.swimming = true;
        passenger.grip.side = Some(1.);
        passenger.grip.climb = 0.99;
        crew.people[1] = Some(passenger);
        crew.steer(&mut boat, None, 1. / 60.);
        assert!(!crew.people[1].as_ref().unwrap().swimming);
        assert_eq!(boat.body().mass, 198.);
    }
}
