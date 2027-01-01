use super::{
    actors::{Actors, OCCLUDERS},
    churn::CHURNS,
    daylight::Conditions,
    irradiance::LUMA,
    targets::{CASCADES, SHADOW_SIZE},
    wakes::WAKES,
};
use crate::{
    camera::{FAR, Lens, NEAR},
    picture::Picture,
};
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3, Vec4};
use oxel_ground::{CELL, Falling, Location, systems::STANDARD_GRAVITY};

// One texel per physical lattice point, spanning 9 m around a support.
pub(super) const TRACK_SIZE: u32 = 64;
/// Texture coordinates finer than this repeat after it, in metres.
const FINE_PERIOD: f64 = 9.;

#[derive(Clone, Copy)]
pub struct Settings {
    pub culling: crate::Culling,
    /// 0 to 2. Lower levels drop octaves of detail and screen-space effects.
    pub quality: u8,
    /// 0 is the image, 1 shows materials, 2 water and traffic, 3 motion,
    /// 4 normal, 5 base colour, 6 roughness and 7 depth.
    pub view: u8,
    /// Write motion, depth, normal and base colour + roughness targets for this frame.
    pub targets: bool,
    /// Let rays find the shadows of the sun on all that is solid, where the graphics card can.
    /// Everything else still asks the shadow maps, and the shade of crowns comes from maps of
    /// their own. Without `targets` rays also find how much of the sky each place sees.
    pub rays: bool,
    /// Signal a camera jump so motion vectors read as unknown on this frame.
    pub cut: bool,
    /// Subpixel displacement in render pixels (right, down). Removed from motion.
    pub jitter: [f32; 2],
    /// Motion is in output pixels. None uses the render resolution.
    pub output_size: Option<[u32; 2]>,
    pub brush: Option<(Location, f32)>,
    /// Rain and snow, which are drawn and hide what is far. The clouds that they fall out
    /// of dim the light, see [`Renderer::follow`](crate::Renderer::follow).
    pub falling: Falling,
    /// Seconds, for moving patterns such as ripples. Wraps every hour.
    pub time: f64,
    /// Seconds by which the shown moment trails the newest simulated tick,
    /// from zero to one tick. Everything that moves is drawn where it was
    /// then: a particle at `position - pace * lag_s`.
    pub lag_s: f64,
    /// Downward gravity of the place, m/s², for ripples and waves on water.
    pub gravity: f64,
    /// What a player may turn of it.
    pub picture: Picture,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            culling: Default::default(),
            quality: 2,
            view: 0,
            targets: false,
            rays: false,
            cut: false,
            jitter: [0.; 2],
            output_size: None,
            brush: None,
            falling: Falling::default(),
            time: 0.,
            lag_s: 0.,
            gravity: STANDARD_GRAVITY,
            picture: Picture::default(),
        }
    }
}

impl Settings {
    /// A consumer needs the motion of the final picture, including the air.
    pub(super) fn wants_snapshot(&self) -> bool {
        self.targets || self.view >= 3
    }

    /// Whether this frame needs the G-buffer and motion targets.
    pub fn wants_targets(&self) -> bool {
        self.wants_snapshot() || (self.rays && self.view == 0 && self.picture.bounce != 0)
    }
}
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct Frame {
    view_proj: Mat4,
    inv: Mat4,
    pub(super) prev_view_proj: Mat4,
    pub(super) prev_info: Vec4,
    pub(super) prev_planet: Vec4,
    pub(super) previous_origin: Vec4,
    sampling: Vec4,
    pub(super) cloud_drift: Vec4,
    pub(super) mirror_origin: Vec4,
    pub(super) light: [Mat4; CASCADES],
    eye: Vec4,
    sun: Vec4,
    phase: Vec4,
    viewport: Vec4,
    insolation: Vec4,
    pub(super) ambient: Vec4,
    sides: [Vec4; 4],
    pub(super) table_sky: Vec4,
    dipole: [Vec4; 3],
    settings: Vec4,
    pub(super) fine: Vec4,
    focus: Vec4,
    pub(super) imprint: Vec4,
    brush: Vec4,
    pub(super) track: Vec4,
    extinction: Vec4,
    cloud: Vec4,
    blockers: [[Vec4; 2]; OCCLUDERS],
    pub(super) wakes: [Vec4; WAKES],
    pub(super) churns: [[Vec4; 2]; CHURNS],
    pub(super) sheets: [Vec4; 2],
    pub(super) swells: [Vec4; 3],
    pub(super) lens: Vec4,
    pub(super) film: [Vec4; 4],
    pub(super) pools: [Vec4; 2],
    pub(super) mirror_pools: [Vec4; 2],
    pub(super) globe: Vec4,
    pub(super) planet: Vec4,
    pub(super) stars: Vec4,
    pub(super) hole: Vec4,
    solar: Vec4,
    gains: Vec4,
    pub(super) falls: [Vec4; 12],
    pub(super) roofs: [[Vec4; 3]; 2],
    pub(super) deck: [Vec4; super::deck::WORDS],
    pub(super) trails: super::deck::Trails,
    pub(super) weather: [Vec4; crate::weathered::BLOCK],
    pub(super) lights_info: [u32; 4],
    pub(super) lights: [crate::lights::GpuLight; crate::lights::LIGHTS],
    pub(super) ripples: [Vec4; 3],
    pub(super) wind_waves: [Vec4; oxel_ground::wind_sea::COMPONENTS],
    pub(super) wind_meta: [Vec4; 4],
    pub(super) wind_gusts: [Vec4; 2],
    pub(super) lee_grid: [[u32; 4]; 64],
    pub(super) afar: [Vec4; 2 * crate::afar::LAYERS],
    tuning: [[f32; 4]; 8],
}

