//! Clear daylight reduced from spectral scans. The same angular radiance
//! feeds the background, reflections, atmospheric perspective and diffuse
//! lighting.
use super::{
    column::Column,
    deck::{Over, land},
    gpu::Gpu,
    irradiance::LUMA,
    skylight::ease,
};
use glam::{DVec3, Vec3};
use half::f16;
use std::f64::consts::TAU;
use wgpu::*;

const WIDTH: u32 = 160;
const HEIGHT: u32 = 96;

/// Where the sun stands, in degrees. Azimuth runs from +Z towards +X.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sun {
    pub azimuth: f32,
    pub elevation: f32,
}
impl Default for Sun {
    fn default() -> Self {
        Self {
            azimuth: 58.,
            elevation: 33.,
        }
    }
}

/// Clouds are white by day, though the light on them is that of a low sun.
pub(super) const WHITE: DVec3 = DVec3::new(0.86, 1.02, 1.1);
/// The numbers for the card hold little below a ten thousandth. So what comes from a sky
/// in the dark is made this much brighter before it gets there: light on level ground
/// below which that begins, and the power by which it does. [`Conditions::gained`] says
/// how much it was, and the exposure takes it off again.
const DIM: f64 = 0.7;
const USED: f64 = 0.9;

/// Share of the light of the land that is that of a closed sky, if clouds cover so much
/// of it: more than its square would have been counted from the ground, where one sees
/// their sides, too (Kasten and Czeplak 1980, for the part of the light that is not
/// straight from the sun).
pub(super) fn veils(cover: f64) -> f64 {
    cover * cover
}
/// Share of the daylight above them that such clouds let through. With [`veils`] it is
/// for the whole sky as in the same paper (`oxel_ground::sky::light::clouded`). A few of
/// them shine, many are dark.
pub(super) fn dulls(cover: f64) -> f64 {
    1. - 0.75 * cover.powf(1.4)
}
/// Share of the light from the land that a closed layer of clouds sends down again. The
/// rest of what does not come through [`dulls`] they keep.
const BACK: f64 = 0.7;
/// Light goes up and down between snow and clouds many times (Bird and Hulstrom 1981),
/// so there is more of it than over the bare land where one measured [`dulls`]: twice as
/// much under a closed sky. It comes from the clouds, so this is how much brighter they
/// have to be, where `around` falls on level ground and `cloud` where they close the sky.
pub(super) fn again(over: Over, around: f64, cloud: f64) -> f64 {
    let all = |snow| 1. / (1. - BACK * over.cover * luma(land(snow).as_dvec3()));
    let more = all(over.snow) / all(0.) - 1.;
    1. + more * around / (veils(over.cover).max(1e-3) * cloud)
}
/// Whoever stands in the shade of a cloud has it over them, and it takes so much of their
/// blue sky.
const OVERHEAD: f64 = 0.5;
/// Share of the light at the eye that is that of a closed sky, and how bright this one is
/// beside `cloud`: shade is as bright as ever, but paler. All are light on level ground:
/// of the clear sky, of a closed one, and of the mean of both for all of the land.
pub(super) fn overhead(over: Over, sky: f64, cloud: f64, mean: f64) -> [f64; 2] {
    let veils = veils(over.cover);
    if over.shade <= 0. {
        return [veils, 1.];
    }
    let here = veils + (1. - veils) * OVERHEAD * over.shade;
    [here, (mean - (1. - here) * sky) / (here * cloud)]
}
pub(super) fn used(light: f64) -> f64 {
    (1. + (DIM / light).powi(2)).powf(0.5 * USED)
}
pub(super) fn luma(rgb: DVec3) -> f64 {
    rgb.dot(LUMA.as_dvec3())
}

// Vertical irradiance, integrated independently for suspended particles.
fn integrate(radiance: impl Fn(f64, f64) -> DVec3) -> DVec3 {
    const N: usize = 48;
    const M: usize = 96;
    let mut h = DVec3::ZERO;
    for i in 0..N {
        let y = (i as f64 + 0.5) / N as f64;
        let r = (1. - y * y).sqrt();
        for j in 0..M {
            let x = r * (TAU * (j as f64 + 0.5) / M as f64).cos();
            let flux = radiance(x, y) * (TAU / (N * M) as f64);
            h += flux * y;
        }
    }
    h
}

