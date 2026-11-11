//! The open sky (SPEC 7.8, docs/look.md): a physically based atmosphere of
//! Rayleigh and Mie scattering and ozone absorption, after Hillaire (2020),
//! built on the CPU. A transmittance table and a multiple-scattering table
//! are made once per haze; a sky-view table, the sky light's spherical
//! harmonics, the key light and the exposure are made whenever the sky
//! changes. Everything is plain f32 arithmetic and `libm`, so the same sky
//! gives the same tables everywhere.

use oxel_core::glam::Vec3;
use oxel_core::libm;
use oxel_core::snapshot::Sky;

/// Sky-view table columns: azimuth, all the way round.
pub const VIEW_W: usize = 64;
/// Sky-view table rows: elevation, packed toward the horizon.
pub const VIEW_H: usize = 32;

const PI: f32 = std::f32::consts::PI;
/// Ground and atmosphere top radii, in km.
const RG: f32 = 6360.0;
const RT: f32 = 6460.0;
/// The eye's height for the sky, in km.
const EYE_H: f32 = 0.05;
/// Rayleigh scattering at sea level, per km, and its scale height.
const RAYLEIGH: Vec3 = Vec3::new(5.802e-3, 13.558e-3, 33.1e-3);
const RAYLEIGH_H: f32 = 8.0;
/// Mie scattering and extinction at sea level per km for haze 1, and its scale height.
const MIE_SCATTER: f32 = 3.996e-3;
const MIE_EXTINCT: f32 = 4.44e-3;
const MIE_H: f32 = 1.2;
const MIE_G: f32 = 0.8;
/// Ozone absorption per km at its peak, in a tent 30 km wide at 25 km.
const OZONE: Vec3 = Vec3::new(0.65e-3, 1.881e-3, 0.085e-3);
const GROUND_ALBEDO: f32 = 0.3;

/// The full moon's light as a fraction of the sun's, and its tint: far
/// brighter and bluer than nature's 1/400000, so a moonlit night reads as a
/// dark blue scene rather than black (an artistic choice, docs/look.md).
const MOON: f32 = 0.004;
const MOON_TINT: Vec3 = Vec3::new(0.55, 0.7, 1.0);

/// The horizontal illuminance (luminance-weighted) the exposure aims for.
const EXPOSURE_TARGET: f32 = 2.0;
/// How much of the difference from the target the exposure makes up: below
/// 1, so nights stay darker than days.
const EXPOSURE_POWER: f32 = 0.75;
const EXPOSURE_RANGE: (f32, f32) = (0.05, 40.0);

const T_W: usize = 64;
const T_H: usize = 32;
const MS_N: usize = 16;

/// The atmosphere's fixed tables for one haze.
pub struct Atmosphere {
    haze: f32,
    /// Transmittance to the top, by (cos zenith, height); 0 where the ground is in the way.
    transmittance: Vec<Vec3>,
    /// Multiple scattering per unit illuminance, by (cos sun zenith, height).
    multiple: Vec<Vec3>,
}

/// What a sky lights the scene with.
#[derive(Clone, Debug, PartialEq)]
pub struct SkyLight {
    /// Radiance by direction, `VIEW_W` x `VIEW_H`, row 0 at the nadir; see [`view_uv`].
    pub view: Vec<Vec3>,
    /// Irradiance as order-2 spherical harmonics (cosine-convolved), so the
    /// irradiance on a surface of normal n is the sum of `sh[i] * Y_i(n)`.
    pub sh: [Vec3; 9],
    /// Unit vector toward the key light: the sun by day, the moon by night.
    pub key_dir: Vec3,
    /// The key light's colour at the ground (after the atmosphere).
    pub key_color: Vec3,
    /// The sun's and moon's colour at the ground.
    pub sun_color: Vec3,
    /// See `sun_color`.
    pub moon_color: Vec3,
    /// Extinction near the ground per metre, for aerial perspective.
    pub extinction: Vec3,
    /// How far the night has come: 0 by day, 1 once the sun is well down.
    pub night: f32,
    /// Exposure multiplier for the light at the ground.
    pub exposure: f32,
}

