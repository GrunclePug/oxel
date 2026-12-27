//! A propeller as rings of blade sections. Each ring of water has its own
//! speed, so nothing is iterated and every direction of flow and turn works.
use crate::foil::*;
use glam::DVec3;
use oxel_ground::systems::params;
use std::f64::consts::PI;

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug)]
pub struct Station {
    pub r: f64,
    pub dr: f64,
    pub chord: f64,
    /// Angle of the nose-tail line to the disc.
    pub pitch: f64,
    pub camber: f64,
    pub thick: f64,
}

params! {
    /// Constants of the method. All others are geometry.
    #[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq)]
    pub struct Law {
        /// Lift slope of a section over 2 pi, at no chord.
        pub slope: f64 = 0.485, "lift" [0.1..=1.5, "", 0.01];
        /// Loss of slope with the share of the ring that blades cover.
        pub crowd: f64 = 0., "loss between the blades" [0.0..=5., "", 0.05];
        /// Effect of camber over that of a thin section, at no chord.
        pub bend: f64 = 0.819, "camber" [0.0..=2., "", 0.01];
        /// Loss of that effect with chord over radius.
        pub curve: f64 = 0., "loss of camber" [0.0..=5., "", 0.05];
        /// Sine of the angle at which a blade that turns ahead stalls.
        pub stall: f64 = 0.122, "stall ahead" [0.02..=0.9, "", 0.01];
        /// Sine of the angle at which a blade stalls that turns with its tail first.
        pub astern: f64 = 0.272, "stall astern" [0.02..=0.9, "", 0.01];
        /// Push on a stalled blade that stands square to the water.
        pub plate: f64 = 4.11, "stalled blade" [0.5..=10., "", 0.05];
        /// Mixing that keeps water moving through a disc whose own wake returns.
        pub mix: f64 = 0.202, "mixing" [0.0..=2., "", 0.01];
        /// Steepest flow, as a sine, for which blades shed one common wake.
        pub steep: f64 = 0.241, "steepest wake" [0.06..=1., "", 0.01];
        /// How readily air comes down from the surface to a propeller at rest.
        pub air: f64 = 14.2, "air at rest" [0.0..=60., "", 0.2];
        /// How much headway keeps the air away.
        pub headway: f64 = 17.4, "air with headway" [0.0..=60., "", 0.2];
        /// How much depth keeps the air away.
        pub deep: f64 = 4.47, "air with depth" [0.0..=30., "", 0.05];
    }
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
pub struct Propeller {
    /// Downward acceleration over the disc, m/s², which sets cavitation pressure.
    pub gravity: f64,
    pub diameter: f64,
    pub blades: f64,
    /// 1 turns clockwise seen from behind, -1 the other way.
    pub hand: f64,
    pub stations: Vec<Station>,
    pub law: Law,
}

/// Water at the hub, in axes of the shaft: forward, then two across it.
#[derive(Clone, Copy, Debug, Default)]
pub struct Inflow {
    /// Speed of the water past the hub, positive from the bow aft.
    pub along: f64,
    pub across: [f64; 2],
    /// Depth of the hub, and how much deeper one metre along each cross axis is.
    pub depth: f64,
    pub down: [f64; 2],
    /// Length by which a plate or hull above lengthens the way of the air.
    pub cover: f64,
}

/// Forces of the water on the shaft, in the same axes.
#[derive(Clone, Copy, Debug, Default)]
pub struct Load {
    pub thrust: f64,
    /// Resists the turning.
    pub torque: f64,
    /// How much more it resists for each rad/s more, N m s.
    pub stiff: f64,
    pub side: [f64; 2],
    /// Moment about the two cross axes.
    pub bend: [f64; 2],
}

/// Speed that each ring adds to the water, aft and with the turning.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, Default)]
pub struct Wake {
    pub aft: Vec<f64>,
    pub swirl: Vec<f64>,
    /// Share of the blades whose back is open to the air.
    pub air: f64,
    /// What each ring of all blades got in the last step: thrust, and the force
    /// against the turning, N.
    pub rings: Vec<[f64; 2]>,
    /// Impulse handed to the water in the last step: aft along the shaft, and
    /// about it. What the disc of water still holds is part of it.
    pub given: [f64; 2],
}

pub const AIR: f64 = 101_325.;
pub const VAPOUR: f64 = 1_700.;
/// Places round the circle at which a blade is asked.
pub const TURN: usize = 12;

fn logistic(x: f64) -> f64 {
    1. / (1. + (-x).exp())
}

impl Propeller {
    /// Rings between tabulated radii `(r/R, c/D, P/D, f/c, t/c)`.
    pub fn new(diameter: f64, blades: f64, table: &[[f64; 5]], hub: f64) -> Self {
        const RINGS: usize = 8;
        let radius = 0.5 * diameter;
        let at = |x: f64, k: usize| {
            let i = table
                .iter()
                .rposition(|row| row[0] <= x)
                .unwrap_or(0)
                .min(table.len() - 2);
            let t = ((x - table[i][0]) / (table[i + 1][0] - table[i][0])).clamp(0., 1.);
            table[i][k] * (1. - t) + table[i + 1][k] * t
        };
        let edge = |i: usize| hub + (1. - hub) * (0.5 * PI * i as f64 / RINGS as f64).sin();
        let stations = (0..RINGS)
            .map(|i| {
                let (a, b) = (edge(i), edge(i + 1));
                let x = 0.5 * (a + b);
                // The chord falls steeply at the tip, so take its mean.
                let chord = (0..8)
                    .map(|k| at(a + (b - a) * (k as f64 + 0.5) / 8., 1))
                    .sum::<f64>()
                    / 8.;
                Station {
                    r: x * radius,
                    dr: (b - a) * radius,
                    chord: chord * diameter,
                    pitch: (at(x, 2) / (PI * x)).atan(),
                    camber: at(x, 3),
                    thick: at(x, 4),
                }
            })
            .collect();
        Self {
            gravity: G,
            diameter,
            blades,
            hand: 1.,
            stations,
            law: Law::default(),
        }
    }
    /// How far the middle of a section lies behind the line of its blade, m.
    pub fn skew(&self, r: f64, chord: f64) -> f64 {
        0.35 * (2. * r / self.diameter).powi(2) * chord
    }
    /// A point of blade 0 at a radius, in axes of the shaft with the hub at the
    /// origin: `x` along the chord from -0.5 to 0.5, `off` out of it, m.
    pub fn blade(&self, r: f64, chord: f64, pitch: f64, x: f64, off: f64) -> DVec3 {
        let (sin, cos) = pitch.sin_cos();
        let along = x * chord - self.skew(r, chord);
        let around = -self.hand * (along * cos - off * sin) / r;
        let (a, b) = around.sin_cos();
        DVec3::new(-a * r, b * r, along * sin + off * cos)
    }
    pub fn still(&self) -> Wake {
        let n = self.stations.len();
        Wake {
            aft: vec![0.; n],
            swirl: vec![0.; n],
            air: 0.,
            rings: vec![[0.; 2]; n],
            given: [0.; 2],
        }
    }
    fn foil(&self, s: &Station, speed: f64) -> Foil {
        let l = &self.law;
        let crowd = self.blades * s.chord / (2. * PI * s.r);
        Foil {
            slope: 2. * PI * l.slope / (1. + l.crowd * crowd),
            camber: 2. * s.camber * l.bend / (1. + l.curve * s.chord / s.r),
            stall: [l.stall, l.astern],
            soft: 0.03,
            plate: l.plate,
            skin: 2. * friction(speed * s.chord / NU) * (1. + 2. * s.thick + 60. * s.thick.powi(4)),
            cross: 0.,
            induced: 0.,
            thick: s.thick,
        }
    }
    /// Moves the water of every ring by `dt` and returns the load on the shaft
    /// that turns with `spin` rad/s.
    pub fn step(&self, wake: &mut Wake, spin: f64, w: &Inflow, dt: f64) -> Load {
        let radius = 0.5 * self.diameter;
        let mut load = Load::default();
        let across = w.across[0].hypot(w.across[1]);
        let mut jet = [0., 0.];
        wake.given = [0.; 2];
        for (i, s) in self.stations.iter().enumerate() {
            let (aft, swirl) = (wake.aft[i], wake.swirl[i]);
            let axial = w.along + aft;
            let foil = self.foil(s, axial.hypot(spin * s.r));
            let (sin, cos) = s.pitch.sin_cos();
            let share = self.blades * s.chord * s.dr / TURN as f64;
            let crowd = self.blades * s.chord / (2. * PI * s.r);
            // Thrust and turning force of the ring, how much both answer to
            // the speed of the water, and the part of the ring in the water.
            let (mut push, mut drag, mut stiff, mut wet) = (0., 0., 0., 0.);
            for k in 0..TURN {
                let (y, x) = ((k as f64 + 0.5) * 2. * PI / TURN as f64).sin_cos();
                let depth = w.depth + s.r * (x * w.down[0] + y * w.down[1]);
                if depth <= 0. {
                    continue;
                }
                wet += 1. / TURN as f64;
                // Blades move along (-y, x) when they turn with the hand.
                let round = self.hand * (w.across[1] * x - w.across[0] * y);
                let past = spin * s.r - swirl - round;
                let speed = axial.hypot(past).max(1e-6);
                let q = 0.5 * RHO * speed * speed;
                let (a, b) = (
                    (past * sin - axial * cos) / speed,
                    (past * cos + axial * sin) / speed,
                );
                let head = RHO * self.gravity * depth;
                let gap = axial.abs() / (speed * crowd);
                let full = foil.force(a, b, (AIR - VAPOUR + head) / q, gap);
                let open = if wake.air > 1e-3 {
                    foil.force(a, b, head / q, gap)
                } else {
                    full
                };
                let mean = |f: f64, o: f64| (f + wake.air * (o - f)) * q * share;
                let (n, t) = (mean(full.normal, open.normal), mean(full.along, open.along));
                let (up, back) = (n * cos - t * sin, n * sin + t * cos);
                push += up;
                drag += back;
                stiff += 0.5 * RHO * speed * share * foil.slope * b.abs();
                load.side[0] += self.hand * back * y;
                load.side[1] -= self.hand * back * x;
                load.bend[0] += up * s.r * y;
                load.bend[1] -= up * s.r * x;
            }
            if wet == 0. {
                (wake.aft[i], wake.swirl[i]) = (0., 0.);
                wake.rings[i] = [0.; 2];
                continue;
            }
            let area = 2. * PI * s.r * s.dr * wet;
            // Loss at the tips of few blades (Prandtl).
            let angle =
                (axial.abs() / axial.hypot(spin * s.r).max(1e-6)).clamp(0.05, self.law.steep);
            let f = 0.5 * self.blades * (radius - s.r) / (s.r * angle);
            let tip = (2. / PI * (-f).exp().acos()).max(0.05);
            let flow = (axial * axial + across * across + self.law.mix * aft * aft).sqrt();
            let away = 2. * RHO * tip * area * flow;
            // Water of 0.85 radii moves with the disc (Pitt and Peters).
            let mass = RHO * area * 0.85 * radius / dt;
            let ease = [stiff * cos * cos, stiff * sin * sin];
            let change = [
                (push - away * aft) / (mass + away + ease[0]),
                (drag - away * swirl) / (mass + away + ease[1]),
            ];
            wake.aft[i] += change[0];
            wake.swirl[i] += change[1];
            // The blades feel the water as it is at the end of the step, so
            // what the shaft gets is what the water loses.
            let ring = [push - ease[0] * change[0], drag - ease[1] * change[1]];
            wake.rings[i] = ring;
            load.thrust += ring[0];
            load.torque += ring[1] * s.r;
            load.stiff += ease[1] * s.r * s.r;
            wake.given[0] += (mass * change[0] + away * wake.aft[i]) * dt;
            wake.given[1] += (mass * change[1] + away * wake.swirl[i]) * dt * s.r;
            jet[0] += area * aft;
            jet[1] += area;
        }
        // Drag goes with the square of the speed.
        load.stiff += 2. * load.torque.abs() / spin.abs().max(1.);
        self.breathe(
            wake,
            spin,
            w,
            if jet[1] > 0. { jet[0] / jet[1] } else { 0. },
            dt,
        );
        load
    }
    /// Air finds its way to the blades near the surface, the easier the more
    /// they pull at the water. Fitted to Kozlowska 2019.
    fn breathe(&self, wake: &mut Wake, spin: f64, w: &Inflow, aft: f64, dt: f64) {
        let slope = w.down[0].hypot(w.down[1]);
        let h = (w.depth + w.cover) / (0.5 * self.diameter * slope.max(0.2));
        let ahead = (w.along / (w.along + 2. * aft).abs().max(1e-3))
            .abs()
            .clamp(0., 1.);
        let Law {
            air: ready,
            headway,
            deep,
            ..
        } = self.law;
        let goal = logistic(ready - headway * ahead - deep * h) * logistic((1.5 - h) / 0.1);
        let turns = if goal > wake.air {
            ((h - 1.2) * 6.2).exp().clamp(0.5, 200.)
        } else {
            4.
        };
        let done = -(-spin.abs() / (2. * PI) * dt / turns).exp_m1();
        wake.air += (goal - wake.air) * done;
    }
    /// Load after the water has settled.
    pub fn settled(&self, spin: f64, w: &Inflow) -> (Load, Wake) {
        let mut wake = self.still();
        let dt =
            0.06 * self.diameter / (w.along.abs() + 0.1 * spin.abs() * self.diameter).max(1e-3);
        let mut last = Load::default();
        for _ in 0..400 {
            let load = self.step(&mut wake, spin, w, dt);
            let still = (load.thrust - last.thrust).abs() + (load.torque - last.torque).abs();
            last = load;
            if still < 1e-7 * (load.thrust.abs() + load.torque.abs()) {
                break;
            }
        }
        (last, wake)
    }
    /// Water that the disc adds at a place behind it: `x` aft of the disc and
    /// `r` from the shaft, as speed aft and with the turning. The jet narrows
    /// as it gains speed, then mixes with the water around it.
    pub fn jet(&self, wake: &Wake, along: f64, x: f64, r: f64) -> [f64; 2] {
        let radius = 0.5 * self.diameter;
        if x < -radius {
            return [0.; 2];
        }
        let gain = 1. + x / x.hypot(radius);
        let mean = wake
            .aft
            .iter()
            .zip(&self.stations)
            .map(|(u, s)| u * s.r * s.dr)
            .sum::<f64>()
            / self.stations.iter().map(|s| s.r * s.dr).sum::<f64>();
        let narrow = ((along + mean).abs() / (along + gain * mean).abs().max(1e-6))
            .clamp(0.5, 1.)
            .sqrt();
        // A free jet spreads by a tenth of its way and keeps its momentum.
        let edge = radius * narrow;
        let wide = edge + 0.1 * x.max(0.);
        if r > wide {
            return [0.; 2];
        }
        let mixed = (edge / wide).powi(if mean.abs() > along.abs() { 1 } else { 2 });
        let own = r / wide * radius;
        let i = self
            .stations
            .iter()
            .position(|s| s.r + 0.5 * s.dr >= own)
            .unwrap_or(self.stations.len() - 1);
        [wake.aft[i] * gain * mixed, 2. * wake.swirl[i] * mixed]
    }
}

/// Largest speed of the water at a flat bed below a propeller at rest, and how
/// far behind the disc it lies. `speed` is that of the jet, `height` that of
/// the shaft over the bed (jet of Blaauw and van de Kaa 1978).
pub fn on_bed(speed: f64, diameter: f64, height: f64) -> [f64; 2] {
    [0.306 * speed * diameter / height, 5.55 * height]
}

/// The Wageningen B-series: blades, area ratio and pitch ratio.
pub fn wageningen(diameter: f64, blades: usize, area: f64, pitch: f64) -> Propeller {
    let shape = crate::data::rows(include_str!("../data/bseries_geometry.csv"));
    let bend = crate::data::rows(include_str!("../data/bseries_camber.csv"));
    let kind = if blades == 3 { "3" } else { "4-7" };
    let z = blades as f64;
    let mut table: Vec<[f64; 5]> = shape
        .iter()
        .filter(|r| r[0] == kind)
        .map(|r| {
            let v = |i: usize| r[i].parse::<f64>().expect("numbers after the kind");
            let c = v(2) * area / z;
            let t = v(5) - v(6) * z;
            let ft = bend
                .iter()
                .find(|b| b[0] == kind && b[1] == r[1])
                .map(|b| b[2].parse().expect("numbers after the kind"));
            let part = if blades == 4 { v(7) } else { 1. };
            let thick = if c > 0. { t / c } else { 0.03 };
            [v(1), c, pitch * part, ft.unwrap_or(0.5) * thick, thick]
        })
        .collect();
    // The outline closes at the tip like an ellipse.
    let near = table[table.len() - 2];
    let end = table.len() - 1;
    for x in [0.95, 0.975] {
        let mut row = near;
        row[0] = x;
        row[1] = near[1] * ((1. - x * x) / (1. - near[0] * near[0])).sqrt();
        table.insert(table.len() - 1, row);
    }
    table[end + 2] = [1., 0., near[2], near[3], near[4]];
    Propeller::new(diameter, z, &table, 0.18)
}
