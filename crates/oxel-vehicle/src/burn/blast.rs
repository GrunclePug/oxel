//! Where a jet comes from and what it does to any place that it reaches: ground,
//! water, a wall, somebody on foot. Loads of several jets add up.
use crate::burn::plume::{DENTS, Fan, Plume, Touch};
use oxel_systems::{
    ANY, Air, Blend, Location, Vec3, keep,
    math::{dot, norm as size},
};
use std::f64::consts::PI;

/// One jet in the world. Whoever blows, shows it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Blast {
    /// The end of the nozzle.
    pub from: Location,
    /// The way that the gas goes, of length 1.
    pub way: Vec3,
    pub plume: Plume,
}
keep!(Blast { from, way, plume });
impl Blend for Blast {
    fn blend(&self, to: &Self, s: f64) -> Self {
        let mut way: Vec3 = std::array::from_fn(|i| self.way[i] + (to.way[i] - self.way[i]) * s);
        let mut long = size(way);
        if long < 1e-6 {
            let pick = if self.way[0].abs() < 0.5 {
                [1., 0., 0.]
            } else {
                [0., 1., 0.]
            };
            let perp = [
                self.way[1] * pick[2] - self.way[2] * pick[1],
                self.way[2] * pick[0] - self.way[0] * pick[2],
                self.way[0] * pick[1] - self.way[1] * pick[0],
            ];
            let p_len = size(perp);
            if p_len > 1e-9 {
                way = perp;
                long = p_len;
            } else {
                way = [0., 1., 0.];
                long = 1.;
            }
        }
        let by = to.from.relative_to(self.from).map(|v| v * s);
        Self {
            from: self.from.translated(by),
            way: way.map(|v| v / long),
            plume: self.plume.toward(&to.plume, s),
        }
    }
}

impl Blast {
    /// Neighbours that lie closer together than `apart` m, along the ground from
    /// each other, as one jet: far below them their exhaust is one stream. Force,
    /// flow and the area of the nozzles stay.
    pub fn join(jets: &[Self], apart: f64) -> Vec<Self> {
        let mut out: Vec<Self> = Vec::with_capacity(jets.len());
        for jet in jets.iter().filter(|j| j.plume.force > 0.) {
            let near = out
                .iter_mut()
                .find(|o| dot(o.way, jet.way) > 0.94 && size(jet.from.relative_to(o.from)) < apart);
            match near {
                Some(o) => {
                    let share = jet.plume.force / (o.plume.force + jet.plume.force);
                    let by = jet.from.relative_to(o.from).map(|v| v * share);
                    let way: Vec3 =
                        std::array::from_fn(|i| o.way[i] + (jet.way[i] - o.way[i]) * share);
                    let long = size(way);
                    *o = Self {
                        from: o.from.translated(by),
                        way: way.map(|v| v / long),
                        plume: o.plume.with(&jet.plume),
                    };
                }
                None => out.push(*jet),
            }
        }
        out
    }
}

/// What a surface feels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Load {
    pub axes: u32,
    /// Pa into the surface, above the pressure of the air.
    pub p: f64,
    /// Pa along the surface, the way that the gas drags it.
    pub shear: Vec3,
    /// W/(m² K) that gas of `still` K brings to it. Settle with these two.
    pub carries: f64,
    pub still: f64,
    /// kg/m³ and m/s of the gas that drags.
    pub dense: f64,
    pub speed: f64,
}
impl Default for Load {
    fn default() -> Self {
        Self {
            axes: ANY,
            p: 0.,
            shear: [0.; 3],
            carries: 0.,
            still: 0.,
            dense: 0.,
            speed: 0.,
        }
    }
}
impl Load {
    pub fn plus(self, o: Self) -> Self {
        let carries = self.carries + o.carries;
        let [a, b] = [self.drags(), o.drags()];
        Self {
            axes: self.axes.min(o.axes),
            p: self.p + o.p,
            shear: std::array::from_fn(|i| self.shear[i] + o.shear[i]),
            carries,
            still: (self.carries * self.still + o.carries * o.still) / carries.max(1e-12),
            dense: (a * self.dense + b * o.dense) / (a + b).max(1e-12),
            speed: (a * self.speed + b * o.speed) / (a + b).max(1e-12),
        }
    }
    /// Pa along the surface.
    pub fn drags(&self) -> f64 {
        size(self.shear)
    }
    /// W/m² into a surface of `t` K.
    pub fn heat(&self, t: f64) -> f64 {
        self.carries * (self.still - t)
    }
}

