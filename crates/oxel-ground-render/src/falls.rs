//! Rain and snow in the air around the eye. They fill boxes that repeats of them
//! continue without end and that stand in the world, so that a camera that moves
//! goes through them and never drags them along. A drop takes hardly a fiftieth of the
//! light on the line that it draws while a shutter is open. What all of them take on
//! average is haze, see [`dims`], and what is drawn is the grain in it. The graphics card
//! makes them from numbers alone.
use crate::{camera::Lens, frame::Frame, gpu::*};
use glam::{DVec3, Vec3, Vec4};
use oxel_ground::{CELL, Falling, Location, Roof, systems::STANDARD_GRAVITY};
use oxel_hydro::SURFACE_TENSION;
use std::f64::consts::{PI, TAU};
use wgpu::*;

/// Sides of the boxes, m. Whole cells, and shares of the length after which
/// [`Location::phase`] repeats. Each one hands over to the next, see `falls.wgsl`.
const SIDES: [f64; 3] = [32. * CELL, 64. * CELL, 128. * CELL];
/// After this way all of them repeat, m.
const REPEATS: f64 = 1024. * CELL;
/// Drops of 0.8 to 1.6, to 2.8 and of more mm, which are drawn with 1.2, 2.1 and
/// 3.4 mm. Smaller ones are mist, and the few large ones are what one sees.
const DROPS: [f64; 4] = [0.8, 1.6, 2.8, f64::INFINITY];
/// Shares of flakes of 3.5, 5 and 6.5 mm, by eye, and their masses in kg: loose
/// aggregates of dendrites, `0.073 D^1.4` mg (Locatelli and Hobbs 1974). In light snow
/// all of them are smaller, see [`flake`].
const FLAKES: [f64; 3] = [0.55, 0.3, 0.15];
const MASSES: [f64; 3] = [0.42e-6, 0.69e-6, 1.0e-6];
/// Fall of the drops (Atlas and others 1973) and of the flakes (Locatelli and Hobbs
/// 1974), m/s.
const SPEEDS: [f64; 6] = [4.6, 6.8, 8.7, 0.8, 1., 1.3];
/// As many of a size are in a box at most.
const MOST: f64 = 64_000.;
/// In how many of the boxes each size is drawn. Smaller drops are lost sooner.
const SEEN: [usize; 6] = [1, 2, 3, 3, 3, 3];
/// Less than this is no weather, mm/h.
const LEAST: f64 = 0.01;
/// Seconds in which a shower gets to its strength when somebody orders one.
const COMES: f64 = 1.;
/// Marshall and Palmer's rain and falling snow take light out of the air: 1/m for
/// a mm/h. Snow of 2.5 mm/h leaves a sight of 400 m, the limit of heavy snow of
/// weather services. Rasmussen and others 1999 found three times less and more.
const RAINS: f64 = 1.823e-4;
const SNOWS: f64 = 0.0098 / 2.5;

/// Light that is lost on each metre through what falls.
pub(crate) fn dims(falling: &Falling) -> f64 {
    let [rain, snow] = rates(falling);
    RAINS * rain.powf(0.63) + SNOWS * snow
}
/// mm/h of rain and of melted snow.
fn rates(falling: &Falling) -> [f64; 2] {
    [falling.rain, falling.snow].map(|v| 3600. * v.max(0.))
}
/// How wide flakes are, over those of 1 mm/h or more. Water of their median grows with
/// the rate to the power of 0.45, measured as the size of its drop (Sekhon and
/// Srivastava 1970). A hint of snow is dust and not flakes.
fn flake(snow: f64) -> f64 {
    snow.powf(0.45 * 3. / 1.4).clamp(0.2, 1.)
}
/// How many of each size are in a cubic metre. Rain after Marshall and Palmer 1948.
fn crowd([rain, snow]: [f64; 2]) -> [f64; 6] {
    let mut all = [0.; 6];
    if rain > LEAST {
        let thins = 4.1 * rain.powf(-0.21);
        let above = |d: f64| 8000. / thins * (-thins * d).exp();
        (0..3).for_each(|i| all[i] = above(DROPS[i]) - above(DROPS[i + 1]));
    }
    if snow > LEAST {
        let each = flake(snow).powf(1.4)
            * (0..3)
                .map(|i| FLAKES[i] * MASSES[i] * SPEEDS[3 + i])
                .sum::<f64>();
        (0..3).for_each(|i| all[3 + i] = FLAKES[i] * snow / 3600. / each);
    }
    all
}