#[derive(Clone, Copy)]
pub(super) struct Survey {
    pub sun: Vec3,
    pub column: Column,
    pub sky: DVec3,
    /// Under clouds that hold nothing back.
    pub cloud: DVec3,
}
impl Survey {
    pub fn new(at: Sun) -> Self {
        let (s, c) = at.azimuth.to_radians().sin_cos();
        let (e, h) = at.elevation.clamp(3., 90.).to_radians().sin_cos();
        let column = Column::new(f64::from(e), false);
        let sky = integrate(|x, y| column.sky(y, x * f64::from(h) + y * f64::from(e)));
        Self {
            sun: Vec3::new(s * h, e, c * h),
            column,
            sky,
            cloud: (sky + column.beam() * column.sine) * WHITE,
        }
    }
}

#[derive(Clone, Copy)]
pub struct Conditions {
    /// Where the light comes from that throws shadows, always above the horizon.
    pub sun: Vec3,
    /// Where the sun stands, also when it has set.
    pub solar: Vec3,
    /// Of the whole sun. What clouds hold back is told for each place, see `deck.wgsl`.
    pub direct: Vec3,
    pub diffuse: Vec3,
    pub cloud: Vec3,
    /// Of the sun as high up as the clouds are, and of the clear sky above them.
    pub aloft: Vec3,
    pub above: Vec3,
    /// Share of the light that is as if there were no clouds, see [`veils`].
    pub clear: f32,
    /// What lights things at the eye, see [`overhead`]: the share of a closed sky in it,
    /// and what its light is over that in the table for one.
    pub here: f32,
    pub dulls: f32,
    /// On level ground, before any gain: of the sun without clouds, and of the sky with them.
    pub level: Vec3,
    pub veiled: Vec3,
    /// How much brighter all other light here is already, beside a tint after sunset.
    pub gained: f32,
    pub extinction: Vec3,
    /// How much of the sun's disc is to be seen, and the sine of the height of the
    /// sky that near haze has its light from.
    pub disc: f32,
    pub near: f32,
    /// The sun goes on from frame to frame.
    pub moves: bool,
}

/// The light of a sun that stands still, over or under clouds.
pub(super) fn conditions(survey: &Survey, over: Over) -> Conditions {
    let Survey {
        sun,
        column,
        sky,
        cloud,
    } = *survey;
    let (direct, level) = (column.beam(), column.beam() * column.sine);
    let veils = veils(over.cover);
    let bare = cloud * dulls(over.cover);
    let around = luma(level * (1. - veils) + sky.lerp(bare, veils));
    let dulls = dulls(over.cover) * again(over, around, luma(bare));
    let cloud = cloud * dulls;
    let mean = luma(sky.lerp(cloud, veils));
    let [here, paler] = overhead(over, luma(sky), luma(cloud), mean);
    let diffuse = sky.lerp(cloud * paler, here);
    Conditions {
        sun,
        solar: sun,
        direct: direct.as_vec3(),
        diffuse: diffuse.as_vec3(),
        cloud: cloud.as_vec3(),
        aloft: direct.as_vec3(),
        above: sky.as_vec3(),
        clear: (1. - veils) as f32,
        here: here as f32,
        dulls: (dulls * paler) as f32,
        level: level.as_vec3(),
        veiled: diffuse.as_vec3(),
        gained: 1.,
        extinction: column.extinction().as_vec3(),
        disc: disc(over.lit),
        near: 0.,
        moves: false,
    }
}

/// How much of the sun's disc shows past clouds that let so much of its light
/// through. It is so bright that a tenth of it would still blind.
pub(super) fn disc(lit: f64) -> f32 {
    ease(lit, [0.3, 0.8]) as f32
}

// Sample square-root elevation sine and half-angle sine. The coordinates
// provide precision where the directional field changes most rapidly.
fn value(model: Column, x: u32, y: u32) -> DVec3 {
    let u = f64::from(x) / f64::from(WIDTH - 1);
    let v = f64::from(y) / f64::from(HEIGHT - 1);
    model.sky(v * v, 1. - 2. * u * u)
}

