//! A motorcycle's chain can rattle in neutral. A slipping clutch can carry
//! torque even before the rear wheel turns.
use super::Stream;
use crate::{Chain, Road};
use oxel_audio::live::calls::Kind;

#[derive(Default)]
pub(crate) struct Bike {
    chain: Stream,
    tyre: Stream,
    clutch: Stream,
    target: Option<Levels>,
    seed: u32,
}

struct Levels {
    chain: [f32; 2],
    clutch: [f32; 2],
    tyre: [f32; 2],
}

impl Bike {
    pub fn tune(&mut self, road: &mut Road, chain: Option<Chain>, seed: u32) {
        let Some(link) =
            chain.filter(|c| c.torque.is_finite() && c.slip.is_finite() && c.omega.is_finite())
        else {
            if self.target.is_some() {
                *self = Self::default();
            }
            return;
        };
        if self.seed == 0 {
            self.seed = (seed ^ 0x7290_fb93).max(1);
        }
        // Rolling follows the asphalt portion of the load. Leave the
        // continuous squeal to the sliding patch as the contact breaks away.
        let rolling = road.speed / (9. + road.speed);
        let skid = road.slip / (3. + road.slip);
        let tyre = road.weight[0].sqrt() * rolling.sqrt();
        road.weight[0] *= skid.max(road.wetness);
        let spin = link.omega.abs() / (55. + link.omega.abs());
        let torque = link.torque.abs() / (175. + link.torque.abs());
        let slip = link.slip.abs() / (2500. + link.slip.abs());
        self.target = Some(Levels {
            chain: [(0.085 + 0.21 * torque) * spin.sqrt(), 0.58 + 0.86 * spin],
            clutch: [0.36 * slip.sqrt(), 0.72 + 0.61 * slip],
            tyre: [tyre * (0.56 + 0.29 * skid), 0.66 + 0.68 * rolling],
        });
    }
    pub fn drive(&mut self) -> f32 {
        let Some(t) = &self.target else {
            return 0.;
        };
        let [gain, rate] = t.chain;
        let chain = self.chain.sample(Kind::Chain, gain, rate, &mut self.seed);
        let [gain, rate] = t.clutch;
        chain + self.clutch.sample(Kind::Clutch, gain, rate, &mut self.seed)
    }
    pub fn tyre(&mut self) -> f32 {
        let Some(t) = &self.target else {
            return 0.;
        };
        let [gain, rate] = t.tyre;
        self.tyre.sample(Kind::Paving, gain, rate, &mut self.seed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn powered(chain: Chain, asphalt: f32, speed: f32, hz: usize) -> Vec<f32> {
        let mut bike = Bike::default();
        let mut out = Vec::new();
        for i in 0..48_000 {
            if i == 0 || i * hz / 48_000 != (i - 1) * hz / 48_000 {
                let mut road = Road {
                    speed,
                    weight: [asphalt, 0., 0., 0., 0., 0.],
                    ..Road::default()
                };
                bike.tune(&mut road, Some(chain), 88);
            }
            out.push(bike.drive() + bike.tyre());
        }
        out
    }

    #[test]
    fn a_spinning_chain_a_slipping_clutch_and_a_rolling_tyre_are_independent() {
        let still = Chain::default();
        assert!(powered(still, 1., 0., 60).iter().all(|s| *s == 0.));
        let mut previous = None;
        for (link, asphalt, speed) in [
            (
                Chain {
                    omega: 32.,
                    torque: 200.,
                    ..still
                },
                0.,
                0.,
            ),
            (
                Chain {
                    slip: 3600.,
                    ..still
                },
                0.,
                0.,
            ),
            (still, 1., 15.),
        ] {
            let one = powered(link, asphalt, speed, 1);
            for frames in [30, 60, 144] {
                assert!(powered(link, asphalt, speed, frames) == one, "{frames} Hz");
            }
            assert!(one.iter().all(|s| s.is_finite() && s.abs() < 1.));
            assert!(one.iter().map(|s| s * s).sum::<f32>() > 0.04);
            if let Some(other) = previous {
                assert_ne!(one, other);
            }
            previous = Some(one);
        }
    }
}