// Project the integer chart origin into a shadow texel, modulo one.
// Keep the fractional turn in fixed point. Even a 2^105-cell offset
// then advances by the same fraction per step as it does at the origin.
fn snap(p: f32, axis: Vec4, anchor: Location, step: f32) -> f32 {
    const TURN: f64 = (1u128 << 64) as f64;
    let step = f64::from(step);
    let offset = |cell: i128, component: f32| {
        let turn = (CELL * f64::from(component) / step).fract();
        (cell as u64).wrapping_mul((turn * TURN).round() as i128 as u64)
    };
    let world = offset(anchor.cell[0], axis.x).wrapping_add(offset(anchor.cell[1], axis.z));
    let local = axis.truncate().as_dvec3().dot(anchor.local.into());
    let phase = world as f64 / TURN + local / step;
    (((f64::from(p) / step + phase).round() - phase) * step) as f32
}

/// Nothing that is drawn, and nothing that throws a shadow on it, is farther from the
/// middle of a shadow map than this. A mountain at the horizon shades the wheels
/// under a low sun, so the widest map reaches as far.
const DEEP: f32 = 2. * FAR as f32;
/// The sun is half a degree wide, so the shadow of something far away has soft edges.
/// A map holds what is up to this many times half its width away towards the sun. The
/// shadows of all that is farther are as soft as the texels of the next wider map are
/// wide, and come from there, see `unblocked_at`.
const NEAR_BY: f32 = 1.3;
/// Cells between two places around which the shadow texels of a moving sun turn.
const TURNS: i128 = 128;

/// Shadow texels lie on a lattice that is fast to the ground. A sun that moves turns
/// it, and far from its middle a hair of a turn moves it by many texels, so that
/// all edges flicker. So its middle is near the camera then.
fn lattice(light: &Conditions, anchor: Location, focus: Vec3) -> Location {
    if !light.moves {
        return anchor;
    }
    let near = anchor
        .translated(focus.as_dvec3().to_array())
        .cell
        .map(|c| c.div_euclid(TURNS) * TURNS);
    Location {
        cell: [0, 1].map(|k| anchor.cell[k].wrapping_sub(near[k])),
        ..anchor
    }
}

/// `rise` is how far towards the sun it reaches from the focus.
fn shadow_matrix(anchor: Location, focus: Vec3, direction: Vec3, radius: f32, rise: f32) -> Mat4 {
    let axes = glam::camera::rh::view::look_at_mat4(Vec3::ZERO, -direction, Vec3::Y);
    let p = axes.transform_point3(focus);
    let step = 2. * radius / SHADOW_SIZE as f32;
    let center = Vec3::new(
        snap(p.x, axes.row(0), anchor, step),
        snap(p.y, axes.row(1), anchor, step),
        p.z + rise,
    );
    glam::camera::rh::proj::directx::orthographic(
        -radius,
        radius,
        -radius,
        radius,
        0.1,
        rise + DEEP,
    ) * Mat4::from_translation(-center)
        * axes
}

/// Half widths of the shadow cascades around the focus, finest first.
fn cascade_radii(range: f32) -> [f32; CASCADES] {
    // Use the zoom setting so rebasing cannot perturb the shadow spacing.
    let first = (range * 0.95).clamp(7.5, 60.);
    std::array::from_fn(|i| first * 4.4_f32.powi(i as i32))
}