/// The table coordinate (0..1 each) of direction `d` in the sky-view table:
/// absolute azimuth from -Z toward +X, and elevation packed by its square
/// root about the horizon. Matches `sky_radiance` in world.wgsl and composite.wgsl.
pub fn view_uv(d: Vec3) -> (f32, f32) {
    let az = libm::atan2f(d.x, -d.z);
    let el = libm::asinf(d.y.clamp(-1.0, 1.0));
    let u = az / (2.0 * PI) + 0.5;
    let s = (el.abs() / (PI / 2.0)).sqrt();
    let v = 0.5 + 0.5 * if el < 0.0 { -s } else { s };
    (u, v)
}

fn view_dir(u: f32, v: f32) -> Vec3 {
    let az = (u - 0.5) * 2.0 * PI;
    let s = (v - 0.5) * 2.0;
    let el = s * s.abs() * PI / 2.0;
    let (ce, se) = (libm::cosf(el), libm::sinf(el));
    Vec3::new(ce * libm::sinf(az), se, -ce * libm::cosf(az))
}

/// Scattering (Rayleigh, Mie) and extinction at height `h` km.
fn medium(h: f32, haze: f32) -> (Vec3, f32, Vec3) {
    let h = h.max(0.0);
    let r = RAYLEIGH * libm::expf(-h / RAYLEIGH_H);
    let m = libm::expf(-h / MIE_H) * haze;
    let oz = (1.0 - (h - 25.0).abs() / 15.0).max(0.0);
    (
        r,
        MIE_SCATTER * m,
        r + Vec3::splat(MIE_EXTINCT * m) + OZONE * oz,
    )
}

fn exp3(v: Vec3) -> Vec3 {
    Vec3::new(libm::expf(v.x), libm::expf(v.y), libm::expf(v.z))
}

/// Distance from radius `r` along cosine `mu` to the top of the atmosphere.
fn to_top(r: f32, mu: f32) -> f32 {
    let disc = (r * r * (mu * mu - 1.0) + RT * RT).max(0.0);
    (-r * mu + disc.sqrt()).max(0.0)
}

/// Distance from radius `r` along cosine `mu` to the ground, if it hits it.
fn to_ground(r: f32, mu: f32) -> Option<f32> {
    let disc = r * r * (mu * mu - 1.0) + RG * RG;
    if mu >= 0.0 || disc < 0.0 {
        return None;
    }
    let t = -r * mu - disc.sqrt();
    Some(t.max(0.0))
}

/// Bilinear lookup in a `w` x `h` table over [0, 1]^2 with samples at the ends.
fn lookup(table: &[Vec3], w: usize, h: usize, x: f32, y: f32) -> Vec3 {
    let fx = x.clamp(0.0, 1.0) * (w - 1) as f32;
    let fy = y.clamp(0.0, 1.0) * (h - 1) as f32;
    // Clamped to the table above: never negative, never past the end.
    let (x0, y0) = ((fx as usize).min(w - 2), (fy as usize).min(h - 2));
    let (tx, ty) = (fx - x0 as f32, fy - y0 as f32);
    let at = |i: usize, j: usize| table[j * w + i];
    let a = at(x0, y0).lerp(at(x0 + 1, y0), tx);
    let b = at(x0, y0 + 1).lerp(at(x0 + 1, y0 + 1), tx);
    a.lerp(b, ty)
}

fn height_coord(h: f32) -> f32 {
    (h.max(0.0) / (RT - RG)).sqrt()
}

fn rayleigh_phase(c: f32) -> f32 {
    3.0 / (16.0 * PI) * (1.0 + c * c)
}

