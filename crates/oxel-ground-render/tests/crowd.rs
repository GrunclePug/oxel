//! Draws crowds offscreen, on a graphics card or on Mesa's lavapipe.
mod bounce;
mod film;
#[path = "crowd/foliage.rs"]
mod foliage;

use oxel_ground::{Column, Domain, Location, Mesh};
use oxel_ground_render::{
    Actors, Crowd, Gpu, Part, Renderer, Scene, Settings, SolidVertex, Solids, Style, Sun,
    camera::Orbit,
    crowd::{Coat, Copy, Corner, FarTree, Joint, Level, Model, Picture, Pictures, Plot, Skin},
    offscreen,
};
use std::sync::Arc;

const SIZE: [u32; 2] = [640, 400];

/// A bush of square sheets with a side of so many metres.
fn bush(coat: u8, count: u32, side: f32, until: f32) -> Level {
    // Fills a cube evenly.
    let dice = |i: u32, k: usize| (i as f32 * [0.819_173, 0.671_044, 0.549_7][k]).fract();
    let mut level = Level {
        corners: vec![],
        indices: vec![],
        until,
        whole: 0.6 * until,
        least: 0.4,
    };
    for i in 0..count {
        let middle = [0, 1, 2].map(|k| 3. * (dice(i, k) - 0.5) + if k == 1 { 1.7 } else { 0. });
        let first = level.corners.len() as u32;
        for (x, y) in [(-1., -1.), (1., -1.), (1., 1.), (-1., 1.)] {
            let arm = [0.5 * side * x, 0.5 * side * y, 0.];
            level.corners.push(Corner {
                position: [0, 1, 2].map(|k| middle[k] + arm[k]),
                arm,
                rank: (i as f32 + 0.5) / count as f32,
                grows: true,
                normal: [0., 0., -1.],
                tone: 0.5,
                open: 1.,
                coat,
                ..Corner::default()
            });
        }
        level.indices.extend([0, 1, 2, 0, 2, 3].map(|k| first + k));
    }
    level
}

/// A page of so many texels full of green needles, each 2.5 of them thick, that cover a third
/// of it. On a sheet of half a metre with 64 of them a needle is as thick as a pixel some 8 m
/// away, with 512 at 1 m.
fn needles(side: u32) -> Picture {
    let covered = |x: u32, y: u32| (f64::from(x) + 0.3 * f64::from(y)) % 7.5 < 2.5;
    Picture {
        colour: image::RgbImage::from_pixel(side, side, image::Rgb([0, 255, 0])),
        relief: image::RgbImage::from_fn(side, side, |x, y| {
            image::Rgb([128, 128, if covered(x, y) { 255 } else { 0 }])
        }),
    }
}
/// The same bush whose sheets are cut out of that page.
fn leafy(coat: u8, count: u32, side: f32, until: f32) -> Level {
    let mut level = bush(coat, count, side, until);
    for (i, corner) in level.corners.iter_mut().enumerate() {
        corner.cut = true;
        corner.tone = ((i / 4) as f32 * 0.618_034).fract();
        corner.uv = [[0., 1.], [1., 1.], [1., 0.], [0., 0.]][i % 4];
    }
    level
}

const GREEN: Coat = Coat {
    colours: [[0., 1., 0.]; 2],
    turns: None,
    rough: 1.,
    sheet: Some([1., 0.]),
    skin: None,
};
/// Draws a crowd on dark ground from a distance, seen along Z.
struct Stage {
    gpu: Gpu,
    renderer: Renderer,
    world: Domain,
    mesh: Mesh,
    crowd: Crowd,
    coat: u8,
    /// Shadows of the sun by rays.
    rays: bool,
}
const NO_CARD: &str = "a graphics driver, which may be Mesa's lavapipe";
impl Stage {
    fn new() -> Self {
        Self::against("0.", false)
    }
    fn against(background: &str, linear: bool) -> Self {
        let gpu = Gpu::new(&wgpu::Instance::default(), None).expect(NO_CARD);
        let format = wgpu::TextureFormat::Rgba8Unorm;
        // The four-sample resolve downweights bright highlights. In the
        // photometry rig, a common blue peak gives each sample equal weight.
        let light = if linear {
            "vec3f(m.albedo.rg,1.)"
        } else {
            "m.albedo"
        };
        let style = Style {
            name: "Outline".into(),
            light: format!("fn style_light(m:Material, p:vec3f, n:vec3f, sun:f32, env:vec3f)->vec3f {{ return {light}; }}").into(),
            ground: format!("fn style_ground(g:Ground)->Material {{ return material(vec3f({background}),1.,0.,g.n); }}").into(),
            sky: format!("fn style_sky(ray:vec3f)->vec3f {{ return vec3f({background}); }}").into(),
            air: "fn style_air(p:vec3f,c:vec3f)->vec3f { return c; }".into(),
            // The non-sRGB output runs displayed() afterwards. Undo that transfer
            // for measurements that integrate light or coverage.
            finish: if linear {
                "fn style_finish(uv:vec2f)->vec3f {
                    let c=saturate(behind_at(uv));
                    return select(pow((c+0.055)/1.055,vec3f(2.4)),c/12.92,c<=vec3f(0.04045));
                }"
            } else {
                "fn style_finish(uv:vec2f)->vec3f { return behind_at(uv); }"
            }.into(),
            ..Style::natural()
        };
        let renderer = Renderer::new(&gpu, SIZE, format, style, Sun::default(), None)
            .expect("the style compiles");
        let mut world = Domain::new_empty(|_: [f64; 2]| Column {
            soil: [0., 0.5, 0., 0.],
            ..Column::default()
        });
        world.step_empty(1. / 60., Location::ZERO);
        let mut crowd = Crowd::default();
        let coat = crowd.coat(&GREEN);
        crowd
            .restyle(&renderer.kit(&gpu))
            .expect("the crowd compiles with the style");
        Self {
            gpu,
            renderer,
            world,
            mesh: Mesh::default(),
            crowd,
            coat,
            rays: false,
        }
    }
    /// Square metres that show, and the way from the eye to where it looks.
    fn covers(&mut self, range: f64) -> (f64, [f64; 3]) {
        let (image, ahead) = self.picture(range, 0.);
        (
            image
                .pixels()
                .map(|p| f64::from(p.0[1]) / 255.)
                .sum::<f64>()
                * range
                * range,
            ahead,
        )
    }
    /// Share of what it covers that changes as the eye goes aside by 2 cm.
    fn flickers(&mut self, range: f64) -> f64 {
        let pictures: Vec<_> = (0..11)
            .map(|k| self.picture(range, 0.02 * f64::from(k)).0)
            .collect();
        let green = |p: &image::Rgba<u8>| f64::from(p.0[1]);
        let changes = pictures
            .windows(2)
            .flat_map(|w| w[0].pixels().zip(w[1].pixels()))
            .map(|(a, b)| (green(a) - green(b)).abs());
        changes.sum::<f64>()
            / pictures[1..]
                .iter()
                .flat_map(|i| i.pixels())
                .map(green)
                .sum::<f64>()
    }
    /// A coat that is cut out of a page of so many texels.
    fn needles(&mut self, side: u32) -> u8 {
        let pages = [needles(side)];
        let pictures = Pictures::new(&self.gpu.device, &self.gpu.queue, &[], &pages);
        self.crowd.wear(pictures.expect("a square"));
        self.crowd.coat(&Coat {
            colours: [[1.; 3]; 2],
            turns: None,
            rough: 1.,
            sheet: Some([1., 0.]),
            skin: Some(Skin::Page(0)),
        })
    }
    /// The same bush of plain sheets and of ones that are cut out of a page.
    fn plain_and_cut(&mut self, side: u32) -> [Vec<Arc<Plot>>; 2] {
        let cut = self.needles(side);
        let whole = bush(self.coat, 60, 0.5, f32::INFINITY);
        let cut = leafy(cut, 60, 0.5, f32::INFINITY);
        [whole, cut].map(|level| {
            let level = Level {
                whole: f32::INFINITY,
                least: 1.,
                ..level
            };
            one(self.crowd.shape(&self.gpu, &[level]), None)
        })
    }
    fn picture(&mut self, range: f64, aside: f64) -> (image::RgbaImage, [f64; 3]) {
        self.seen(Orbit {
            target: Location::new(aside, 1.7, 0.),
            yaw: 0.,
            pitch: 0.05,
            range,
            ..Orbit::chase(self.world.pose())
        })
    }
    fn seen(&mut self, camera: Orbit) -> (image::RgbaImage, [f64; 3]) {
        self.sample(camera, false)
    }
    fn sample(&mut self, camera: Orbit, targets: bool) -> (image::RgbaImage, [f64; 3]) {
        self.frame(
            camera,
            SIZE,
            Settings {
                targets,
                rays: self.rays,
                ..Default::default()
            },
        )
    }
    fn frame(
        &mut self,
        camera: Orbit,
        size: [u32; 2],
        settings: Settings,
    ) -> (image::RgbaImage, [f64; 3]) {
        self.world.mesh(camera.target, 1800., 2, &mut self.mesh);
        let lens = camera.lens(self.mesh.anchor, size, f64::MIN);
        let target = offscreen(&self.gpu.device, size);
        let mut commands = self.gpu.device.create_command_encoder(&Default::default());
        let scene = Scene {
            mesh: &self.mesh,
            particles: &[],
            flames: &[],
            globe: None,
            imprints: None,
            foam: &[],
            swell: None,
            wakes: &[],
            churns: &[],
            lens: &lens,
            settings,
        };
        self.renderer.draw(
            &self.gpu,
            &mut commands,
            &target.create_view(&Default::default()),
            scene,
            &mut self.crowd,
        );
        self.gpu.queue.submit([commands.finish()]);
        let image = self
            .gpu
            .screenshot(&target)
            .expect("the pixels come back from the GPU");
        let eye = self
            .mesh
            .anchor
            .translated(lens.eye.to_array().map(f64::from));
        (image, camera.target.relative_to(eye))
    }
}