pub(super) fn table(gpu: &Gpu, survey: &Survey) -> TextureView {
    let size = Extent3d {
        width: WIDTH,
        height: HEIGHT,
        depth_or_array_layers: 1,
    };
    let tex = gpu.device.create_texture(&TextureDescriptor {
        label: Some("Daylight angular radiance"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format: TextureFormat::Rgba16Float,
        usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let mut buffer = Vec::with_capacity((WIDTH * HEIGHT) as usize);
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let rgb = value(survey.column, x, y);
            buffer.push(
                rgb.extend(1.)
                    .to_array()
                    .map(|a| f16::from_f64(a).to_bits()),
            );
        }
    }
    gpu.queue.write_texture(
        tex.as_image_copy(),
        bytemuck::cast_slice(&buffer),
        TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(WIDTH * 8),
            rows_per_image: Some(HEIGHT),
        },
        size,
    );
    tex.create_view(&TextureViewDescriptor {
        dimension: Some(TextureViewDimension::D2Array),
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Without a cloud the light is that of a clear day. A few heaps take little of it
    /// and a closed layer three quarters.
    #[test]
    fn clouds_take_as_much_light_as_they_should() {
        let survey = Survey::new(Sun::default());
        let all = |cover: f64| {
            let c = conditions(
                &survey,
                Over {
                    cover,
                    lit: 1. - cover,
                    shade: 0.,
                    snow: 0.,
                },
            );
            let level = c.direct * (c.clear * c.sun.y) + c.diffuse;
            luma(level.as_dvec3())
        };
        let clear = survey.sky + survey.column.beam() * survey.column.sine;
        assert!((all(0.) / luma(clear) - 1.).abs() < 1e-5);
        // Kasten and Czeplak 1980: 1 - 0.75 n^3.4. White takes a little of the red.
        for cover in [0.25_f64, 0.5, 1.] {
            let light = all(cover);
            assert!(
                (light / all(0.) / (1. - 0.75 * cover.powf(3.4)) - 1.).abs() < 0.03,
                "{cover}: {light}"
            );
        }
    }
    /// Snow and a closed sky hand the light to each other. Under a clear one nothing comes
    /// back, and under a few clouds some of it, all of it from the sky.
    #[test]
    fn a_closed_sky_is_brighter_over_snow() {
        let survey = Survey::new(Sun::default());
        let all = |cover: f64, snow: f64| {
            let c = conditions(
                &survey,
                Over {
                    cover,
                    lit: 1.,
                    shade: 0.,
                    snow,
                },
            );
            assert!((c.diffuse - c.cloud.lerp(c.above, c.clear)).length() < 1e-4);
            luma((c.direct * (c.clear * c.sun.y) + c.diffuse).as_dvec3())
        };
        let gains = [0., 1e-3, 0.25, 0.6, 1.].map(|cover| all(cover, 1.) / all(cover, 0.));
        assert!(
            (gains[0] - 1.).abs() < 1e-6 && gains[1] < 1.001,
            "{gains:?}"
        );
        assert!((1.1..1.2).contains(&gains[2]), "{gains:?}");
        assert!(gains[3] > gains[2] && gains[3] < gains[4], "{gains:?}");
        assert!((2. ..2.4).contains(&gains[4]), "{gains:?}");
        // Half as bright as a fair day (Hamburg without snow: a quarter).
        let dull = all(1., 1.) / all(0., 1.);
        assert!((0.45..0.65).contains(&dull), "{dull}");
    }
    /// In the shade of a cloud there is as much light of the sky as beside it, but that
    /// sky is not all blue.
    #[test]
    fn shade_under_a_cloud_is_paler() {
        let survey = Survey::new(Sun::default());
        let all = |cover: f64, shade: f64| {
            conditions(
                &survey,
                Over {
                    cover,
                    lit: 1. - shade,
                    shade,
                    snow: 0.,
                },
            )
        };
        let blue = |c: &Conditions| f64::from(c.diffuse.z / c.diffuse.x);
        for cover in [0.05, 0.25, 0.7, 1.] {
            let (sun, shade) = (all(cover, 0.), all(cover, 1.));
            let bright = [&sun, &shade].map(|c| luma(c.diffuse.as_dvec3()));
            assert!(
                (bright[1] / bright[0] - 1.).abs() < 1e-4,
                "{cover}: {bright:?}"
            );
            assert!((sun.clear, sun.cloud) == (shade.clear, shade.cloud));
            // What the shaders put together from the two tables.
            let table = shade.above * (1. - shade.here)
                + survey.cloud.as_vec3() * (shade.dulls * shade.here);
            assert!((table - shade.diffuse).length() < 1e-4, "{cover}: {table}");
        }
        let [sun, shade] = [0., 1.].map(|shade| blue(&all(0.25, shade)));
        assert!(
            shade < 0.93 * sun && shade > 1.,
            "blue over red {sun} and {shade}"
        );
    }
}