fn mie_phase(c: f32) -> f32 {
    let g = MIE_G;
    let k = 1.0 + g * g - 2.0 * g * c;
    (1.0 - g * g) / (4.0 * PI * k * k.sqrt())
}

fn luminance(c: Vec3) -> f32 {
    c.dot(Vec3::new(0.2126, 0.7152, 0.0722))
}

/// The real spherical harmonics of order 2 at unit vector `n`.
pub fn sh_basis(n: Vec3) -> [f32; 9] {
    [
        0.282_095,
        0.488_603 * n.y,
        0.488_603 * n.z,
        0.488_603 * n.x,
        1.092_548 * n.x * n.y,
        1.092_548 * n.y * n.z,
        0.315_392 * (3.0 * n.z * n.z - 1.0),
        1.092_548 * n.x * n.z,
        0.546_274 * (n.x * n.x - n.y * n.y),
    ]
}

/// Point `i` of `n` spread evenly over the sphere (a Fibonacci lattice).
fn sphere_point(i: usize, n: usize) -> Vec3 {
    let y = 1.0 - 2.0 * (i as f32 + 0.5) / n as f32;
    let r = (1.0 - y * y).max(0.0).sqrt();
    let a = i as f32 * 2.399_963;
    Vec3::new(r * libm::cosf(a), y, r * libm::sinf(a))
}

impl Atmosphere {
    /// Builds the tables for `haze` (1 is a clear day).
    pub fn new(haze: f32) -> Self {
        let mut transmittance = vec![Vec3::ZERO; T_W * T_H];
        for j in 0..T_H {
            let v = j as f32 / (T_H - 1) as f32;
            let r = RG + v * v * (RT - RG);
            for i in 0..T_W {
                let mu = -1.0 + 2.0 * i as f32 / (T_W - 1) as f32;
                transmittance[j * T_W + i] = if to_ground(r, mu).is_some() {
                    Vec3::ZERO
                } else {
                    let t_max = to_top(r, mu);
                    let n = 40;
                    let dt = t_max / n as f32;
                    let mut depth = Vec3::ZERO;
                    for k in 0..n {
                        let t = (k as f32 + 0.5) * dt;
                        let h = (r * r + t * t + 2.0 * r * mu * t).sqrt() - RG;
                        depth += medium(h, haze).2 * dt;
                    }
                    exp3(-depth)
                };
            }
        }
        let mut atm = Self {
            haze,
            transmittance,
            multiple: vec![Vec3::ZERO; MS_N * MS_N],
        };
        atm.multiple = atm.build_multiple();
        atm
    }

    /// The haze these tables are for.
    pub fn haze(&self) -> f32 {
        self.haze
    }

    /// Transmittance from height `h` km toward cosine `mu` to space.
    fn sun_transmittance(&self, h: f32, mu: f32) -> Vec3 {
        lookup(
            &self.transmittance,
            T_W,
            T_H,
            mu * 0.5 + 0.5,
            height_coord(h),
        )
    }

    fn multiple_at(&self, h: f32, mu_s: f32) -> Vec3 {
        lookup(
            &self.multiple,
            MS_N,
            MS_N,
            mu_s * 0.5 + 0.5,
            height_coord(h),
        )
    }

