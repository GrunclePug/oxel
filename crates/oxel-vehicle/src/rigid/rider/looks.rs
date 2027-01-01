//! Look along the tracks for stones, ledges and holes. The rider gets up on the pegs before
//! the front wheel is there, takes the weight off it, and stays up until the rear has passed.
use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub(in crate::rigid) struct Ahead {
    /// How far ahead of the front wheel they have seen the way, m.
    seen: f64,
    /// The way to the nearest rough place in front of that wheel and to the last one, m. They
    /// are behind it once negative.
    rough: Option<[f64; 2]>,
    /// The same to where both wheels were last in the air.
    lands: Option<f64>,
    /// The heading of the way that they looked over, rad. Whoever gets on looks again.
    #[serde(skip)]
    way: Option<f64>,
    /// How far the wheel has gone to the side of that way, m.
    #[serde(skip)]
    aside: f64,
}

/// What they do about a rough place.
#[derive(Clone, Copy, Default)]
pub(super) struct Sees {
    /// How far they rise from the saddle, and how far forward they go at a walk, m.
    pub rise: f64,
    pub fore: f64,
    /// Extra travel of the knees for a lip, m.
    pub stroke: f64,
    /// Where they are along the machine at speed, m, and how much of that it is, 0 to 1.
    pub back: f64,
    pub fast: f64,
}

impl Ahead {
    pub(super) fn climbing(&self, approach: f64, base: f64) -> bool {
        self.rough
            .is_some_and(|[first, last]| first <= approach && last >= -base)
    }

    pub(super) fn landing(&self) -> bool {
        self.lands.is_some()
    }

    pub(in crate::rigid) fn valid(&self) -> bool {
        self.seen.is_finite()
            && self
                .rough
                .iter()
                .flatten()
                .chain(&self.lands)
                .all(|x| x.is_finite())
    }
}

