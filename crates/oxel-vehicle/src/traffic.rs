//! Choose the wheel solver for unattended vehicles in one scene. Players
//! supply their positions and velocities, independently of where they look.
mod lot;
use crate::{Detail, Vehicle};
pub use lot::Lot;
use oxel_systems::{
    Location, Vec3,
    math::{add, dot, norm, scale, sub},
    params,
};

params! {
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Traffic {
        /// Use simpler tyre and suspension physics at a distance. Off keeps every vehicle in full detail.
        pub enabled: bool = true, "enabled";
        /// Always keep full detail within this distance of any player, even over budget.
        pub near: f64 = 60., "always full within" [0.0..=2000., "m", 5.];
        /// Spend spare slots on the closest vehicles out to here.
        pub through: f64 = 180., "full if possible within" [0.0..=5000., "m", 5.];
        /// How many more awake vehicles beyond the near ones can run in full detail.
        pub extra: usize = 2, "extra full vehicles" [0.0..=1000., "", 1.];
        /// Look this far ahead along the paths of both the player and the vehicle.
        pub ahead: f64 = 1., "look ahead" [0.0..=5., "s", 0.1];
        /// Keep the full solver a little longer on the way out to avoid switching back and forth.
        pub margin: f64 = 8., "margin" [0.0..=100., "m", 1.];
    }
}

/// Only submit vehicles without a driver. Keep driven vehicles at [`Detail::Full`].
pub struct Candidate<'a> {
    pub at: Location,
    pub vehicle: &'a Vehicle,
    pub asleep: bool,
    pub next: &'a mut Detail,
}

impl Traffic {
    /// Choose before asking for fine ground patches. Give each vehicle a
    /// stable place in the slice. Earlier ones win ties for the spare slots.
    pub fn choose(&self, players: &[(Location, Vec3)], vehicles: &mut [Option<Candidate<'_>>]) {
        let distance = |c: &Candidate<'_>| {
            let closest = players
                .iter()
                .filter(|(p, _)| p.chart == c.at.chart)
                .map(|&(p, v)| {
                    let r = c.at.relative_to(p);
                    let u = sub(c.vehicle.velocity, v);
                    let speed2 = dot(u, u);
                    if speed2 == 0. {
                        return norm(r);
                    }
                    let t = (-dot(r, u) / speed2).clamp(0., self.ahead);
                    norm(add(r, scale(u, t)))
                })
                .fold(f64::INFINITY, f64::min);
            if c.vehicle.detail() == Detail::Full {
                closest - self.margin
            } else {
                closest
            }
        };
        for c in vehicles.iter_mut().flatten() {
            *c.next = if !self.enabled || !c.vehicle.can_simplify() || distance(c) <= self.near {
                Detail::Full
            } else {
                Detail::Far
            };
        }
        // A short pass per spare slot keeps both allocation and tie breaking
        // independent of the order in which players were supplied.
        for _ in 0..self.extra {
            let nearest = vehicles
                .iter_mut()
                .flatten()
                .filter(|c| !c.asleep && *c.next == Detail::Far)
                .map(|c| (distance(c), &mut *c.next))
                .min_by(|a, b| a.0.total_cmp(&b.0));
            let Some((_, next)) = nearest.filter(|(m, _)| *m <= self.through) else {
                break;
            };
            *next = Detail::Full;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn budget_is_for_the_closest_awake_vehicles_beyond_the_near_ones() {
        let place = Location::at_cell(1 << 70, -(1 << 75));
        let car = Vehicle::default();
        let choose = |policy: Traffic| {
            let mut next = [Detail::Far; 6];
            let cars = [120., 100., 80., 100., 20., 300.];
            let mut i = 0;
            let mut candidates = next.each_mut().map(|next| {
                let x = cars[i];
                i += 1;
                Some(Candidate {
                    at: place.translated([x, 0., 0.]),
                    vehicle: &car,
                    asleep: x == 80.,
                    next,
                })
            });
            policy.choose(&[(place, [0.; 3])], &mut candidates);
            next
        };
        use Detail::{Far, Full};
        let mut policy = Traffic {
            extra: 1,
            ..Default::default()
        };
        assert_eq!(choose(policy), [Far, Full, Far, Far, Full, Far]);
        policy.extra = 10;
        assert_eq!(choose(policy), [Full, Full, Far, Full, Full, Far]);
        policy.enabled = false;
        assert_eq!(choose(policy), [Full; 6]);
    }

    #[test]
    fn either_player_can_close_the_gap_before_the_next_tick() {
        let policy = Traffic {
            extra: 0,
            ..Default::default()
        };
        let mut car = Vehicle::default();
        for w in &mut car.wheels {
            w.grounded = true;
        }
        let players = [
            (Location::ZERO.on(1), [0.; 3]),
            (Location::ZERO, [35., 0., 0.]),
        ];
        let mut next = Detail::Far;
        for (speed, expected) in [(-30., Detail::Full), (40., Detail::Far)] {
            car.velocity[0] = speed;
            policy.choose(
                &players,
                &mut [Some(Candidate {
                    at: Location::new(120., 0., 0.),
                    vehicle: &car,
                    asleep: false,
                    next: &mut next,
                })],
            );
            assert_eq!(next, expected);
        }
    }
}
