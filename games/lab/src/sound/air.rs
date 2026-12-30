//! Sample the moving gust field at each radiator, on the world thread.
use super::{Domain, Listener, Location, Report, Weather};
use glam::{DQuat, DVec3};
use oxel_ground::systems::Time;

#[derive(Default)]
pub(super) struct Surroundings {
    last: Option<(Time, Location)>,
    eye: Option<(Time, Location)>,
    shelter: f64,
    pub banks: super::banks::Banks,
}

// Test a segment in a part's own axes. A body containing either end
// houses that source or listener and is not an intervening wall.
fn crosses(from: DVec3, to: DVec3, bounds: [[f64; 3]; 2]) -> bool {
    let [mut enter, mut exit] = [f64::NEG_INFINITY, f64::INFINITY];
    for i in 0..3 {
        let step = to[i] - from[i];
        if step.abs() < 1e-9 {
            if from[i] < bounds[0][i] || from[i] > bounds[1][i] {
                return false;
            }
        } else {
            let [a, b] = bounds.map(|p| (p[i] - from[i]) / step);
            enter = enter.max(a.min(b));
            exit = exit.min(a.max(b));
        }
    }
    enter < exit && enter > 0. && exit < 1.
}

pub(super) fn blocked(world: &Domain, report: &Report, from: Location, to: Location) -> bool {
    blocked_over(report, None, from, to, |at| world.sample(at).height)
}

pub(super) fn blocked_over(
    report: &Report,
    emitter: Option<usize>,
    from: Location,
    to: Location,
    mut height: impl FnMut(Location) -> f64,
) -> bool {
    let delta = DVec3::from(to.relative_to(from));
    // The compound chassis can have several panels between its centre
    // and an ear. Omit that one body only. Cargo and trailers can screen
    // the sound, even when the camera counts them as the player's own.
    for (index, body) in report.obstacles.iter().enumerate() {
        if Some(index) == emitter || body.at.chart != from.chart {
            continue;
        }
        let inverse = DQuat::from_array(body.turn).inverse();
        let a = inverse * DVec3::from(from.relative_to(body.at));
        let b = a + inverse * delta;
        for part in body.pieces.iter() {
            if !part.meets.grains && !part.meets.bodies {
                continue;
            }
            let local = DQuat::from_array(part.turn).inverse();
            let centre = DVec3::from(part.at);
            if crosses(
                local * (a - centre),
                local * (b - centre),
                part.shape.bounds(),
            ) {
                return true;
            }
        }
    }
    let n = (delta.length() / 0.65).ceil().min(80.) as usize;
    (1..n).any(|i| {
        let at = from.translated((delta * (i as f64 / n as f64)).to_array());
        height(at) > at.local[1]
    })
}