/// What covers the picture must not change at once anywhere on the way from
/// near to far, although the shape changes from many small sheets to a few.
#[test]
fn levels_of_detail_change_without_a_jump() {
    let mut stage = Stage::new();
    let levels = [
        bush(stage.coat, 900, 0.12, 0.03),
        bush(stage.coat, 100, 0.36, f32::INFINITY),
    ];
    let shape = stage.crowd.shape(&stage.gpu, &levels);
    let copy = Copy {
        shape,
        ..Copy::default()
    };
    stage.crowd.plots = vec![Arc::new(Plot::new(Location::ZERO, vec![copy], vec![]))];
    let ways: Vec<f64> = (0..70).map(|i| 6. * 1.025_f64.powi(i)).collect();
    let all: Vec<f64> = ways.iter().map(|r| stage.covers(*r).0).collect();
    let most = all.iter().fold(0., |a: f64, b| a.max(*b));
    assert!(most > 1e4, "no bush to be seen");
    for (i, pair) in all.windows(2).enumerate() {
        let jump = (pair[1] / pair[0] - 1.).abs();
        assert!(jump < 0.08, "{:.0} % at {:.1} m", 100. * jump, ways[i]);
    }
    let least = all.iter().fold(f64::INFINITY, |a, b| a.min(*b));
    assert!(
        least > 0.7 * most,
        "{:.0} % of it is left somewhere",
        100. * least / most
    );
}

/// A crowd in green on ground that shows so much light, on a card that follows rays.
fn on_ground(light: &str) -> Option<Stage> {
    let mut stage = Some(Stage::new()).filter(|stage| stage.gpu.rays)?;
    let style = Style {
        name: "Shade".into(),
        light: format!("fn style_light(m:Material,p:vec3f,n:vec3f,sun:f32,env:vec3f)->vec3f {{ return select(m.albedo,vec3f({light}),m.albedo.g<0.5); }}").into(),
        ground: "fn style_ground(g:Ground)->Material { return material(vec3f(0.),1.,0.,g.n); }".into(),
        sky: "fn style_sky(ray:vec3f)->vec3f { return vec3f(0.); }".into(),
        air: "fn style_air(p:vec3f,c:vec3f)->vec3f { return c; }".into(),
        finish: "fn style_finish(uv:vec2f)->vec3f { return behind_at(uv); }".into(),
        ..Style::natural()
    };
    stage
        .renderer
        .set_style(&stage.gpu, style, &mut stage.crowd)
        .expect("this style compiles");
    stage.renderer.set_sun(
        &stage.gpu,
        Sun {
            azimuth: 80.,
            elevation: 30.,
        },
    );
    Some(stage)
}
/// As light and as dark as the grass below a tree in the picture.
const SUNLIT: &str = "0.03+0.28*sun";
/// It has as much red as green.
fn is_ground(p: &image::Rgba<u8>) -> bool {
    p.0[1].abs_diff(p.0[0]) < 8
}
fn from_above(range: f64) -> Orbit {
    Orbit {
        target: Location::new(0., 0., 0.),
        yaw: 0.3,
        pitch: 1.,
        range,
        following: false,
        align: false,
        ..Orbit::default()
    }
}
/// One copy with its foot in the middle that stands, or hangs on a joint and leans.
fn one(shape: usize, leans: Option<f32>) -> Vec<Arc<Plot>> {
    let turn = |by: f32| [(0.5 * by).sin(), 0., 0., (0.5 * by).cos()];
    let joints: Vec<_> = leans
        .iter()
        .map(|by| Joint {
            span: [0., 4.],
            turn: turn(*by),
            ..Joint::default()
        })
        .collect();
    let copy = Copy {
        shape,
        joints: 0..joints.len() as u32,
        ..Copy::default()
    };
    vec![Arc::new(Plot::new(Location::ZERO, vec![copy], joints))]
}

/// The shadow of a bush, as the eye goes away from it and one level turns into the next, is
/// never replaced all at once, whether maps or rays have it.
#[test]
fn leaves_follow_the_previous_joint() {
    let mut stage = Stage::new();
    let shape = stage
        .crowd
        .shape(&stage.gpu, &[bush(stage.coat, 70, 0.3, f32::INFINITY)]);
    let camera = Orbit {
        target: Location::new(0., 1.7, 0.),
        yaw: 0.,
        pitch: 0.05,
        range: 9.,
        ..Orbit::chase(stage.world.pose())
    };
    stage.crowd.plots = one(shape, Some(0.));
    let old = stage.sample(camera.clone(), true).0;
    stage.crowd.plots = one(shape, Some(0.1));
    let now = stage.sample(camera, true).0;
    let raw = stage
        .gpu
        .read_pixels(stage.renderer.targets().unwrap().motion)
        .unwrap();
    let mut count = 0;
    let mut hit = 0;
    for ((x, y, p), &m) in now
        .enumerate_pixels()
        .zip(bytemuck::cast_slice::<_, [f32; 2]>(&raw))
    {
        if p[1] < 100 {
            continue;
        }
        assert!(oxel_ground_render::motion_known(m));
        if m[0].abs() + m[1].abs() < 1. {
            continue;
        }
        count += 1;
        let [u, v] = (glam::vec2(x as f32, y as f32) - glam::Vec2::from(m))
            .round()
            .as_uvec2()
            .to_array();
        hit += usize::from(old.get_pixel_checked(u, v).is_some_and(|p| p[1] >= 100));
    }
    assert!(
        count > 500 && hit * 10 > count * 9,
        "{hit}/{count} reprojected leaves"
    );
}

