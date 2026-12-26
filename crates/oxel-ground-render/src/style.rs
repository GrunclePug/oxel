//! What a project replaces to get its own look.
//!
//! The renderer owns geometry, levels of detail, shadows, particles and pass
//! order. A [`Style`] owns every colour. It is ten WGSL hooks plus optional
//! texture layers, and each hook receives physical quantities in SI units.
//! Start from [`Style::natural`] and replace only what should differ:
//!
//! ```no_run
//! use oxel_ground_render::Style;
//! let painted = Style {
//!     name: "Painted".into(),
//!     ground: "fn style_ground(g:Ground)->Material { return material(vec3f(g.snow),0.9,0.,g.n); }".into(),
//!     ..Style::natural()
//! };
//! ```
//!
//! Hooks may define helper functions. Their names share one module, so prefix
//! them. `shaders/surface.wgsl` documents every field of `Ground` and `Water`,
//! and `shaders/water.wgsl` holds ripples, foam and reflections to build on.
use image::RgbaImage;
use std::{borrow::Cow, sync::Arc};

type Wgsl = Cow<'static, str>;

#[derive(Clone)]
pub struct Style {
    pub name: Cow<'static, str>,
    /// `fn style_light(m:Material, p:vec3f, n:vec3f, sun:f32, env:vec3f) -> vec3f`.
    /// Light leaving any opaque surface, including stones and actors.
    pub light: Wgsl,
    /// `fn style_ground(g:Ground) -> Material`. Soil, rock, pavement and snow. One
    /// that shows prints with real depth sets `ground_beyond` to the metres along
    /// the line of sight from the triangle to the point it shows, so that what
    /// stands in them is seen. It also runs for each vertex that rays may meet, so it
    /// takes `g.dx` and `g.dy` and asks for no derivatives.
    pub ground: Wgsl,
    /// `fn style_water(w:Water) -> vec3f`. The composited water surface.
    pub water: Wgsl,
    /// Under water. `fn style_roof(w:Water) -> vec3f` is the light that the
    /// surface sends down to an eye below it, and `fn style_depths(d:Depths)
    /// -> vec3f` what is left of any light, and added to it, after its way
    /// through the water. `shaders/depths.wgsl` documents `Depths`.
    pub depths: Wgsl,
    /// `fn style_sky(ray:vec3f) -> vec3f`. Background and reflections.
    pub sky: Wgsl,
    /// `fn style_clouds(ray:vec3f, clear:vec3f, seen:vec2f, air:vec3f, through:vec3f)
    /// -> vec3f`. Clouds before the background `clear`. `seen` is the share of the sky
    /// that they cover in this direction and how thick they are there, both 0 to 1.
    /// Haze, rain and snow before all that let `through` of its light through, and
    /// `air` is what so much of them that nothing gets through would shine.
    pub clouds: Wgsl,
    /// `fn style_air(p:vec3f, radiance:vec3f) -> vec3f`. Haze over distance.
    pub air: Wgsl,
    /// `fn style_grain(albedo:vec3f, light:vec3f) -> vec3f`. Crumbs of soil too
    /// small on screen for a shape, and dust. `light` is the irradiance on
    /// them. Stones and clods with a shape go through `style_light`.
    pub grain: Wgsl,
    /// `fn style_spray(tint:vec3f, light:vec3f) -> vec3f`. Drops and mist.
    /// `tint` is white when clean and coloured by the silt it carries, `light`
    /// the radiance the drop sends to the eye.
    pub spray: Wgsl,
    /// `fn style_finish(uv:vec2f) -> vec3f`. Linear display colour, 0 to 1.
    pub finish: Wgsl,
    /// Periodic RGBA8 layers, sampled as `packs` with `pack_sampler`. All are
    /// square with the same power-of-two side.
    pub maps: Vec<Arc<RgbaImage>>,
    /// Free parameters, readable in every hook as `frame.tuning` and cheap to
    /// change between frames.
    pub tuning: [[f32; 4]; 8],
}

macro_rules! wgsl {
    ($path:literal) => {
        Cow::Borrowed(include_str!(concat!("../shaders/", $path)))
    };
}

impl Style {
    /// Physically based daylight on measured materials.
    pub fn natural() -> Self {
        Self {
            name: "Natural".into(),
            light: wgsl!("natural/light.wgsl"),
            ground: wgsl!("natural/ground.wgsl"),
            water: wgsl!("natural/water.wgsl"),
            depths: wgsl!("natural/depths.wgsl"),
            sky: wgsl!("natural/sky.wgsl"),
            clouds: wgsl!("natural/clouds.wgsl"),
            air: wgsl!("natural/air.wgsl"),
            grain: wgsl!("natural/grain.wgsl"),
            spray: wgsl!("natural/spray.wgsl"),
            finish: wgsl!("natural/finish.wgsl"),
            maps: vec![crate::relief::tile()],
            tuning: [[0.; 4]; 8],
        }
    }

    /// Everything an app-drawn object needs to be lit like the terrain.
    pub(crate) fn prelude(&self, rays: bool) -> String {
        [
            if rays { "enable wgpu_ray_query;" } else { "" },
            include_str!("../shaders/frame.wgsl"),
            include_str!("../shaders/light.wgsl"),
            include_str!("../shaders/deck.wgsl"),
            include_str!("../shaders/globe.wgsl"),
            include_str!("../shaders/pool.wgsl"),
            include_str!("../shaders/drops.wgsl"),
            if rays {
                concat!(
                    include_str!("../shaders/rays.wgsl"),
                    include_str!("../shaders/sun_rays.wgsl"),
                    include_str!("../shaders/by_rays.wgsl")
                )
            } else {
                include_str!("../shaders/no_rays.wgsl")
            },
            &self.air,
            &self.sky,
            &self.light,
            include_str!("../shaders/lit.wgsl"),
        ]
        .join("\n")
    }

