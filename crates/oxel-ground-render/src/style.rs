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
//! them. `shaders/ground_sample.wgsl` and `shaders/surface.wgsl` document `Ground` and `Water`,
//! and `shaders/water.wgsl` holds ripples, foam and reflections to build on.
use crate::pack::Maps;
use std::{borrow::Cow, path::PathBuf, sync::LazyLock};

type Wgsl = Cow<'static, str>;

/// Mean colours of dry gravel, sand, loam and mud. `frame.wgsl` has the same.
pub const MINERALS: [[f32; 3]; 4] = [
    [0.183, 0.166, 0.144],
    [0.44, 0.345, 0.235],
    [0.185, 0.125, 0.078],
    [0.098, 0.066, 0.044],
];

#[derive(Clone)]
pub struct Style {
    pub name: Cow<'static, str>,
    /// `fn style_light(m:Material, p:vec3f, n:vec3f, sun:f32, env:vec3f) -> vec3f`.
    /// Light leaving any opaque surface, including stones and actors.
    pub light: Wgsl,
    /// `fn style_ground(g:Ground) -> Material`. Soil, rock, pavement and snow. One
    /// that shows relief sets `ground_beyond` to signed metres along the ray
    /// from the triangle to the visible point, negative towards the eye.
    /// It also runs for each vertex that rays may meet, so it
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
    /// `fn style_clouds(ray:vec3f, clear:vec3f, cloud:vec4f) -> vec3f`. Clouds before the
    /// background `clear`. `cloud` is the light that they and the haze before them send,
    /// and in `a` the share of what lies behind them that gets through.
    /// Before land and in mirrors, too, so twice as much `clear` has to show twice as much.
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
    pub maps: Maps,
    /// Free parameters, readable in every hook as `frame.tuning` and cheap to
    /// change between frames.
    pub tuning: [[f32; 4]; 8],
}

static FOLDER: LazyLock<Option<PathBuf>> =
    LazyLock::new(|| std::env::var_os("OXEL_SHADERS").map(PathBuf::from));

/// A shader of this crate, or with `OXEL_SHADERS` the file of that name in the folder it
/// says, so that whoever works on one sees it without a build.
fn wgsl_of(name: &str, embedded: &'static str) -> Wgsl {
    let Some(folder) = &*FOLDER else {
        return Cow::Borrowed(embedded);
    };
    let path = folder.join(name);
    match std::fs::read_to_string(&path) {
        Ok(text) => Cow::Owned(text),
        Err(why) => panic!("OXEL_SHADERS: {}: {why}", path.display()),
    }
}
macro_rules! wgsl {
    ($path:literal) => {
        wgsl_of($path, include_str!(concat!("../shaders/", $path)))
    };
    ($first:literal, $($rest:literal),+ $(,)?) => {
        if FOLDER.is_some() {
            [wgsl!($first), $(wgsl!($rest)),+].concat().into()
        } else {
            Cow::Borrowed(concat!(
                include_str!(concat!("../shaders/", $first)),
                $(include_str!(concat!("../shaders/", $rest))),+
            ))
        }
    };
}

impl Style {
    /// Physically based daylight on measured materials.
    pub fn natural() -> Self {
        Self {
            name: "Natural".into(),
            light: wgsl!("natural/light.wgsl"),
            ground: wgsl!(
                "natural/scans.wgsl",
                "natural/asphalt.wgsl",
                "natural/ground.wgsl"
            ),
            water: wgsl!("natural/water.wgsl"),
            depths: wgsl!("natural/depths.wgsl"),
            sky: wgsl!("natural/sky.wgsl"),
            clouds: wgsl!("natural/clouds.wgsl"),
            air: wgsl!("natural/air.wgsl"),
            grain: wgsl!("natural/grain.wgsl"),
            spray: wgsl!("natural/spray.wgsl"),
            finish: wgsl!("natural/finish.wgsl"),
            maps: Maps::Scans,
            tuning: [[0.; 4]; 8],
        }
    }

