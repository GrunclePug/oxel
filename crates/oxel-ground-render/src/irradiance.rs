//! Directional moments of the incident diffuse field. The sky and ground
//! illuminate tilted faces as well as an upward-facing patch. The irradiance
//! and directional weights are linear in the two weather end points.
use super::{daylight::Survey, deck::land, gpu::Gpu};
use glam::{DVec3, Vec3, Vec3Swizzles, Vec4, Vec4Swizzles};
use half::f16;
use std::{
    f64::consts::{PI, TAU},
    sync::LazyLock,
};
use wgpu::*;

pub(super) const SIZE: usize = 33;
pub(super) const AREA: usize = SIZE * SIZE;
/// Three moment textures for a clear and for an overcast sky.
const LAYERS: usize = 3 * 2;
pub(super) const LUMA: Vec3 = Vec3::new(0.2126, 0.7152, 0.0722);
/// RGB irradiance of a face, and the first and second moments of its light by
/// brightness: x of the first, then y, z, xx and yy, then xy, xz and yz.
pub(super) type Moments = [Vec4; 3];

// Source power per solid angle over a stratified equal-area sphere.
// The solar disk is included only in the flux reflected by the bed. Direct
// sun reaching a receiver is evaluated independently by the shadow pass.
struct Source {
    direction: Vec3,
    flux: Vec3,
}

fn directions(ground: DVec3, radiance: impl Fn(DVec3) -> DVec3, rings: usize) -> Vec<Source> {
    let opposite = ground * land(0.).as_dvec3() / PI;
    let sectors = 2 * rings;
    let subtended = TAU / (rings * sectors) as f64;
    let mut result = Vec::with_capacity(2 * rings * sectors);
    for j in 0..rings {
        let y = (j as f64 + 0.5) / rings as f64;
        let h = (1. - y * y).sqrt();
        for i in 0..sectors {
            let (s, c) = ((i as f64 + 0.5) * TAU / sectors as f64).sin_cos();
            let w = DVec3::new(h * s, y, h * c);
            result.push(Source {
                direction: w.as_vec3(),
                flux: (radiance(w) * subtended).as_vec3(),
            });
            result.push(Source {
                direction: Vec3::new(w.x as f32, -(y as f32), w.z as f32),
                flux: (opposite * subtended).as_vec3(),
            });
        }
    }
    result
}

fn integrate(rays: &[Source], normal: Vec3) -> Moments {
    let mut irradiance = Vec3::ZERO;
    let mut first = Vec3::ZERO;
    let mut diag = Vec3::ZERO;
    let mut cross = Vec3::ZERO;
    for ray in rays {
        let d = ray.direction;
        let cos = normal.dot(d);
        if cos <= 0. {
            continue;
        }
        let rgb = ray.flux * cos;
        let y = rgb.dot(LUMA);
        irradiance += rgb;
        first += d * y;
        diag += d * d * y;
        cross += d.xxy() * d.yzz() * y;
    }
    [
        irradiance.extend(first.x),
        Vec4::new(first.y, first.z, diag.x, diag.y),
        cross.extend(0.),
    ]
}

// Octahedral XZ encoding with Y up. Opposite sides of a fold share the
// same end samples, including the four copies of the bottom pole.
pub(super) fn oct(i: usize) -> Vec3 {
    let point = |k| 2. * k as f32 / (SIZE - 1) as f32 - 1.;
    let x = point(i % SIZE);
    let z = point(i / SIZE);
    let y = 1. - x.abs() - z.abs();
    if y < 0. {
        Vec3::new((1. - z.abs()) * x.signum(), y, (1. - x.abs()) * z.signum())
    } else {
        Vec3::new(x, y, z)
    }
    .normalize()
}

/// The four samples around a direction and its place between them.
pub(super) fn cell(n: Vec3) -> [f32; 4] {
    let n = n / (n.x.abs() + n.y.abs() + n.z.abs());
    let [x, z] = if n.y < 0. {
        [
            (1. - n.z.abs()) * 1f32.copysign(n.x),
            (1. - n.x.abs()) * 1f32.copysign(n.z),
        ]
    } else {
        [n.x, n.z]
    };
    let [x, z] = [x, z].map(|v| (0.5 * v + 0.5) * (SIZE - 1) as f32);
    let [i, j] = [x, z].map(|v| v.floor().clamp(0., (SIZE - 2) as f32));
    [i, j, x - i, z - j]
}