impl Frame {
    pub(super) fn sources(&self, through: f32) -> oxel_path::Sources {
        // The same photometric conversion as local_light_at in lights.wgsl.
        let unit = Vec4::new(0.0259, 0.0266, 0.0234, 1.);
        oxel_path::Sources {
            lights: self.lights.map(|light| oxel_path::Emitter {
                position: light.place.to_array(),
                intensity: (light.light * unit).to_array(),
                aim: light.aim.to_array(),
            }),
            count: self.lights_info[0],
            rebased: u32::from(self.previous_origin.truncate() != Vec3::ZERO),
            radius: 0.00465045,
            clear: self.ambient.w,
            pools: self.pools.map(|p| p.to_array()),
            sky_scale: self.dipole[0].to_array(),
            sky_along: self.dipole[1].to_array(),
            sky_up: self.dipole[2].to_array(),
            sky_across: [0.; 4],
            leaf_light: crate::crowd::leaf_light(through),
        }
    }

    pub(super) fn bounce(&self, samples: u32) -> oxel_path::View {
        oxel_path::View {
            clip: self.view_proj.to_cols_array_2d(),
            inverse: self.inv.to_cols_array_2d(),
            eye: self.eye.truncate().to_array(),
            reach: crate::rays::REACH,
            sun: self.sun.truncate().to_array(),
            direct: self.insolation.truncate().to_array(),
            diffuse: self.ambient.truncate().to_array(),
            samples,
            seed: 0,
            bias: 0.006,
        }
    }

    pub fn new(
        lens: &Lens,
        light: Conditions,
        gains: Vec3,
        settings: Settings,
        tuning: [[f32; 4]; 8],
    ) -> Self {
        let anchor = lens.anchor;
        let phase = anchor.phase();
        let [w, h] = lens.size.map(|x| x as f32);
        let [x, y] = settings.jitter;
        let jitter = Mat4::from_translation(Vec3::new(2. * x / w, -2. * y / h, 0.));
        let brush = settings.brush.map_or(Vec4::ZERO, |(p, r)| {
            let [x, y, z] = p.relative_to(anchor);
            if x.abs().max(z.abs()) > FAR + f64::from(r) {
                return Vec4::ZERO;
            }
            Vec4::new(x as f32, y as f32, z as f32, r)
        });
        // Wide cascades look ahead, where the terrain in view is.
        let ahead = (lens.focus - lens.eye) * Vec3::new(1., 0., 1.);
        let ahead = ahead.normalize_or_zero();
        let mut index = 0;
        let ground = lattice(&light, anchor, lens.focus);
        let light_view = cascade_radii(lens.range).map(|radius| {
            let lead = if index < 2 { 0. } else { 0.6 * radius };
            index += 1;
            let rise = if index == CASCADES {
                DEEP
            } else {
                (1. + NEAR_BY) * radius
            };
            shadow_matrix(ground, lens.focus + ahead * lead, light.sun, radius, rise)
        });
        let fine = [phase[0], anchor.local[1], phase[1]].map(|v| v.rem_euclid(FINE_PERIOD) as f32);
        Self {
            view_proj: jitter * lens.view_proj,
            inv: lens.inverse.as_mat4() * jitter.inverse(),
            prev_view_proj: Mat4::ZERO,
            prev_info: Vec4::ZERO,
            prev_planet: Vec4::W,
            previous_origin: Vec4::ZERO,
            cloud_drift: Vec4::ZERO,
            mirror_origin: Vec4::ZERO,
            sampling: Vec4::new(
                settings.jitter[0],
                settings.jitter[1],
                settings.output_size.unwrap_or(lens.size)[0] as f32 / w,
                settings.output_size.unwrap_or(lens.size)[1] as f32 / h,
            ),
            light: light_view,
            eye: lens.eye.extend(1.),
            sun: light.sun.extend(1.0),
            phase: Vec4::new(
                phase[0] as f32,
                phase[1] as f32,
                anchor.local[1] as f32,
                NEAR as f32,
            ),
            viewport: Vec4::new(w, h, 1. / w, 1. / h),
            insolation: light.direct.extend(gains.dot(LUMA)),
            ambient: light.diffuse.extend(light.clear),
            sides: [Vec4::ZERO; 4],
            table_sky: light.diffuse.extend(0.),
            dipole: [
                light.sky_dipole.scale,
                light.sky_dipole.along,
                light.sky_dipole.up,
            ]
            .map(|v| v.extend(0.)),
            extinction: light.extinction.extend(light.dulls),
            cloud: light.cloud.extend(1. - light.disc),
            blockers: [[Vec4::ZERO; 2]; OCCLUDERS],
            wakes: [Vec4::ZERO; WAKES],
            churns: [[Vec4::ZERO; 2]; CHURNS],
            sheets: [Vec4::ZERO; 2],
            swells: [Vec4::ZERO; 3],
            lens: Vec4::ZERO,
            film: [Vec4::ZERO; 4],
            pools: [Vec4::ZERO; 2],
            mirror_pools: [Vec4::ZERO; 2],
            globe: Vec4::ZERO,
            planet: Vec4::W,
            stars: Vec4::W,
            hole: Vec4::ZERO,
            solar: light.solar.extend(light.near),
            gains: gains.extend(light.gained),
            falls: [Vec4::ZERO; 12],
            roofs: [[Vec4::ZERO; 3]; 2],
            // No clouds, and the eye in the sun.
            deck: std::array::from_fn(|i| match i {
                7 => Vec4::new(0., 1., 0., light.here),
                _ => Vec4::ZERO,
            }),
            trails: Zeroable::zeroed(),
            weather: [Vec4::ZERO; crate::weathered::BLOCK],
            lights_info: [0; 4],
            lights: [crate::lights::GpuLight::default(); crate::lights::LIGHTS],
            ripples: {
                let g = settings.gravity.max(1e-3);
                [
                    Vec4::ZERO,
                    Vec4::ZERO,
                    Vec4::new(0., 0., g as f32, (g / STANDARD_GRAVITY).sqrt() as f32),
                ]
            },
            wind_waves: [Vec4::ZERO; oxel_ground::wind_sea::COMPONENTS],
            wind_meta: [Vec4::ZERO; 4],
            wind_gusts: [Vec4::ZERO; 2],
            lee_grid: [[u32::MAX; 4]; 64],
            afar: [Vec4::ZERO; 2 * crate::afar::LAYERS],
            settings: Vec4::new(
                settings.view as f32,
                settings.quality as f32,
                settings.time.rem_euclid(3600.) as f32,
                1. / SHADOW_SIZE as f32,
            ),
            fine: Vec3::from(fine).extend(0.),
            focus: lens.focus.extend(lens.wider()),
            imprint: Vec4::ZERO,
            brush,
            track: Vec4::ZERO,
            tuning,
        }
    }

