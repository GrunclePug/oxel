//! The same contact shapes and impulses as the lab. Timber already lives
//! in Bodies. An empty pedestrian row has no second body beside its vehicle.
use super::*;
use oxel_bodies::bumps::Mover;
use oxel_ground::{
    Ground, Road,
    systems::{Body, Push, pieces::Pieces},
};

#[derive(Default)]
pub(super) struct Shapes {
    hull: Option<Box<oxel_boat::solid::Hull>>,
    #[cfg(test)]
    received: [f64; 6],
    #[cfg(test)]
    without_spray: Option<Pieces>,
}

impl Entry {
    pub(super) fn present(&self) -> bool {
        match self.actor {
            Actor::Feet(_) => {
                self.aboard.is_none() && (self.driver.is_some() || self.motion.recovery.is_some())
            }
            Actor::Wood(_) => false,
            _ => true,
        }
    }
}

impl Guest for Entry {
    fn first_wheel(&self) -> Option<usize> {
        if let Actor::Rig(r) = &self.actor {
            r.first_wheel()
        } else {
            None
        }
    }
    fn drive(&mut self, road: &mut dyn Road, origin: Location, dt: f64) {
        self.actor
            .guest()
            .expect("moving guest")
            .drive(road, origin, dt);
    }
    fn at(&self) -> Location {
        match &self.actor {
            Actor::Boat(b) => b.at(),
            Actor::Feet(p) => p.at(),
            Actor::Rig(r) => r.at(),
            Actor::Wood(_) => unreachable!("timber belongs to Bodies"),
        }
    }
    fn supports(&self, hold: &mut dyn FnMut(Location)) {
        match &self.actor {
            Actor::Rig(r) => r.supports(hold),
            Actor::Boat(b) => b.supports(hold),
            _ => hold(self.at()),
        }
    }
    fn meet(&mut self, ground: &mut dyn Ground, origin: Location, dt: f64) {
        self.actor
            .guest()
            .expect("moving guest")
            .meet(ground, origin, dt);
    }
    fn undisturbed(&mut self, road: &dyn Road, origin: Location) -> bool {
        self.actor
            .guest()
            .expect("moving guest")
            .undisturbed(road, origin)
    }
    fn vehicle(
        &mut self,
        origin: Location,
    ) -> Option<(&mut oxel_vehicle::Vehicle, oxel_vehicle::Controls)> {
        self.actor.guest()?.vehicle(origin)
    }
}

impl Mover for Entry {
    fn solid(&mut self) -> Vec<(Body, Pieces)> {
        let solids = match &mut self.actor {
            Actor::Boat(b) => vec![
                self.shapes
                    .hull
                    .get_or_insert_with(|| Box::new(oxel_boat::solid::Hull::new(b)))
                    .solid(b),
            ],
            Actor::Feet(p) => vec![p.solid()],
            Actor::Rig(r) => r.solid(),
            Actor::Wood(_) => unreachable!("timber belongs to Bodies"),
        };
        #[cfg(test)]
        if let Some(pieces) = &self.shapes.without_spray {
            return vec![(solids[0].0, pieces.clone())];
        }
        solids
    }
    fn shove(&mut self, _: usize, push: Push) {
        #[cfg(test)]
        for (sum, p) in self.shapes.received.iter_mut().zip(push.six) {
            *sum += p;
        }
        match &mut self.actor {
            Actor::Boat(b) => b.shove(&push.six),
            Actor::Feet(p) => p.hit(push),
            Actor::Rig(r) => {
                r.shove(0, push);
            }
            Actor::Wood(_) => unreachable!("timber belongs to Bodies"),
        }
    }
}