const RINGS: usize = 32;
/// The light on faces that look along each sample, from a sky of this radiance over
/// ground that gets so much.
pub(super) fn moments(ground: DVec3, radiance: impl Fn(DVec3) -> DVec3) -> Vec<Moments> {
    let rays = directions(ground, radiance, RINGS);
    (0..AREA).map(|i| integrate(&rays, oct(i))).collect()
}
/// Ratio of vertical-face to horizontal-face irradiance for a CIE overcast sky:
/// `integral_{y>0, x>0} (3/(7*pi)) * (1 + 2*y) * x domega = 3/14 + 4/(7*pi)`.
pub(super) fn overcast_side() -> f64 {
    f64::from(3) / f64::from(14) + f64::from(4) / (f64::from(7) * PI)
}

/// Directional sky radiance relative to `level / PI`, matching level irradiance
/// and solar-vs-antisolar vertical irradiance without a sharp circumsolar spike.
#[derive(Clone, Copy, Debug, Default)]
pub struct SkyDipole {
    pub scale: Vec3,
    pub along: Vec3,
    pub up: Vec3,
}

/// Level irradiance and the vertical irradiances towards and away from `sun_h`.
pub(super) fn sides(sun_h: [f64; 2], radiance: impl Fn(DVec3) -> DVec3) -> [DVec3; 3] {
    let rays = directions(DVec3::ZERO, radiance, RINGS);
    let mut level = DVec3::ZERO;
    let mut plus = DVec3::ZERO;
    let mut minus = DVec3::ZERO;
    for ray in &rays {
        if ray.direction.y <= 0. {
            continue;
        }
        let flux = ray.flux.as_dvec3();
        level += flux * f64::from(ray.direction.y);
        let h = f64::from(ray.direction.x) * sun_h[0] + f64::from(ray.direction.z) * sun_h[1];
        if h > 0. {
            plus += flux * h;
        } else {
            minus += flux * (-h);
        }
    }
    [level, plus, minus]
}

/// Invert the hemispherical dipole `(1 + along * dot(w.xz, sun_h) + up * (w.y - 2/3))`
/// from level, sunward and anti-solar irradiances, then renormalize after clamping.
pub(super) fn dipole(level: DVec3, plus: DVec3, minus: DVec3) -> SkyDipole {
    if level.min_element() <= 1e-12 {
        return SkyDipole::default();
    }
    let p = plus / level;
    let m = minus / level;
    let three = f64::from(3);
    let along = (three / 2.) * (p - m);
    let up = (p + m - DVec3::ONE) / (2. * (2. / (three * PI) - 1. / three));
    let rings = 8usize;
    let sectors = 2 * rings;
    let dw = TAU / (rings * sectors) as f64;
    let floor = DVec3::splat(1. / f64::from(20));
    let mut norm = DVec3::ZERO;
    for j in 0..rings {
        let y = (j as f64 + 0.5) / rings as f64;
        let h = (1. - y * y).sqrt();
        for i in 0..sectors {
            let cos = ((i as f64 + 0.5) * TAU / sectors as f64).cos();
            let shape = (DVec3::ONE + along * (h * cos) + up * (y - 2. / three)).max(floor);
            norm += shape * (y * dw / PI);
        }
    }
    SkyDipole {
        scale: (DVec3::ONE / norm).as_vec3(),
        along: along.as_vec3(),
        up: up.as_vec3(),
    }
}

/// The light of such a sky on level ground.
pub(super) fn level(radiance: impl Fn(DVec3) -> DVec3) -> DVec3 {
    sides([0., 1.], radiance)[0]
}

/// Light of another colour. The moments are weighed by its brightness.
pub(super) fn tinted(m: &Moments, by: DVec3) -> Moments {
    let was = m[0].xyz();
    let rgb = was * by.as_vec3();
    let share = rgb.dot(LUMA) / was.dot(LUMA).max(1e-12);
    [rgb.extend(m[0].w * share), m[1] * share, m[2] * share]
}
/// Below such light the land around is bare. This is what more of it comes up from the
/// snow that covers a share of it, where `falls` comes down.
pub(super) fn snowed(k: usize, falls: DVec3, snow: f64) -> Moments {
    /// Over ground that sends back one unit.
    static BELOW: LazyLock<Vec<Moments>> =
        LazyLock::new(|| moments(land(0.).as_dvec3().recip(), |_| DVec3::ZERO));
    if snow <= 0. {
        return Default::default();
    }
    tinted(&BELOW[k], falls * (land(snow) - land(0.)).as_dvec3())
}