#[test]
fn no_shadow_leaps_as_a_level_ends() {
    let Some(mut stage) = on_ground(SUNLIT) else {
        return;
    };
    for core in [false, true] {
        let mut levels = [
            bush(stage.coat, 400, 0.18, 0.03),
            bush(stage.coat, 100, 0.36, f32::INFINITY),
        ];
        levels
            .iter_mut()
            .flat_map(|l| &mut l.corners)
            .for_each(|c| c.core = core);
        let shape = stage.crowd.shape(&stage.gpu, &levels);
        stage.crowd.plots = one(shape, None);
        let [maps, rays] = [false, true].map(|rays| {
            stage.rays = rays;
            // From the first sheet of the second level to the last of the first.
            (0..160)
                .map(|frame| stage.seen(from_above(8. * 1.01_f64.powi(frame))).0)
                .collect::<Vec<_>>()
        });
        film::as_steady([&maps, &rays], 500, 2100);
    }
}

/// The middle of a glossy panel, with and without a sheet behind the eye.
fn reflected_sheet(
    away: f32,
    make: impl FnOnce(&mut Stage) -> Level,
) -> Option<[image::RgbaImage; 2]> {
    reflected_panels(away, false, Grown::default(), make)
}

/// How a copy stands beside its shape. Its corners come out as high as without that.
#[derive(Clone, Copy, Debug)]
struct Grown {
    size: [f32; 2],
    /// Metres that the wind pushes its top aside.
    bend: f32,
    /// Whether it stands on a joint, which has the card bend it for the rays.
    jointed: bool,
}
impl Default for Grown {
    fn default() -> Self {
        Self {
            size: [1.; 2],
            bend: 0.,
            jointed: false,
        }
    }
}

fn reflected_panels(
    away: f32,
    seam: bool,
    grown: Grown,
    make: impl FnOnce(&mut Stage) -> Level,
) -> Option<[image::RgbaImage; 2]> {
    struct Both<'a> {
        crowd: &'a mut Crowd,
        solids: &'a mut Solids,
    }
    impl Actors for Both<'_> {
        fn restyle(&mut self, kit: &oxel_ground_render::Kit<'_>) -> anyhow::Result<()> {
            self.crowd.restyle(kit)?;
            self.solids.restyle(kit)
        }
        fn prepare(&mut self, gpu: &Gpu, scene: &Scene<'_>) {
            self.crowd.prepare(gpu, scene);
            self.solids.prepare(gpu, scene);
        }
        fn cast(
            &mut self,
            gpu: &Gpu,
            cmd: &mut wgpu::CommandEncoder,
            scene: &Scene<'_>,
            casters: &mut oxel_ground_render::Casters,
        ) {
            self.crowd.cast(gpu, cmd, scene, casters);
            self.solids.cast(gpu, cmd, scene, casters);
        }
        fn opaque(&self, pass: &mut wgpu::RenderPass<'_>) {
            self.solids.opaque(pass);
        }
        fn opaque_gbuffer(&self, pass: &mut wgpu::RenderPass<'_>) {
            self.crowd.opaque_gbuffer(pass);
            self.solids.opaque_gbuffer(pass);
        }
        fn foliage(&mut self) -> Option<&mut Crowd> {
            Some(self.crowd)
        }
        fn finish_picture(&mut self, encoder: &mut wgpu::CommandEncoder) {
            self.crowd.finish_picture(encoder);
            self.solids.finish_picture(encoder);
        }
    }
    let mut stage = Stage::new();
    if !bounce::available(&stage.gpu) {
        return None;
    }
    let style = Style {
        name: "Mirror".into(),
        ground:
            "fn style_ground(g:Ground)->Material { return material(vec3f(0.,1.,0.),1.,0.,g.n); }"
                .into(),
        sky: "fn style_sky(ray:vec3f)->vec3f { return vec3f(1.,0.,select(0.5,0.,ray.y>=0.)); }"
            .into(),
        clouds: "fn style_clouds(ray:vec3f,clear:vec3f,cloud:vec4f)->vec3f { return clear; }"
            .into(),
        air: "fn style_air(p:vec3f,c:vec3f)->vec3f { return c; }".into(),
        finish: "fn style_finish(uv:vec2f)->vec3f { return behind_at(uv); }".into(),
        ..Style::natural()
    };
    stage
        .renderer
        .set_style(&stage.gpu, style, &mut stage.crowd)
        .expect("mirror style compiles");
    stage.renderer.set_sun(
        &stage.gpu,
        Sun {
            azimuth: 80.,
            elevation: 30.,
        },
    );
    let probe = Orbit {
        target: Location::new(0., 6., 0.),
        yaw: 0.,
        pitch: 0.,
        range: 3.,
        following: false,
        align: false,
        ..Orbit::default()
    };
    let side = probe.eye().relative_to(probe.target)[2].signum();
    let mut solids = Solids::default();
    let panel = [(-3., 4.), (3., 4.), (3., 8.), (-3., 8.)].map(|(x, y)| SolidVertex {
        position: [x, y, 0.],
        normal: [0., 0., side as f32],
        colour: [1.; 3],
        metal: 1.,
        rough: 0.06,
        ..Default::default()
    });
    let mirror = solids.shape(&stage.gpu, &panel, &[0, 1, 2, 0, 2, 3]);
    solids
        .restyle(&stage.renderer.kit(&stage.gpu))
        .expect("mirror style for the glossy panel");
    let mut parts = vec![Part {
        key: 1,
        shape: mirror,
        at: Location::ZERO,
        turn: [0., 0., 0., 1.],
    }];
    if seam {
        // A second panel ends a quarter pixel to one side of the
        // centre. Some coverage samples see it and some see past it.
        let edge = 0.25 * probe.lens(Location::ZERO, SIZE, f64::MIN).pixel_at(2.8);
        let half = panel.map(|mut v| {
            v.position[0] = v.position[0].min(edge);
            v.position[2] = 0.2 * side as f32;
            v
        });
        parts.push(Part {
            key: 2,
            shape: solids.shape(&stage.gpu, &half, &[0, 1, 2, 0, 2, 3]),
            at: Location::ZERO,
            turn: [0., 0., 0., 1.],
        });
    }
    solids.show(parts);
    // Keep all the rays of the centre crop above the plain, unless
    // the test supplies a landscape behind the eye.
    stage.world = Domain::new_empty(|_: [f64; 2]| Column {
        height: -400.,
        ..Column::default()
    });
    let mut level = make(&mut stage);
    let after = std::mem::take(&mut stage.crowd.plots);
    for v in &mut level.corners {
        v.position = [v.arm[0], (6. + v.arm[1]) / grown.size[1], 0.];
    }
    let copy = Copy {
        shape: stage.crowd.shape(&stage.gpu, &[level]),
        at: [0., 0., away * side as f32],
        size: grown.size,
        bend: [grown.bend, 0.],
        joints: 0..u32::from(grown.jointed),
        ..Default::default()
    };
    let joint = Joint {
        span: [0., 100.],
        ..Joint::default()
    };
    let joints = if grown.jointed { vec![joint] } else { vec![] };
    stage.crowd.plots = vec![Arc::new(Plot::new(Location::ZERO, vec![copy], joints))];
    let mut draw = |stage: &mut Stage| {
        stage.world.mesh(probe.target, 1800., 2, &mut stage.mesh);
        let lens = probe.lens(stage.mesh.anchor, SIZE, f64::MIN);
        let target = offscreen(&stage.gpu.device, SIZE);
        let mut commands = stage.gpu.device.create_command_encoder(&Default::default());
        let scene = Scene {
            mesh: &stage.mesh,
            particles: &[],
            flames: &[],
            globe: None,
            imprints: None,
            foam: &[],
            swell: None,
            wakes: &[],
            churns: &[],
            lens: &lens,
            settings: Settings {
                rays: true,
                picture: oxel_ground_render::Picture {
                    bounce: 1,
                    upscale: oxel_ground_render::Upscale::Off,
                    ..Default::default()
                },
                ..Default::default()
            },
        };
        let mut both = Both {
            crowd: &mut stage.crowd,
            solids: &mut solids,
        };
        stage.renderer.draw(
            &stage.gpu,
            &mut commands,
            &target.create_view(&Default::default()),
            scene,
            &mut both,
        );
        stage.gpu.queue.submit([commands.finish()]);
        let image = stage
            .gpu
            .screenshot(&target)
            .expect("the pixels come back from the GPU");
        image::imageops::crop_imm(&image, 270, 150, 100, 100).to_image()
    };
    for _ in 0..4 {
        draw(&mut stage);
    }
    let reflected = draw(&mut stage);
    stage.crowd.plots = after;
    Some([reflected, draw(&mut stage)])
}