impl Roster {
    pub fn step(&mut self, world: &mut Domain) {
        self.man_boats();
        self.walk_bikes();
        self.sample_riders();
        let focus = self.plan();
        self.register(world);
        let mut met: Vec<_> = self
            .entries
            .iter_mut()
            .enumerate()
            .filter(|(_, e)| e.present())
            .map(|(id, e)| self.collisions.guest(id, e))
            .collect();
        let mut guests: Vec<_> = met
            .iter_mut()
            .map(|g| g as &mut (dyn Guest + Send))
            .collect();
        world.step_among(DT, Default::default(), focus, &mut guests);
        self.spill();
        self.release_riders(world);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::DVec3;
    use oxel_boat::skiff::Design;
    use oxel_bodies::{Pose as Place, Rod, Section, Shape, Solid, Stuff};
    use oxel_ground::Column;

    fn lake(depth: f64) -> (Domain, Roster) {
        let mut world = Domain::new_empty(move |_: [f64; 2]| Column {
            height: -depth,
            water_level: Some(0.),
            ..Column::default()
        });
        let mut guests = Roster::new(Map::Lake, &mut world);
        guests.attach(&mut world);
        guests.bodies.report_impacts(&mut world, Some(0.01));
        (world, guests)
    }

    fn hull(guests: &mut Roster, x: f64, speed: f64) -> usize {
        let mut boat = Design::example().launch(Location::new(x, 0., 0.), 0.);
        boat.load_crew(Some(Default::default())).expect("empty");
        boat.vessel.body.velocity.x = speed;
        guests.add(
            Tag {
                kind: Kind::Skiff,
                owner: Some(0),
            },
            Actor::Boat(Box::new(boat)),
        )
    }

    // Work of the contact impulse alone, before the owners apply buoyancy,
    // drag, shore reactions or engine loads. Include the angular part.
    fn work(body: Body, j: [f64; 6]) -> f64 {
        (0..6)
            .map(|i| {
                let dv: f64 = body.mobility[i].iter().zip(j).map(|(m, p)| m * p).sum();
                j[i] * (body.twist[i] + 0.5 * dv)
            })
            .sum()
    }

    /// Account only for the delivered wrenches. Drag and buoyancy act
    /// separately, so comparing speeds across the whole step would include
    /// energy given to the lake. The delayed part lands on the next tick.
    fn exchange(guests: &mut Roster, world: &mut Domain, ticks: usize) -> f64 {
        let mut loss = 0.;
        let mut transfer = 0.;
        let mut residual = DVec3::ZERO;
        let mut moment = DVec3::ZERO;
        let mut peak = 0_f64;
        for _ in 0..ticks {
            let before = [0, 1].map(|i| guests.entries[i].solid()[0].0);
            guests.step(world);
            for (i, body) in before.into_iter().enumerate() {
                let j = std::mem::take(&mut guests.entries[i].shapes.received);
                let p = DVec3::new(j[0], j[1], j[2]);
                residual += p;
                moment += DVec3::new(j[3], j[4], j[5])
                    + DVec3::from(body.at.relative_to(Location::ZERO)).cross(p);
                if i == 1 {
                    transfer += p.x;
                }
                loss -= work(body, j);
            }
            peak = peak.max(residual.length());
        }
        eprintln!(
            "transfer {transfer:.4} Ns, peak residual {peak:.3e} Ns, final moment {:.3e} Nms, kinetic loss {loss:.4} J",
            moment.length()
        );
        assert!(peak < 1e-6 && moment.length() < 1e-6);
        assert!(loss > 1.);
        transfer
    }

    #[test]
    fn hulls_exchange_momentum_and_lose_energy() {
        let (mut world, mut guests) = lake(4.);
        hull(&mut guests, -0.80, 3.);
        hull(&mut guests, 0.80, -2.);
        assert!(exchange(&mut guests, &mut world, 12) > 100.);
    }

    #[test]
    fn two_close_hulls_going_apart_get_no_push() {
        let (mut world, mut guests) = lake(4.);
        hull(&mut guests, -0.85, -1.);
        hull(&mut guests, 0.85, 1.);
        for _ in 0..5 {
            guests.step(&mut world);
            for e in &guests.entries {
                assert_eq!(e.shapes.received, [0.; 6]);
            }
        }
    }

    #[test]
    fn skiff_strikes_a_parked_and_a_moving_pickup_in_the_shallows() {
        for speed in [0., -1.] {
            let (mut world, mut guests) = lake(0.45);
            hull(&mut guests, -2., 3.);
            let mut r = Rig::on_map(
                1,
                Location::new(0., -0.45, 0.),
                first(1),
                oxel_vehicle::fleet::pickup(),
            );
            if speed != 0. {
                r.take(1, Keys::Owner).expect("pickup owner");
                r.drive(
                    1,
                    oxel_vehicle::Controls {
                        throttle: 0.4,
                        ..Default::default()
                    },
                )
                .expect("driver");
            }
            r.body.velocity[2] = speed;
            r.body.sync_wheels();
            guests.add(
                Tag {
                    kind: Kind::Pickup,
                    owner: Some(1),
                },
                Actor::Rig(Box::new(r)),
            );
            // These wheels throw water onto both bodies, even before
            // contact. Keep the same collision surfaces but exclude that
            // external impulse from this two-body balance.
            for e in &mut guests.entries {
                let (_, pieces) = e.solid().remove(0);
                e.shapes.without_spray = Some(
                    Pieces::new(pieces.iter().cloned().map(|mut p| {
                        p.meets.grains = false;
                        p
                    }))
                    .rubbing(pieces.friction),
                );
            }
            eprintln!("pickup at {speed} m/s");
            assert!(exchange(&mut guests, &mut world, 20) > 10.);
        }
    }

    #[test]
    fn a_post_stops_the_hull_and_a_floating_log_moves() {
        for fixed in [true, false] {
            let (mut world, mut guests) = lake(3.);
            hull(&mut guests, -1., 3.);
            let other = if fixed {
                guests.bodies.lay(
                    &mut world,
                    Solid::new(
                        Shape::Cylinder {
                            radius: 0.08,
                            half: 1.4,
                        },
                        500.,
                    ),
                    Place::at(Location::new(0., -1., 0.)),
                    true,
                )
            } else {
                guests.bodies.add_rod(
                    &mut world,
                    Rod::new(Stuff::WOOD, Section::round(0.12), 2.),
                    Place::at(Location::new(0., 0., -1.))
                        .turned([1., 0., 0.], std::f64::consts::FRAC_PI_2),
                )
            };
            let mut hit = false;
            for _ in 0..12 {
                guests.step(&mut world);
                hit |=
                    guests.bodies.impacts(&world).iter().any(|i| {
                        i.slots.contains(&Some(other)) && i.slots.iter().all(Option::is_some)
                    });
            }
            let j = guests.entries[0].shapes.received[0];
            let speed = guests.bodies.state(&world, other).expect("intact").twist[0];
            eprintln!("fixed {fixed}: hull {j} Ns, struck object {speed} m/s");
            assert!(hit && j < -1.);
            if fixed {
                assert_eq!(speed, 0.);
            } else {
                assert!(speed > 0.1);
            }
        }
    }

    #[test]
    fn a_swimmer_receives_the_other_end_of_the_blow() {
        let (mut world, mut guests) = lake(3.);
        let person = Person::new(Location::new(0., -1., 0.), 0.);
        let id = guests.add(
            Tag {
                kind: Kind::Person,
                owner: Some(1),
            },
            Actor::Feet(Box::new(person)),
        );
        guests.entries[id].driver = Some(1);
        for _ in 0..30 {
            guests.step(&mut world);
        }
        let Actor::Feet(p) = &guests.entries[id].actor else {
            unreachable!()
        };
        assert!(p.swims());
        let x = p.hips().relative_to(Location::ZERO)[0];
        hull(&mut guests, x - 1.15, 3.);
        assert!(exchange(&mut guests, &mut world, 24) < -1.);
    }
}
