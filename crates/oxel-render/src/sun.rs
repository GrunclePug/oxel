//! The sun's cascaded shadow maps (SPEC 7.5): four square cascades of fixed
//! size centred on the eye, not on the view frustum, so turning the camera
//! never changes them. Each cascade's centre is snapped to its own texel grid
//! in light space (across, up and along the light), so as the eye moves its
//! texels stay put in the world and shadow edges don't swim; a cascade only
//! changes when the eye crosses a texel.

use oxel_core::glam::{DVec2, DVec3, Mat4, Vec3, Vec3Swizzles, Vec4};

/// How many cascades.
pub const CASCADES: usize = 4;
/// Edge length of a cascade, in texels.
pub const SUN_SIZE: u32 = 512;
/// Each cascade's half-width in metres: it covers the square of twice this
/// about the eye, seen along the light.
pub const RADII: [f64; CASCADES] = [8.0, 24.0, 80.0, 300.0];
/// How far toward the light from a cascade's centre casters are caught, in metres.
pub const REACH: f64 = 400.0;
/// Down-light reach shared by all cascades. The lateral resolution can
/// change without changing which submerged or downhill receivers fit.
pub const RECEIVER_REACH: f64 = 400.0;

/// The light's frame: `dir` is the way the light travels (away from the sun).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Basis {
    /// Across the light.
    pub right: DVec3,
    /// Up across the light.
    pub up: DVec3,
    /// Along the light, away from the sun.
    pub dir: DVec3,
}

impl Basis {
    /// The frame of a light coming from direction `to_sun` (unit or not).
    pub fn toward(to_sun: DVec3) -> Self {
        let dir = -to_sun.normalize();
        let helper = if dir.y.abs() > 0.99 {
            DVec3::Z
        } else {
            DVec3::Y
        };
        let right = helper.cross(dir).normalize();
        let up = dir.cross(right);
        Self { right, up, dir }
    }

    /// `p` in the light's frame: (across, up, along).
    pub fn to_light(&self, p: DVec3) -> DVec3 {
        DVec3::new(p.dot(self.right), p.dot(self.up), p.dot(self.dir))
    }
}

/// One cascade this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cascade {
    /// Its centre's texel cell in the light's frame.
    pub cell: [i64; 3],
    /// Its centre in the world: `cell` times the texel size.
    pub center: DVec3,
    /// Its half-width in metres.
    pub radius: f64,
    /// Its texel size in metres.
    pub texel: f64,
}

/// The cascade of half-width `radius` about `eye` in the light frame `basis`:
/// the eye's position in that frame rounded down to whole texels.
pub fn cascade(basis: &Basis, eye: DVec3, radius: f64) -> Cascade {
    let texel = 2.0 * radius / f64::from(SUN_SIZE);
    let l = basis.to_light(eye);
    // Realm coordinates in texels fit an i64 by far.
    let cell = [l.x, l.y, l.z].map(|x| (x / texel).floor() as i64);
    let [x, y, z] = cell.map(|c| c as f64 * texel);
    Cascade {
        cell,
        center: basis.right * x + basis.up * y + basis.dir * z,
        radius,
        texel,
    }
}

impl Cascade {
    /// Horizontal bounds of the fixed square extruded to both depth planes,
    /// `REACH` toward the sun and `RECEIVER_REACH` away from it. Expand by
    /// the root-to-mesh extent so a root outside the volume can contribute.
    pub(crate) fn caster_columns(&self, basis: &Basis, root_margin: f64) -> [DVec2; 2] {
        let start = self.center - basis.dir * REACH;
        let end = self.center + basis.dir * RECEIVER_REACH;
        let extent = (basis.right.abs() + basis.up.abs()) * self.radius + root_margin;
        [
            (start.min(end) - extent).xz(),
            (start.max(end) + extent).xz(),
        ]
    }

    /// Whether a sphere at `center` (world) of `radius` can cast into this cascade.
    pub fn reaches(&self, basis: &Basis, center: DVec3, radius: f64) -> bool {
        let q = basis.to_light(center - self.center);
        let r = self.radius + radius;
        q.x.abs() <= r && q.y.abs() <= r && q.z >= -REACH - radius && q.z <= RECEIVER_REACH + radius
    }

