//! The lab owns the people. Only their loads and efforts go into the boat.
use super::{Boat, Ground, Helm, Key, Location, Orders, poses};
use glam::{DVec3, Vec3Swizzles};
use oxel_boat::skiff::{Loads, Skiff};
use oxel_walker::{Intent, Person, skeleton::Pose};

#[derive(Default)]
pub(super) struct Crew {
    people: [Option<Rider>; 3],
    pub(super) bailing: Option<f64>,
}

struct Rider {
    who: Person,
    swimming: bool,
    grip: Option<f64>,
    climb: f64,
}

fn hip(s: &Skiff, i: usize) -> DVec3 {
    if i == 0 {
        s.hip()
    } else {
        s.passenger(i - 1).expect("spare thwart")
    }
}

impl Rider {
    fn new() -> Self {
        Self {
            who: Person::new(Location::ZERO, 0.),
            swimming: false,
            grip: None,
            climb: 0.,
        }
    }

    fn fall(&mut self, boat: &Boat, seat: DVec3) {
        let hull = boat.pose();
        let out = (hull.turn * DVec3::Y).with_y(0.).normalize_or(DVec3::X);
        let arm = hull.turn * (seat - hull.centre);
        // Leave with the speed of the seat, including the roll, clear of the side.
        let way = hull.velocity + hull.spin.cross(arm);
        let at = hull
            .at
            .translated((arm + out * (1.1 - arm.dot(out)).max(0.)).to_array());
        self.who.decks.clear();
        self.who.relocate(at, (-out.x).atan2(-out.z));
        self.who.shove((self.who.mass() * way).to_array(), 0.);
        self.swimming = true;
    }

    fn swim(&mut self, boat: &mut Boat, i: usize, helm: &Helm, dt: f64) {
        let p = &mut self.who;
        let c = helm.controls;
        p.intent = if i == 0 {
            Intent::from_view(c.throttle, c.steer, helm.look)
        } else {
            Intent::default()
        };
        if !helm.held.has(Key::B) && self.climb == 0. {
            self.grip = None;
            return;
        }
        let hull = boat.pose();
        let s = boat.skiff().expect("skiff");
        let z = hip(s, i).z;
        let rail = |side| hull.place(s.rail_at(side, z));
        let gap = |side| DVec3::from(rail(side).relative_to(p.hips()));
        let side = self.grip.unwrap_or_else(|| {
            if gap(1.).length_squared() < gap(-1.).length_squared() {
                1.
            } else {
                -1.
            }
        });
        let to = gap(side);
        let reach = to.xz().length();
        let level = boat.vessel.heel().abs() < 15.;
        if self.grip.is_none() {
            p.intent.go = to.xz().normalize_or_zero().to_array();
            if reach > 0.58 || to.y.abs() > 1.12 || (i != 0 && !level) {
                return;
            }
            self.grip = Some(side);
        }
        p.intent = Intent::default();
        // Pull swimmer and rail together. Match the moving rail's velocity
        // and give the hull the other end of the impulse.
        let arm = DVec3::from(rail(side).relative_to(hull.at));
        let drift = hull.velocity + hull.spin.cross(arm) - DVec3::from(p.velocity());
        let out = (hull.turn * DVec3::X).with_y(0.).normalize_or(DVec3::X) * side;
        let error = to + out * 0.32 - DVec3::Y * 0.68;
        let push = p.mass() * (drift + 6. * error).clamp_length_max(2.5) * (7. * dt).min(1.);
        p.shove(push.to_array(), 0.);
        boat.push(rail(side), -push);
        if level {
            self.climb += dt / 1.55;
            if self.climb >= 1. {
                self.swimming = false;
                self.climb = 0.;
                self.grip = None;
            }
        } else {
            self.climb = 0.;
        }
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
                .filter(|r| r.grip.is_some())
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
                r.fall(boat, hip(boat.skiff().expect("skiff"), i));
            }
            if r.swimming {
                r.who.meet(ground, origin, dt);
            }
        }
        self.weigh(boat);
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
                Some(if let Some(side) = r.grip {
                    poses::hang(boat, side, r.who.hips(), r.climb, i.checked_sub(1))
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::craft::boat::skiff;
    use glam::DQuat;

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
        assert!(crew.people[0].as_ref().unwrap().grip.is_none());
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
        passenger.grip = Some(1.);
        passenger.climb = 0.99;
        crew.people[1] = Some(passenger);
        crew.steer(&mut boat, None, 1. / 60.);
        assert!(!crew.people[1].as_ref().unwrap().swimming);
        assert_eq!(boat.body().mass, 198.);
    }
}
