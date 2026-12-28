//! Feet that kick what rolls. A foot steps onto what is flat and low, and a trunk runs into
//! what is high. A football is neither.
use super::hands::{nearest, rolls};
use glam::{DQuat, DVec3};
use oxel_bodies::Bodies;
use oxel_ground::{
    Domain, Location,
    systems::{
        Slot, params,
        params::{Params, Tuned},
        pieces::Shape,
    },
};
use oxel_walker::Person;

params! {
    /// What a foot does to a ball or rolling drum.
    #[derive(Clone, Debug)]
    pub struct Kick {
        /// The mass of foot and shank that is behind it.
        leg: f64 = 3., "mass behind a kick" [0.5..=30., "kg", 0.5];
        /// A ball leaves about 1.2 times as fast as the foot came (Lees et al. 2010).
        springs: f64 = 0.4, "a kick springs back" [0.0..=1., "", 0.05];
        /// How much of the kick goes up.
        lifts: f64 = 0.25, "a kick goes up" [0.0..=1., "", 0.05];
        /// Half the thickness of a boot, and its middle over the sole.
        boot: f64 = 0.06, "half boot thickness" [0.02..=0.15, "m", 0.01];
        /// How far the toes lie ahead of the middle of the sole.
        toes: f64 = 0.1, "toes ahead of sole" [0.02..=0.2, "m", 0.01];
        /// Foot speed below which the foot is planted and kicks nothing.
        min_speed: f64 = 0.2, "minimum kick speed" [0.05..=1.0, "m/s", 0.05];
        /// Separation beyond boot contact required before the same swing may kick a body again.
        clearance: f64 = 0.18, "kick reset clearance" [0.04..=0.5, "m", 0.02];
        /// Height of the sole below the hips for recoil impulses.
        sole_y: f64 = -0.95, "sole offset" [-1.2..=-0.6, "m", 0.05];
    }
}