    /// Hillaire's psi_ms: second-order light per unit illuminance, summed
    /// over all orders by the geometric series 1 / (1 - f_ms).
    fn build_multiple(&self) -> Vec<Vec3> {
        let dirs = 64;
        let steps = 20;
        let mut out = vec![Vec3::ZERO; MS_N * MS_N];
        for j in 0..MS_N {
            let v = j as f32 / (MS_N - 1) as f32;
            let r = RG + v * v * (RT - RG);
            let x0 = Vec3::new(0.0, r, 0.0);
            for i in 0..MS_N {
                let mu_s = -1.0 + 2.0 * i as f32 / (MS_N - 1) as f32;
                let sun = Vec3::new((1.0 - mu_s * mu_s).max(0.0).sqrt(), mu_s, 0.0);
                let mut l2 = Vec3::ZERO;
                let mut fms = Vec3::ZERO;
                for k in 0..dirs {
                    let w = sphere_point(k, dirs);
                    let ground = to_ground(r, w.y);
                    let t_max = ground.unwrap_or_else(|| to_top(r, w.y));
                    let dt = t_max / steps as f32;
                    let mut tv = Vec3::ONE;
                    for s in 0..steps {
                        let p = x0 + w * ((s as f32 + 0.5) * dt);
                        let pr = p.length();
                        let (sr, sm, ext) = medium(pr - RG, self.haze);
                        let scatter = sr + Vec3::splat(sm);
                        let seg = exp3(-ext * dt);
                        let through = (Vec3::ONE - seg) / ext;
                        let ts = self.sun_transmittance(pr - RG, p.dot(sun) / pr);
                        l2 += tv * scatter * ts * through / (4.0 * PI);
                        fms += tv * scatter * through;
                        tv *= seg;
                    }
                    if let Some(t) = ground {
                        let p = x0 + w * t;
                        let mu = (p.dot(sun) / p.length()).max(0.0);
                        l2 += tv * self.sun_transmittance(0.0, mu) * mu * GROUND_ALBEDO / PI;
                    }
                }
                let l2 = l2 / dirs as f32;
                let fms = fms / dirs as f32;
                out[j * MS_N + i] = l2 / (Vec3::ONE - fms).max(Vec3::splat(1e-3));
            }
        }
        out
    }

    /// Radiance from direction `d` at the eye, lit by unit lights toward
    /// `lights` of the given colours.
    fn radiance(&self, d: Vec3, lights: &[(Vec3, Vec3)]) -> Vec3 {
        let r = RG + EYE_H;
        let x0 = Vec3::new(0.0, r, 0.0);
        let ground = to_ground(r, d.y);
        let t_max = ground.unwrap_or_else(|| to_top(r, d.y));
        let steps = 32;
        let mut tv = Vec3::ONE;
        let mut sum = Vec3::ZERO;
        let mut prev = 0.0;
        for s in 0..steps {
            // Denser near the eye, where the air is.
            let f = (s as f32 + 1.0) / steps as f32;
            let t1 = t_max * f * f;
            let dt = t1 - prev;
            let t = 0.5 * (prev + t1);
            prev = t1;
            let p = x0 + d * t;
            let pr = p.length();
            let h = pr - RG;
            let up = p / pr;
            let (sr, sm, ext) = medium(h, self.haze);
            let mut source = Vec3::ZERO;
            for &(l, color) in lights {
                let c = d.dot(l);
                let mu_s = up.dot(l);
                let single = (sr * rayleigh_phase(c) + Vec3::splat(sm * mie_phase(c)))
                    * self.sun_transmittance(h, mu_s);
                source += (single + (sr + Vec3::splat(sm)) * self.multiple_at(h, mu_s)) * color;
            }
            let seg = exp3(-ext * dt);
            sum += tv * source * (Vec3::ONE - seg) / ext;
            tv *= seg;
        }
        if let Some(t) = ground {
            let p = x0 + d * t;
            let up = p / p.length();
            for &(l, color) in lights {
                let mu = up.dot(l).max(0.0);
                sum += tv * self.sun_transmittance(0.0, mu) * mu * color * GROUND_ALBEDO / PI;
            }
        }
        sum
    }

