//! Burning jets, marched as the glowing gas that they are. Whoever knows a jet
//! says how long and wide it is, where its shocks stand and how bright its parts
//! are. The gas is clear where it is dim, and hides what is behind it as it nears the
//! brightest that a picture can show in colour. So jets side by side keep their hue.
use crate::{Gpu, gpu::*};
use bytemuck::{Pod, Zeroable};
use oxel_ground::{Location, systems::params};
use wgpu::*;

params! {
    /// How rocket plumes and their shocks are drawn.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Look {
        /// How bright flames look in the picture.
        pub brightness: f64 = 1., "brightness" [0.2..=4., "×", 0.05];
        /// Strength of Mach shock diamonds and flat shock disks inside supersonic jets.
        pub shocks: f64 = 1., "shock diamonds" [0.0..=3., "×", 0.05];
        /// How strongly eddies tear the edge of the plume and pad fire into tongues.
        pub turbulence: f64 = 1., "turbulence" [0.0..=2., "×", 0.05];
        /// How fast eddies stream away from the nozzle and across the ground.
        pub speed: f64 = 1., "eddy speed" [0.2..=3., "×", 0.05];
    }
}

/// One jet. Lengths in metres from the nozzle along the jet. Light in
/// W/(m² sr) as it leaves the side, linear red, green and blue.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Flame {
    /// The middle of the end of the nozzle, and the way the gas goes, of length 1.
    pub at: Location,
    pub way: [f64; 3],
    /// Width at the nozzle, and once its pressure is that of the air.
    pub exit: f32,
    pub width: f32,
    /// Where the last of it stops to glow.
    pub length: f32,
    /// Radians by which its edge leaves the axis at the nozzle.
    pub opens: f32,
    /// Length of the first shock cell, 0 without any, and how strong they are:
    /// above 0 the jet bulges, below 0 the air pinches it.
    pub cell: f32,
    pub uneven: f32,
    /// Way along it to the flat shock behind which all of the gas is hot again, or 0
    /// where there is none.
    pub disk: f32,
    /// Way along it to the ground, which it meets square and which turns it outwards,
    /// or 0 where there is none.
    pub ground: f32,
    /// Radius of the shock that it begins at, m, or 0 at a nozzle.
    pub bow: f32,
    /// Of the gas right at the nozzle, before it widens and cools.
    pub mouth: [f32; 3],
    /// Of the jet, of the spots behind its shocks, and of its end.
    pub body: [f32; 3],
    pub spots: [f32; 3],
    pub tail: [f32; 3],
    /// Tells its eddies from those of the others. The same for as long as it burns.
    pub seed: u32,
}
impl Flame {
    /// The moment at `t` from here to `next`, but for its place and its way, which
    /// belong to whatever it burns on.
    pub fn towards(&self, next: &Self, t: f32) -> Self {
        let mix = |a: f32, b: f32| a + (b - a) * t;
        // What is only there at one end stays where it is until halfway, or else it would
        // slide out of the nozzle.
        let stands = |a: f32, b: f32| {
            if a > 0. && b > 0. {
                mix(a, b)
            } else if t < 0.5 {
                a
            } else {
                b
            }
        };
        let light = |a: [f32; 3], b: [f32; 3]| std::array::from_fn(|i| mix(a[i], b[i]));
        Self {
            exit: mix(self.exit, next.exit),
            width: mix(self.width, next.width),
            length: mix(self.length, next.length),
            opens: mix(self.opens, next.opens),
            cell: mix(self.cell, next.cell),
            uneven: mix(limited(self.uneven), limited(next.uneven)),
            disk: stands(self.disk, next.disk),
            ground: stands(self.ground, next.ground),
            bow: mix(self.bow, next.bow),
            mouth: light(self.mouth, next.mouth),
            body: light(self.body, next.body),
            spots: light(self.spots, next.spots),
            tail: light(self.tail, next.tail),
            seed: next.seed,
            at: next.at,
            way: next.way,
        }
    }
    /// With this share of its light.
    pub fn dimmed(self, share: f32) -> Self {
        let dim = |light: [f32; 3]| light.map(|v| v * share);
        Self {
            mouth: dim(self.mouth),
            body: dim(self.body),
            spots: dim(self.spots),
            tail: dim(self.tail),
            ..self
        }
    }
}
/// The unevenness that a picture tells apart. In a vacuum it has no end.
const PINCHED: f32 = -2.;
const BULGING: f32 = 4.;
fn limited(uneven: f32) -> f32 {
    uneven.clamp(PINCHED, BULGING)
}
/// W/(m² sr) that nobody sees. High up a jet goes on for kilometres, but all of its
/// light comes from close to the nozzle, within so many widths of that. Where nothing
/// holds it together its light fans out twice as far.
const DARK: f32 = 0.02;
const NEAR: f32 = 8.;
const FAN: f32 = 2. * NEAR;
/// Radians from which a jet that opens is such a fan. `flames.wgsl` blends around it.
const OPEN: f32 = 0.25;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Instance {
    at: [f32; 3],
    exit: f32,
    way: [f32; 3],
    width: f32,
    /// Length, opening, cell, unevenness.
    shape: [f32; 4],
    body: [f32; 3],
    ground: f32,
    spots: [f32; 3],
    seed: f32,
    /// Its light, and the way to the flat shock.
    tail: [f32; 4],
    /// Its light, and the radius of the shock that it begins at.
    mouth: [f32; 4],
    last_at: [f32; 4],
    last_way: [f32; 4],
}
impl Instance {
    /// `None` for a jet without a shape, a way or any light.
    fn of(f: &Flame, anchor: Location) -> Option<Self> {
        let lit = |lights: &[[f32; 3]]| lights.as_flattened().iter().any(|v| *v >= DARK);
        let long = f.way.iter().map(|v| v * v).sum::<f64>().sqrt();
        let shaped = f.length > 0. && f.exit > 0. && f.width > 0. && long > 0.;
        if !shaped || !long.is_finite() || !lit(&[f.mouth, f.body, f.spots, f.tail]) {
            return None;
        }
        let length = if lit(&[f.body, f.spots, f.tail]) {
            f.length
        } else {
            f.length
                .min(f.exit * if f.opens > OPEN { FAN } else { NEAR })
        };
        // Spread over 0 to 1, so that neighbours are far apart.
        let seed = f.seed.wrapping_mul(0x9E37_79B9) >> 16;
        Some(Self {
            last_at: [0.; 4],
            last_way: [0.; 4],
            at: f.at.relative_to(anchor).map(|v| v as f32),
            exit: f.exit,
            way: f.way.map(|v| (v / long) as f32),
            width: f.width,
            shape: [length, f.opens, f.cell, limited(f.uneven)],
            body: f.body,
            ground: f.ground,
            spots: f.spots,
            seed: seed as f32 / f32::from(u16::MAX),
            tail: [f.tail[0], f.tail[1], f.tail[2], f.disk],
            mouth: [f.mouth[0], f.mouth[1], f.mouth[2], f.bow],
        })
    }
}
const ATTRIBUTES: [VertexAttribute; 9] = vertex_attr_array![0=>Float32x4,1=>Float32x4,2=>Float32x4,3=>Float32x4,4=>Float32x4,5=>Float32x4,6=>Float32x4,7=>Float32x4,8=>Float32x4];