/// The turn that takes an eye without roll from looking along `a` to `b`, in rad.
fn turn(a: DVec3, b: DVec3) -> DVec3 {
    let side = |v: DVec3| v.x.atan2(v.z);
    let round = (side(b) - side(a) + PI).rem_euclid(2. * PI) - PI;
    DVec3::Y * round + b.cross(DVec3::Y).normalize_or_zero() * (b.y.asin() - a.y.asin())
}
/// Ripple octaves tracked with phase-continuous drift for the place's gravity (`k = -3..=1`).
const RIPPLE_OCTAVES: usize = 5;
const RIPPLE_FIRST: i32 = -3;

/// Phase speed of gravity-capillary ripples of wavelength `2 * CELL * 2^k` at `gravity` m/s².
fn ripple_speed(k: i32, gravity: f64) -> f64 {
    let wave = 2. * CELL * 2_f64.powi(k);
    (gravity * wave / TAU + SURFACE_TENSION * TAU / (1000. * wave)).sqrt()
}

#[derive(Default)]
pub(crate) struct Falls {
    /// mm/h of rain and snow, how far the air and their fall took each size, and the
    /// speed of the air along X and Z.
    rate: [f64; 2],
    /// Which way ripples run, for how many seconds along x and z they have, and
    /// how many metres each octave has drifted under the place's gravity.
    heads: [f64; 2],
    ran: [f64; 2],
    ripples: [[f64; 2]; RIPPLE_OCTAVES],
    gravity: f64,
    drift: [DVec3; 6],
    wind: [f64; 2],
    from: f64,
    roofs: [Option<Roof>; 2],
    /// Per cubic metre.
    crowd: [f64; 6],
    /// Seconds of the last frame, and how long it took.
    last: Option<f64>,
    took: f64,
    /// Where the eye was then and which way it looked, and how fast it goes in m/s and
    /// turns in rad/s. None before it has been seen twice.
    eye: Option<(Location, DVec3)>,
    goes: Option<[DVec3; 2]>,
}
impl Falls {
    pub fn go_on(&mut self, falling: &Falling, gravity: f64, time: f64) {
        let gravity = gravity.max(1e-3);
        self.gravity = gravity;
        let wants = rates(falling);
        // After a break they are somewhere else, and nobody can tell.
        self.took = self.last.map_or(0., |t| (time - t).clamp(0., 0.25));
        if self.last.replace(time).is_none() {
            self.rate = wants;
        }
        let comes = 1. - (-self.took / COMES).exp();
        for (rate, wants) in self.rate.iter_mut().zip(wants) {
            *rate += (wants - *rate) * comes;
        }
        (self.wind, self.from, self.roofs) = (falling.wind, falling.from, falling.roofs);
        // They keep their way in a calm.
        let blows = self.wind[0].hypot(self.wind[1]);
        if blows > 0.1 {
            self.heads = self.wind.map(|v| v / blows);
        } else if self.heads == [0.; 2] {
            self.heads = [1., 0.];
        }
        for (ran, heads) in self.ran.iter_mut().zip(self.heads) {
            *ran += heads * self.took;
        }
        for (i, way) in self.ripples.iter_mut().enumerate() {
            let speed = ripple_speed(RIPPLE_FIRST + i as i32, gravity);
            for (coord, heads) in way.iter_mut().zip(self.heads) {
                *coord += heads * speed * self.took;
            }
        }
        for (drift, speed) in self.drift.iter_mut().zip(SPEEDS) {
            let way = DVec3::new(self.wind[0], -speed, self.wind[1]) * self.took;
            *drift = (*drift + way).map(|v| v.rem_euclid(REPEATS));
        }
    }
    pub fn describe(&mut self, frame: &mut Frame, lens: &Lens) {
        let eye = lens.anchor.translated(lens.eye.as_dvec3().to_array());
        let ahead = (lens.focus - lens.eye).normalize_or(Vec3::Z);
        // Whoever drives through rain sees it come from ahead. A cut to another place
        // is no way.
        if let Some((was, looked)) = self.eye.filter(|_| self.took > 0.) {
            let went = DVec3::from_array(eye.relative_to(was)) / self.took;
            let turned = turn(looked, ahead.as_dvec3()) / self.took;
            let now = if went.length() < 80. {
                [went, turned]
            } else {
                [DVec3::ZERO; 2]
            };
            let part = 1. - (-self.took / 0.1).exp();
            self.goes = Some(
                self.goes
                    .map_or(now, |was| [0, 1].map(|k| was[k].lerp(now[k], part))),
            );
        }
        self.eye = Some((eye, ahead.as_dvec3()));
        let [goes, turns] = self.goes.unwrap_or_default();
        // Nothing falls above the clouds. They reach a kilometre up from their base, and
        // land inside them gets all of the rain.
        let below = ((self.from + 1000. - eye.local[1]) / 400.).clamp(0., 1.);
        self.crowd = crowd(self.rate.map(|r| r * below));
        let [x, z] = Location::phase(eye);
        let at = DVec3::new(x, eye.local[1], z);
        for (i, drift) in self.drift.iter().enumerate() {
            let way = (*drift - at).map(|v| v.rem_euclid(REPEATS));
            frame.falls[i] = way.as_vec3().extend(SPEEDS[i] as f32);
        }
        let past = DVec3::new(self.wind[0], 0., self.wind[1]) - goes;
        frame.falls[6] = past.as_vec3().extend(lens.pixel_at(1.));
        for kind in 0..2 {
            let [a, b, c] = std::array::from_fn(|i| self.crowd[3 * kind + i] as f32);
            frame.falls[7 + kind] = Vec4::new(a, b, c, self.wind[kind] as f32);
        }
        for (three, roof) in frame.roofs.iter_mut().zip(&self.roofs) {
            *three = roof.map_or([Vec4::ZERO; 3], |roof| {
                let [x, y, z, w] = roof.turn.map(|v| v as f32);
                let [at, half] =
                    [roof.at.relative_to(eye), roof.half].map(|v| Vec3::from(v.map(|v| v as f32)));
                [at.extend(1.), half.extend(0.), Vec4::new(-x, -y, -z, w)]
            });
        }
        frame.falls[9] = ahead.extend(MOST as f32);
        frame.falls[10] = turns.as_vec3().extend(0.);
        frame.falls[11].x = flake(self.rate[1]) as f32;
        frame.falls[11].y = (self.rate[0] * below) as f32;
        [frame.falls[11].z, frame.falls[11].w] = self.ran.map(|v| v as f32);
        let g = if self.gravity > 0. {
            self.gravity
        } else {
            STANDARD_GRAVITY
        };
        let r = self.ripples;
        frame.ripples[0] = Vec4::new(
            r[0][0] as f32,
            r[0][1] as f32,
            r[1][0] as f32,
            r[1][1] as f32,
        );
        frame.ripples[1] = Vec4::new(
            r[2][0] as f32,
            r[2][1] as f32,
            r[3][0] as f32,
            r[3][1] as f32,
        );
        frame.ripples[2] = Vec4::new(
            r[4][0] as f32,
            r[4][1] as f32,
            g as f32,
            (g / STANDARD_GRAVITY).sqrt() as f32,
        );
    }
    /// Into a pass that has the scene bound.
    pub fn draw<'a>(&self, pass: &mut RenderPass<'a>, look: &'a RenderPipeline) {
        if self.crowd == [0.; 6] {
            return;
        }
        pass.set_pipeline(look);
        for (i, crowd) in self.crowd.iter().enumerate() {
            for (k, side) in SIDES.iter().enumerate().take(SEEN[i]) {
                // The number of an instance says its size and its box as well.
                let first = ((3 * i + k) as u32) << 20;
                let count = (crowd * side.powi(3)).min(MOST).ceil() as u32;
                if count > 0 {
                    pass.draw(0..6, first..first + count);
                }
            }
        }
    }
}
pub(crate) fn pipeline(
    device: &Device,
    module: &ShaderModule,
    scene: &BindGroupLayout,
    coverage: bool,
) -> RenderPipeline {
    let over = BlendComponent {
        src_factor: BlendFactor::SrcAlpha,
        dst_factor: BlendFactor::OneMinusSrcAlpha,
        operation: BlendOperation::Add,
    };
    let keep = BlendComponent {
        src_factor: BlendFactor::Zero,
        dst_factor: if coverage {
            BlendFactor::OneMinusSrcAlpha
        } else {
            BlendFactor::One
        },
        operation: BlendOperation::Add,
    };
    Pipeline {
        label: "Rain and snowfall",
        shader: module,
        layouts: &[Some(scene)],
        buffers: &[],
        vertex: "fall_vs",
        fragment: Some("fall_fs"),
        format: HDR,
        depth: Some(CompareFunction::Greater),
        blend: Some(BlendState {
            color: over,
            alpha: keep,
        }),
        cull: None,
        samples: 1,
    }
    .create(device)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_turn_carries_what_the_eye_looks_at_along() {
        let look = |yaw: f64, pitch: f64| {
            DVec3::new(
                yaw.sin() * pitch.cos(),
                pitch.sin(),
                yaw.cos() * pitch.cos(),
            )
        };
        for (yaw, pitch) in [(0., 0.), (PI - 1e-4, 0.3), (-2., -0.6)] {
            let (a, b) = (look(yaw, pitch), look(yaw + 3e-4, pitch - 2e-4));
            assert!(
                (turn(a, b).cross(a) - (b - a)).length() < 1e-6,
                "{yaw} {pitch}"
            );
        }
    }

    /// The drops and flakes of a cubic metre take as much light as the haze of the
    /// same weather says. There were a hundred times too few, and nobody saw any.
    #[test]
    fn as_many_fall_as_the_light_says() {
        for (weather, sizes, fills) in [
            ([5., 0.], [1.2, 2.1, 3.4], 1.),
            ([60., 0.], [1.2, 2.1, 3.4], 1.),
            ([0., 1.], [3.5, 5., 6.5], 0.5),
        ] {
            let all = crowd(weather);
            let kind = if weather[0] > 0. { 0 } else { 3 };
            let area: f64 = (0..3)
                .map(|i| {
                    all[kind + i] * fills * std::f64::consts::PI / 4. * (sizes[i] * 1e-3f64).powi(2)
                })
                .sum();
            let falling = Falling {
                rain: weather[0] / 3600.,
                snow: weather[1] / 3600.,
                ..Falling::default()
            };
            let share = area / dims(&falling);
            assert!((0.6..1.6).contains(&share), "{share} at {weather:?} mm/h");
        }
        assert_eq!(crowd([0.; 2]), [0.; 6]);
    }
    #[test]
    fn boxes_go_on_where_the_phase_of_a_place_repeats() {
        let repeats = Location::phase(Location::at_cell(16383, 0))[0] + CELL;
        for side in SIDES {
            assert_eq!((repeats / side).fract(), 0.);
        }
    }
    /// One long frame takes them as far as many short ones.
    #[test]
    fn they_fall_the_same_at_any_rate() {
        let falling = Falling {
            rain: 5. / 3600.,
            wind: [7., -2.],
            ..Falling::default()
        };
        let [slow, fast] = [15, 240].map(|rate| {
            let mut falls = Falls::default();
            (0..=2 * rate).for_each(|i| {
                falls.go_on(&falling, STANDARD_GRAVITY, f64::from(i) / f64::from(rate))
            });
            (falls.drift, falls.ran, falls.ripples)
        });
        for (a, b) in slow.0.iter().zip(fast.0) {
            assert!((*a - b).length() < 1e-9, "{a} and {b}");
        }
        for (a, b) in slow.1.iter().zip(fast.1) {
            assert!((a - b).abs() < 1e-9, "ripples ran {a} s and {b} s");
        }
        for (a, b) in slow.2.iter().zip(fast.2) {
            assert!((a[0] - b[0]).abs() < 1e-9 && (a[1] - b[1]).abs() < 1e-9);
        }
        assert!(
            (slow.1[0].hypot(slow.1[1]) - 2.).abs() < 1e-9,
            "{:?}",
            slow.1
        );
    }

    /// Gravity-dominated ripples run slower under lunar gravity and do not jump if gravity changes.
    #[test]
    fn ripples_follow_place_gravity_without_jumping() {
        let falling = Falling {
            wind: [5., 0.],
            ..Falling::default()
        };
        let mut earth = Falls::default();
        let mut moon = Falls::default();
        for i in 0..=20 {
            let t = 0.1 * f64::from(i);
            earth.go_on(&falling, 9.81, t);
            moon.go_on(&falling, 1.62, t);
        }
        // Longest octave (k = 1, wavelength 0.5 m) is gravity-dominated: moon speed is ~41% of Earth.
        let ratio = moon.ripples[4][0] / earth.ripples[4][0];
        let expected = ripple_speed(1, 1.62) / ripple_speed(1, 9.81);
        assert!(
            (ratio - expected).abs() < 1e-9 && ratio < 0.45,
            "{ratio} vs {expected}"
        );
        // Shortest octave (k = -3, wavelength 3.1 cm) is capillary-dominated: still runs, slower than Earth.
        assert!(moon.ripples[0][0] > 0. && moon.ripples[0][0] < earth.ripples[0][0]);
        // Switching gravity mid-run advances smoothly by a single step rather than jumping.
        let before = earth.ripples[4][0];
        earth.go_on(&falling, 1.62, 2.05);
        let step = earth.ripples[4][0] - before;
        let expected_step = ripple_speed(1, 1.62) * 0.05;
        assert!(
            (step - expected_step).abs() < 1e-9,
            "{step} vs {expected_step}"
        );
    }
}
