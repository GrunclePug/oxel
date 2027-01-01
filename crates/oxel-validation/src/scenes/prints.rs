//! Prints and what comes over them. A pad with a relief of its own is pressed
//! into a box of ground, and the relief is read where it shows.
use crate::scenes::{hand::drive_with, tick, ticks};
use oxel_ground::{Brush, Column, Contact, Domain, Location, Material, Road, Rolling, Tool, Tread};

/// Half a side of the box, metres.
pub const HALF: f64 = 0.7;
pub const MIDDLE: Location = Location::ZERO;
pub struct Bed {
    pub world: Domain,
    pub pad: Tread,
}
impl Bed {
    /// Level ground, and a pad with the lugs of an off-road tyre.
    pub fn new(ground: impl Fn([f64; 2]) -> Column + Send + Sync + 'static) -> Self {
        let world = Domain::new_box(ground, [[-HALF; 2], [HALF; 2]]);
        let pad = world.tread(0).clone();
        let mut bed = Self { world, pad };
        bed.wait(0.5);
        bed
    }
    /// Gives the pad another relief: how deep it is in metres, `along` metres
    /// from the middle of what will touch the ground.
    pub fn carve(mut self, depth: impl Fn(f64) -> f64) -> Self {
        let (around, across) = (self.pad.around, self.pad.across);
        self.pad.cells = self
            .pad
            .cells
            .iter()
            .enumerate()
            .map(|(k, cell)| {
                let turn = ((k / across) as f64 + 0.5) / around as f64 - 0.5;
                oxel_ground::TreadCell {
                    recess_m: depth(turn * std::f64::consts::TAU * oxel_vehicle::rigid::RADIUS)
                        as f32,
                    ..*cell
                }
            })
            .collect();
        self
    }
    /// Press the pad down, half a metre long and turned by some radians, and
    /// take it off again.
    pub fn press(&mut self, turn: f64) {
        self.press_at(MIDDLE, turn);
        self.wait(0.5);
    }
    pub fn press_at(&mut self, at: Location, turn: f64) {
        self.press_pad(0, at, turn);
    }
    /// Give each physical pad its own contact history. A groove carved
    /// into a copy of a tyre does not change the name of its casting.
    pub(crate) fn press_pad(&mut self, slot: usize, at: Location, turn: f64) {
        let load = 6000.;
        let (length, width) = (0.5, oxel_vehicle::rigid::WIDTH);
        let pad = &self.pad;
        let press = |ground: &mut dyn Road, origin, dt: f64| {
            let [x, _, z] = at.relative_to(origin);
            ground.roll(
                Contact {
                    wheel: Some(slot),
                    point: [x, ground.sample(x, z).height, z],
                    normal: [0., 1., 0.],
                    forward: [turn.sin(), 0., turn.cos()],
                    impulse: [0., -load * dt, 0.],
                    normal_load: load,
                    pressure: load / (length * width),
                    length,
                    width,
                    dt,
                    ..Contact::default()
                },
                Rolling {
                    patch_angle: std::f64::consts::PI,
                    // Both pads are clean. Filled grooves would leave a smooth band.
                    coverage: 0.,
                    ..Rolling::default()
                },
                Some(pad),
            );
        };
        for _ in 0..ticks(1. / 60.) {
            drive_with(&mut self.world, MIDDLE, press);
        }
    }
    pub fn wait(&mut self, seconds: f64) {
        for _ in 0..ticks(seconds) {
            self.world.step_empty(tick(), MIDDLE);
        }
    }
    pub fn pour(&mut self, depth: f64, material: Material) {
        self.world
            .release_column(MIDDLE, 2. * HALF, depth, material);
        self.wait(0.5);
    }
    pub fn height(&self) -> f64 {
        self.world.sample(MIDDLE).height
    }
    /// Height of the ground without the snow on it.
    pub fn soil(&self) -> f64 {
        let s = self.world.sample(MIDDLE);
        s.height - s.snow
    }
    /// Take ground off until the surface is down to a height.
    pub fn dig(&mut self, height: f64) {
        let brush = Brush {
            tool: Tool::Excavate,
            radius: 20. * HALF,
            strength: 1.,
            ..Brush::default()
        };
        for _ in 0..4 {
            let deep = (self.height() - height).max(0.);
            self.world.brush(MIDDLE, brush, deep);
        }
        self.wait(0.5);
    }
    /// The relief on a line along the pad, as metres along and height.
    pub fn line(&self, across: f64) -> Vec<[f64; 2]> {
        line(&self.world, across)
    }
    /// How rough the ground under the pad is, metres.
    pub fn roughness(&self) -> f64 {
        let all: Vec<f64> = (-8..=8)
            .flat_map(|i| self.line(0.018 * f64::from(i)))
            .map(|p| p[1])
            .collect();
        let n = all.len() as f64;
        let mean = all.iter().sum::<f64>() / n;
        (all.iter().map(|h| (h - mean).powi(2)).sum::<f64>() / n).sqrt()
    }
    /// Rise of the middle ridge over the lowest ground beside it, metres.
    pub fn rise(&self, spacing: f64) -> f64 {
        rise(&self.world, 0., spacing)
    }
}
/// The relief `across` metres beside the middle, as metres along and height.
pub fn line(world: &Domain, across: f64) -> Vec<[f64; 2]> {
    let prints = world.imprints();
    (-48..=48)
        .map(|i| f64::from(i) * 0.005)
        .map(|z| [z, prints.relief(MIDDLE.translated([across, 0., z]))])
        .collect()
}
pub fn rise(world: &Domain, across: f64, spacing: f64) -> f64 {
    let prints = world.imprints();
    let half = ((0.5 * spacing / 0.005).floor() as i32).min(48);
    let near = (-half..=half)
        .map(|i| f64::from(i) * 0.005)
        .map(|z| prints.relief(MIDDLE.translated([across, 0., z])));
    let (low, high) = near.fold((f64::MAX, f64::MIN), |(a, b), h| (a.min(h), b.max(h)));
    high - low
}
/// Three ridges of the `prints/ridges-under-snowfall` rig, as how deep the ground lies below their tops.
pub fn ridges(spacing: f64) -> impl Fn(f64) -> f64 {
    move |s| {
        let beside = (-1..=1)
            .map(|k| (s - f64::from(k) * spacing).abs())
            .fold(f64::MAX, f64::min);
        0.02 * (1. - beside / 0.039).max(0.)
    }
}