    pub(crate) fn source(&self, rays: bool) -> String {
        [
            self.prelude(rays).as_str(),
            &self.clouds,
            include_str!("../shaders/ground.wgsl"),
            include_str!("../shaders/surface.wgsl"),
            // Without rays nobody runs it, but a look that it cannot use is refused at once.
            include_str!("../shaders/laid.wgsl"),
            include_str!("../shaders/weathered.wgsl"),
            include_str!("../shaders/water.wgsl"),
            &self.grain,
            &self.spray,
            &self.ground,
            &self.water,
            &self.depths,
            &self.finish,
            include_str!("../shaders/depths.wgsl"),
            include_str!("../shaders/bodies.wgsl"),
            include_str!("../shaders/thrown.wgsl"),
            include_str!("../shaders/flames.wgsl"),
            include_str!("../shaders/falls.wgsl"),
            include_str!("../shaders/globe_land.wgsl"),
            include_str!("../shaders/haze_light.wgsl"),
            include_str!("../shaders/haze.wgsl"),
            include_str!("../shaders/murk.wgsl"),
        ]
        .join("\n")
    }
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        path::{Path, PathBuf},
    };

    fn strip_comments(wgsl: &str) -> String {
        wgsl.lines()
            .map(|line| line.split("//").next().unwrap_or(""))
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn walk_wgsl(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk_wgsl(&path, out);
            } else if path.extension().is_some_and(|e| e == "wgsl") {
                out.push(path);
            }
        }
    }

    /// Nobody mixes light outside `crates/oxel-ground-render/shaders/lit.wgsl`.
    #[test]
    fn no_opaque_surface_mixes_light_outside_lit() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap();
        let mut wgsl_files = Vec::new();
        walk_wgsl(&root.join("crates"), &mut wgsl_files);
        walk_wgsl(&root.join("games/lab"), &mut wgsl_files);
        assert!(!wgsl_files.is_empty());

        // 1. Only `lit.wgsl` and its part `by_rays.wgsl` may call `style_light(`, and every `style_ground` returns `Material`.
        for path in &wgsl_files {
            let rel = path
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            let code = strip_comments(&fs::read_to_string(path).unwrap());
            if !["lit.wgsl", "by_rays.wgsl"]
                .iter()
                .any(|name| rel == format!("crates/oxel-ground-render/shaders/{name}"))
            {
                for (i, line) in code.lines().enumerate() {
                    if line.contains("style_light(") && !line.contains("fn style_light(") {
                        panic!(
                            "{rel}:{}: calls style_light outside lit.wgsl: {}",
                            i + 1,
                            line.trim()
                        );
                    }
                }
            }
            for (i, line) in code.lines().enumerate() {
                if line.contains("fn style_ground(") {
                    assert!(
                        line.contains("->Material") || line.contains("-> Material"),
                        "{rel}:{}: style_ground must return Material: {}",
                        i + 1,
                        line.trim()
                    );
                }
            }
        }

        // 2. Opaque surface shaders only build Materials; lighting, shadows, sky, rain crowns and haze live in `lit.wgsl`.
        const FORBIDDEN: &[&str] = &[
            "style_light(",
            "visibility_at(",
            "sunlit_at(",
            "sunlit_under(",
            "unblocked_at(",
            "sun_rays(",
            "sky_irradiance(",
            "style_sky(",
            "style_air(",
            "drops_light(",
            "drops_burst(",
            "globe_sunlight(",
            "globe_daylight(",
            "frame.insolation",
            "frame.ambient",
            "frame.cloud",
        ];
        let opaque_sections: &[(&str, Option<&str>, Option<&str>)] = &[
            (
                "crates/oxel-ground-render/shaders/natural/ground.wgsl",
                None,
                None,
            ),
            ("crates/oxel-ground-render/shaders/solids.wgsl", None, None),
            ("crates/oxel-ground-render/shaders/crowd.wgsl", None, None),
            (
                "crates/oxel-ground-render/shaders/globe_land.wgsl",
                None,
                None,
            ),
            ("crates/oxel-walker/src/draw/figure.wgsl", None, None),
            ("games/lab/styles/cel/ground.wgsl", None, None),
            ("games/lab/styles/survey/ground.wgsl", None, None),
            (
                "games/lab/shaders/truck.wgsl",
                None,
                Some("@fragment fn model_glass_fs"),
            ),
            (
                "crates/oxel-ground-render/shaders/bodies.wgsl",
                Some("struct CrumbOut"),
                Some("struct GrainOut"),
            ),
            (
                "crates/oxel-ground-render/shaders/surface.wgsl",
                Some("fn ground_of("),
                Some("struct Wet"),
            ),
        ];
        for &(rel, start, end) in opaque_sections {
            let full =
                fs::read_to_string(root.join(rel)).unwrap_or_else(|e| panic!("missing {rel}: {e}"));
            let slice = match start {
                Some(marker) => {
                    full.split_once(marker)
                        .unwrap_or_else(|| panic!("{rel}: missing {marker}"))
                        .1
                }
                None => full.as_str(),
            };
            let slice = match end {
                Some(marker) => {
                    slice
                        .split_once(marker)
                        .unwrap_or_else(|| panic!("{rel}: missing {marker}"))
                        .0
                }
                None => slice,
            };
            let code = strip_comments(slice);
            for (i, line) in code.lines().enumerate() {
                for &token in FORBIDDEN {
                    assert!(
                        !line.contains(token),
                        "{rel} (opaque section line {}): mixes light via `{token}`: {}",
                        i + 1,
                        line.trim()
                    );
                }
            }
        }
    }
}