/// One third of the page is green. The gaps must show red sky.
#[test]
fn a_mirror_sees_both_needles_and_the_gaps() {
    let Some(pair) = reflected_sheet(5., |stage| leafy(stage.needles(64), 1, 4., f32::INFINITY))
    else {
        return;
    };
    let [(green, sky), empty] = pair.map(|centre| {
        let green = centre.pixels().filter(|p| p[1] > p[0]).count();
        let sky = centre
            .pixels()
            .filter(|p| p[0] > 200 && p[0] > p[1].saturating_add(50))
            .count();
        (green, sky)
    });
    assert!(
        (2500..4200).contains(&green) && sky > 5200,
        "{green} needles, {sky} sky"
    );
    assert_eq!(empty, (0, 10000));
}

/// Distant crowns still have holes, and must go away with their trees.
#[test]
fn a_mirror_sees_the_far_wood_behind_the_eye() {
    let Some(pair) = reflected_sheet(160., |stage| {
        leafy(stage.needles(64), 1, 80., f32::INFINITY)
    }) else {
        return;
    };
    let [green, empty] = pair.map(|centre| centre.pixels().filter(|p| p[1] > p[0]).count());
    assert!(
        (2500..4200).contains(&green),
        "{green} needles across the valley"
    );
    assert_eq!(empty, 0);
}

/// Multisample coverage and the centre ray both see a green sheet.
/// If the coverage ray misses it, a red sky line appears at the seam.
#[test]
fn a_mirror_keeps_the_far_wood_at_a_panel_edge() {
    let Some([sheet, sky]) = reflected_panels(160., true, Grown::default(), |stage| {
        let mut level = bush(stage.crowd.coat(&GREEN), 1, 80., f32::INFINITY);
        for v in &mut level.corners {
            v.core = true;
        }
        level
    }) else {
        return;
    };
    for x in 48..52 {
        let green = |im: &image::RgbaImage| {
            (0..im.height())
                .filter(|&y| {
                    let p = im.get_pixel(x, y);
                    p[1] > p[0]
                })
                .count()
        };
        assert!(
            green(&sheet) > 95,
            "column {x} has {} green pixels",
            green(&sheet)
        );
        assert_eq!(green(&sky), 0);
    }
}

/// A hill a hundred metres behind the observer rises into the reflection.
/// Once the nearby sheet is gone it must not be replaced by red sky.
#[test]
fn a_mirror_sees_the_hill_behind_the_eye() {
    let Some([_, hill]) = reflected_sheet(5., |stage| {
        stage.world = Domain::new_empty(|[_, z]: [f64; 2]| Column {
            height: 32. * ((z.abs() - 96.) / 20.).clamp(0., 1.),
            ..Column::default()
        });
        leafy(stage.needles(64), 1, 4., f32::INFINITY)
    }) else {
        return;
    };
    let green = hill.pixels().filter(|p| p[1] > p[0]).count();
    assert!(green > 9500, "{green} hill pixels");
}

/// Loading a wood behind the mirror must not take away the reflection
/// of the hill, even on the first frame with more than 64 new meshes.
#[test]
fn a_mirror_keeps_its_hill_while_a_wood_loads() {
    for near in [true, false] {
        let Some([_, hill]) = reflected_sheet(5., |stage| {
            stage.world = Domain::new_empty(|[_, z]: [f64; 2]| Column {
                height: 32. * ((z.abs() - 96.) / 20.).clamp(0., 1.),
                ..Column::default()
            });
            let coat = stage.needles(64);
            let forest = (0..96)
                .map(|i| {
                    let level = leafy(coat, 1, 4., f32::INFINITY);
                    Copy {
                        shape: stage.crowd.shape(&stage.gpu, &[level]),
                        // Inside the bounce range, behind the eye and beyond
                        // the margin of the frustum, or far across the lake.
                        at: if near {
                            [23., 6., -20. + (i as f32 - 48.) * 0.06]
                        } else {
                            [168., 0., (i as f32 - 48.) * 3.]
                        },
                        ..Default::default()
                    }
                })
                .collect();
            stage
                .crowd
                .plots
                .push(Arc::new(Plot::new(Location::ZERO, forest, vec![])));
            leafy(coat, 1, 4., f32::INFINITY)
        }) else {
            return;
        };
        let green = hill.pixels().filter(|p| p[1] > p[0]).count();
        assert!(
            green > 9500,
            "near {near}, {green} hill pixels during upload"
        );
    }
}

/// Red is the sky above the horizon. Below it a miss is pink, and
/// a submerged object or the lakebed on its own is green.
#[test]
fn a_mirror_sees_water_over_a_submerged_object_and_deep_water() {
    for deep in [false, true] {
        let Some([_, lake]) = reflected_sheet(5., |stage| {
            stage.world = Domain::new_empty(move |_: [f64; 2]| Column {
                height: if deep { -100. } else { -16. },
                water_level: Some(0.),
                ..Column::default()
            });
            if !deep {
                let mut sheet = bush(stage.crowd.coat(&GREEN), 1, 108., f32::INFINITY);
                for v in &mut sheet.corners {
                    v.position = [v.arm[0], v.arm[1] * 0.14, 0.];
                    v.core = true;
                }
                let shape = stage.crowd.shape(&stage.gpu, &[sheet]);
                let posts = [-288., 288.].map(|z| Copy {
                    shape,
                    at: [0., -8., z],
                    ..Default::default()
                });
                stage
                    .crowd
                    .plots
                    .push(Arc::new(Plot::new(Location::ZERO, posts.to_vec(), vec![])));
            }
            leafy(stage.needles(64), 1, 4., f32::INFINITY)
        }) else {
            return;
        };
        let strip = image::imageops::crop_imm(&lake, 0, 60, 100, 6);
        let sky = strip
            .to_image()
            .pixels()
            .filter(|p| p[0] > 180 && p[1] < 80 && p[2] < 80)
            .count();
        assert!(sky > 540, "deep {deep}, {sky} sky pixels on the water");
    }
}

/// Only one or two rows look into a narrow inlet. Both the first
/// part of the ray and its endpoint on the green bed are on dry land.
#[test]
fn a_mirror_crosses_an_inlet_between_dry_banks() {
    let Some([_, lake]) = reflected_sheet(5., |stage| {
        stage.world = Domain::new_empty(|[_, z]: [f64; 2]| Column {
            height: -4.,
            water_level: (222. ..278.).contains(&z.abs()).then_some(0.),
            ..Column::default()
        });
        leafy(stage.needles(64), 1, 4., f32::INFINITY)
    }) else {
        return;
    };
    let red = |y| {
        lake.rows()
            .nth(y)
            .unwrap()
            .filter(|p| p[0] > 180 && p[1] < 80 && p[2] < 80)
            .count()
    };
    assert!(red(60) > 85, "{} sky pixels across the inlet", red(60));
    assert!(red(65) < 10, "{} sky pixels across the bank", red(65));
}