/// A jet over a stretch of ground. Make one per jet and step, then ask it for
/// each cell. It costs as much as some thousand questions.
#[derive(Clone, Debug)]
pub struct Reach {
    blast: Blast,
    /// m along the jet at which `fan` holds, and from which its angles count.
    away: f64,
    height: f64,
    /// The way up from the ground as a whole, and by how much it lies higher
    /// than the place that the jet meets, m.
    up: Vec3,
    rises: f64,
    /// m from the middle where it presses half as hard.
    half: f64,
    /// Pa in the middle on level ground, and nozzle exit area in m².
    top: f64,
    exit_area: f64,
    fan: Fan,
}
/// kg/m³ of the air that whatever flies here reckons with.
const PLAIN: f64 = 1.225;
/// Speed at which air comes down to the sheet of gas on the ground, as a share of the
/// fastest there. Its speed falls with the power 1.12 of its way and its thickness
/// grows as fast as that (Poreh and others 1967), so what flows in it grows with the
/// power 0.88, by 0.09 of its speed for each metre of way. The profile over the height
/// follows from the same, and farther up it fades with the distance as over any plane
/// that takes in air.
const TAKES_IN: f64 = 0.09;
impl Reach {
    /// `away` is the distance along the jet to the ground, `grain` makes that
    /// rough, both in m. A shear below `least` in Pa counts as none.
    pub fn new(blast: &Blast, away: f64, air: &Air, grain: f64, least: f64) -> Self {
        let away = away.max(0.1);
        let (height, half, fan) = if blast.plume.force > 0. {
            let f = blast.plume.below(away, air, grain);
            let fan = Fan::new(&f, least);
            let half = if fan.reach > 0. {
                (f.height * (2.0_f64.powf(2. / f.narrow) - 1.).max(0.).sqrt()).min(fan.reach)
            } else {
                0.
            };
            (f.height, half, fan)
        } else {
            (away, 0., Fan::none())
        };
        let top = fan.some(0., |t| [t.p])[0];
        let exit_area = (0.25 * PI * blast.plume.exit * blast.plume.exit).max(1e-9);
        Self {
            blast: *blast,
            away,
            height,
            up: [0., 1., 0.],
            rises: 0.,
            half,
            top,
            exit_area,
            fan,
        }
    }
    /// The same over ground that as a whole looks towards `up`, of length 1, and
    /// lies `rises` m higher than the bottom of the hollow that the jet may have
    /// made in it.
    pub fn over(self, up: Vec3, rises: f64) -> Self {
        Self { up, rises, ..self }
    }
    /// m across on level ground, where it presses half as hard as in the middle.
    pub fn width(&self) -> f64 {
        2. * self.half
    }
    /// Pa in the middle, on the ground.
    pub fn top(&self) -> f64 {
        self.top
    }
    /// The touch by distance on level ground.
    pub fn touch(&self, r: f64) -> Touch {
        self.fan.touch(r)
    }
    pub fn blast(&self) -> &Blast {
        &self.blast
    }
    /// m from the middle beyond which nothing happens, on level ground.
    pub fn radius(&self) -> f64 {
        self.fan.reach
    }
    /// Half-thickness in m of the radial wall jet running along the ground below `place`
    /// (`0.09 * run + 0.01 * away`, Poreh 1967 / Launder & Rodi 1983), or 0 when the jet
    /// is off. `run` is measured along the ground plane from the jet's virtual origin
    /// projection, matching [`Self::wind`].
    pub fn sheet_thickness(&self, place: Location) -> f64 {
        if self.fan.reach <= 0. {
            return 0.;
        }
        let up = self.up;
        let hit = place.relative_to(
            self.blast
                .from
                .translated(self.blast.way.map(|v| v * self.away)),
        );
        let above = (dot(hit, up) - self.rises).max(0.);
        let Some((ray, _)) = self.seen(place.translated(up.map(|v| -v * above))) else {
            return 0.;
        };
        let meets = -dot(ray, up);
        if meets <= 0. {
            return 0.;
        }
        let slide: Vec3 = std::array::from_fn(|i| ray[i] + up[i] * meets);
        TAKES_IN * size(slide) + 1e-2 * self.away
    }
    /// A place seen from the point that the jet seems to come from, and how far
    /// down the jet it is.
    fn seen(&self, place: Location) -> Option<(Vec3, f64)> {
        let ray = place.relative_to(self.blast.from);
        let along = dot(ray, self.blast.way);
        // The jet spreads as if it came from a point behind the nozzle.
        let far = along + self.height - self.away;
        let ray = std::array::from_fn(|i| ray[i] + self.blast.way[i] * (far - along));
        (along > 0. && far > 0.).then_some((ray, far))
    }
    /// m/s that air of 1.225 kg/m³ would need to push as hard as the gas does
    /// at a place: down in the jet, and outwards along the ground.
    ///
    /// Outwards it is fastest close to the ground and half as fast at a tenth
    /// of the way that it has come (Poreh and others 1967), with the profile of
    /// Verhoff (1963). That sheet takes in the air above it, which comes down to it.
    pub fn wind(&self, place: Location) -> Vec3 {
        if self.fan.reach <= 0. {
            return [0.; 3];
        }
        let (way, up) = (self.blast.way, self.up);
        let hit = place.relative_to(self.blast.from.translated(way.map(|v| v * self.away)));
        let above = (dot(hit, up) - self.rises).max(0.);
        // Down in the jet, until the ground turns it.
        let down = if above <= 0. || self.half <= 0. {
            0.
        } else {
            self.seen(place).map_or(0., |(ray, far)| {
                let grown = self.height / far;
                let out = size(std::array::from_fn(|i| ray[i] - way[i] * far));
                let span = out * grown / self.half;
                if span > f64::from(5) {
                    return 0.;
                }
                let fades = (-(span * span)).exp2();
                let p = self.top * fades;
                let push = (p * grown * grown).min(self.blast.plume.force / self.exit_area);
                (2. * push / PLAIN).sqrt() * -(-above / (0.1 * self.away)).exp_m1()
            })
        };
        // Outwards from where it meets the ground, also beside the nozzle and over it.
        let (mut outwards, mut sinks) = (0., 0.);
        let mut slide = [0.; 3];
        if let Some((ray, _)) = self.seen(place.translated(up.map(|v| -v * above))) {
            let meets = -dot(ray, up);
            slide = std::array::from_fn(|i| ray[i] + up[i] * meets);
            let run = size(slide);
            if meets > 0. && run > 0. {
                let edge = run * self.height / meets;
                // Farther out than the ground feels it, it still blows.
                let last = edge.min(0.999 * self.fan.reach);
                let [speed, dense] = self.fan.some(last, |t| [t.speed, t.dense]);
                let fast = speed * (dense / PLAIN).sqrt() * (last / edge);
                if fast >= 0.01 {
                    let high = above.max(1e-3) / (0.09 * run + 0.01 * self.away);
                    let profile = 1.48 * high.powf(1. / 7.) * (1. - (0.77 * high).tanh());
                    outwards = fast * profile.min(1.) / run;
                    sinks =
                        fast * TAKES_IN * -(-0.3 * high * high).exp_m1() * run / run.hypot(above);
                }
            }
        }
        std::array::from_fn(|i| way[i] * down + slide[i] * outwards - up[i] * sinks)
    }
    /// The load at a place whose surface looks towards `normal`, of length 1.
    pub fn at(&self, place: Location, normal: Vec3) -> Load {
        self.load(place, normal)
    }
    /// The same for a patch of rough ground, such as the wall of a crater, for each
    /// m² that it covers of the ground as a whole. The gas runs along that, as
    /// [`Self::over`] has it, and leaves all its push in the crater.
    pub fn on(&self, place: Location) -> Load {
        self.load(place, self.up)
    }
    /// Pa on water that lies level at a place.
    pub fn dents(&self, place: Location) -> f64 {
        let Some((ray, far)) = self.seen(place) else {
            return 0.;
        };
        let grown = (self.height / far).min(f64::from(5));
        let out = size(std::array::from_fn(|i| ray[i] - self.blast.way[i] * far));
        let [p] = self.fan.some(DENTS.sqrt() * out * grown, |t| [t.p]);
        let tilt = (-ray[1] / far).max(0.);
        DENTS * p * (grown * tilt).powi(2)
    }
    fn load(&self, place: Location, up: Vec3) -> Load {
        let Some((ray, far)) = self.seen(place) else {
            return Load::default();
        };
        let meets = -dot(ray, up);
        if meets <= 0. {
            return Load::default();
        }
        // Far from the nozzle every section looks the same.
        let grown = (self.height / far).min(f64::from(5));
        let out = size(std::array::from_fn(|i| ray[i] - self.blast.way[i] * far));
        // A tilted surface catches less of it, and the gas runs down along it.
        let slide: Vec3 = std::array::from_fn(|i| ray[i] + up[i] * meets);
        let run = size(slide);
        let (away, edge) = (out * grown, run * self.height / meets);
        if away.min(edge) >= self.fan.reach {
            return Load::default();
        }
        let [p] = self.fan.some(away, |t| [t.p]);
        let [shear, carries, still, dense, speed] = self
            .fan
            .some(edge, |t| [t.shear, t.carries, t.still, t.dense, t.speed]);
        let share = grown * grown;
        let drag = shear * share / run.max(1e-9);
        let tilt = meets / far;
        Load {
            axes: place.chart,
            p: p * share * tilt * tilt,
            shear: slide.map(|v| v * drag),
            carries: carries * share,
            still,
            dense: dense * share,
            speed,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLUME: Plume = Plume {
        force: 12e3,
        flow: 4.,
        t0: 2900.,
        r: 380.,
        t: 1100.,
        mach: 4.5,
        exit: 1.5,
        throat: 0.2,
        pc: 2e5,
        gamma: 1.25,
    };
    /// Sum of the loads on a plane 200 m wide, N.
    fn on_plane(tilt: f64, air: &Air) -> Vec3 {
        let blast = Blast {
            from: Location::default().translated([0., 5., 0.]),
            way: [0., -1., 0.],
            plume: PLUME,
        };
        let normal = [tilt.sin(), tilt.cos(), 0.];
        let reach = Reach::new(&blast, 5., air, 1e-4, 0.01);
        let (mut sum, step) = ([0.; 3], 0.25);
        for i in 0..800 {
            for k in 0..800 {
                let [x, z] = [i, k].map(|i| (f64::from(i) - 399.5) * step);
                let place = Location::default().translated([x, -x * tilt.tan(), z]);
                let load = reach.at(place, normal);
                let area = step * step / tilt.cos();
                for (a, sum) in sum.iter_mut().enumerate() {
                    *sum -= load.p * normal[a] * area;
                }
            }
        }
        sum
    }

    #[test]
    fn level_ground_takes_all_of_the_force() {
        for air in [Air::earth(0., 100., 0.), Air::default()] {
            let sum = on_plane(0., &air);
            assert!((sum[1] / -12e3 - 1.).abs() < 0.03, "{sum:?} at {air:?}");
            assert!(sum[0].abs() < 1e-6);
        }
    }

    #[test]
    fn a_jet_that_is_off_loads_nothing() {
        let off = Blast {
            way: [0., -1., 0.],
            ..Blast::default()
        };
        let reach = Reach::new(&off, 5., &Air::default(), 1e-4, 0.01);
        let place = Location::default().translated([1., -5., 0.]);
        assert_eq!(reach.radius(), 0.);
        assert_eq!(reach.at(place, [0., 1., 0.]), Load::default());
    }

    #[test]
    fn neighbours_blow_as_one() {
        let blast = |x: f64, force: f64| Blast {
            from: Location::default().translated([x, 5., 0.]),
            way: [0., -1., 0.],
            plume: Plume { force, ..PLUME },
        };
        let jets = [
            blast(0., 12e3),
            blast(1., 4e3),
            blast(9., 12e3),
            blast(9.5, 0.),
        ];
        let joined = Blast::join(&jets, 2.);
        assert_eq!(joined.len(), 2);
        assert_eq!(joined[0].plume.force, 16e3);
        assert_eq!(joined[0].plume.flow, 2. * PLUME.flow);
        assert!((joined[0].from.relative_to(jets[0].from)[0] - 0.25).abs() < 1e-12);
        assert_eq!(joined[1], jets[2]);
    }

    #[test]
    fn it_blows_down_in_the_middle_and_outwards_along_the_ground() {
        let blast = Blast {
            from: Location::default().translated([0., 5., 0.]),
            way: [0., -1., 0.],
            plume: PLUME,
        };
        let reach = Reach::new(&blast, 5., &Air::default(), 1e-4, 0.1);
        let wind = |x: f64, y: f64| reach.wind(Location::default().translated([x, y, 0.]));
        let [_, down, _] = wind(0., 2.5);
        assert!(down < -100., "{down}");
        assert!(wind(0., 0.)[1].abs() < 1e-9 && wind(0., 6.) == [0.; 3]);
        let [near, far, high] = [wind(3., 0.05), wind(12., 0.2), wind(12., 4.)];
        assert!(near[0] > 2. * far[0] && far[0] > 5., "{near:?} {far:?}");
        assert!(high[0] < 0.1 * far[0], "{high:?}");
        // Over the sheet the air comes down, and beside the nozzle it does so too.
        for y in [4., 8.] {
            let [_, sinks, _] = wind(12., y);
            assert!(
                (-0.1 * far[0]..-0.03 * far[0]).contains(&sinks),
                "{sinks} m/s at {y} m"
            );
        }
        assert!(wind(12., 0.2)[1].abs() < 0.01 * far[0]);
        // No jump where the ground stops to feel it.
        let edge = reach.radius();
        let [a, b] = [0.999, 1.001].map(|s| wind(s * edge, 0.1)[0]);
        assert!((a / b - 1.).abs() < 0.01, "{a} {b}");
    }

    #[test]
    fn a_slope_takes_what_points_into_it() {
        // Gas that slides along a slope pushes only square to it.
        let tilt = 0.4f64;
        let sum = on_plane(tilt, &Air::earth(0., 100., 0.));
        let into = -(sum[0] * tilt.sin() + sum[1] * tilt.cos());
        assert!((into / (12e3 * tilt.cos()) - 1.).abs() < 0.05, "{into}");
    }

    #[test]
    fn blend_opposite_vectors_stays_unit_length() {
        let a = Blast {
            from: Location::default(),
            way: [0., -1., 0.],
            plume: PLUME,
        };
        let b = Blast {
            way: [0., 1., 0.],
            ..a
        };
        let mid = a.blend(&b, 0.5);
        assert!((size(mid.way) - 1.).abs() < 1e-12, "way={:?}", mid.way);
        assert!(dot(mid.way, a.way).abs() < 1e-12);
    }

    #[test]
    fn near_nozzle_load_and_dents_are_capped() {
        let blast = Blast {
            from: Location::default().translated([0., 5., 0.]),
            way: [0., -1., 0.],
            plume: PLUME,
        };
        let reach = Reach::new(&blast, 5., &Air::default(), 1e-4, 0.01);
        let close = Location::default().translated([0., 4.999, 0.]);
        let load = reach.at(close, [0., 1., 0.]);
        let dent = reach.dents(close);
        assert!(load.p.is_finite() && load.p <= 25.01 * reach.top());
        assert!(dent.is_finite() && dent <= 25.01 * DENTS * reach.top());
    }

    #[test]
    fn sheet_thickness_grows_linearly_with_wall_jet_run() {
        let blast = Blast {
            from: Location::default().translated([0., 5., 0.]),
            way: [0., -1., 0.],
            plume: PLUME,
        };
        let reach = Reach::new(&blast, 5., &Air::default(), 1e-4, 0.01);
        let near = reach.sheet_thickness(Location::default().translated([2., 0., 0.]));
        let far = reach.sheet_thickness(Location::default().translated([10., 0., 0.]));
        assert!((near - (0.09 * 2. + 0.01 * 5.)).abs() < 1e-9, "near={near}");
        assert!((far - (0.09 * 10. + 0.01 * 5.)).abs() < 1e-9, "far={far}");
        let above = reach.sheet_thickness(Location::default().translated([0., 8., 0.]));
        assert!((above - 0.01 * 5.).abs() < 1e-9, "above={above}");
        let off = Reach::new(
            &Blast {
                way: [0., -1., 0.],
                ..Blast::default()
            },
            5.,
            &Air::default(),
            1e-4,
            0.01,
        );
        assert_eq!(off.sheet_thickness(Location::default()), 0.);
        // Tilted jet stays finite and grows monotonically with distance from its virtual origin.
        let tilt = 0.25_f64;
        let tilted = Reach::new(
            &Blast {
                from: Location::default().translated([0., 5., 0.]),
                way: [tilt.sin(), -tilt.cos(), 0.],
                plume: PLUME,
            },
            5. / tilt.cos(),
            &Air::default(),
            1e-4,
            0.01,
        );
        let t_near = tilted.sheet_thickness(Location::default().translated([2., 0., 0.]));
        let t_far = tilted.sheet_thickness(Location::default().translated([10., 0., 0.]));
        assert!(t_near > 0. && t_far > t_near, "tilted: {t_near} -> {t_far}");
    }
}