/// The light under a sun that stands still.
pub(super) struct Standing {
    texture: Texture,
    /// Under a clear sky and under a closed one that lets everything through, and how
    /// much falls on level ground there.
    bare: [Vec<Moments>; 2],
    falls: [DVec3; 2],
    snow: f64,
}
impl Standing {
    pub fn new(gpu: &Gpu, site: &Survey) -> Self {
        let clear = site.sky + site.column.beam() * f64::from(site.sun.y);
        let sun = site.sun.as_dvec3();
        let made = Self {
            texture: gpu.device.create_texture(&TextureDescriptor {
                label: Some("Incident irradiance and angular moments"),
                size: Self::SIZE,
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format: TextureFormat::Rgba16Float,
                usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
                view_formats: &[],
            }),
            bare: [
                moments(clear, |w| site.column.sky(w.y, w.dot(sun).clamp(-1., 1.))),
                moments(site.cloud, |w| {
                    site.cloud * (3. * (1. + 2. * w.y) / (7. * PI))
                }),
            ],
            falls: [clear, site.cloud],
            snow: 0.,
        };
        made.write(gpu);
        made
    }
    const SIZE: Extent3d = Extent3d {
        width: SIZE as u32,
        height: SIZE as u32,
        depth_or_array_layers: LAYERS as u32,
    };
    pub fn view(&self) -> TextureView {
        self.texture.create_view(&Default::default())
    }
    /// Over land of which snow covers so much.
    pub fn over(&mut self, gpu: &Gpu, snow: f64) {
        if (snow - self.snow).abs() > 0.004 {
            self.snow = snow;
            self.write(gpu);
        }
    }
    fn write(&self, gpu: &Gpu) {
        let mut out = vec![[0; 4]; AREA * LAYERS];
        for (sky, (bare, falls)) in self.bare.iter().zip(self.falls).enumerate() {
            for (i, bare) in bare.iter().enumerate() {
                let more = snowed(i, falls, self.snow);
                for (slot, (bare, more)) in bare.iter().zip(more).enumerate() {
                    out[(3 * sky + slot) * AREA + i] = (*bare + more)
                        .to_array()
                        .map(|x| f16::from_f32(x).to_bits());
                }
            }
        }
        gpu.queue.write_texture(
            self.texture.as_image_copy(),
            bytemuck::cast_slice(&out),
            TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(SIZE as u32 * 8),
                rows_per_image: Some(SIZE as u32),
            },
            Self::SIZE,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dipole_matches_overcast_zero_and_level_energy() {
        // Zero level falls back to uniform (scale = 0).
        let zero = dipole(DVec3::ZERO, DVec3::ZERO, DVec3::ZERO);
        assert_eq!(zero.scale, Vec3::ZERO);

        // Pure CIE overcast: L(y) = (3/(7*pi)) * (1 + 2y) => along = 0, up = 6/7, scale = 1.
        let [lvl, plus, minus] =
            sides([1., 0.], |w| DVec3::splat(3. * (1. + 2. * w.y) / (7. * PI)));
        assert!((lvl.x - 1.).abs() < 1e-3, "level {lvl:?}");
        assert!((plus.x - overcast_side()).abs() < 1e-3, "plus {plus:?}");
        let oc = dipole(lvl, plus, minus);
        assert!(oc.along.length() < 1e-3, "along {:?}", oc.along);
        assert!((oc.up.x - 6. / 7.).abs() < 0.01, "up {:?}", oc.up);
        assert!((oc.scale.x - 1.).abs() < 0.01, "scale {:?}", oc.scale);

        // Strong low-sun clear sky: level integral of clamped dipole must equal 1.
        let clear = dipole(
            DVec3::new(0.2, 0.25, 0.33),
            DVec3::new(0.45, 0.44, 0.41),
            DVec3::new(0.11, 0.16, 0.24),
        );
        let [re_lvl, _, _] = sides([1., 0.], |w| {
            let s = (Vec3::ONE + clear.along * w.x as f32 + clear.up * (w.y as f32 - 2. / 3.))
                .max(Vec3::splat(0.05))
                * clear.scale;
            s.as_dvec3() / PI
        });
        assert!(
            (re_lvl - DVec3::ONE).abs().max_element() < 0.01,
            "renormalized level {re_lvl:?}"
        );
    }
}
