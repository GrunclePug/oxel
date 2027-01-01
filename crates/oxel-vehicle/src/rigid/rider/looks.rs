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
}

impl Ahead {
    pub(in crate::rigid) fn valid(&self) -> bool {
        self.seen.is_finite() && self.rough.iter().flatten().all(|x| x.is_finite())
    }
}

impl Vehicle {
    /// How far they rise from the saddle, and how far forward, m.
    pub(super) fn looks(&mut self, ground: &impl Road, dt: f64) -> [f64; 2] {
        let Some(rider) = &self.build.rider else {
            return [0.; 2];
        };
        let how = &rider.ways.ledge;
        let Some(mut look) = self.stance.as_deref().map(|s| s.ahead) else {
            return [0.; 2];
        };
        let (front, rear) = (&self.wheels[0], &self.wheels[1]);
        let base = front.mount.at[2] - rear.mount.at[2];
        let speed = dot(self.velocity, self.forward());
        look.seen = (look.seen - speed * dt).max(0.);
        if let Some(place) = &mut look.rough {
            *place = place.map(|z| z - speed * dt);
            if place[1] < -base - how.stays * speed.max(1.) {
                look.rough = None;
            }
        }
        if speed < how.from {
            look = Ahead::default();
        } else {
            let axle = rotate(self.orientation, front.local_axle());
            let forward = unit_or(cross(axle, Y), Z);
            let [nearest, farthest] = how.between;
            let far = (how.sees * speed).clamp(nearest, farthest);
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
        let Some([first, last]) = look.rough else {
            return [0.; 2];
        };
        // Back over the rear wheel until the front one is up, and then forward to let the rear
        // one come after it.
        let pegs = 1. - feet[0].max(feet[1]);
        let over = ((last + 0.5 * base) / (0.5 * base)).clamp(-1., 1.);
        let fore = if first > 0. || over > 0. {
            -how.aft * over
        } else {
            -how.fore * over
        };
        [pegs * how.high, pegs * fore]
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
