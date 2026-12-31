//! Look along the tracks before the front reaches a ledge. The rider
//! can rise on the pegs, move aft and let the machine come up to them.
use super::*;

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub(in crate::rigid) struct Approach {
    next: f64,
    through: f64,
}

/// Longest time that they stay up on the pegs for one ledge, s.
const LONGEST: f64 = 2.;

impl Approach {
    pub(super) fn valid(&self) -> bool {
        (-1. ..=1.).contains(&self.next) && (0. ..=LONGEST).contains(&self.through)
    }
}

impl Vehicle {
    pub(super) fn unweight(&mut self, speed: f64, ground: &impl Road, dt: f64) -> [f64; 2] {
        let (Some(s), Some(rider)) = (self.stance.as_deref_mut(), &self.build.rider) else {
            return [0.; 2];
        };
        let how = &rider.ways.ledge;
        let state = &mut s.approach;
        state.through = (state.through - dt).max(0.);
        state.next -= dt;
        // Hold through both wheels. Avoid treating the downward slope
        // behind a crest, or a smooth climb, as a fresh step.
        let front = &self.wheels[0];
        let rear = &self.wheels[1];
        let base = front.mount.at[2] - rear.mount.at[2];
        if state.next <= 0. {
            state.next += how.looks;
            if speed >= how.from && front.grounded {
                let axle = rotate(self.orientation, front.local_axle());
                let forward = unit_or(cross(axle, Y), Z);
                let [nearest, farthest] = how.between;
                let far = (how.sees * speed).clamp(nearest, farthest);
                let step = scale(forward, far);
                let centre = add(front.position, step);
                let near = ground.obstacles().is_some_and(|(origin, obstacles)| {
                    let at = origin.translated(centre);
                    if !obstacles.near(at, self.moulds[0].reach() + how.near) {
                        return false;
                    }
                    let mut raised = false;
                    obstacles.contacts(at, &self.moulds[0], axle, how.near, &mut |hit| {
                        raised |= hit.arm[1] + front.mount.tyre.radius > how.rock;
                    });
                    raised
                });
                let y = ground.height(centre[0], centre[2]);
                let mid = sub(centre, scale(step, 0.5));
                let half = ground.height(mid[0], mid[2]);
                let from = front.point[1];
                let rough = (y + from - 2. * half).abs() > how.bump;
                if near || rough {
                    state.through = ((far + base) / speed + how.stays).min(LONGEST);
                }
            }
        }
        if state.through <= 0. {
            return [0.; 2];
        }
        // The hands keep their grips. Flex the knees while the forks
        // compress and move back over the pegs to let the rear come up.
        let pegs = 1. - s.feet[0].out.max(s.feet[1].out);
        let stroke = (front.mount.spring.stands - front.travel).clamp(0., how.follows);
        let lifting = (state.through - base / speed.max(1.)).clamp(0., how.shifts) / how.shifts;
        [
            pegs * (how.high - how.knees * stroke),
            pegs * (how.fore - how.aft * lifting),
        ]
    }
}