    pub(super) fn with_actors(mut self, anchor: Location, actors: &dyn Actors) -> Self {
        let local = |p: Location| {
            let at = p.relative_to(anchor);
            at.into_iter()
                .all(|v| v.abs() < FAR + 5.)
                .then(|| Vec3::from(at.map(|v| v as f32)))
        };
        for (slot, occluder) in self.blockers.iter_mut().zip(actors.occluders()) {
            if let Some(o) = occluder
                && let Some(at) = local(o.position)
                && o.scale > 0.
            {
                *slot = [
                    at.extend(o.scale.recip()),
                    Vec4::from_array(o.rotation.conjugate().to_array()),
                ];
            }
        }
        if let Some([x, _, z]) = actors
            .support()
            .and_then(local)
            .map(|v| v.to_array().map(f64::from))
        {
            let snapped = |p: f64| ((p / CELL).round() * CELL) as f32;
            self.track = Vec4::new(snapped(x), snapped(z), 1. / CELL as f32, TRACK_SIZE as f32);
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::Orbit;

    fn orbit(target: Location) -> Orbit {
        Orbit {
            target,
            yaw: 0.72,
            pitch: 0.28,
            range: 8.4,
            following: false,
            align: false,
            ..Orbit::default()
        }
    }

    fn frame(lens: &Lens, settings: Settings) -> Frame {
        let survey = crate::daylight::Survey::new(Default::default());
        Frame::new(
            lens,
            crate::daylight::conditions(&survey, Default::default()),
            Vec3::ONE,
            settings,
            [[0.; 4]; 8],
        )
    }

    struct Prop(Location, bool);
    impl Actors for Prop {
        fn occluders(&self) -> [Option<crate::Occluder>; OCCLUDERS] {
            let mut out = [None; OCCLUDERS];
            out[0] = Some(crate::Occluder {
                position: self.0,
                rotation: glam::Quat::IDENTITY,
                scale: 1.,
            });
            out
        }
        fn support(&self) -> Option<Location> {
            self.1.then_some(self.0)
        }
    }

    #[test]
    fn culled_actors_cannot_shadow_the_ground() {
        let origin = Location::ZERO;
        for coordinate in [f64::NAN, f64::INFINITY, -FAR - 5., FAR + 5.] {
            for axis in 0..3 {
                let mut at = origin;
                at.local[axis] = coordinate;
                let frame = frame(
                    &orbit(origin).lens(origin, [640, 360], 0.),
                    Settings::default(),
                )
                .with_actors(origin, &Prop(at, true));
                assert_eq!(frame.blockers, [[Vec4::ZERO; 2]; OCCLUDERS]);
                assert_eq!(frame.track, Vec4::ZERO);
            }
        }
    }

    #[test]
    fn contact_grid_stays_put_when_the_chart_moves() {
        for i in [0, 1i128 << 105, -(1i128 << 105)] {
            let base = Location::at_cell(i + 683, -i - 219);
            let at = base.translated([1.28, 0.65, -2.13]);
            let grid = |anchor, down| {
                frame(
                    &orbit(base).lens(anchor, [640, 360], 0.),
                    Settings::default(),
                )
                .with_actors(anchor, &Prop(at, down))
                .track
            };
            assert_eq!(grid(base, false), Vec4::ZERO);
            for (x, z) in [(-115, 34), (82, -62), (1230, 310)] {
                let next = Location::at_cell(base.cell[0] + x, base.cell[1] + z);
                let shift = Vec4::new(x as f32, z as f32, 0., 0.) * CELL as f32;
                assert_eq!(grid(next, true) + shift, grid(base, true));
            }
        }
    }

    #[test]
    fn shadow_texels_stay_fixed_across_ground_chart_changes() {
        for x in [0, 1i128 << 105, -(1i128 << 103)] {
            let base = Location::at_cell(x + 679, -x - 278);
            let other = Location::at_cell(base.cell[0] - 124, base.cell[1] + 75);
            let mut camera = orbit(base.translated([1.28, 4.75, -2.13]));
            for range in [8.4, 24.2, 550.] {
                camera.range = range;
                let project_at = |anchor| {
                    let lens = camera.lens(anchor, [1440, 900], 0.);
                    frame(&lens, Settings::default())
                        .light
                        .map(|m| m.transform_point3(lens.focus))
                };
                for (a, b) in project_at(base).into_iter().zip(project_at(other)) {
                    let pixels = (a - b).truncate().abs() * (SHADOW_SIZE as f32 * 0.5);
                    assert!(pixels.max_element() < 0.02, "shifted by {pixels:?} px");
                }
            }
        }
    }

    #[test]
    fn remote_brush_does_not_overflow_the_screen_distance() {
        let origin = Location::at_cell(1i128 << 105, -895);
        let lens = orbit(origin).lens(origin, [1920, 1080], 0.);
        let frame = frame(
            &lens,
            Settings {
                brush: Some((Location::ZERO, 2.)),
                ..Default::default()
            },
        );
        assert!(frame.brush.length_squared().is_finite());
        assert_eq!(frame.brush.w, 0.);
    }

    #[test]
    fn low_sun_covers_near_and_far_sides_of_the_light_frustum() {
        let (s, c) = 20_f32.to_radians().sin_cos();
        let light = Vec3::new(c, s, 0.);
        for radius in [91., 364.] {
            let m = shadow_matrix(Location::ZERO, Vec3::ZERO, light, radius, DEEP);
            for side in [-1., 1.] {
                let p = m.transform_point3(Vec3::new(side * 0.76 * radius / s, 0., 0.));
                assert!(p.y.abs() < 0.77 && p.z > 0. && p.z < 1., "{p:?}");
            }
        }
    }

    /// The shade of a mountain at the horizon reaches the widest map, and its depths
    /// still tell a step of a centimetre.
    #[test]
    fn a_far_mountain_shades_the_wheels() {
        for sine in [0.3_f32, 0.02, 0.004, 1e-3] {
            let light = Vec3::new((1. - sine * sine).sqrt(), sine, 0.);
            let m = shadow_matrix(Location::ZERO, Vec3::ZERO, light, 640., DEEP);
            let [ridge, wheel] = [8000., 0.].map(|far| m.transform_point3(light * far));
            assert!(
                ridge.truncate().distance(wheel.truncate()) < 1e-3,
                "{ridge:?} {wheel:?}"
            );
            assert!(ridge.z > 0. && wheel.z < 1., "{ridge:?} {wheel:?}");
            assert!(m.transform_point3(light * 0.014).z < wheel.z);
        }
    }
}