    /// The ray-tracing pieces joined into [`Self::prelude`] when rays are on.
    fn ray_prelude(pairs: Option<bool>) -> String {
        // Only the actor module draws windows. Keep the natural material
        // helpers out of a project's own ground shader namespace.
        let panes = if let Some(pairs) = pairs {
            Cow::Owned(
                [
                    wgsl!("ground_sample.wgsl"),
                    wgsl!("marks.wgsl"),
                    wgsl!("natural/scans.wgsl"),
                    wgsl!("natural/asphalt.wgsl"),
                    Cow::Borrowed(if pairs {
                        "fn pane_active(needed:bool)->bool {return subgroupAny(needed);}
                     fn beside_pane(v:vec4f)->vec4f {return quadSwapX(v);}"
                    } else {
                        "fn pane_active(needed:bool)->bool {return needed;}
                     fn beside_pane(v:vec4f)->vec4f {return v;}"
                    }),
                    wgsl!("pane.wgsl"),
                ]
                .join("\n"),
            )
        } else {
            Cow::Borrowed(
                "fn pane_ground(t:RayGround,h:RayIntersection,p:vec3f,w:vec3f,q:vec3f,d:f32)->Surface {return t.base;}",
            )
        };
        [
            wgsl!("rays.wgsl"),
            wgsl!("sun_rays.wgsl"),
            wgsl!("by_rays.wgsl"),
            Cow::Borrowed(oxel_path::RAY_MATERIAL),
            Cow::Borrowed(oxel_path::RAY_COVERAGE),
            Cow::Borrowed(oxel_path::RAY_WATER),
            wgsl!("ray_ground.wgsl"),
            wgsl!("mirror_scene.wgsl"),
            panes,
            wgsl!("mirrors.wgsl"),
        ]
        .concat()
    }

    /// Ray-tracing pieces of the deferred compute mirror pass.
    fn mirror_compute_rays() -> String {
        [
            wgsl!("rays.wgsl"),
            wgsl!("sun_rays.wgsl"),
            Cow::Borrowed(oxel_path::RAY_MATERIAL),
            Cow::Borrowed(oxel_path::RAY_COVERAGE),
            Cow::Borrowed(oxel_path::RAY_WATER),
            wgsl!("ray_ground.wgsl"),
            wgsl!("mirror_scene.wgsl"),
            wgsl!("mirror_pass.wgsl"),
        ]
        .concat()
    }

    /// Full WGSL source for the deferred glossy/glazing compute pass.
    pub(crate) fn mirror_compute(&self) -> String {
        [
            Cow::Borrowed("enable wgpu_ray_query;"),
            Cow::Owned(crate::picture::wgsl()),
            wgsl!("frame.wgsl"),
            wgsl!("light.wgsl"),
            wgsl!("deck.wgsl"),
            wgsl!("globe.wgsl"),
            wgsl!("pool.wgsl"),
            wgsl!("ground_sample.wgsl"),
            wgsl!("ground.wgsl"),
            wgsl!("print_map.wgsl"),
            wgsl!("print_bed.wgsl"),
            Cow::Owned(Self::mirror_compute_rays()),
            Cow::Borrowed(&*self.air),
            Cow::Borrowed(&*self.sky),
            Cow::Borrowed(&*self.clouds),
        ]
        .join("\n")
    }

    /// Everything an app-drawn object needs to be lit like the terrain.
    pub(crate) fn prelude(&self, rays: bool) -> String {
        self.raster(rays, None)
    }

    pub(crate) fn actor_prelude(&self, gpu: &crate::Gpu, rays: bool) -> String {
        self.raster(
            rays,
            Some(gpu.device.features().contains(wgpu::Features::SUBGROUP)),
        )
    }

    fn raster(&self, rays: bool, pairs: Option<bool>) -> String {
        [
            Cow::Borrowed(if rays { "enable wgpu_ray_query;" } else { "" }),
            Cow::Owned(crate::picture::wgsl()),
            wgsl!("frame.wgsl"),
            wgsl!("light.wgsl"),
            wgsl!("lights.wgsl"),
            wgsl!("deck.wgsl"),
            wgsl!("globe.wgsl"),
            wgsl!("pool.wgsl"),
            wgsl!("drops.wgsl"),
            if rays {
                Cow::Owned(Self::ray_prelude(pairs))
            } else {
                wgsl!("no_rays.wgsl")
            },
            Cow::Borrowed(&*self.air),
            Cow::Borrowed(&*self.sky),
            Cow::Borrowed(&*self.clouds),
            Cow::Borrowed(&*self.light),
            wgsl!("trails.wgsl"),
            wgsl!("finish.wgsl"),
            wgsl!("lit.wgsl"),
        ]
        .join("\n")
    }