/// A horizontal panel two millimetres below the water is not the bed.
#[test]
fn a_mirror_keeps_the_surface_above_a_sunken_panel() {
    for level in [0., 4.8] {
        let Some([_, lake]) = reflected_sheet(5., |stage| {
            stage.world = Domain::new_empty(move |_: [f64; 2]| Column {
                height: -4.,
                water_level: Some(level),
                ..Column::default()
            });
            let mut sheet = bush(stage.crowd.coat(&GREEN), 1, 120., f32::INFINITY);
            for v in &mut sheet.corners {
                v.position = [v.arm[0], 0., v.arm[1]];
                v.core = true;
            }
            let shape = stage.crowd.shape(&stage.gpu, &[sheet]);
            let panel = Copy {
                shape,
                at: [
                    0.,
                    level as f32 - 0.002,
                    if level > 0. { -72. } else { -228. },
                ],
                ..Default::default()
            };
            stage
                .crowd
                .plots
                .push(Arc::new(Plot::new(Location::ZERO, vec![panel], vec![])));
            leafy(stage.needles(64), 1, 4., f32::INFINITY)
        }) else {
            return;
        };
        // The red sky must dominate, but a little green from the
        // submerged panel still comes through by Fresnel transmission.
        let sky = lake
            .rows()
            .skip(60)
            .take(5)
            .flatten()
            .filter(|p| p[0] > 220 && p[1] > 40 && p[0] > p[1].saturating_mul(2) && p[2] < 55)
            .count();
        assert!(
            sky > 450,
            "water at {level} m, {sky} sky pixels over the panel"
        );
    }
}

/// The lower strip of the mirror looks down at a green bed, beyond the
/// water chart. Flooding the bed should turn it into a mirror of the red sky.
#[test]
fn a_mirror_sees_the_lake_beyond_the_chart() {
    for wet in [false, true] {
        let Some([_, image]) = reflected_sheet(5., |stage| {
            stage.world = Domain::new_empty(move |_: [f64; 2]| Column {
                height: -2.,
                water_level: wet.then_some(0.),
                ..Column::default()
            });
            leafy(stage.needles(64), 1, 4., f32::INFINITY)
        }) else {
            return;
        };
        let strip = image::imageops::crop_imm(&image, 0, 58, 100, 8);
        let red = strip.to_image().pixels().filter(|p| p[0] > p[1]).count();
        assert!(
            if wet { red > 750 } else { red < 50 },
            "wet {wet}, {red} red pixels"
        );
    }
}

/// From dry land the chart's datum is at the focus. The water enters
/// the ray inside the chart, although the lakebed lies well beyond it.
#[test]
fn a_mirror_sees_the_near_water_from_the_bank() {
    let Some([_, lake]) = reflected_sheet(5., |stage| {
        stage.world = Domain::new_empty(|[_, z]: [f64; 2]| Column {
            height: 4.2 - (z.abs() - 13.).clamp(0., 12.),
            water_level: Some(4.),
            ..Column::default()
        });
        leafy(stage.needles(64), 1, 4., f32::INFINITY)
    }) else {
        return;
    };
    let strip = image::imageops::crop_imm(&lake, 0, 66, 100, 8);
    let red = strip.to_image().pixels().filter(|p| p[0] > p[1]).count();
    assert!(red > 700, "{red} red pixels on the lake");
}

/// The white tint alone says nothing about the colours in the bark. Both
/// colours must appear within each triangle, and zero relief is still solid.
#[test]
fn a_mirror_sees_the_texture_on_a_trunk() {
    check_bark(1, 1);
}

#[test]
fn a_mirror_sees_bark_even_with_full_texture_arrays() {
    check_bark(129, 128);
}

/// A far trunk has faces some metres high. Each took the bark of one of its corners, so a
/// birch stood in glass and water with a brown foot as high as that. Those that have grown
/// taller than their shape had the change higher up again, and so had those that lean in the
/// wind or stand on a joint.
#[test]
fn a_mirror_sees_the_bark_change_at_its_height() {
    for size in [[1.; 2], [1., 1.25], [0.9, 0.8]] {
        for (bend, jointed) in [(0., false), (0.8, false), (0., true)] {
            bark_changes_at_its_height(Grown {
                size,
                bend,
                jointed,
            });
        }
    }
}

fn bark_changes_at_its_height(grown: Grown) {
    let Some([image, _]) = reflected_panels(5., false, grown, |stage| {
        let bark = |colour| Picture {
            colour: image::RgbImage::from_pixel(64, 64, image::Rgb(colour)),
            relief: image::RgbImage::from_pixel(64, 64, image::Rgb([128, 128, 0])),
        };
        let tiles = [bark([0, 255, 0]), bark([0, 0, 255])];
        let pictures = Pictures::new(&stage.gpu.device, &stage.gpu.queue, &tiles, &[needles(64)]);
        stage.crowd.wear(pictures.expect("two tiles and a page"));
        let mut level = bush(0, 1, 4., f32::INFINITY);
        let tile = |number| oxel_ground_render::crowd::Tile {
            number,
            wide: 1.,
            deep: 0.,
        };
        let coat = stage.crowd.coat(&Coat {
            colours: [[1.; 3]; 2],
            // The mirror hangs 6 m over the ground, and shows the trunk from 4 to 8 m.
            turns: Some([5.9, 6.1]),
            rough: 1.,
            sheet: None,
            skin: Some(Skin::Bark {
                tiles: [tile(0), tile(1)],
                moss: 0.,
            }),
        });
        for v in &mut level.corners {
            v.core = true;
            v.coat = coat;
            v.uv = [v.arm[0], v.arm[1]];
        }
        level
    }) else {
        return;
    };
    let is = |p: &image::Rgba<u8>, c: usize| p[c] > p[0].max(p[3 - c]).saturating_mul(3);
    // The rows in which a column of the mirror shows each.
    let mut edges = Vec::new();
    for x in 0..image.width() {
        let rows = |c| -> Vec<u32> {
            let shows = |y: &u32| is(image.get_pixel(x, *y), c);
            (0..image.height()).filter(shows).collect()
        };
        let [foot, stem] = [rows(1), rows(2)];
        if foot.len() > 8 && stem.len() > 8 {
            assert!(
                stem.iter().max() <= foot.iter().min().map(|y| y + 2).as_ref(),
                "column {x}: {stem:?} over {foot:?}"
            );
            edges.push(*foot.iter().min().expect("a foot"));
        }
    }
    let columns = edges.len();
    assert!(columns > 30, "both barks in {columns} columns: {grown:?}");
    let [low, high] = [edges.iter().min(), edges.iter().max()].map(|y| *y.expect("an edge"));
    // The face lies upright before the mirror, so the edge is level but for its perspective.
    assert!(high - low < 12, "from row {low} to {high}: {grown:?}");
    assert!(
        (35..65).contains(&low),
        "row {low} is not 6 m high: {grown:?}"
    );
}

fn check_bark(tiles: usize, pages: usize) {
    let Some([image, _]) = reflected_sheet(5., |stage| {
        let tile = oxel_ground_render::crowd::Tile {
            number: (tiles - 1) as u8,
            wide: 1.,
            deep: 0.,
        };
        let bark = Picture {
            colour: image::RgbImage::from_fn(64, 64, |x, _| {
                image::Rgb(if x < 32 { [0, 255, 0] } else { [0, 0, 255] })
            }),
            relief: image::RgbImage::from_pixel(64, 64, image::Rgb([128, 128, 0])),
        };
        let tiles: Vec<_> = (0..tiles)
            .map(|_| Picture {
                colour: bark.colour.clone(),
                relief: bark.relief.clone(),
            })
            .collect();
        let pages: Vec<_> = (0..pages).map(|_| needles(64)).collect();
        let pictures = Pictures::new(&stage.gpu.device, &stage.gpu.queue, &tiles, &pages);
        stage
            .crowd
            .wear(pictures.expect("the arrays fit independently"));
        let coat = stage.crowd.coat(&Coat {
            colours: [[1.; 3]; 2],
            turns: Some([0., 1.]),
            rough: 1.,
            sheet: None,
            skin: Some(Skin::Bark {
                tiles: [tile; 2],
                moss: 0.,
            }),
        });
        let mut level = bush(coat, 1, 4., f32::INFINITY);
        for v in &mut level.corners {
            v.core = true;
            v.uv = [v.arm[0], v.arm[1]];
        }
        level
    }) else {
        return;
    };
    let [green, blue] = [1, 2].map(|channel| {
        image
            .pixels()
            .filter(|p| p[channel] > p[0].max(p[3 - channel]).saturating_mul(3))
            .count()
    });
    assert!(green > 3500 && blue > 3500, "{green} green, {blue} blue");
}