impl Surroundings {
    pub fn weather(
        &mut self,
        world: &Domain,
        report: &Report,
        listener: &Listener,
        at: Location,
        velocity: Option<DVec3>,
        mix: super::Mix,
    ) -> Weather {
        let (cab, underwater) = (mix.cab, mix.underwater);
        let now = world.graph().now();
        let previous = self.eye.replace((now, at));
        // The free eye has no craft velocity. Ignore teleports and clock resets.
        let velocity = velocity.unwrap_or_else(|| {
            if let Some((t, p)) = previous
                && now > t
                && at.chart == p.chart
            {
                let motion = DVec3::from(at.relative_to(p)) / Time(now.0 - t.0).seconds();
                if motion.length_squared() < 100. * 100. {
                    return motion;
                }
            }
            DVec3::ZERO
        });
        let ground = world.sample(at);
        let mut weather = Weather {
            rain: report.falling.rain as f32,
            roof: cab || report.falling.misses(at),
            water: ground.water > 0.,
            cab,
            ..Default::default()
        };
        if underwater {
            return weather;
        }
        let above = (at.local[1] - ground.height - ground.water).max(0.);
        let wind = DVec3::from(world.wind_at(at, above));
        if self.last.is_none_or(|(t, p)| {
            now < t
                || Time(now.0 - t.0).seconds() >= 0.1
                || p.chart != at.chart
                || DVec3::from(at.relative_to(p)).length_squared() > 25.
        }) {
            self.last = Some((now, at));
            let upstream = at.translated((-wind.normalize_or_zero() * 16.).to_array());
            self.shelter = if blocked(world, report, at, upstream) {
                0.28
            } else {
                1.
            };
            self.banks.survey(world, report, listener, at);
        }
        self.banks.water(world, listener, at, &mut weather);
        let shade = 1. - 0.67 * ground.crowns.clamp(0., 1.) * (1. - above / 12.).clamp(0., 1.);
        let relative = wind * self.shelter * shade - velocity;
        let up = listener.right.cross(listener.forward);
        weather.wind = DVec3::new(
            relative.dot(listener.right),
            relative.dot(up),
            relative.dot(listener.forward),
        )
        .as_vec3();
        let add = |out: &mut oxel_audio::weather::Source,
                   p: Location,
                   h: f64,
                   strength: f32,
                   v: DVec3| {
            if p.chart != at.chart || strength <= 0. {
                return;
            }
            let offset = DVec3::from(p.relative_to(at));
            if offset.length_squared() > 125. * 125. {
                return;
            }
            let speed = (DVec3::from(world.wind_at(p, h)) - v).length() as f32;
            let level = (speed / 12.).min(2.).powi(2) * strength * if cab { 0.2 } else { 1. };
            out.part(listener, offset, level, speed, self.banks.cover(offset));
        };
        for &(base, grass, cover) in &self.banks.plants {
            add(
                &mut weather.grass,
                base.translated([0., 0.35, 0.]),
                0.35,
                0.042 * grass as f32,
                DVec3::ZERO,
            );
            add(
                &mut weather.crowns,
                base.translated([0., 8., 0.]),
                8.,
                0.090 * cover as f32,
                DVec3::ZERO,
            );
        }
        if let Some(woods) = &report.woods {
            for tree in woods.pieces.iter() {
                if let Some(top) = tree.links.last()
                    && top.widest > 0.25
                {
                    let crown = top.at + top.turn * DVec3::Y * (top.span[1] - top.span[0]) * 0.6;
                    add(
                        &mut weather.crowns,
                        tree.origin.translated(crown.to_array()),
                        top.span[1],
                        0.035 * top.widest.min(3.) as f32,
                        DVec3::ZERO,
                    );
                }
            }
            if let Some(line) = &woods.line
                && line.ends.iter().all(|p| p.chart == at.chart)
            {
                let [a, b] = line.ends;
                let middle = a.translated(b.relative_to(a).map(|d| 0.5 * d));
                let speed = DVec3::from(world.wind_at(middle, 2.)).length() as f32;
                let level = 0.026 * (speed / 12.).min(2.).powi(2) * if cab { 0.2 } else { 1. };
                weather.wires.line(
                    listener,
                    line.ends.map(|p| DVec3::from(p.relative_to(at))),
                    level,
                    speed,
                    |p| self.banks.cover(p),
                );
            }
        }
        for boat in report
            .crafts
            .iter()
            .filter(|s| s.card.key == "boat" && !s.away())
        {
            let mast = DQuat::from_array(boat.turn) * DVec3::new(0., 3., 0.85);
            add(
                &mut weather.wires,
                boat.at.translated(mast.to_array()),
                3.,
                0.12,
                boat.velocity.into(),
            );
        }
        weather
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_wall_shelters_the_ear_but_its_own_body_does_not() {
        let bounds = [[-1.; 3], [1.; 3]];
        assert!(crosses(-2. * DVec3::X, 2. * DVec3::X, bounds));
        assert!(!crosses(DVec3::ZERO, 2. * DVec3::X, bounds));
        assert!(!crosses(DVec3::splat(2.), 2. * DVec3::Y, bounds));
    }
}