    /// Everything `sky` lights the scene with.
    pub fn light(&self, sky: &Sky) -> SkyLight {
        let sun = sky.sun.as_vec3().normalize_or(Vec3::Y);
        let moon = sky.moon.as_vec3().normalize_or(Vec3::NEG_Y);
        let sun_light = Vec3::splat(sky.illuminance);
        let moon_light = MOON_TINT * (sky.illuminance * MOON);
        let lights = [(sun, sun_light), (moon, moon_light)];
        // Each texel is its own march, so rows are split across threads; the
        // result doesn't depend on the split.
        let mut view = vec![Vec3::ZERO; VIEW_W * VIEW_H];
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
        let rows = VIEW_H.div_ceil(threads);
        std::thread::scope(|scope| {
            for (k, chunk) in view.chunks_mut(rows * VIEW_W).enumerate() {
                let lights = &lights;
                scope.spawn(move || {
                    for (n, texel) in chunk.iter_mut().enumerate() {
                        let (j, i) = (k * rows + n / VIEW_W, n % VIEW_W);
                        let d = view_dir(
                            (i as f32 + 0.5) / VIEW_W as f32,
                            (j as f32 + 0.5) / VIEW_H as f32,
                        );
                        *texel = self.radiance(d, lights);
                    }
                });
            }
        });
        // Radiance projected on the harmonics, then convolved with the
        // clamped cosine (pi, 2 pi / 3, pi / 4 by band): irradiance.
        let n = 1024;
        let mut sh = [Vec3::ZERO; 9];
        for k in 0..n {
            let d = sphere_point(k, n);
            let l = sample_view(&view, d);
            for (c, y) in sh.iter_mut().zip(sh_basis(d)) {
                *c += l * y * (4.0 * PI / n as f32);
            }
        }
        let bands = [
            PI,
            2.0 * PI / 3.0,
            2.0 * PI / 3.0,
            2.0 * PI / 3.0,
            PI / 4.0,
            PI / 4.0,
            PI / 4.0,
            PI / 4.0,
            PI / 4.0,
        ];
        for (c, a) in sh.iter_mut().zip(bands) {
            *c *= a;
        }
        let sun_color = sun_light * self.sun_transmittance(EYE_H, sun.y);
        let moon_color = moon_light * self.sun_transmittance(EYE_H, moon.y);
        let (key_dir, key_color) = if sun.y >= 0.0 {
            (sun, sun_color)
        } else {
            (moon, moon_color)
        };
        let up: f32 = sh_basis(Vec3::Y)
            .iter()
            .zip(&sh)
            .map(|(y, c)| luminance(*c) * y)
            .sum();
        let ground = luminance(key_color) * key_dir.y.max(0.0) + up.max(0.0);
        let exposure = libm::powf(EXPOSURE_TARGET / ground.max(1e-6), EXPOSURE_POWER)
            .clamp(EXPOSURE_RANGE.0, EXPOSURE_RANGE.1);
        let ext = medium(0.0, self.haze).2;
        SkyLight {
            view,
            sh,
            key_dir,
            key_color,
            sun_color,
            moon_color,
            // Per km to per metre.
            extinction: ext * 1e-3,
            night: ((0.05 - sun.y) / 0.25).clamp(0.0, 1.0),
            exposure,
        }
    }
}

impl SkyLight {
    /// This light with only `daylight` (0 to 1) of it reaching the view, as
    /// through a doorway into an interior (`Sky::daylight`, SPEC 5.22): the
    /// sky, sun, moon and stars scaled by it, and the exposure moved
    /// geometrically from the sky's (at 1) to `indoor` (at 0). At 1 or more
    /// it is this light unchanged.
    pub fn dimmed(&self, daylight: f32, indoor: f32) -> SkyLight {
        if daylight >= 1.0 {
            return self.clone();
        }
        let d = daylight.max(0.0);
        let mut sh = self.sh;
        for c in &mut sh {
            *c *= d;
        }
        SkyLight {
            view: self.view.iter().map(|c| *c * d).collect(),
            sh,
            key_dir: self.key_dir,
            key_color: self.key_color * d,
            sun_color: self.sun_color * d,
            moon_color: self.moon_color * d,
            extinction: self.extinction,
            night: self.night * d,
            exposure: libm::powf(indoor.max(1e-6), 1.0 - d)
                * libm::powf(self.exposure.max(1e-6), d),
        }
    }
}