/// A few rays would show the shade of leaves as grain that sparkles, so with rays it is that of
/// the shadow maps, once.
#[test]
fn leaves_shade_the_ground_as_with_maps() {
    let Some(mut stage) = on_ground(SUNLIT) else {
        return;
    };
    for leans in [None, Some(0.6)] {
        let shape = stage
            .crowd
            .shape(&stage.gpu, &[bush(0, 3000, 0.06, f32::INFINITY)]);
        stage.crowd.plots = one(shape, leans);
        let [maps, rays] = [false, true].map(|rays| {
            stage.rays = rays;
            stage.seen(from_above(9.)).0
        });
        let pairs: Vec<_> = maps
            .pixels()
            .zip(rays.pixels())
            .filter(|(a, b)| is_ground(a) && is_ground(b))
            .collect();
        let light = pairs.iter().map(|(a, _)| a.0[1]).max().unwrap();
        let shady = pairs.iter().filter(|(a, _)| a.0[1] < light / 4 * 3).count();
        let other = pairs
            .iter()
            .filter(|(a, b)| a.0[1].abs_diff(b.0[1]) > 6)
            .count();
        println!(
            "{shady} pixels in the shade of leaves, {other} are not as with maps, leans {leans:?}"
        );
        assert!(
            shady > 1000 && other < shady / 50,
            "{other} of {shady} pixels are not as with maps, leans {leans:?}"
        );
    }
}

/// In a map a shadow begins a little beside what throws it. That of a stem begins at its foot
/// with rays, and so does that of a cable or a root plate, which is no plant.
#[test]
fn the_shadow_of_a_stem_begins_at_its_foot() {
    let Some(mut stage) = on_ground(SUNLIT) else {
        return;
    };
    let camera = || from_above(1.5);
    // The darkest ground so many centimetres around the foot.
    let around = |stage: &mut Stage, cm: i32| {
        let (image, _) = stage.seen(camera());
        let lens = camera().lens(stage.mesh.anchor, SIZE, f64::MIN);
        let foot = Location::ZERO
            .relative_to(stage.mesh.anchor)
            .map(|v| v as f32);
        let ring = (0..360).map(|k| {
            let (s, c) = (k as f32).to_radians().sin_cos();
            let out = 0.01 * cm as f32;
            let at = lens.view_proj.project_point3(glam::vec3(
                foot[0] + out * c,
                foot[1],
                foot[2] + out * s,
            ));
            let [x, y] = [0.5 + 0.5 * at.x, 0.5 - 0.5 * at.y];
            image
                .get_pixel((x * SIZE[0] as f32) as u32, (y * SIZE[1] as f32) as u32)
                .to_owned()
        });
        ring.filter(is_ground).map(|p| p.0[1]).min().unwrap()
    };
    for (core, leans) in [
        (true, None),
        (true, Some(0.2)),
        (false, None),
        (false, Some(0.2)),
    ] {
        // Two crossed boards, 6 cm wide and 3 m high.
        let mut stem = Level {
            corners: vec![],
            indices: vec![],
            until: f32::INFINITY,
            whole: f32::INFINITY,
            least: 1.,
        };
        for side in [[0.03, 0.], [0., 0.03]] {
            let first = stem.corners.len() as u32;
            for (out, high) in [(-1., -0.1), (1., -0.1), (1., 3.), (-1., 3.)] {
                let position = [out * side[0], high, out * side[1]];
                stem.corners.push(Corner {
                    position,
                    normal: [0., 0., -1.],
                    tone: 0.5,
                    open: 1.,
                    core,
                    ..Corner::default()
                });
            }
            stem.indices.extend([0, 1, 2, 0, 2, 3].map(|k| first + k));
        }
        let shape = stage.crowd.shape(&stage.gpu, &[stem]);
        stage.crowd.plots = one(shape, leans);
        let [maps, rays] = [false, true].map(|rays| {
            stage.rays = rays;
            [1, 2, 3, 4, 5, 6, 8, 10, 12].map(|cm| around(&mut stage, cm))
        });
        println!("core {core}, leans {leans:?}: maps {maps:?}, rays {rays:?}");
        // The light is 151 there and the shade 48. The first one says that this can see a gap.
        assert!(
            maps[0] > 100 && rays.iter().all(|dark| *dark < 60),
            "core {core}, leans {leans:?}: maps {maps:?}, rays {rays:?}"
        );
    }
}

/// Rays that look for the sky meet the leaves over a place.
#[test]
fn a_crown_keeps_the_light_of_the_sky_off() {
    let Some(mut stage) = on_ground("0.2*(env.r+env.g+env.b)") else {
        return;
    };
    let shape = stage
        .crowd
        .shape(&stage.gpu, &[bush(0, 3000, 0.2, f32::INFINITY)]);
    // Leaves in the sun would send back as much as they keep off.
    stage.renderer.set_sun(
        &stage.gpu,
        Sun {
            azimuth: 80.,
            elevation: 1.,
        },
    );
    // Its lowest leaves hang half a metre over the ground.
    let copy = Copy {
        shape,
        at: [0., 0.4, 0.],
        ..Copy::default()
    };
    let [bare, below] = [vec![], vec![copy]].map(|copies| {
        stage.crowd.plots = vec![Arc::new(Plot::new(Location::ZERO, copies, vec![]))];
        // What was found for another picture goes. Then so many frames count together.
        stage.rays = false;
        stage.seen(from_above(4.));
        stage.rays = true;
        let image = (0..24)
            .map(|_| {
                stage
                    .seen(Orbit {
                        pitch: 0.1,
                        ..from_above(4.)
                    })
                    .0
            })
            .last()
            .unwrap();
        // The middle of the picture is the ground below the middle of the bush.
        let near = (0..40 * 20).map(|i| image.get_pixel(300 + i % 40, 190 + i / 40));
        assert!(near.clone().all(is_ground));
        near.map(|p| f64::from(p.0[1])).sum::<f64>() / 800.
    });
    println!("{below:.0} of {bare:.0} below a crown");
    assert!(below < 0.9 * bare, "{below:.0} of {bare:.0} below a crown");
}

/// The finest map ends some way towards the sun, and that place goes along with the eye. A tree
/// top that comes there goes over to the next map leaf by leaf, or its shade leaps.
#[test]
fn no_shade_of_leaves_leaps_where_a_map_ends() {
    let Some(mut stage) = on_ground(SUNLIT) else {
        return;
    };
    stage.renderer.set_sun(
        &stage.gpu,
        Sun {
            azimuth: 80.,
            elevation: 89.9,
        },
    );
    // A thin layer of level leaves, 20 m above the foot of what carries them. The light goes
    // straight down, so its shade stays where it is as the layer goes up through the end of the
    // map.
    let mut level = leafy(stage.needles(512), 60, 0.5, f32::INFINITY);
    for corner in &mut level.corners {
        let [x, y, z] = corner.position;
        corner.position = [x, 20. + 0.02 * z, y - 1.7];
        corner.arm = [corner.arm[0], 0., corner.arm[1]];
        corner.normal = [0., 1., 0.];
    }
    let shape = stage.crowd.shape(&stage.gpu, &[level]);
    let pictures: Vec<_> = (0..40)
        .map(|i| {
            let copy = Copy {
                shape,
                at: [0., 0.3 * i as f32 - 8., 0.],
                ..Copy::default()
            };
            stage.crowd.plots = vec![Arc::new(Plot::new(Location::ZERO, vec![copy], vec![]))];
            stage.seen(from_above(9.)).0
        })
        .collect();
    let changes = |a: &image::RgbaImage, b: &image::RgbaImage| {
        let changed = |(a, b): (&image::Rgba<u8>, &image::Rgba<u8>)| a.0[1].abs_diff(b.0[1]) > 12;
        a.pixels().zip(b.pixels()).filter(|p| changed(*p)).count()
    };
    let all = changes(&pictures[0], &pictures[39]);
    let most = pictures.windows(2).map(|w| changes(&w[0], &w[1])).max();
    let most = most.expect("there are forty of them");
    println!("{most} pixels leap of {all} that change");
    assert!(
        all > 2000,
        "only {all} pixels change, so this sees no map end"
    );
    assert!(5 * most < all, "{most} pixels leap of {all} that change");
}