    pub(crate) fn source(&self, rays: bool) -> String {
        [
            Cow::Owned(self.prelude(rays)),
            wgsl!("ground_sample.wgsl"),
            wgsl!("marks.wgsl"),
            wgsl!("ground.wgsl"),
            wgsl!("print_map.wgsl"),
            wgsl!("print_bed.wgsl"),
            wgsl!("surface.wgsl"),
            wgsl!("afar.wgsl"),
            wgsl!("billows.wgsl"),
            wgsl!("centre.wgsl"),
            wgsl!("samples.wgsl"),
            wgsl!("resolve.wgsl"),
            // Without rays nobody runs it, but a look that it cannot use is refused at once.
            wgsl!("laid.wgsl"),
            wgsl!("weathered.wgsl"),
            wgsl!("water.wgsl"),
            wgsl!("dodge.wgsl"),
            Cow::Borrowed(&*self.grain),
            Cow::Borrowed(&*self.spray),
            Cow::Borrowed(&*self.ground),
            Cow::Borrowed(if self.ground.contains("fn style_bed(") {
                ""
            } else {
                "fn style_bed(g:Ground)->Material { return style_ground(g); }"
            }),
            Cow::Borrowed(&*self.water),
            Cow::Borrowed(&*self.depths),
            Cow::Borrowed(&*self.finish),
            wgsl!("depths.wgsl"),
            Cow::Owned(oxel_ground::stone::wgsl()),
            wgsl!("bodies.wgsl"),
            wgsl!("thrown.wgsl"),
            wgsl!("flames.wgsl"),
            wgsl!("falls.wgsl"),
            wgsl!("globe_land.wgsl"),
            wgsl!("haze_light.wgsl"),
            wgsl!("haze.wgsl"),
            wgsl!("murk.wgsl"),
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

    #[test]
    fn natural_ground_uses_the_selected_shader_folder() {
        // The shader folder is read once per process. Setting it in a
        // child neither races the other tests nor needs unsafe code.
        if std::env::var_os("OXEL_SHADERS").is_some() {
            let style = super::Style::natural();
            let read = |name| super::wgsl_of(name, "");
            let ground = [
                read("natural/scans.wgsl"),
                read("natural/asphalt.wgsl"),
                read("natural/ground.wgsl"),
            ]
            .concat();
            assert!(style.ground == ground, "the ground ignored OXEL_SHADERS");
            return;
        }
        let dir = tempfile::tempdir().expect("scratch shaders");
        let natural = dir.path().join("natural");
        fs::create_dir(&natural).unwrap();
        for entry in fs::read_dir("shaders/natural").unwrap() {
            let file = entry.unwrap();
            fs::write(
                natural.join(file.file_name()),
                file.file_name().to_str().unwrap(),
            )
            .unwrap();
        }
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .arg("natural_ground_uses_the_selected_shader_folder")
            .env("OXEL_SHADERS", dir.path())
            .status()
            .expect("the shader test");
        assert!(status.success());
    }

    #[test]
    fn soil_has_one_colour_in_the_shaders_and_here() {
        let shader = include_str!("../shaders/frame.wgsl");
        for (name, [r, g, b]) in ["STONE", "SAND", "DIRT", "MUD"].iter().zip(super::MINERALS) {
            let line = format!("const MINERAL_{name}=vec3f({r},{g},{b});");
            assert!(shader.contains(&line), "{line}");
        }
    }

    fn strip_comments(wgsl: &str) -> String {
        let mut out = String::with_capacity(wgsl.len());
        let bytes = wgsl.as_bytes();
        let mut i = 0;
        let mut block = 0u32;
        while i < bytes.len() {
            if block > 0 {
                if bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'*') {
                    block += 1;
                    i += 2;
                } else if bytes[i] == b'*' && bytes.get(i + 1) == Some(&b'/') {
                    block -= 1;
                    i += 2;
                    out.push(' ');
                } else {
                    if bytes[i] == b'\n' {
                        out.push('\n');
                    }
                    i += 1;
                }
            } else if bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'/') {
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
            } else if bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'*') {
                block = 1;
                i += 2;
            } else {
                let ch = wgsl[i..].chars().next().unwrap();
                out.push(ch);
                i += ch.len_utf8();
            }
        }
        out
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