pub(crate) fn pipeline(
    device: &Device,
    module: &ShaderModule,
    layouts: &[Option<&BindGroupLayout>],
    motion: bool,
) -> RenderPipeline {
    let mut spec = Pipeline {
        label: "Flames",
        shader: module,
        layouts,
        buffers: &[Some(VertexBufferLayout {
            array_stride: size_of::<Instance>() as u64,
            step_mode: VertexStepMode::Instance,
            attributes: &ATTRIBUTES,
        })],
        vertex: "flame_vs",
        fragment: Some("flame_fs"),
        format: HDR,
        // It looks up by itself how far it can be seen.
        depth: Some(CompareFunction::Always),
        blend: Some(BlendState {
            // Premultiplied: thin gas only adds, bright gas hides what is behind it.
            color: BlendComponent {
                src_factor: BlendFactor::One,
                dst_factor: BlendFactor::OneMinusSrcAlpha,
                operation: BlendOperation::Add,
            },
            alpha: BlendComponent {
                src_factor: BlendFactor::Zero,
                dst_factor: BlendFactor::One,
                operation: BlendOperation::Add,
            },
        }),
        // The far side of its box, so that it stays when the eye is inside.
        cull: Some(Face::Front),
        samples: 1,
    };
    if motion {
        spec.fragment = Some("flame_motion_fs");
        spec.format = crate::MOTION;
        // Read the same scene depth as the colour pass, without replacing it.
        return spec.create_for(device, &[(crate::MOTION, None)]);
    }
    spec.create(device)
}