/// Leaves cover as much of the picture from near by and from far away, where a needle is
/// thinner than a pixel. Else a wood would thin out with the distance.
#[test]
fn cut_out_leaves_cover_as_much_from_afar() {
    // Compare linear cover. The four-sample resolve downweights bright
    // green on black, while distant crowns blend a continuous fraction
    // of each needle. Keep the blue peak equal in both the sky and the bush.
    let mut stage = Stage::against("0.,0.,1.", true);
    let [_, leaves] = stage.plain_and_cut(64);
    stage.crowd.plots = leaves;
    // Nearer by the bush does not fit into the picture.
    let all: Vec<_> = (0..22)
        .map(|i| 6. * 1.15_f64.powi(i))
        .map(|range| (range, stage.covers(range).0))
        .collect();
    let near = all[0].1;
    for pair in all.windows(2) {
        let (range, now) = pair[1];
        println!("{:.2} of it at {range:.1} m", now / near);
        assert!(
            (0.7..1.4).contains(&(now / near)),
            "{:.2} of it is left at {range:.1} m",
            now / near
        );
        let jump = (now / pair[0].1 - 1.).abs();
        assert!(jump < 0.12, "{:.0} % at {range:.1} m", 100. * jump);
    }
}

/// A twig far away covers some of the samples of a pixel. If all took the same ones, a crown
/// would never hide more than one twig does.
#[test]
fn leaves_behind_one_another_close_the_gaps() {
    let mut stage = Stage::new();
    let (plain, cut) = (stage.coat, stage.needles(512));
    let mut shows = |coat: u8, count: u32| {
        let mut level = leafy(coat, count, 0.5, f32::INFINITY);
        (level.whole, level.least) = (f32::INFINITY, 1.);
        for (i, corner) in level.corners.iter_mut().enumerate() {
            let middle = [0., 1.7, 0.03 * (i / 4) as f32];
            corner.position = [0, 1, 2].map(|k| middle[k] + corner.arm[k]);
            corner.cut = coat == cut;
        }
        stage.crowd.plots = one(stage.crowd.shape(&stage.gpu, &[level]), None);
        stage.covers(20.).0
    };
    let all = shows(plain, 1);
    let [first, many] = [1, 12].map(|count| shows(cut, count) / all);
    println!("one covers {first:.2}, twelve behind one another {many:.2}");
    assert!((0.2..0.5).contains(&first) && many > 0.9, "{first} {many}");
}

/// Needles thinner than a pixel flicker little more than the edges of plain sheets as the eye
/// moves. Thicker ones would show here as well, for each of them goes its way in the picture.
#[test]
fn cut_out_leaves_do_not_flicker_as_the_eye_moves() {
    let mut stage = Stage::new();
    let sets = stage.plain_and_cut(512);
    // A software renderer samples edges a little differently: 2.04 times at 40 m.
    for (range, most) in [(8., 3.), (15., 2.5), (40., 2.2)] {
        let [plain, leaves] = sets.each_ref().map(|plots| {
            stage.crowd.plots.clone_from(plots);
            stage.flickers(range)
        });
        println!("at {range} m {plain:.3} of plain sheets changes, {leaves:.3} of these");
        assert!(
            leaves < most * plain,
            "{leaves:.3} flickers at {range} m, of plain sheets {plain:.3}"
        );
    }
}

/// The sun shines through between leaves as it does in the picture.
#[test]
fn the_shade_of_leaves_has_their_gaps() {
    let Some(mut stage) = on_ground(SUNLIT) else {
        return;
    };
    let sets = stage.plain_and_cut(512);
    let [none, plain, leaves] = [&vec![], &sets[0], &sets[1]].map(|plots| {
        stage.crowd.plots.clone_from(plots);
        let image = stage.seen(from_above(9.)).0;
        let ground = image.pixels().filter(|p| is_ground(p));
        let (sum, count) = ground.fold((0., 0.), |(sum, n), p| (sum + f64::from(p.0[1]), n + 1.));
        sum / count
    });
    let share = (none - leaves) / (none - plain);
    println!("leaves keep {share:.2} of the light off that plain sheets do");
    assert!((0.2..0.75).contains(&share), "{share:.2}");
}

/// Finer levels come when somebody goes near. Then a shape is as if it had them from the start.
#[test]
fn a_shape_that_is_refined_shows_all_its_levels() {
    let mut stage = Stage::new();
    let coat = stage.coat;
    let near = || bush(coat, 900, 0.12, 0.019);
    let far = || bush(coat, 100, 0.36, f32::INFINITY);
    let model = |level: Level| Model::new(&[level], false);
    let late = stage.crowd.add(&stage.gpu, model(far()), &[GREEN]);
    stage.crowd.plots = one(late, None);
    let coarse = [5., 40.].map(|range| stage.picture(range, 0.).0);
    stage
        .crowd
        .refine(&stage.gpu, late, model(near()), &[GREEN]);
    let refined = [5., 40.].map(|range| stage.picture(range, 0.).0);
    let whole = stage.crowd.shape(&stage.gpu, &[near(), far()]);
    stage.crowd.plots = one(whole, None);
    let made_whole = [5., 40.].map(|range| stage.picture(range, 0.).0);
    assert!(refined == made_whole, "it looks other than one made whole");
    assert!(coarse[0] != refined[0] && coarse[1] == refined[1]);
}

/// A tree that fell towards the eye shows its leaves from close by, however far
/// away its foot is.
#[test]
fn what_fell_shows_as_fine_as_what_stands_there() {
    let mut stage = Stage::new();
    let levels = [
        bush(stage.coat, 900, 0.12, 0.019),
        bush(stage.coat, 100, 0.36, f32::INFINITY),
    ];
    let shape = stage.crowd.shape(&stage.gpu, &levels);
    let mut triangles = |at: Location, joints: Vec<Joint>| {
        let copy = Copy {
            shape,
            joints: 0..joints.len() as u32,
            ..Copy::default()
        };
        stage.crowd.plots = vec![Arc::new(Plot::new(at, vec![copy], joints))];
        let (_, ahead) = stage.covers(5.);
        (stage.crowd.triangles()[0], ahead)
    };
    let (stands, ahead) = triangles(Location::ZERO, vec![]);
    let far = [ahead[0], 0., ahead[2]].map(|v| 1.4 * v);
    let (behind, _) = triangles(Location::ZERO.translated(far), vec![]);
    let joint = Joint {
        span: [0., 4.],
        at: far.map(|v| -v as f32),
        ..Joint::default()
    };
    let (fell, _) = triangles(Location::ZERO.translated(far), vec![joint]);
    assert!(
        stands > 1500 && behind < 500,
        "{stands} near by, {behind} behind"
    );
    assert_eq!(fell, stands);
}

/// Limbs that lie on the ground or against a truck give way in the picture, those on the
/// other side stay as they are, and so does the stem.
#[test]
fn pressed_limbs_give_way() {
    let mut stage = Stage::new();
    let mut seen = |core: bool, press: [[f32; 3]; 8]| {
        let mut level = bush(stage.coat, 400, 0.18, f32::INFINITY);
        level.corners.iter_mut().for_each(|c| c.core = core);
        let shape = stage.crowd.shape(&stage.gpu, &[level]);
        let joint = Joint {
            span: [0., 4.],
            reach: 1.,
            press,
            ..Joint::default()
        };
        let copy = Copy {
            shape,
            joints: 0..1,
            ..Copy::default()
        };
        stage.crowd.plots = vec![Arc::new(Plot::new(Location::ZERO, vec![copy], vec![joint]))];
        stage.picture(6., 0.).0
    };
    let free = [[0.; 3]; 8];
    let pushed = [[0., 1.5, 0.]; 8];
    assert!(
        seen(false, free) != seen(false, pushed),
        "limbs stay in what presses them"
    );
    assert!(seen(true, free) == seen(true, pushed), "a stem gives way");
    let count = |a: &[u8], b: &[u8]| a.iter().zip(b).filter(|(a, b)| a != b).count();
    let mut half = free;
    (0..3).for_each(|k| half[k] = pushed[k]);
    let (whole, half) = (seen(false, pushed), seen(false, half));
    let still = seen(false, free);
    let [all, some] = [&whole, &half].map(|p| count(&still, p));
    assert!(some > 0 && some < all, "{some} of {all} bytes differ");
}