    /// Every shader of the simulation. The engine's renderer has rules of its own.
    fn shaders(root: &Path) -> Vec<PathBuf> {
        let mut files = Vec::new();
        for part in fs::read_dir(root.join("crates")).unwrap().flatten() {
            // These two draw the voxel engine and have rules of their own.
            let engine = ["oxel-render", "oxel-tool"];
            if !engine.iter().any(|name| part.file_name() == *name) {
                walk_wgsl(&part.path(), &mut files);
            }
        }
        walk_wgsl(&root.join("games/lab"), &mut files);
        assert!(files.len() > 40, "only {} shaders", files.len());
        files
    }

    /// Nobody mixes light outside `crates/oxel-ground-render/shaders/lit.wgsl`.
    #[test]
    fn no_opaque_surface_mixes_light_outside_lit() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap();
        let wgsl_files = shaders(root);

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
            "sky_ambient(",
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
            (
                "crates/oxel-ground-render/shaders/solids.wgsl",
                None,
                Some("@fragment fn solid_glass_fs"),
            ),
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
                "crates/oxel-scene-render/shaders/vehicle/truck.wgsl",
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

    fn words(code: &str) -> impl Iterator<Item = &str> {
        code.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '.'))
            .filter(|w| w.starts_with(|c: char| c.is_alphabetic() || c == '_'))
    }
    /// Whether something in `code` gives `name` another value, or hands it to a function that may.
    fn changes(code: &str, name: &str) -> bool {
        const GIVES: [&str; 13] = [
            "=", "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "<<=", ">>=", "++", "--",
        ];
        let inside = |c: char| c.is_alphanumeric() || c == '_' || c == '.';
        code.match_indices(name).any(|(at, _)| {
            let (before, after) = (&code[..at], &code[at + name.len()..]);
            if before.ends_with(inside) || after.starts_with(inside) {
                return false;
            }
            let after = after.trim_start();
            let hands = before
                .strip_suffix('&')
                .is_some_and(|b| b.trim_end().ends_with(['(', ',']));
            hands || !after.starts_with("==") && GIVES.iter().any(|gives| after.starts_with(gives))
        })
    }
    /// From the first bracket in `code` to the one that closes it, and where that ends.
    fn within(code: &str, [open, close]: [char; 2]) -> Option<(&str, usize)> {
        let start = code.find(open)?;
        let mut deep = 0;
        for (i, c) in code[start..].char_indices() {
            deep += i32::from(c == open) - i32::from(c == close);
            if deep == 0 {
                return Some((&code[start + 1..start + i], start + i + 1));
            }
        }
        None
    }
    /// What is wrong with the loops of a shader. Each has to count one way to a limit that nothing
    /// in it moves. Beside rays that is a constant and no turn is left early, so that anybody can
    /// see where it ends. A `ray_query` is declared before the loop: naga 30 clears a variable of
    /// a loop at every turn, and SPIR-V has no empty value for this one
    /// (`VUID-VkShaderModuleCreateInfo-pCode-08737`).
    fn endless(code: &str) -> Vec<String> {
        let code = strip_comments(code);
        let mut wrong = Vec::new();
        let rays = ["rayQuery", "ray_hit(", "ray_meets(", "sun_rays("]
            .iter()
            .any(|call| code.contains(call));
        for word in words(&code) {
            if word == "while" || word == "loop" || rays && word == "continue" {
                wrong.push(format!("`{word}`"));
            }
        }
        for (at, _) in code.match_indices("for") {
            let rest = &code[at + 3..];
            if code[..at].ends_with(|c: char| c.is_alphanumeric() || c == '_')
                || !rest.trim_start().starts_with('(')
            {
                continue;
            }
            let (head, ends) = within(rest, ['(', ')']).expect("a closed loop");
            let body = within(&rest[ends..], ['{', '}'])
                .expect("a loop with a body")
                .0;
            let [_, until, step] = head.split(';').collect::<Vec<_>>()[..] else {
                wrong.push(format!("for({head})"));
                continue;
            };
            let name = words(step).next().unwrap_or_default();
            let step = step.trim()[name.len()..].trim();
            let up = step == "++" || step.starts_with("+=");
            let down = step == "--" || step.starts_with("-=") || step.starts_with(">>=");
            let counts = until.split("&&").any(|part| {
                let Some(at) = part.find(['<', '>']) else {
                    return false;
                };
                let (left, limit) = (part[..at].trim(), part[at + 1..].trim_start_matches('='));
                let counter = left == name
                    || left
                        .strip_prefix(name)
                        .is_some_and(|by| by.starts_with('*') && words(by).next().is_none());
                let fixed = !rays
                    || words(limit).all(|w| {
                        w.chars()
                            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
                    });
                counter
                    && (up && part[at..].starts_with('<') || down && part[at..].starts_with('>'))
                    && fixed
                    && !words(limit).any(|w| w == name || changes(body, w))
            });
            if words(body).any(|w| w == "ray_query") {
                wrong.push("`ray_query` in a loop".into());
            }
            if !counts || until.contains("||") || changes(body, name) {
                wrong.push(format!("for({head})"));
            }
        }
        wrong
    }
    /// A loop that a graphics card never leaves takes the whole desktop with it. So this reads all
    /// shaders before one of them runs.
    #[test]
    fn every_loop_in_a_shader_ends() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap();
        for path in shaders(root) {
            let wrong = endless(&fs::read_to_string(&path).unwrap());
            assert!(
                wrong.is_empty(),
                "{} may never end: {wrong:?}",
                path.display()
            );
        }
        // Helpers joined into a ray shader inherit the ray rules even when
        // they do not mention rays themselves.
        let bounce_material = concat!(
            include_str!("../shaders/bounce.wgsl"),
            include_str!("../shaders/ray_ground.wgsl"),
        );
        for (name, composed) in [
            ("ray prelude", super::Style::ray_prelude(None)),
            ("window rays", super::Style::ray_prelude(Some(true))),
            ("mirror compute", super::Style::mirror_compute_rays()),
            (
                "bounce filtered",
                oxel_path::Bounce::shader_source(
                    bounce_material,
                    true,
                    true,
                    true,
                    true,
                    true,
                    true,
                ),
            ),
            (
                "bounce filtered half",
                oxel_path::Bounce::shader_source_half(bounce_material, true),
            ),
            (
                "bounce fresh half",
                oxel_path::Bounce::shader_source_half_mode(bounce_material, true, false),
            ),
            (
                "bounce unfiltered",
                oxel_path::Bounce::shader_source(
                    bounce_material,
                    true,
                    true,
                    true,
                    true,
                    false,
                    true,
                ),
            ),
        ] {
            let wrong = endless(&composed);
            assert!(wrong.is_empty(), "{name} may never end: {wrong:?}");
        }
        // It has to find them.
        for good in [
            "for(var i=0;i<4;i++) { a+=i; }",
            "for (var k = 2; k > -4; k--) { let i=k==2; b[k]=1.; }",
            "for(var word=0u;word*32u<sorted;word++) { sum+=f(word); }",
            "for(var side=32u;side>0u;side>>=1u) { x&=side; } ray_hit(p);",
            "for(var n=0;n<49 && i<SUN_RAYS;n++) { i+=4; } sun_rays(p);",
            "var q:ray_query; for(var s=0u;s<4u;s++) { rayQueryInitialize(&q,a,d); }",
        ] {
            assert_eq!(endless(good), [""; 0], "{good}");
        }
        for bad in [
            "loop { if a { break; } }",
            "while a<b { a++; }",
            "for(var i=0;i<9;i++) { if i==4 { continue; } b+=i; } ray_hit(p);",
            "for(var s=0u;s<4u;s++) { var q:ray_query; rayQueryInitialize(&q,a,d); }",
            "for(var i=0;i<4;i++) { if a { i--; } }",
            "for(var i=0;i<4;i++) { i = 0; }",
            "for(var i=0;i<count;i++) { count+=1; }",
            "for(var i=0;i<4;i++) { turn(&i); }",
            "for(var i=0;i<4;i--) { a+=1; }",
            "for(var i=0;i<4 || a;i++) { b+=1; }",
            "for(var i=0;a<4;i++) { a=b; }",
            "for(;;) { a+=1; }",
            "for(var i=0;i<count;i++) { a+=1; } ray_meets(p);",
        ] {
            assert_eq!(endless(bad).len(), 1, "{bad}: {:?}", endless(bad));
        }
    }

    /// Opaque G-buffer raster shaders defer reflections to the compute mirror pass,
    /// and raster mirror helpers (`mirrors.wgsl`) never run a loop over taps.
    #[test]
    fn opaque_gbuffer_raster_traces_no_mirrors_and_raster_has_no_tap_loop() {
        let fn_body = |source: &str, name: &str| -> String {
            let code = strip_comments(source);
            let needle = format!("fn {name}(");
            let start = code
                .find(&needle)
                .unwrap_or_else(|| panic!("missing `{needle}`"));
            let (body, _) = within(&code[start..], ['{', '}']).expect("function body");
            body.to_string()
        };
        let forbidden = [
            "mirror_once(",
            "mirror_light(",
            "mirror_trace(",
            "glazing(",
            "shade_material(",
            "light_with(",
            "light_material(",
            "rayQuery",
            "ray_hit(",
            "ray_meets(",
        ];
        let lit = include_str!("../shaders/lit.wgsl");
        for name in [
            "light_gbuf",
            "shade_gbuf",
            "gbuffer_finish",
            "gbuffer_out",
            "gbuffer_glazed",
            "ground_gbuffer_out",
        ] {
            let body = fn_body(lit, name);
            for call in forbidden {
                assert!(
                    !body.contains(call),
                    "lit.wgsl `{name}` must not call `{call}`"
                );
            }
        }
        let light = include_str!("../shaders/natural/light.wgsl");
        let style_light = fn_body(light, "style_light");
        for call in forbidden {
            assert!(
                !style_light.contains(call),
                "natural/light.wgsl `style_light` must not call `{call}`"
            );
        }
        // Check every G-buffer fragment entry point across all workspace WGSL files.
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap();
        let mut gbuf_entries = 0usize;
        for path in shaders(root) {
            let source = fs::read_to_string(&path).expect("read shader");
            let code = strip_comments(&source);
            let mut rest = code.as_str();
            while let Some(pos) = rest.find("fn ") {
                rest = &rest[pos + 3..];
                let end = rest
                    .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                    .unwrap_or(rest.len());
                let name = &rest[..end];
                if name.ends_with("_gbuf_fs")
                    || name.ends_with("_gbuffer_fs")
                    || name == "globe_gbuf"
                {
                    let (body, after) = within(rest, ['{', '}']).expect("gbuffer function body");
                    gbuf_entries += 1;
                    for call in forbidden {
                        assert!(
                            !body.contains(call),
                            "{} `{name}` must not call `{call}`",
                            path.display()
                        );
                    }
                    rest = &rest[after..];
                }
            }
        }
        assert!(
            gbuf_entries >= 14,
            "expected at least 14 G-buffer entries across workspace, found {gbuf_entries}"
        );
        // Raster mirrors.wgsl may keep a single hoisted ray with candidate-accept
        // loop, never a loop calling rayQueryInitialize (no multi-tap glazing).
        let mirrors = strip_comments(include_str!("../shaders/mirrors.wgsl"));
        assert!(
            !mirrors.contains("GLAZING_TAPS") && !mirrors.contains("fn glazing("),
            "raster mirrors.wgsl must not contain a tap loop; keep multi-tap glazing in mirror_pass.wgsl"
        );
        let is_ident = |c: char| c.is_ascii_alphanumeric() || c == '_';
        for kind in ["for", "while", "loop"] {
            for (at, _) in mirrors.match_indices(kind) {
                let before = &mirrors[..at];
                let after = &mirrors[at + kind.len()..];
                if before.ends_with(is_ident) || after.starts_with(is_ident) {
                    continue;
                }
                let Some((body, _)) = within(after, ['{', '}']) else {
                    continue;
                };
                assert!(
                    !body.contains("rayQueryInitialize"),
                    "raster mirrors.wgsl `{kind}` loop must not call rayQueryInitialize (no tap loops in raster shaders)"
                );
            }
        }
        let sun = fn_body(include_str!("../shaders/sun_rays.wgsl"), "sun_rays");
        assert!(
            !sun.contains("ray_meets("),
            "sun_rays must hoist its ray_query instead of calling ray_meets inside the loop"
        );
    }
}