impl Vehicle {
    /// Look at the next stretch, and get ready for what is there.
    pub(super) fn looks(&mut self, ground: &impl Road, dt: f64) -> Sees {
        let Some(rider) = &self.build.rider else {
            return Sees::default();
        };
        let how = &rider.ways.ledge;
        let Some(mut look) = self.stance.as_deref().map(|s| s.ahead) else {
            return Sees::default();
        };
        let (front, rear) = (&self.wheels[0], &self.wheels[1]);
        let base = front.mount.at[2] - rear.mount.at[2];
        let speed = dot(self.velocity, self.forward());
        look.seen = (look.seen - speed * dt).max(0.);
        let passed = -base - how.stays * speed.max(1.);
        look.rough = look
            .rough
            .map(|place| place.map(|z| z - speed * dt))
            .filter(|place| place[1] >= passed);
        look.lands = look.lands.map(|z| z - speed * dt).filter(|&z| z >= passed);
        if front.clear(ground).min(rear.clear(ground)) > how.drop {
            look.lands = Some(0.);
        }
        if speed < how.from {
            look = Ahead::default();
        } else {
            let axle = rotate(self.orientation, front.local_axle());
            let forward = unit_or(cross(axle, Y), Z);
            let [nearest, farthest] = how.between;
            let far = (how.sees * speed).clamp(nearest, farthest);
            // In a turn or a slide the wheel goes somewhere else. Once that is a tyre beside the
            // way they looked over, they look again from the wheel on. What it is on stays.
            let heading = forward[0].atan2(forward[2]);
            let way = *look.way.get_or_insert(heading);
            let arm = sub(front.position, self.position);
            let goes = add(self.velocity, cross(self.angular_velocity, arm));
            look.aside += (goes[0] * way.cos() - goes[2] * way.sin()) * dt;
            let there = look.aside + (heading - way).sin() * look.seen;
            if look.aside.abs().max(there.abs()) > front.mount.tyre.width {
                look.rough = look
                    .rough
                    .filter(|[first, _]| *first <= 0.)
                    .map(|[first, last]| [first, last.min(0.)]);
                (look.seen, look.way, look.aside) = (0., Some(heading), 0.);
            }
            // Once they see the next stretch they look all over it.
            while look.seen + how.steps <= far {
                look.seen += how.steps;
                let at = add(front.position, scale(forward, look.seen));
                if self.rough_at(rider, at, forward, axle, ground) {
                    let first = look.rough.map_or(look.seen, |[first, _]| first);
                    look.rough = Some([first, look.seen]);
                }
            }
        }
        let feet = self.feet();
        let s = self.stance.as_deref_mut().expect("somebody rides");
        s.ahead = look;
        let pegs = 1. - feet[0].max(feet[1]);
        let Some([first, last]) = look.rough else {
            return Sees {
                rise: look.lands.map_or(0., |_| pegs * how.high),
                ..Sees::default()
            };
        };
        // Back over the rear wheel until the front one is up, and then forward to let the rear
        // one come after it.
        let over = ((last + 0.5 * base) / (0.5 * base)).clamp(-1., 1.);
        let fore = if first > 0. || over > 0. {
            -how.aft * over
        } else {
            -how.fore * over
        };
        let [walks, climbs] = how.climbs;
        let fast = if look.lands.is_some() {
            0.
        } else {
            pegs * ((speed - walks) / (climbs - walks).max(0.01)).clamp(0., 1.)
        };
        let mut stroke = 0.;
        // At a drop, ride up with the fork if the rear will still
        // be on level ground when the front comes off the lip.
        // If both are already climbing, let the machine come up
        // under bent knees instead. Start one knee stroke early.
        let lead = speed / rider.ways.trunk.knees;
        if fast > 0. && last > -base && last < base + lead {
            let axle = rotate(self.orientation, front.local_axle());
            let forward = unit_or(cross(axle, Y), Z);
            let height = |ahead: f64| {
                let [x, _, z] = add(front.position, scale(forward, last + ahead));
                ground.height(x, z)
            };
            let step = how.steps;
            let lip = height(-step);
            if lip - height(step) > how.drop {
                let rear = height(-base);
                let starts = front.mount.spring.stands.max(how.bump);
                let climb = stance::ease((lip - rear) / starts);
                let both = stance::ease((rear - height(-2. * base)) / starts);
                let load = stance::ease(1. - (last - base) / lead);
                let clear = stance::ease(1. + last / base);
                let extend = stance::ease(1. + last / step);
                let high = rider.ways.trunk.tall;
                let goal = high * extend * (1. - both);
                stroke = fast * climb * load * clear * (goal - how.high);
            }
        }
        Sees {
            rise: pegs * how.high,
            stroke,
            fore: pegs * fore,
            back: -how.hangs,
            // Once the rear wheel is over they come back to the middle.
            fast,
        }
    }

    /// Whether something stands out of the ground there, or the ground makes a step.
    fn rough_at(
        &self,
        rider: &Rider,
        at: Vec3,
        forward: Vec3,
        axle: Vec3,
        ground: &impl Road,
    ) -> bool {
        let how = &rider.ways.ledge;
        let height = |z: f64| {
            let [x, _, z] = add(at, scale(forward, z));
            ground.height(x, z)
        };
        let half = 0.5 * how.steps;
        let floor = height(0.);
        let bend = height(half) + height(-half) - 2. * floor;
        if bend.abs() > how.bump {
            return true;
        }
        let Some((origin, obstacles)) = ground.obstacles() else {
            return false;
        };
        // As if the wheel stood there.
        let radius = self.wheels[0].mount.tyre.radius;
        let hub = origin.translated([at[0], floor + radius, at[2]]);
        if !obstacles.near(hub, self.moulds[0].reach() + how.near) {
            return false;
        }
        let mut raised = false;
        obstacles.contacts(hub, &self.moulds[0], axle, how.near, &mut |hit| {
            raised |= hit.arm[1] + radius > how.rock;
        });
        raised
    }
}