/// What is left of a crooked stem that was cut has nothing beside it. All that was above the cut
/// lay there as a flat strip once, as far aside as the stem went.
#[test]
fn a_cut_stem_leaves_nothing_aside() {
    let mut stage = Stage::new();
    let mut seen = |rows: u32| {
        let mut stem = Level {
            corners: vec![],
            indices: vec![],
            until: f32::INFINITY,
            whole: f32::INFINITY,
            least: 1.,
        };
        for [a, b] in [[0.08, 0.], [0., 0.08]] {
            let first = stem.corners.len() as u32;
            for row in 0..rows {
                // It goes aside by half a metre for each one up.
                let high = row as f32;
                stem.corners.extend([-1., 1.].map(|side| Corner {
                    position: [0.5 * high + side * a, high, side * b],
                    arm: [side * a, 0., side * b],
                    normal: [0., 1., 0.],
                    hangs: high,
                    tone: 0.5,
                    open: 1.,
                    coat: stage.coat,
                    core: true,
                    ..Corner::default()
                }));
            }
            for row in 0..rows - 1 {
                let k = first + 2 * row;
                stem.indices.extend([k, k + 1, k + 3, k, k + 3, k + 2]);
            }
        }
        // The cut mesh has only the surviving belt. On the original
        // shape only the crown may survive, including where it bends.
        let mut kept = vec![];
        for face in stem.indices.as_chunks::<3>().0 {
            if face.iter().all(|&i| stem.corners[i as usize].hangs <= 1.) {
                kept.extend(*face);
            }
        }
        let mut copies = vec![];
        let mut joints = vec![];
        let mut put = |stem: &Level, branches_only| {
            let shape = stage.crowd.shape(&stage.gpu, std::slice::from_ref(stem));
            let i = joints.len() as u32;
            joints.push(Joint {
                span: [0., 1.],
                branches_only,
                ..Joint::default()
            });
            copies.push(Copy {
                shape,
                joints: i..i + 1,
                ..Copy::default()
            });
        };
        if rows > 2 {
            put(&stem, true);
        }
        stem.indices = kept;
        put(&stem, false);
        stage.crowd.plots = vec![Arc::new(Plot::new(Location::ZERO, copies, joints))];
        stage.seen(from_above(5.)).0
    };
    let (short, cut) = (seen(2), seen(4));
    let differ = short.pixels().zip(cut.pixels()).filter(|(a, b)| a != b);
    assert!(differ.count() < 4, "something lies beside the stump");
}

/// Trees uploaded into the GPU-culled distant band render past `woods.far` and disappear once
/// their tile is removed.
#[test]
fn distant_wood_draws_from_far_band_and_clears() {
    let mut stage = Stage::new();
    let level = Level {
        whole: f32::INFINITY,
        least: 1.,
        ..bush(stage.coat, 24, 4., f32::INFINITY)
    };
    let shape = stage.crowd.shape(&stage.gpu, &[level]);
    stage.crowd.set_far_tile_side(64.);
    let trees: Vec<FarTree> = (0..16)
        .map(|i| {
            let x = (((i % 4) as u32 * 16_000) + 8_000) as u16;
            let z = (((i / 4) as u32 * 16_000) + 8_000) as u16;
            FarTree::pack([x, z], 0., [2., 4.], shape, [0, 128, 255]).expect("shape fits")
        })
        .collect();
    stage
        .crowd
        .set_far_tile(&stage.gpu, [0, 0], Location::new(-32., 0., -32.), &trees);
    stage.crowd.set_far_wind([0.02, 0.], [1., 0.], 0.);
    let green = |img: &image::RgbaImage| img.pixels().filter(|p| p.0[1] > 32).count();
    let first = stage.picture(1500., 0.).0;
    let shown = green(&first);
    assert!(shown > 0, "distant wood drew no pixels at 1500 m");
    stage.crowd.remove_far_tile([0, 0]);
    let cleared = stage.picture(1500., 0.).0;
    assert_eq!(green(&cleared), 0, "removed distant tile still drew pixels");
}

#[test]
fn a_wood_above_the_eye_stays_on_the_side_of_the_picture() {
    let mut stage = Stage::new();
    let tree = bush(stage.coat, 18, 2., f32::INFINITY);
    let shape = stage.crowd.shape(&stage.gpu, &[tree]);
    stage.crowd.set_far_tile_side(12.);
    let row = [FarTree::pack([32768, 32768], 650., [2., 3.], shape, [0, 128, 255]).unwrap()];
    stage
        .crowd
        .set_far_tile(&stage.gpu, [16, 0], Location::new(192., 0., -6.), &row);
    // A steep view from a valley. At the eye's height the same tile
    // would be outside the right plane. The crown is inside it.
    let camera = Orbit {
        target: Location::new(0., 655., 0.),
        yaw: 0.,
        pitch: -1.1,
        range: 720.,
        fov: 0.4,
        ..Orbit::default()
    };
    let picture = stage.seen(camera).0;
    let shown = picture.pixels().filter(|p| p.0[1] > 32).count();
    assert!(shown > 40, "lost the wood on the hillside, {shown} pixels");
}

/// A slender crown just beyond the side plane can bend back into view.
/// The streaming and screen tests must both bound the moving tips.
#[test]
fn distant_wood_keeps_windblown_tips_at_the_edge() {
    let mut stage = Stage::new();
    let mut tree = bush(stage.coat, 1, 1., f32::INFINITY);
    for c in &mut tree.corners {
        c.position = [0.6 * c.arm[0], 0.75 + 0.5 * c.arm[1], 0.];
        c.arm = [0.; 3];
        c.hangs = c.position[1];
        c.core = true;
    }
    let shape = stage.crowd.shape(&stage.gpu, &[tree]);
    stage.crowd.set_far_tile_side(1.);
    let tip = FarTree::pack([0, 0], 10., [1., 1.], shape, [0, 128, 255]).unwrap();
    // At 1.2 km this view is 48 m wide. The tree is entirely
    // outside it at rest. In the gust the top leans in by 50 cm.
    let at = Location::new(24.65, 0., 0.);
    stage.crowd.set_far_tile(&stage.gpu, [0, 0], at, &[tip]);
    let camera = Orbit {
        target: Location::new(0., 10.5, 0.),
        yaw: 0.,
        pitch: 0.,
        range: 1200.,
        fov: 0.025,
        ..Orbit::default()
    };
    let away = Orbit {
        target: Location::new(0., 10.5, -2400.),
        yaw: std::f64::consts::PI,
        ..camera.clone()
    };
    let shown = |s: &mut Stage, eye: &Orbit, targets| {
        s.sample(eye.clone(), targets)
            .0
            .pixels()
            .filter(|p| p[1] > 32)
            .count()
    };
    for targets in [false, true] {
        stage.crowd.set_far_wind([0.; 2], [0.; 2], 0.);
        assert_eq!(shown(&mut stage, &camera, targets), 0);
        stage.crowd.set_far_wind([-0.5, 0.], [0.; 2], 0.);
        let visible = shown(&mut stage, &camera, targets);
        assert!(visible > 0, "the bent top was culled with the upright stem");
        assert_eq!(shown(&mut stage, &away, targets), 0);
        assert_eq!(shown(&mut stage, &camera, targets), visible);
    }
}