    /// The shadow pass's projection of a position relative to the cascade's
    /// centre: x and y across the square, and depth with the side toward the
    /// light nearest (reversed, as the pass keeps the greatest).
    pub fn clip_from_light(&self, basis: &Basis) -> Mat4 {
        let r = self.radius;
        let span = RECEIVER_REACH + REACH;
        let row = |v: DVec3, s: f64, w: f64| (v * s).as_vec3().extend(w as f32);
        Mat4::from_cols(
            row(basis.right, 1.0 / r, 0.0),
            row(basis.up, 1.0 / r, 0.0),
            row(basis.dir, -1.0 / span, RECEIVER_REACH / span),
            Vec4::W,
        )
        .transpose()
    }
}

/// A sphere relative to a cascade's centre, (x, y, z, radius), for culling
/// mesh parts the way [`Cascade::reaches`] culls whole casters.
pub fn part_reaches(basis: &Basis, cascade: &Cascade, sphere: Vec4) -> bool {
    let c = sphere.truncate().as_dvec3();
    cascade.reaches(basis, cascade.center + c, f64::from(sphere.w))
}

/// The light frame as three f32 vectors, for the world shader.
pub fn basis_f32(basis: &Basis) -> [Vec3; 3] {
    [basis.right, basis.up, basis.dir].map(|v| v.as_vec3())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cascades_snap_to_whole_texels() {
        let basis = Basis::toward(DVec3::new(0.3, 0.8, 0.2));
        for radius in RADII {
            let texel = 2.0 * radius / f64::from(SUN_SIZE);
            let at = |x: f64, y: f64, z: f64| {
                basis.right * (x * texel) + basis.up * (y * texel) + basis.dir * (z * texel)
            };
            let base = cascade(&basis, at(1000.3, -4.6, 2.2), radius);
            assert_eq!(base.cell, [1000, -5, 2]);
            // Less than a texel, any way: nothing changes.
            for (x, y, z) in [
                (1000.9, -4.6, 2.2),
                (1000.3, -4.05, 2.2),
                (1000.3, -4.6, 2.95),
            ] {
                let moved = cascade(&basis, at(x, y, z), radius);
                assert_eq!(moved, base, "{radius}: ({x}, {y}, {z})");
                assert_eq!(moved.clip_from_light(&basis), base.clip_from_light(&basis));
            }
            // A whole texel: the centre moves by exactly one texel that way.
            let cases = [
                ((1001.3, -4.6, 2.2), [1001, -5, 2], basis.right),
                ((1000.3, -3.6, 2.2), [1000, -4, 2], basis.up),
                ((1000.3, -4.6, 1.2), [1000, -5, 1], -basis.dir),
            ];
            for ((x, y, z), cell, way) in cases {
                let moved = cascade(&basis, at(x, y, z), radius);
                assert_eq!(moved.cell, cell, "{radius}");
                let step = moved.center - base.center;
                assert!((step - way * texel).length() < 1e-9, "{radius}: {step}");
            }
        }
    }

    #[test]
    fn projection_maps_the_square_and_depth() {
        let basis = Basis::toward(DVec3::new(-0.2, 0.6, 0.5));
        let c = cascade(&basis, DVec3::new(12.0, 3.0, -40.0), 24.0);
        let m = c.clip_from_light(&basis);
        let clip = |q: DVec3| m * q.as_vec3().extend(1.0);
        // The square's corner and the far end of its depth.
        let corner = clip(basis.right * 24.0 + basis.up * 24.0 + basis.dir * RECEIVER_REACH);
        assert!(
            (corner - Vec4::new(1.0, 1.0, 0.0, 1.0)).length() < 1e-5,
            "{corner}"
        );
        // REACH toward the sun is depth 1, the nearest.
        let near = clip(-basis.dir * REACH);
        assert!((near.z - 1.0).abs() < 1e-5, "{near}");
        assert!(c.reaches(&basis, c.center - basis.dir * 300.0, 1.0));
        assert!(!c.reaches(&basis, c.center + basis.right * 30.0, 1.0));
    }

    #[test]
    fn depth_support_does_not_end_at_the_cascade_width() {
        let basis = Basis::toward(DVec3::new(0.0, 1.0, 0.1));
        for radius in RADII {
            let c = cascade(&basis, DVec3::new(1.0, 2.0, 3.0), radius);
            for z in [0.9 * radius, radius + 1.5, RECEIVER_REACH - 12.0] {
                let p = basis.dir * z;
                let clip = c.clip_from_light(&basis) * p.as_vec3().extend(1.0);
                assert!(
                    0.0 < clip.z && clip.z < 1.0,
                    "{radius}: {z} maps to {}",
                    clip.z
                );
                assert!(c.reaches(&basis, c.center + p, 0.0), "{radius}: {z}");
            }
        }
    }
}