/// They had looked over the old way up to its end, and after a turn saw only what was beyond.
#[test]
fn a_rock_on_a_new_way_is_seen_in_time() {
    use oxel_systems::ground::{Ground, Surface};
    struct Rock([f64; 2]);
    impl Ground for Rock {
        fn sample(&self, x: f64, z: f64) -> Surface {
            let far = (x - self.0[0]).hypot(z - self.0[1]);
            Surface {
                height: 0.15 * f64::from(u8::from(far < 0.3)),
                ..Default::default()
            }
        }
    }
    impl Road for Rock {}
    for hz in [30, 60, 144] {
        let dt = 1. / f64::from(hz);
        let mut road = Rock([1e3, 1e3]);
        let mut v = Vehicle::new(crate::fleet::motorcycle()).put(0., 0., 0., &road);
        v.roll_at(10.);
        let rolls = crate::Controls::default();
        for _ in 0..hz / 3 {
            v.step(dt, rolls, &mut road);
        }
        let ahead = |v: &Vehicle| v.stance.as_ref().expect("a rider").ahead;
        assert!(ahead(&v).seen > 5. && ahead(&v).rough.is_none());
        // They turn by 17° onto a way with a rock 3 m ahead of the wheel.
        let (s, c) = 0.15_f64.sin_cos();
        v.orientation = [0., s, 0., c];
        v.roll_at(10.);
        let [x, _, z] = v.wheels[0].position;
        let way = v.forward();
        road.0 = [x + 3. * way[0], z + 3. * way[2]];
        v.step(dt, rolls, &mut road);
        let seen = ahead(&v).rough.expect("the rock");
        assert!((2. ..3.2).contains(&seen[0]), "{hz} Hz: {seen:?}");
    }
}

/// Whoever slides sideways gets onto another way with the same heading.
#[test]
fn a_rock_beside_the_way_is_seen_in_a_slide() {
    use oxel_systems::ground::{Ground, Surface};
    struct Rock;
    impl Ground for Rock {
        fn sample(&self, x: f64, z: f64) -> Surface {
            let far = (x - 0.6).hypot(z - 8.);
            Surface {
                height: 0.15 * f64::from(u8::from(far < 0.3)),
                ..Default::default()
            }
        }
    }
    impl Road for Rock {}
    for hz in [30, 60, 144] {
        let dt = 1. / f64::from(hz);
        let mut v = Vehicle::new(crate::fleet::motorcycle()).put(0., 0., 0., &Rock);
        v.roll_at(10.);
        let mut ahead = v.stance.as_deref().expect("a rider").ahead;
        // Over the way straight ahead, and then half a metre aside without turning.
        for tick in 0..hz / 2 {
            let slides = f64::from(tick) * dt >= 0.1;
            let side = if slides { 5. } else { 0. };
            v.velocity = [side, 0., 10.];
            v.looks(&Rock, dt);
            v.position = add(v.position, scale(v.velocity, dt));
            v.sync_wheels();
            ahead = v.stance.as_deref().expect("a rider").ahead;
            if !slides {
                assert!(ahead.seen > 5. && ahead.rough.is_none(), "{ahead:?}");
            }
            if v.position[0] > 0.5 {
                break;
            }
        }
        let [x, _, z] = v.wheels[0].position;
        assert!(x < 0.8 && z < 6., "past it at {x}, {z}");
        assert!(ahead.rough.is_some(), "{hz} Hz: {ahead:?}");
    }
}

/// Written by the version 11 rider while above a flat road. A row
/// written by today's structs could not catch the loss of `lands`.
#[test]
fn a_saved_rider_remembers_the_landing() -> std::io::Result<()> {
    let row = include_bytes!("../../../data/rigs/motorcycle-v11.bin");
    oxel_systems::state::payload(*b"RIGS", 11, row)?;
    let (v, parked) = crate::state::decode(row)?;
    let test = |v: &Vehicle| {
        let rider = v.stance.as_deref().unwrap();
        assert_eq!(rider.person.height, 1.81);
        assert_eq!(rider.ahead.lands, Some(0.));
        assert!(!rider.on_pedal());
        assert_eq!(rider.fork, 0.);
    };
    test(&v);
    let saved = crate::state::encode(&v, &parked)?;
    oxel_systems::state::payload(*b"RIGS", 12, &saved)?;
    test(&crate::state::decode(&saved)?.0);
    Ok(())
}