pub(crate) struct Flames {
    instances: Stream,
    scratch: Vec<Instance>,
    last: Vec<Flame>,
    next: Vec<Flame>,
}
impl Flames {
    pub fn new(device: &Device) -> Self {
        Self {
            instances: Stream::new(device, "Flames", BufferUsages::VERTEX),
            scratch: vec![],
            last: vec![],
            next: vec![],
        }
    }
    pub fn upload(&mut self, gpu: &Gpu, flames: &[Flame], anchor: Location) {
        self.scratch.clear();
        self.next.clear();
        for f in flames {
            let Some(mut now) = Instance::of(f, anchor) else {
                continue;
            };
            if let Some(was) = self
                .last
                .iter()
                .find(|old| old.seed == f.seed)
                .and_then(|f| Instance::of(f, anchor))
            {
                now.last_at = [was.at[0], was.at[1], was.at[2], was.shape[0]];
                now.last_way = [was.way[0], was.way[1], was.way[2], was.width];
            }
            self.next.push(*f);
            self.scratch.push(now);
        }
        self.instances
            .write(gpu, bytemuck::cast_slice(&self.scratch));
    }
    pub fn finish_picture(&mut self) {
        std::mem::swap(&mut self.last, &mut self.next);
    }
    /// Into a pass that has the scene and the image behind bound.
    pub fn draw<'a>(&'a self, pass: &mut RenderPass<'a>, look: &'a RenderPipeline) {
        if self.scratch.is_empty() {
            return;
        }
        pass.set_pipeline(look);
        pass.set_vertex_buffer(0, self.instances.buffer.slice(..));
        pass.draw(0..36, 0..self.scratch.len() as u32);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lit() -> Flame {
        Flame {
            way: [0., -2., 0.],
            exit: 1.,
            width: 1.5,
            length: 30.,
            mouth: [1., 14., 40.],
            body: [2.; 3],
            ..Flame::default()
        }
    }

    #[test]
    fn a_jet_into_a_vacuum_never_mixes_to_no_number() {
        let at = |uneven| Flame { uneven, ..lit() };
        for (a, b) in [
            (f32::INFINITY, f32::INFINITY),
            (f32::INFINITY, 0.3),
            (0.3, f32::INFINITY),
            (f32::NEG_INFINITY, f32::INFINITY),
        ] {
            for t in [0., 0.3, 1.] {
                let mixed = at(a).towards(&at(b), t).uneven;
                assert!((PINCHED..=BULGING).contains(&mixed), "{a} {b} {t}: {mixed}");
            }
        }
        assert_eq!(at(0.).towards(&at(1.), 0.5).uneven, 0.5);
    }

    #[test]
    fn the_ground_and_the_flat_shock_stay_until_halfway_to_a_moment_without_them() {
        let on = Flame {
            ground: 6.,
            disk: 2.,
            ..lit()
        };
        let off = lit();
        let both = |f: Flame| [f.ground, f.disk];
        assert_eq!(both(on.towards(&off, 0.)), [6., 2.]);
        assert_eq!(both(on.towards(&off, 0.4)), [6., 2.]);
        assert_eq!(both(on.towards(&off, 1.)), [0., 0.]);
        assert_eq!(both(off.towards(&on, 0.)), [0., 0.]);
        assert_eq!(both(off.towards(&on, 1.)), [6., 2.]);
        let far = Flame {
            ground: 8.,
            disk: 3.,
            ..lit()
        };
        assert_eq!(both(on.towards(&far, 0.5)), [7., 2.5]);
    }

    #[test]
    fn a_jet_keeps_its_seed_whatever_else_burns() {
        let one = Flame { seed: 7, ..lit() };
        let other = Flame { seed: 8, ..lit() };
        assert_eq!(one.towards(&one, 0.5).seed, 7);
        let seed = |f| Instance::of(&f, Location::ZERO).unwrap().seed;
        assert!((seed(one) - seed(other)).abs() > 0.1);
        assert!((0. ..=1.).contains(&seed(one)));
    }

    #[test]
    fn only_a_jet_with_light_a_shape_and_a_way_is_drawn() {
        let seen = |f: Flame| Instance::of(&f, Location::ZERO);
        assert_eq!(seen(lit()).unwrap().way, [0., -1., 0.]);
        for none in [
            lit().dimmed(0.),
            Flame { width: 0., ..lit() },
            Flame { exit: 0., ..lit() },
            Flame {
                length: 0.,
                ..lit()
            },
            Flame {
                way: [0.; 3],
                ..lit()
            },
        ] {
            assert!(seen(none).is_none(), "{none:?}");
        }
    }

    #[test]
    fn a_dark_jet_is_cut_short_but_a_fan_keeps_its_length() {
        let long = |f: Flame| Instance::of(&f, Location::ZERO).unwrap().shape[0];
        let dark = Flame {
            body: [0.; 3],
            ..lit()
        };
        let fan = Flame {
            opens: 1.,
            length: 14.,
            ..dark
        };
        assert_eq!(long(lit()), 30.);
        assert_eq!(long(dark), NEAR);
        assert_eq!(long(fan), 14.);
        assert_eq!(long(Flame { length: 4e4, ..fan }), FAN);
    }
}