#[derive(Default)]
pub struct Feet {
    kick: Tuned<Kick>,
    bodies: Option<Bodies>,
    /// Where the toes were a tick ago.
    were: Option<[Location; 2]>,
    /// Bodies already kicked by each foot during the current swing, so a heavy body
    /// receives one impulse per kick at any tick rate.
    struck: [Vec<Slot>; 2],
    /// Total impulses delivered, for diagnostics and tests.
    pub kicks: u64,
}
impl Feet {
    pub fn launch(&mut self, bodies: &Bodies) {
        self.bodies = Some(bodies.clone());
    }
    pub fn params(&mut self, to: &mut params::Walk<'_>) {
        self.kick.params(to);
    }
    /// Somebody was put elsewhere.
    pub fn jump(&mut self) {
        self.were = None;
        self.struck = [vec![], vec![]];
    }
    /// Before the tick: kick what the toes have run into in the last one.
    pub fn act(&mut self, world: &mut Domain, who: &mut Person, held: Option<Slot>, dt: f64) {
        let soles = who.soles();
        let are = soles.map(|sole| {
            let ahead = DVec3::new(sole.yaw.sin(), 0., sole.yaw.cos()) * self.kick.toes;
            sole.at
                .translated((ahead + DVec3::Y * self.kick.boot).to_array())
        });
        let were = self.were.replace(are);
        let (Some(were), false) = (were, who.lies() || who.swims()) else {
            self.struck = [vec![], vec![]];
            return;
        };
        for (foot, ((was, now), sole)) in were.into_iter().zip(are).zip(soles).enumerate() {
            let way = DVec3::from_array(now.relative_to(was));
            // A planted or slow foot kicks nobody and resets for the next stride.
            if !sole.down && way.length() > self.kick.min_speed * dt {
                self.meet(world, who, foot, (now, way, dt), held);
            } else {
                self.struck[foot].clear();
            }
        }
    }
    /// The toes of `foot` are at a place now and came by `way` in this tick.
    fn meet(
        &mut self,
        world: &mut Domain,
        who: &mut Person,
        foot: usize,
        (toes, way, dt): (Location, DVec3, f64),
        held: Option<Slot>,
    ) {
        let Some(bodies) = self.bodies.clone() else {
            return;
        };
        let boot = self.kick.boot;
        let clear = boot + self.kick.clearance;
        let mut kicked = vec![];
        let mut keep = vec![];
        let ports = world.ports();
        let forms = world.graph().look(&ports.pieces);
        for slot in bodies.slots(world) {
            let (Some(body), Some(form)) = (bodies.state(world, slot), forms.get(slot)) else {
                continue;
            };
            let already = self.struck[foot].contains(&slot);
            let from = DVec3::from_array(body.at.relative_to(toes));
            let size = form
                .iter()
                .map(|p| DVec3::from_array(p.at).length() + p.shape.reach());
            let near = size.fold(0., f64::max) + way.length() + clear;
            let turn = DQuat::from_array(body.turn);
            if from.length() > near || held == Some(slot) || !rolls(form, turn) {
                continue;
            }
            let gap_at = |s: f64| {
                let toe = way * (s - 1.);
                let spot = from + turn * nearest(form, turn.inverse() * (toe - from));
                (toe, spot.distance(toe))
            };
            // Check both the centre projection and evenly spaced samples along the sweep so
            // oblique contacts against a lying cylinder rim are never skipped.
            let proj = ((from + way).dot(way) / way.length_squared()).clamp(0., 1.);
            let (mut share, mut closest) = (proj, gap_at(proj).1);
            for k in 0..=4 {
                let s = 0.25 * f64::from(k);
                let g = gap_at(s).1;
                if g < closest {
                    (share, closest) = (s, g);
                }
            }
            if already {
                if closest <= clear {
                    keep.push(slot);
                }
                continue;
            }
            if closest > boot {
                continue;
            }
            // Find the first contact along the sweep so large steps do not overshoot
            // past the centre and turn the kick direction sideways.
            let (mut lo, mut hi) = (0., share);
            let toe = if gap_at(0.).1 <= boot {
                gap_at(0.).0
            } else {
                for _ in 0..8 {
                    let mid = 0.5 * (lo + hi);
                    if gap_at(mid).1 <= boot {
                        hi = mid;
                    } else {
                        lo = mid;
                    }
                }
                gap_at(hi).0
            };
            // Away from the toes, but not along what is long.
            let long = form
                .iter()
                .next()
                .map_or(DVec3::ZERO, |piece| match piece.shape {
                    Shape::Ball { .. } => DVec3::ZERO,
                    _ => turn * DQuat::from_array(piece.turn) * DVec3::Y,
                });
            let arm = from - toe;
            let aside = long * arm.dot(long);
            let out = arm - aside;
            let out = DVec3::new(out.x, 0., out.z).normalize_or_zero();
            let [x, y, z, ..] = body.twist;
            let fast = (way / dt - DVec3::new(x, y, z)).dot(out);
            let mass = bodies.solid(world, slot).map_or(0., |s| s.mass());
            if fast <= 0. || mass <= 0. || bodies.stands(world, slot) {
                continue;
            }
            let both = 1. / (1. / self.kick.leg + 1. / mass);
            let push =
                (out + DVec3::Y * self.kick.lifts) * ((1. + self.kick.springs) * fast * both);
            keep.push(slot);
            kicked.push((slot, body.at.translated((-aside).to_array()), push));
        }
        drop(forms);
        self.struck[foot] = keep;
        for (slot, at, push) in kicked {
            self.kicks += 1;
            bodies.push(world, slot, at, push.to_array());
            let [x, _, z] = (-push).to_array();
            who.shove([x, 0., z], self.kick.sole_y);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxel_bodies::{Pose, Solid};
    use oxel_ground::Column;
    use oxel_walker::Intent;
    use std::f64::consts::FRAC_PI_2;

    /// They walk into a ball that lies in their way, and it rolls ahead of them. A crate of the
    /// same size stays where it is, that is for the trunk or the soles.
    #[test]
    fn a_ball_rolls_away_from_who_walks_into_it() {
        for rate in [15., 60., 240.] {
            let ends = [Shape::ball(0.11), Shape::cuboid([0.11; 3])].map(|shape| {
                let firm = |_: [f64; 2]| Column {
                    hardness: 1.,
                    joints: 0.,
                    ..Column::default()
                };
                let mut world = Domain::new_box(firm, [[-3., -2.], [3., 25.]]);
                let bodies = Bodies::join(&mut world);
                let mut feet = Feet::default();
                feet.launch(&bodies);
                let ball = Solid::new(shape, 1.).weighing(0.43).bouncing(0.88);
                let at = Pose::at(Location::new(0.05, 0.111, 1.5));
                let ball = bodies.add(&mut world, ball, at);
                let mut who = Person::new(Location::ZERO, 0.);
                who.intent = Intent {
                    go: [0., 1.],
                    ..Intent::default()
                };
                for _ in 0..(3. * rate) as usize {
                    feet.act(&mut world, &mut who, None, 1. / rate);
                    let at = who.at();
                    let now = Default::default();
                    world.step_among(1. / rate, now, Some(at), &mut [&mut who]);
                }
                assert!(!who.lies(), "they fell over it at {rate} Hz");
                bodies
                    .state(&world, ball)
                    .unwrap()
                    .at
                    .relative_to(Location::ZERO)[2]
            });
            let [ball, block] = ends;
            assert!(ball > 3.5, "the ball is at {ball} m at {rate} Hz");
            assert!((block - 1.5).abs() < 0.05, "the block is at {block} m");
        }
    }

    /// A heavy lying steel drum gets strictly one impulse from the swinging foot at
    /// 15, 60 and 240 Hz, rather than a stream of kicks that scales with tick rate.
    #[test]
    fn a_heavy_drum_gets_one_impulse_per_kick_at_every_rate() {
        let mut speeds = [0.; 3];
        for (idx, rate) in [15., 60., 240.].into_iter().enumerate() {
            let firm = |_: [f64; 2]| Column {
                hardness: 1.,
                joints: 0.,
                ..Column::default()
            };
            let mut world = Domain::new_box(firm, [[-3., -2.], [3., 10.]]);
            let bodies = Bodies::join(&mut world);
            let mut feet = Feet::default();
            feet.launch(&bodies);
            let drum = Solid::new(
                Shape::Cylinder {
                    radius: 0.29,
                    half: 0.44,
                },
                1.,
            )
            .weighing(70.);
            let at = Pose::at(Location::new(0.05, 0.291, 1.5)).turned([0., 0., 1.], FRAC_PI_2);
            let drum = bodies.add(&mut world, drum, at);
            let mut who = Person::new(Location::ZERO, 0.);
            who.intent = Intent {
                go: [0., 1.],
                ..Intent::default()
            };
            let mut hit_time = None;
            let mut speed_after = 0.;
            for step in 0..(2.5 * rate) as usize {
                let before = feet.kicks;
                feet.act(&mut world, &mut who, None, 1. / rate);
                let at = who.at();
                world.step_among(1. / rate, Default::default(), Some(at), &mut [&mut who]);
                let t = (step + 1) as f64 / rate;
                if feet.kicks > before && hit_time.is_none() {
                    hit_time = Some(t);
                }
                if let Some(t0) = hit_time
                    && t - t0 >= 0.25
                {
                    assert_eq!(
                        feet.kicks, 1,
                        "expected 1 kick impulse in 0.25 s window at {rate} Hz, got {}",
                        feet.kicks
                    );
                    let [_, _, vz, ..] = bodies.state(&world, drum).unwrap().twist;
                    speed_after = vz;
                    break;
                }
            }
            assert!(
                hit_time.is_some(),
                "foot never kicked the drum at {rate} Hz"
            );
            assert!(!who.lies(), "person fell kicking the drum at {rate} Hz");
            assert!(
                speed_after > 0.05 && speed_after < 0.40,
                "single kick speed on 70 kg drum was {speed_after:.3} m/s at {rate} Hz"
            );
            speeds[idx] = speed_after;
        }
        let ratio = speeds.into_iter().fold(0.0f64, f64::max)
            / speeds.into_iter().fold(f64::INFINITY, f64::min);
        assert!(
            ratio < 1.35,
            "kick speed varied too much across tick rates: {speeds:?} (ratio {ratio:.2})"
        );
    }
}
