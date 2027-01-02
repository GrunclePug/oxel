//! Draws crowds offscreen, on a graphics card or on Mesa's lavapipe.
mod bounce;
#[path = "crowd/foliage.rs"]
mod foliage;

use oxel_ground::{Column, Domain, Location, Mesh};
use oxel_ground_render::{
    Actors, Crowd, Gpu, Part, Renderer, Scene, Settings, SolidVertex, Solids, Style, Sun,
    camera::Orbit,
    crowd::{Coat, Copy, Corner, FarTree, Joint, Level, Picture, Pictures, Plot, Skin},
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