/// Bilinear lookup of direction `d` in a sky-view table, wrapping in
/// azimuth. Matches `sky_radiance` in the shaders.
pub fn sample_view(view: &[Vec3], d: Vec3) -> Vec3 {
    let (u, v) = view_uv(d);
    let fx = u * VIEW_W as f32 - 0.5;
    let fy = (v * VIEW_H as f32 - 0.5).clamp(0.0, (VIEW_H - 1) as f32);
    let x0 = libm::floorf(fx);
    let y0 = libm::floorf(fy);
    let (tx, ty) = (fx - x0, fy - y0);
    let w = VIEW_W as i32;
    // Whole numbers in a small range: exact.
    let col = |x: f32| (x as i32).rem_euclid(w) as usize;
    let row = |y: f32| (y as usize).min(VIEW_H - 1);
    let at = |x: f32, y: f32| view[row(y) * VIEW_W + col(x)];
    let a = at(x0, y0).lerp(at(x0 + 1.0, y0), tx);
    let b = at(x0, y0 + 1.0).lerp(at(x0 + 1.0, y0 + 1.0), tx);
    a.lerp(b, ty)
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxel_asset::SkyData;

    fn sky(hour: f64) -> Sky {
        Sky::at(
            hour,
            &SkyData {
                hour,
                day_minutes: 0.0,
                latitude: 45.0,
                declination: 10.0,
                north: 0.0,
                haze: 1.0,
                illuminance: 8.0,
            },
        )
    }

    #[test]
    fn view_coordinates_round_trip() {
        for (u, v) in [(0.1, 0.2), (0.5, 0.5), (0.9, 0.75), (0.3, 0.97)] {
            let (u2, v2) = view_uv(view_dir(u, v));
            assert!((u - u2).abs() < 1e-5 && (v - v2).abs() < 1e-5, "{u} {v}");
        }
    }

    #[test]
    fn noon_is_blue_and_low_sun_is_warm() {
        let atm = Atmosphere::new(1.0);
        let noon = atm.light(&sky(12.0));
        let zenith = sample_view(&noon.view, Vec3::Y);
        assert!(zenith.z > zenith.y && zenith.y > zenith.x, "{zenith}");
        // The noon sun is nearly white, the low sun warm.
        let c = noon.sun_color;
        assert!(c.x > c.z && c.z > 0.6 * c.x, "{c}");
        let dawn = atm.light(&sky(5.7));
        assert!(
            dawn.key_dir.y > 0.0 && dawn.key_dir.y < 0.15,
            "{}",
            dawn.key_dir
        );
        let c = dawn.sun_color;
        assert!(c.x > 2.0 * c.z, "{c}");
        // Blue light from the sky above, warmer light off the sunlit ground below.
        let up: Vec3 = sh_eval(&noon.sh, Vec3::Y);
        let down: Vec3 = sh_eval(&noon.sh, Vec3::NEG_Y);
        assert!(up.z > 2.0 * up.x && down.x > down.z, "{up} {down}");
        // Night is lit by the moon, far darker but exposed up.
        let night = atm.light(&sky(0.0));
        assert!(night.key_dir.y > 0.0 && night.night == 1.0);
        assert!(luminance(night.key_color) < 0.01 * luminance(noon.key_color));
        assert!(night.exposure > 5.0 * noon.exposure);
        let deep = sample_view(&night.view, Vec3::Y);
        assert!(luminance(deep) < 0.01 * luminance(zenith), "{deep}");
    }

    fn sh_eval(sh: &[Vec3; 9], n: Vec3) -> Vec3 {
        sh.iter().zip(sh_basis(n)).map(|(c, y)| *c * y).sum()
    }

    #[test]
    fn the_same_sky_gives_the_same_light() {
        let a = Atmosphere::new(1.0).light(&sky(9.0));
        let b = Atmosphere::new(1.0).light(&sky(9.0));
        assert_eq!(a, b);
    }
}
