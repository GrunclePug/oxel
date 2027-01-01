//! Draws real frames offscreen, on a graphics card or on Mesa's lavapipe.
mod bounce;
mod drops;
mod film;
mod relief;
mod wet;

use oxel_ground::divide::{Scenario, open};
use oxel_ground::{Column, Controls, Domain, Falling, Location, Mesh, Particle};
use oxel_ground_render::{
    Actors, Flame, Globe, Gpu, Look, Part, Picture, Renderer, Scene, Settings, Skin, Skylight,
    SolidVertex, Solids, Style, Sun, camera::Orbit, offscreen,
};
use std::f64::consts::PI;

const SIZE: [u32; 2] = [480, 270];

struct Stage {
    gpu: Gpu,
    renderer: Renderer,
    world: Domain,
    mesh: Mesh,
    /// Seconds of the world.
    time: f64,
    /// Along x and z, m/s.
    wind: [f64; 2],
    /// Downward gravity, m/s².
    gravity: f64,
    /// Shadows of the sun by rays.
    rays: bool,
    culling: oxel_ground_render::Culling,
    picture: Picture,
    /// 0 for the picture, others as in the lab.
    view: u8,
    /// Where the ground is finest, or else where the camera looks.
    observer: Option<Location>,
    /// Active flames drawn and lighting the scene.
    flames: Vec<Flame>,
    /// A planet below, and how high the eye is over it, m.
    above: Option<(std::sync::Arc<dyn Skin>, f64)>,
    /// Whether every patch of it has to be there.
    whole: bool,
    targets: bool,
}
/// A planet without any land.
struct Ball;
impl Skin for Ball {
    fn radius(&self) -> f64 {
        6.4e6
    }
    fn point(&self, up: glam::DVec3, height: f64) -> glam::DVec3 {
        up * (self.radius() + height)
    }
    fn look(&self, _: glam::DVec3, _: f64) -> Look {
        Look {
            height: 0.,
            colour: [0.05; 3],
            depth: -1.,
        }
    }
}
const NO_CARD: &str = "a graphics driver, which may be Mesa's lavapipe";
impl Stage {
    fn new() -> Self {
        let gpu = Gpu::new(&wgpu::Instance::default(), None).expect(NO_CARD);
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let renderer = Renderer::new(&gpu, SIZE, format, Style::natural(), Sun::default(), None)
            .expect("the natural style compiles");
        Self {
            gpu,
            renderer,
            world: open(Scenario::ProvingGround, 42),
            mesh: Mesh::default(),
            time: 0.,
            wind: [0.; 2],
            gravity: oxel_ground::systems::STANDARD_GRAVITY,
            rays: false,
            culling: Default::default(),
            picture: Default::default(),
            view: 0,
            observer: None,
            flames: vec![],
            above: None,
            whole: false,
            targets: false,
        }
    }
    /// With shadow maps, and with rays where the card can.
    fn ways(&self) -> Vec<bool> {
        if self.gpu.rays {
            vec![false, true]
        } else {
            vec![false]
        }
    }
    fn image(&mut self) -> image::RgbaImage {
        self.sized(SIZE).expect("a window with an area is drawn")
    }
    /// None when the renderer uploaded nothing for a window of this size.
    fn sized(&mut self, size: [u32; 2]) -> Option<image::RgbaImage> {
        let particles = self.world.particles().to_vec();
        self.shown(size, &particles)
    }
    fn shown(&mut self, size: [u32; 2], particles: &[Particle]) -> Option<image::RgbaImage> {
        self.seen(&Orbit::chase(self.world.pose()), size, particles)
    }
    fn seen(
        &mut self,
        camera: &Orbit,
        size: [u32; 2],
        particles: &[Particle],
    ) -> Option<image::RgbaImage> {
        self.among(camera, size, particles, &mut ())
    }
    fn among(
        &mut self,
        camera: &Orbit,
        size: [u32; 2],
        particles: &[Particle],
        actors: &mut dyn Actors,
    ) -> Option<image::RgbaImage> {
        self.world.mesh(
            self.observer.unwrap_or(camera.target),
            1800.,
            2,
            &mut self.mesh,
        );
        let floor = self.world.sample(camera.eye()).height;
        let mut lens = camera.lens(self.mesh.anchor, size, floor);
        if let Some(observer) = self.observer {
            lens.focus = glam::DVec3::from_array(observer.relative_to(self.mesh.anchor)).as_vec3();
        }
        let target = offscreen(&self.gpu.device, SIZE);
        let mut commands = self.gpu.device.create_command_encoder(&Default::default());
        let globe = self.above.as_ref().map(|(skin, over)| Globe {
            skin,
            middle: glam::DVec3::NEG_Y * skin.radius(),
            turn: glam::DQuat::IDENTITY,
            radius: skin.radius(),
            height: *over,
            over: *over,
            sun: None,
            stars: glam::DQuat::IDENTITY,
            wait: self.whole,
            now: self.time,
        });
        let upload = self.renderer.draw(
            &self.gpu,
            &mut commands,
            &target.create_view(&Default::default()),
            Scene {
                mesh: &self.mesh,
                particles,
                imprints: Some(self.world.imprints()),
                foam: &[],
                swell: None,
                wakes: &[],
                churns: &[],
                flames: &self.flames,
                globe,
                lens: &lens,
                settings: Settings {
                    time: self.time,
                    gravity: self.gravity,
                    rays: self.rays,
                    culling: self.culling,
                    picture: self.picture,
                    falling: Falling {
                        wind: self.wind,
                        ..Falling::default()
                    },
                    view: self.view,
                    targets: self.targets,
                    ..Settings::default()
                },
            },
            actors,
        );
        self.gpu.queue.submit([commands.finish()]);
        (!size.contains(&0) || upload.writes > 0).then(|| {
            self.gpu
                .screenshot(&target)
                .expect("the pixels come back from the GPU")
        })
    }
}

/// Mean absolute difference between neighbouring pixels in the lower half.
fn detail(image: &image::RgbaImage) -> f64 {
    let (mut sum, mut n) = (0., 0.);
    for y in SIZE[1] / 2..SIZE[1] {
        for x in 1..SIZE[0] {
            let [a, b] = [x - 1, x].map(|x| f64::from(image.get_pixel(x, y)[1]));
            sum += (a - b).abs();
            n += 1.;
        }
    }
    sum / n
}

#[test]
fn ground_without_any_actor_has_detail_down_to_the_pixel() {
    let mut stage = Stage::new();
    let image = stage.image();
    assert!(detail(&image) > 3., "flat ground, {:.2}", detail(&image));
}

/// A number that a player turns reaches the shader that reads it by name, and Rust.
#[test]
fn a_parameter_of_the_picture_shows() {
    let mut stage = Stage::new();
    let before = stage.image();
    let mut with = |turn: fn(&mut Picture)| {
        stage.picture = Picture::default();
        turn(&mut stage.picture);
        stage.image()
    };
    let level = |i: &image::RgbaImage| {
        let all = i.pixels().map(|p| f64::from(p.0[1]));
        all.sum::<f64>() / f64::from(i.width() * i.height())
    };
    let colour = |i: &image::RgbaImage| {
        let far = |p: &image::Rgba<u8>| p.0[0].abs_diff(p.0[1]).max(p.0[1].abs_diff(p.0[2]));
        i.pixels().map(far).max().unwrap()
    };
    assert!(colour(&before) > 20);
    // The curve mixes the channels once more after that, so a trace is left.
    let grey = with(|p| p.finish.colour = 0.);
    assert!(colour(&grey) < 12, "{} of colour is left", colour(&grey));
    let levels = [
        level(&with(|p| p.finish.contrast = 2.)),
        level(&with(|p| p.finish.exposure *= 0.5)),
        level(&before),
        level(&with(|p| p.finish.exposure *= 2.)),
    ];
    let [hard, dark, usual, bright] = levels;
    assert!(
        hard < 0.9 * usual && dark < 0.9 * usual && bright > 1.1 * usual,
        "{levels:?}"
    );
    assert!(with(|_| ()) == before, "back to how it was");
}

fn cut_stage() -> Stage {
    let mut stage = Stage::new();
    let style = Style {
        name: "Cut relief".into(),
        light: "fn style_light(m:Material,p:vec3f,n:vec3f,sun:f32,env:vec3f)->vec3f {
            let slope=n/max(0.01,dot(n,m.outer))-m.outer;
            return vec3f(0.5*length(slope),m.albedo.r,m.albedo.b);
        }"
        .into(),
        air: "fn style_air(p:vec3f,c:vec3f)->vec3f { return c; }".into(),
        finish: "fn style_finish(uv:vec2f)->vec3f { return behind_at(uv); }".into(),
        ..Style::natural()
    };
    stage
        .renderer
        .set_style(&stage.gpu, style, &mut ())
        .expect("cut relief");
    stage
}

fn cut_readings(image: &image::RgbaImage) -> [f64; 3] {
    let mut slope = 0.;
    let mut count = 0.;
    let mut sum = [0.; 2];
    for x in 135..345 {
        for y in 92..178 {
            let this = image.get_pixel(x, y);
            // The off-screen display pass encodes linear light as sRGB.
            slope += (2. * linear(this[0])).powi(2);
            for (j, (i, k)) in [(x + 3, y), (x, y + 3)].into_iter().enumerate() {
                let neighbour = image.get_pixel(i, k);
                sum[j] += f64::from(this[1].abs_diff(neighbour[1])).powi(2);
            }
            count += 1.;
        }
    }
    let rms = (slope / count).sqrt();
    let [across, up] = sum.map(|a| (a / count).sqrt());
    [rms, across, up]
}

/// A scan of sand has slopes around 0.2. Measure relief in the tangent
/// plane and differences in albedo both up and along the cut. A texture
/// pulled down the face changes only along it.
#[test]
fn sand_keeps_grains_in_both_directions_on_a_cut() {
    let mut stage = cut_stage();
    for axis in [0, 1] {
        stage.world = Domain::new_box(
            move |p: [f64; 2]| {
                let high = if p[axis] > 0. { 1.2 } else { 0. };
                Column {
                    height: high,
                    soil: [0., high, 0., 0.],
                    ..Column::default()
                }
            },
            [[-2.; 2], [2.; 2]],
        );
        let camera = Orbit {
            target: Location::new(0., 0.6, 0.),
            yaw: if axis == 0 { 0.5 * PI } else { 0. },
            pitch: 0.02,
            range: 1.4,
            following: false,
            align: false,
            glance: 0.,
            ..Orbit::default()
        };
        let image = stage.seen(&camera, SIZE, &[]).expect("a picture");
        let [rms, across, up] = cut_readings(&image);
        println!("axis {axis}: sand slope {rms}, colour differences across {across}, up {up}");
        assert!((0.04..0.32).contains(&rms), "sand slope {rms}");
        assert!(
            across > 2. && up > 2. && (0.55..1.8).contains(&(up / across)),
            "{up} / {across}"
        );
    }
}

/// Lowering a column preserves its horizontal soil label. The new
/// bank can face sideways even though those labels still lie in a plane.
#[test]
fn grains_on_a_dug_slope_do_not_follow_the_flat_top_down() {
    use oxel_ground::{Brush, CELL, Cells, Tool};

    let mut stage = cut_stage();
    let dig = Brush {
        tool: Tool::Excavate,
        radius: 0.5 * CELL,
        strength: 1.,
        ..Brush::default()
    };
    let grade: f64 = 1.35;
    for axis in [0, 1] {
        stage.world = Domain::new_box_of(
            Cells::Halved(0),
            |_: [f64; 2]| Column {
                height: 0.6,
                soil: [0., 0., 1.5, 0.],
                ..Column::default()
            },
            [[-2.; 2], [2.; 2]],
        );
        let centre = |i| (f64::from(i) + 0.5) * CELL;
        for i in -12..4 {
            let depth = (0.6 - grade * centre(i)).clamp(0., 1.2);
            for k in -8..8 {
                let [x, z] = if axis == 0 { [i, k] } else { [k, i] }.map(centre);
                // The circular spade covers pi/4 of this one cell.
                stage
                    .world
                    .brush(Location::new(x, 0., z), dig, 4. * depth / PI);
            }
        }
        let height = |q| {
            let [x, z] = if axis == 0 { [q, 0.] } else { [0., q] };
            stage.world.sample(Location::new(x, 0., z)).height
        };
        let slope = (height(CELL) - height(-CELL)) / (2. * CELL);
        assert!((slope - grade).abs() < 0.01, "bank slope {slope}");
        let camera = Orbit {
            target: Location::ZERO,
            yaw: if axis == 0 { 0.5 * PI } else { 0. },
            pitch: grade.recip().atan(),
            range: 1.4,
            following: false,
            align: false,
            glance: 0.,
            ..Orbit::default()
        };
        let image = stage.seen(&camera, SIZE, &[]).expect("excavated bank");
        let [_, across, up] = cut_readings(&image);
        println!("axis {axis}: colour differences across {across}, up {up}");
        assert!(
            across > 2. && up > 2. && (0.55..1.8).contains(&(up / across)),
            "axis {axis}: {up} / {across}"
        );
    }
}

/// The side exposes the column. A snow-covered top must not paint the
/// whole bank white, or suppress the mineral beneath the snow everywhere.
#[test]
fn a_cut_exposes_soil_below_the_snow_on_both_axes() {
    let mut stage = Stage::new();
    stage.view = 1;
    for axis in [0, 1] {
        let bank = move |p: [f64; 2]| {
            if p[axis] > 0. {
                Column {
                    height: 0.90,
                    soil: [0., 0., 0.55, 0.],
                    snow_depth: 0.30,
                    snow_density: 150.,
                    ..Column::default()
                }
            } else {
                Column {
                    asphalt: 1.,
                    ..Column::default()
                }
            }
        };
        stage.world = Domain::new_box(bank, [[-2.; 2], [2.; 2]]);
        let camera = Orbit {
            target: Location::new(0., 0.6, 0.),
            yaw: if axis == 0 { 0.5 * PI } else { 0. },
            pitch: 0.05,
            range: 2.,
            following: false,
            align: false,
            glance: 0.,
            ..Orbit::default()
        };
        let image = stage.seen(&camera, SIZE, &[]).expect("a picture");
        let lens = camera.lens(stage.mesh.anchor, SIZE, 0.);
        let colour = |height: f64, along| {
            let across = oxel_ground::CELL * (height / 1.2 - 0.5);
            let [x, z] = if axis == 0 {
                [across, along]
            } else {
                [along, across]
            };
            let p = Location::new(x, height, z).relative_to(stage.mesh.anchor);
            let at = lens.view_proj_f64.project_point3(p.into());
            let [x, y] = [0.5 + 0.5 * at.x, 0.5 - 0.5 * at.y];
            let [r, _, b, _] = image
                .get_pixel(
                    (x * f64::from(SIZE[0])) as u32,
                    (y * f64::from(SIZE[1])) as u32,
                )
                .0;
            [f64::from(r), f64::from(b)]
        };
        for i in -6..=6 {
            let along = f64::from(i) * 0.11;
            let [rock, buried, soil, snow] = [0.22, 0.52, 0.77, 1.02].map(|y| colour(y, along));
            // A finer piece has an extra vertex halfway down the face.
            // It must not start a second snow cap halfway down.
            assert!(
                buried[0] > 1.25 * buried[1],
                "a second snow cap at {along} m: {buried:?}"
            );
            assert!(
                soil[0] > 1.25 * soil[1] && rock[1] < 0.85 * snow[1] && snow[0] < 1.1 * snow[1],
                "axis {axis}, at {along} m: rock {rock:?}, soil {soil:?}, snow {snow:?}"
            );
        }
    }
}

/// The materials without shadows or any pattern on them show which way the ground looks.
#[test]
fn a_wall_is_evenly_lit_and_the_ground_over_it_level_up_to_its_edge() {
    const HIGH: f64 = 1.2;
    let mut stage = Stage::new();
    stage.world = Domain::new_empty(|[x, _]: [f64; 2]| Column {
        height: if x > 0. { HIGH } else { 0. },
        asphalt: 1.,
        ..Column::default()
    });
    stage.view = 1;
    let camera = Orbit {
        target: Location::new(0., 0.8, 0.),
        yaw: 0.5 * PI,
        pitch: 0.6,
        range: 3.5,
        following: false,
        align: false,
        glance: 0.,
        ..Orbit::default()
    };
    // How much the light differs over the wall, and over the ground along its edge.
    let mut uneven = |edges: f64| {
        stage.picture.ground.steep.edges = edges;
        let image = stage.seen(&camera, SIZE, &[]).expect("a picture");
        let lens = camera.lens(stage.mesh.anchor, SIZE, 0.);
        let level = |x: f64, y: f64, z: f64| {
            let p = Location::new(x, y, z).relative_to(stage.mesh.anchor);
            let at = lens.view_proj_f64.project_point3(p.into());
            let at = [0.5 + 0.5 * at.x, 0.5 - 0.5 * at.y];
            let [x, y] = [0, 1].map(|k| (at[k] * f64::from(SIZE[k])) as u32);
            f64::from(image.get_pixel(x, y)[1])
        };
        let half = 0.5 * oxel_ground::CELL;
        let along = || (-6..=6).map(|k| 0.11 * f64::from(k));
        let spread = |all: Vec<f64>| {
            all.iter().copied().fold(0., f64::max) - all.iter().copied().fold(255., f64::min)
        };
        let up = |z| (1..=8).map(move |k| (f64::from(k) / 9., z));
        let wall = along().flat_map(up);
        let wall = wall.map(|(k, z)| level(half * (2. * k - 1.), HIGH * k, z));
        let top = along().flat_map(|z| [0.03, 0.07, 0.11, 0.6].map(|x| (half + x, z)));
        let top = top.map(|(x, z)| level(x, HIGH, z));
        [spread(wall.collect()), spread(top.collect())]
    };
    let (round, sharp) = (uneven(PI), uneven(Picture::default().ground.steep.edges));
    println!("levels apart on the wall and over it: {round:?} when round, {sharp:?} when sharp");
    // The rounded wall is even as well. The ground along its edge is not.
    assert!(round[1] > 12., "nothing to see: {round:?}");
    assert!(sharp.iter().all(|&s| s <= 3.), "{sharp:?}");
}

#[test]
fn what_is_turned_for_steep_ground_leaves_level_ground_alone() {
    let mut stage = Stage::new();
    let mut apart = |rise: f64, turn: fn(&mut Picture)| {
        stage.world = Domain::new_empty(move |[x, _]: [f64; 2]| Column {
            height: rise * x.clamp(-3., 3.),
            hardness: 0.6,
            ..Column::default()
        });
        let camera = Orbit {
            target: Location::ZERO,
            yaw: 0.5 * PI,
            pitch: 0.3,
            range: 3.,
            following: false,
            align: false,
            glance: 0.,
            ..Orbit::default()
        };
        let mut with = |turn: fn(&mut Picture)| {
            stage.picture = Picture::default();
            turn(&mut stage.picture);
            stage.seen(&camera, SIZE, &[]).expect("a picture")
        };
        let (a, b) = (with(|_| ()), with(turn));
        let pairs = a.as_raw().iter().zip(b.as_raw());
        let sum: f64 = pairs.map(|(a, b)| f64::from(a.abs_diff(*b))).sum();
        sum / a.as_raw().len() as f64
    };
    let rough: fn(&mut Picture) = |p| p.ground.steep.relief = 8.;
    let round: fn(&mut Picture) = |p| p.ground.steep.edges = PI;
    assert_eq!([apart(0., rough), apart(0., round)], [0.; 2]);
    let steep = apart(1.6, rough);
    assert!(steep > 1., "a steep face differs by {steep} levels");
}

#[test]
fn a_style_replaces_colours_and_a_broken_one_changes_nothing() {
    let mut stage = Stage::new();
    let natural = stage.image();
    let flat = Style {
        name: "Flat".into(),
        light: "fn style_light(m:Material,p:vec3f,n:vec3f,sun:f32,env:vec3f)->vec3f { return m.albedo; }".into(),
        ground: "fn style_ground(g:Ground)->Material { return material(frame.tuning[0].rgb,1.,0.,g.n); }".into(),
        air: "fn style_air(p:vec3f,c:vec3f)->vec3f { return c; }".into(),
        finish: "fn style_finish(uv:vec2f)->vec3f { return behind_at(uv); }".into(),
        ..Style::natural()
    };
    stage.renderer.set_style(&stage.gpu, flat, &mut ()).unwrap();
    stage.renderer.tuning()[0] = [0., 1., 0., 0.];
    let green = stage.image();
    let count = |i: &image::RgbaImage| i.pixels().filter(|p| p.0 == [0, 255, 0, 255]).count();
    assert_eq!(count(&natural), 0);
    assert!(count(&green) > 20_000, "{} green pixels", count(&green));

    let broken = Style {
        name: "Broken".into(),
        ground: "fn style_ground(g:Ground)->Material { return material(g.nothing,1.,0.,g.n); }"
            .into(),
        ..Style::natural()
    };
    let error = stage
        .renderer
        .set_style(&stage.gpu, broken, &mut ())
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("Broken") && error.contains("nothing"),
        "{error}"
    );
    assert_eq!(stage.renderer.style().name, "Flat");
    assert_eq!(count(&stage.image()), count(&green));
}

#[test]
fn a_refused_look_leaves_the_whole_current_one() {
    let mut stage = Stage::new();
    let before = stage.image();
    let magenta = Style {
        name: "Magenta".into(),
        finish: "fn style_finish(uv:vec2f)->vec3f { return vec3f(1.,0.,1.); }".into(),
        ..Style::natural()
    };
    let odd = Style {
        maps: oxel_ground_render::Maps::Layers(vec![oxel_ground_render::Map {
            image: std::sync::Arc::new(image::RgbaImage::new(3, 3)),
            roots: false,
        }]),
        ..magenta.clone()
    };
    assert!(stage.renderer.set_style(&stage.gpu, odd, &mut ()).is_err());
    assert!(stage.image() == before);

    struct Refuses;
    impl oxel_ground_render::Actors for Refuses {
        fn restyle(&mut self, kit: &oxel_ground_render::Kit<'_>) -> anyhow::Result<()> {
            assert!(kit.prelude.contains("style_light"));
            anyhow::bail!("no such paint")
        }
    }
    assert!(
        stage
            .renderer
            .set_style(&stage.gpu, magenta, &mut Refuses)
            .is_err()
    );
    assert_eq!(stage.renderer.style().name, "Natural");
    assert!(stage.image() == before);
}

/// The shade in the picture lies where the sky has it for plants and wheels, and it
/// stays there when the eye goes elsewhere.
#[test]
fn clouds_shade_the_ground_that_they_hide_from_the_sun() {
    let mut stage = Stage::new();
    stage.world = Domain::new_empty(|_: [f64; 2]| Column {
        soil: [0., 0.5, 0., 0.],
        ..Default::default()
    });
    stage.world.set_weather(0., 15., false);
    let shade = Style {
        name: "Shade".into(),
        light: "fn style_light(m:Material,p:vec3f,n:vec3f,sun:f32,env:vec3f)->vec3f { return vec3f(sunlit_at(p,vec3f(0.,1.,0.))); }".into(),
        ground: "fn style_ground(g:Ground)->Material { return material(vec3f(1.),1.,0.,g.n); }".into(),
        air: "fn style_air(p:vec3f,c:vec3f)->vec3f { return c; }".into(),
        finish: "fn style_finish(uv:vec2f)->vec3f { return behind_at(uv); }".into(),
        ..Style::natural()
    };
    stage
        .renderer
        .set_style(&stage.gpu, shade, &mut ())
        .unwrap();
    let clouds = stage.world.clouds();
    let mut lit = Vec::new();
    // A whole line can lie between two cloud streets. Cross them as
    // well, keeping the original line and the same light limits.
    for i in 0..64 {
        let target = Location::new(
            f64::from(i % 16) * 500. - 4000.,
            0.5,
            6000. - f64::from(i / 16) * 4000.,
        );
        let camera = Orbit {
            target,
            yaw: 0.4,
            pitch: 1.5,
            range: 30.,
            following: false,
            align: false,
            ..Orbit::default()
        };
        let sky = Skylight {
            day: None,
            clouds: clouds.clone(),
            pace: 1.,
            blows: vec![],
            changes: None,
            habit: Default::default(),
            look: Default::default(),
            snow: 0.,
            shroud: None,
            eye: camera.eye(),
            time: 0.,
        };
        stage.renderer.follow(&stage.gpu, Some(&sky), true);
        let code = f64::from(
            stage
                .seen(&camera, SIZE, &[])
                .unwrap()
                .get_pixel(SIZE[0] / 2, SIZE[1] / 2)[1],
        ) / 255.;
        let shown = if code <= 0.04045 {
            code / 12.92
        } else {
            ((code + 0.055) / 1.055).powf(2.4)
        };
        let sun = stage.renderer.sunlit(&clouds, target);
        assert!(
            (shown - sun).abs() < 0.1,
            "{target:?}: {shown:.2} in the picture and {sun:.2}"
        );
        lit.push(sun);
    }
    assert!(
        lit.iter().any(|v| *v < 0.2) && lit.iter().any(|v| *v > 0.8),
        "{lit:?}"
    );
}

fn cloud_sky(stage: &Stage, camera: &Orbit) -> Skylight {
    let mut clouds = stage.world.clouds();
    clouds.cover = 0.25;
    clouds.base = 1000.;
    Skylight {
        day: None,
        clouds,
        pace: 1.,
        blows: vec![],
        changes: None,
        habit: Default::default(),
        look: Default::default(),
        snow: 0.,
        shroud: None,
        eye: camera.eye(),
        time: 0.,
    }
}

/// The sky seen in reflection lights a horizontal receiver with its cosine integral.
/// The red and blue gradients also check the octahedron's solid angle weights.
#[test]
fn a_cloud_lights_the_water_as_brightly_as_it_shows() {
    let mut stage = Stage::new();
    let style = Style {
        clouds: "fn style_clouds(ray:vec3f,clear:vec3f,cloud:vec4f)->vec3f {
            let east=select(0.15,-0.15,frame.settings.z>0.5);
            let side=select(ray.x,ray.z,frame.settings.z>1.5);
            return vec3f(0.9*ray.y,0.2+east*ray.x,side*side)*0.318309886;
        }"
        .into(),
        finish: "fn style_finish(uv:vec2f)->vec3f {
            let up=vec3f(0.,1.,0.);
            if uv.y<0.25 { return sky_mirrored(frame.eye.xyz,up)*3.14159265; }
            if uv.y>0.75 {
                if uv.x<0.25 { return vec3f(frame.sides[1].w); }
                let east=vec3f(1.,0.,0.);
                return vec3f(0.25)+sky_ambient(east)-sky_ambient(-east);
            }
            if uv.x<0.25 { return water_shaded(0.)/0.95; }
            if uv.x<0.5 { return sky_irradiance(frame.eye.xyz,up,up,9u); }
            if uv.x<0.75 { return sky_ambient(up); }
            sheltered=1.;
            return from_sky(frame.eye.xyz,up,up,9u);
        }"
        .into(),
        ..Style::natural()
    };
    stage
        .renderer
        .set_style(&stage.gpu, style, &mut ())
        .unwrap();
    let camera = Orbit::chase(stage.world.pose());
    let sky = cloud_sky(&stage, &camera);
    let ways = stage.ways();
    let mut sample = |weather: Option<&Skylight>, rays: bool, time: f64| {
        stage.time = time;
        stage.rays = rays;
        stage.picture.bounce = 0;
        stage.renderer.follow(&stage.gpu, weather, true);
        let frame = stage.seen(&camera, SIZE, &[]).unwrap();
        if weather.is_some() {
            let zenith = frame.get_pixel(240, 50).0;
            assert!(zenith[0] > 235 && zenith[2] < 10, "sky {zenith:?}");
        }
        (
            [60, 180, 300, 420].map(|x| frame.get_pixel(x, 135).0),
            frame.get_pixel(240, 230).0,
            frame.get_pixel(60, 230)[0] > 128,
        )
    };
    let clear = sample(None, false, 0.);
    for rays in ways.into_iter().rev() {
        let (seen, sides, _) = sample(Some(&sky), rays, 0.);
        // Integrals of y, 1 and x² against y dΩ are 2π/3, π and π/4.
        for pixel in seen {
            for (value, expected) in pixel.into_iter().zip([203, 124, 137]) {
                assert!(
                    value.abs_diff(expected) <= 3,
                    "sky light {seen:?} rays {rays}"
                );
            }
        }
        // The difference between the walls is ∫ x L dΩ = (0, 0.1, 0).
        for (value, expected) in sides.into_iter().zip([137, 160, 137]) {
            assert!(value.abs_diff(expected) <= 3, "east minus west {sides:?}");
        }
    }
    assert!(!sample(Some(&sky), false, 0.).2, "steady sky");
    let (reversed, sides, cut) = sample(Some(&sky), false, 1.);
    assert!(cut && sides[1] < 120, "new direction {sides:?}, cut {cut}");
    assert!(reversed[0][1].abs_diff(124) <= 3, "same level {reversed:?}");
    assert!(!sample(Some(&sky), false, 1.).2, "steady again");
    // Moving the blue pair from east/west to north/south keeps the level
    // and dipole fixed, but not the energy sheltered by a particular wall.
    assert!(sample(Some(&sky), false, 2.).2, "new bright walls");
    assert_eq!(
        sample(None, false, 1.),
        clear,
        "no cloud light left in a clear sky"
    );
}

/// Calm water, looked at from above, mirrors a cloud as one smooth shape. The steps of the
/// walk to it once showed as stacked slices with sharp rims. Ripples finer than a pixel
/// smear it, which once was a matter of chance and left a pattern of dots.
#[test]
fn mirrored_clouds_have_no_slices_and_no_grain() {
    let mut stage = Stage::new();
    stage.world = Domain::new_empty(|_: [f64; 2]| Column {
        soil: [0., 0.5, 0., 0.],
        ..Default::default()
    });
    stage.world.set_weather(0., 15., false);
    let clouds = stage.world.clouds();
    // Still water, water with ripples that nobody can see one by one, and water that gets
    // rougher across the picture. The last two are over the clear sky, so that only clouds
    // make a difference.
    let mirror = Style {
        name: "Mirror".into(),
        light: "fn style_light(m:Material,p:vec3f,n:vec3f,sun:f32,env:vec3f)->vec3f {
            let v=normalize(p-frame.eye.xyz);
            let ray=vec3f(v.x,-v.y,v.z);
            if frame.settings.z<0.5 { return sky_mirrored(p,ray); }
            var hidden=0.004;
            if frame.settings.z>1.5 { hidden*=smoothstep(-100.,100.,p.x); }
            return 0.15*sky_on_water(p,ray,hidden,1.)/max(sky_between(ray),vec3f(1e-3));
        }"
        .into(),
        ground: "fn style_ground(g:Ground)->Material { return material(vec3f(1.),1.,0.,g.n); }"
            .into(),
        air: "fn style_air(p:vec3f,c:vec3f)->vec3f { return c; }".into(),
        finish: "fn style_finish(uv:vec2f)->vec3f { return behind_at(uv); }".into(),
        ..Style::natural()
    };
    stage
        .renderer
        .set_style(&stage.gpu, mirror, &mut ())
        .unwrap();
    let mut looks = |water: f64, pitch: f64| {
        [0.4, 2.5, 4.6].map(|yaw| {
            let camera = Orbit {
                target: Location::new(0., 0.5, 0.),
                yaw,
                pitch,
                range: 300.,
                following: false,
                align: false,
                ..Orbit::default()
            };
            let sky = Skylight {
                day: None,
                clouds: clouds.clone(),
                pace: 1.,
                blows: vec![],
                changes: None,
                habit: Default::default(),
                look: Default::default(),
                snow: 0.,
                shroud: None,
                eye: camera.eye(),
                time: 0.,
            };
            stage.time = water;
            stage.renderer.follow(&stage.gpu, Some(&sky), true);
            stage.seen(&camera, SIZE, &[]).unwrap()
        })
    };
    // Share of all steps from one pixel to the next that `counts`, given the step before, the
    // step itself and the one after, and the brightest pixel over the darkest. From a row on.
    let share = |images: &[image::RgbaImage], top: u32, counts: fn([i32; 3]) -> bool| {
        let (mut found, mut all, mut least, mut most) = (0, 0, 255, 0);
        for image in images {
            let red = |x: u32, y: u32| i32::from(image.get_pixel(x, y)[0]);
            for (x, y) in (2..SIZE[0] - 2).flat_map(|x| (top..SIZE[1] - 2).map(move |y| (x, y))) {
                (least, most) = (least.min(red(x, y)), most.max(red(x, y)));
                for (right, down) in [(1, 0), (0, 1)] {
                    let at = |k: u32| red(x + right * k - right, y + down * k - down);
                    found += u32::from(counts([at(1) - at(0), at(2) - at(1), at(3) - at(2)]));
                    all += 1;
                }
            }
        }
        (f64::from(found) / f64::from(all), f64::from(most - least))
    };
    let rim = |[before, step, after]: [i32; 3]| step.abs() > 3 * before.abs().max(after.abs()) + 4;
    // Up and down again, or down and up, by more than the last digit does.
    let dot = |[before, step, _]: [i32; 3]| before * step < 0 && before.abs().min(step.abs()) > 2;
    let (rims, contrast) = share(&looks(0., 0.8), 2, rim);
    assert!(contrast > 60., "no cloud: {contrast}");
    // The edges of the clouds themselves are 5e-4, as a walk in steps of 12 m has it.
    assert!(rims < 1.5e-3, "{rims:.1e} of the picture are rims");
    for (water, pitch, top) in [(1., 0.8, 2), (1., 0.15, SIZE[1] / 2), (2., 0.8, 2)] {
        // Over the horizon are the clouds themselves.
        let rough = looks(water, pitch);
        let (rims, contrast) = share(&rough, top, rim);
        let (grain, _) = share(&rough, top, dot);
        assert!(contrast > 40., "no cloud in rough water: {contrast}");
        // The creases between the cells of the clouds are 6e-4 of the picture. When dice
        // smeared it, 4e-1 were dots and 3e-2 rims.
        assert!(rims < 3e-3, "{rims:.1e} of the smeared picture are rims");
        assert!(grain < 5e-3, "{grain:.1e} of the smeared picture are grain");
    }
}

/// Haze on the way to a cloud never overflows at high altitude, which made the planet black at
/// 250 km.
#[test]
fn clouds_are_a_number_from_orbit() {
    let mut stage = Stage::new();
    let style = Style {
        name: "Orbit clouds".into(),
        finish: "fn no_number(v:vec3f)->bool {
            let bits=bitcast<vec3u>(v)&vec3u(0x7f800000u);
            return any(bits==vec3u(0x7f800000u));
        }
        fn style_finish(uv:vec2f)->vec3f {
            let up=3.14159265*(uv.x-0.5);
            let ray=vec3f(cos(up),sin(up),0.);
            let far=pow(10.,2.+4.5*uv.y);
            // Moving the same bank from one pass to the other leaves
            // the light through it unchanged, even at a thin edge.
            let cut=bank_cut(fract(17.*uv.y));
            let near=uv.x*uv.y*cut;
            let both=near+(1.-near)*bank_remainder(uv.x,uv.y,cut)*cut;
            if !(abs(both-uv.x*cut)<1e-5) { return vec3f(1.,0.,1.); }
            let clear=deck_clear(frame.globe.y,ray,far);
            if no_number(clear) { return vec3f(1.,0.,0.); }
            if any(clear<vec3f(0.)) || any(clear>vec3f(1.)) { return vec3f(0.,0.,1.); }
            return vec3f(0.,1.,0.);
        }"
        .into(),
        ..Style::natural()
    };
    let (gpu, skin) = (stage.gpu.clone(), std::sync::Arc::new(Ball));
    stage.renderer.set_style(&gpu, style, &mut ()).unwrap();
    for over in [0., 2e3, 2e4, 1e5, 2.5e5, 4e5, 1e6, 6e6] {
        stage.above = Some((skin.clone(), over));
        let image = stage.image();
        let good = image
            .pixels()
            .filter(|p| p.0[0] < 2 && p.0[1] > 253 && p.0[2] < 2)
            .count();
        assert_eq!(good, image.pixels().len(), "from {over} m");
    }
}

/// Outer cloud rims must not be darkened as recessed creases, and sub-pixel bank
/// octaves must fade out before aliasing into stippled dots at half resolution.
#[test]
fn cloud_rims_stay_bright_and_band_limited() {
    let mut stage = Stage::new();
    let style = Style {
        name: "Cloud rims".into(),
        finish: "fn style_finish(uv:vec2f)->vec3f {
            let rim=billows_recess(0.44*uv.x,uv.y,2000.);
            if rim>1e-5 { return vec3f(1.,0.,0.); }
            let crease=billows_recess(0.9,0.1,2000.);
            if crease<0.7 { return vec3f(1.,0.5,0.); }
            let far=billows_recess(0.9,0.1,BILLOWS_WIDE);
            if far>1e-5 { return vec3f(1.,0.,1.); }
            let pixel=20.+200.*uv.y;
            let aliased=bank_octave_weight(2.0*pixel*uv.x,pixel);
            if aliased>1e-5 { return vec3f(0.,0.,1.); }
            let resolved=bank_octave_weight(5.0*pixel+100.*uv.x,pixel);
            if resolved<0.999 { return vec3f(0.,1.,1.); }
            return vec3f(0.,1.,0.);
        }"
        .into(),
        ..Style::natural()
    };
    let gpu = stage.gpu.clone();
    stage.renderer.set_style(&gpu, style, &mut ()).unwrap();
    let sky = Skylight {
        day: None,
        clouds: stage.world.clouds(),
        pace: 1.,
        blows: vec![],
        changes: None,
        habit: Default::default(),
        look: Default::default(),
        snow: 0.,
        shroud: None,
        eye: Location::ZERO,
        time: 0.,
    };
    stage.renderer.follow(&gpu, Some(&sky), true);
    let image = stage.image();
    let good = image
        .pixels()
        .filter(|p| p.0[0] < 2 && p.0[1] > 253 && p.0[2] < 2)
        .count();
    assert_eq!(good, image.pixels().len(), "rim or band-limit check failed");
}

/// Dense smoke and dust plumes must break up into turbulent clefts and lobes
/// along their outer rim instead of presenting a smooth capsule or ball, while
/// staying strictly inside their 2.5*wide bounding sphere.
#[test]
fn smoke_and_dust_edges_break_up_into_turbulent_billows() {
    use oxel_ground::sky::billows::{Cargo, bricks::Changes};
    let mut stage = Stage::new();
    let style = Style {
        name: "Smoke and dust billows".into(),
        finish: "fn style_finish(uv:vec2f)->vec3f {
            let a=frame.trail_puffs[0];
            let has=frame.trail_puffs[1];
            if a.w<=0. || abs(has.w)<=1e-6 { return vec3f(0.,0.,1.); }
            let ang=6.2831853*uv.x;
            let dy=(uv.y-0.5)*1.4*a.w;
            let rad=sqrt(max(0.,1.55*1.55*a.w*a.w-dy*dy));
            let p=a.xyz+vec3f(cos(ang)*rad,dy,sin(ang)*rad);
            let hit=trail_at(1u,p,1.);
            let miss=trail_at(1u,a.xyz+vec3f(2.6*a.w,0.,0.),1.);
            let leak=select(0.,1.,miss.haze.x>1e-6 || miss.haze.y>1e-6);
            let dens=select(hit.haze.x,hit.haze.y,has.w<0.);
            return vec3f(
                saturate(3.0*dens/max(abs(has.w),1e-4)),
                saturate(hit.shade*0.15),
                leak
            );
        }"
        .into(),
        ..Style::natural()
    };
    let gpu = stage.gpu.clone();
    stage.renderer.set_style(&gpu, style, &mut ()).unwrap();
    for (name, cargo, force, heat) in [
        ("smoke", Cargo::Smoke(0.5), [0.; 3], 2e6),
        ("dust", Cargo::Dust(40.), [0., 2e4, 0.], 0.),
    ] {
        let clouds = stage.world.clouds();
        let mut local = Changes::new(clouds.pattern.age() - 1.);
        let source = clouds.blow(Location::new(0., 60., 0.), force, 5., [heat, 0.]);
        local.stir(
            &clouds,
            &Default::default(),
            1.,
            std::iter::once((source, cargo)),
        );
        let sky = Skylight {
            day: None,
            clouds,
            pace: 1.,
            blows: vec![],
            changes: Some(std::sync::Arc::new(local)),
            habit: Default::default(),
            look: Default::default(),
            snow: 0.,
            shroud: None,
            eye: Location::ZERO,
            time: 0.,
        };
        stage.renderer.follow(&gpu, Some(&sky), true);
        let image = stage.image();
        let total = image.pixels().len();
        let leaks = image.pixels().filter(|p| p.0[2] > 0).count();
        let clefts = image.pixels().filter(|p| p.0[0] == 0).count();
        let lobes = image.pixels().filter(|p| p.0[0] > 80).count();
        let (mut g_min, mut g_max) = (255u8, 0u8);
        for p in image.pixels() {
            if p.0[0] > 0 {
                g_min = g_min.min(p.0[1]);
                g_max = g_max.max(p.0[1]);
            }
        }
        assert_eq!(leaks, 0, "{name} leaked outside 2.5*wide bounding ball");
        assert!(
            clefts * 20 >= total && lobes * 20 >= total,
            "{name} rim did not break into clefts ({clefts}/{total}) and lobes ({lobes}/{total})"
        );
        assert!(
            g_max.saturating_sub(g_min) > 20,
            "{name} billow self-shadowing relief too flat: {g_min}..{g_max}"
        );
    }
}

#[test]
fn a_cloud_shows_before_water_and_not_behind_it() {
    // Haze ended at the bed and shone through whatever water lay before it.
    let mut stage = Stage::new();
    let pool = |_: [f64; 2]| Column {
        soil: [0., 0.3, 0., 0.],
        water_level: Some(1.3),
        ..Default::default()
    };
    stage.world = Domain::new_box(pool, [[-6., -6.], [6., 6.]]);
    // Without any light, so that shadows change nothing.
    let flat = Style {
        name: "Black dust and white water".into(),
        light: "fn style_light(m:Material,p:vec3f,n:vec3f,sun:f32,env:vec3f)->vec3f { return m.albedo; }".into(),
        ground: "fn style_ground(g:Ground)->Material { return material(vec3f(0.5),1.,0.,g.n); }".into(),
        water: "fn style_water(w:Water)->vec3f { return vec3f(1.); }".into(),
        air: "fn style_air(p:vec3f,c:vec3f)->vec3f { return c; }".into(),
        grain: "fn style_grain(albedo:vec3f,light:vec3f)->vec3f { return vec3f(0.); }".into(),
        finish: "fn style_finish(uv:vec2f)->vec3f { return behind_at(uv); }".into(),
        ..Style::natural()
    };
    stage.renderer.set_style(&stage.gpu, flat, &mut ()).unwrap();
    let camera = Orbit {
        target: Location::new(0., 1.3, 0.),
        yaw: 0.4,
        pitch: 0.9,
        range: 5.,
        following: false,
        align: false,
        ..Orbit::default()
    };
    let cloud = |height: f64| Particle {
        position: Location::new(0., height, 0.),
        radius: 0.02,
        drop_diameter: 1e-5,
        scatter: 0.12,
        mineral_area: [0., 0., 1., 0.],
        haze: true,
        ..Default::default()
    };
    let clear = stage.seen(&camera, SIZE, &[]).unwrap();
    let mut change = |height| {
        let image = stage.seen(&camera, SIZE, &[cloud(height)]).unwrap();
        let gaps = image
            .as_raw()
            .iter()
            .zip(clear.as_raw())
            .map(|(a, b)| a.abs_diff(*b));
        gaps.max().unwrap()
    };
    let (under, over) = (change(0.75), change(1.9));
    assert!(
        under <= 1 && over > 30,
        "{under} from below the surface, {over} from above"
    );
}

/// Everything is white but the dust, and nothing lights or tints anything.
fn black_dust_on_white() -> Style {
    Style {
        name: "Black dust on white".into(),
        light: "fn style_light(m:Material,p:vec3f,n:vec3f,sun:f32,env:vec3f)->vec3f { return vec3f(1.); }".into(),
        ground: "fn style_ground(g:Ground)->Material { return material(vec3f(1.),1.,0.,g.n); }".into(),
        sky: "fn style_sky(ray:vec3f)->vec3f { return vec3f(1.); }".into(),
        air: "fn style_air(p:vec3f,c:vec3f)->vec3f { return c; }".into(),
        grain: "fn style_grain(albedo:vec3f,light:vec3f)->vec3f { return vec3f(0.); }".into(),
        spray: "fn style_spray(tint:vec3f,light:vec3f)->vec3f { return vec3f(1.); }".into(),
        finish: "fn style_finish(uv:vec2f)->vec3f { return behind_at(uv); }".into(),
        ..Style::natural()
    }
}
/// A cloud a share of the way from the eye to its target, with an optical depth
/// of `through` along the line that joins them.
fn cloud(camera: &Orbit, way: f64, through: f64) -> Particle {
    let gap = camera.target.relative_to(camera.eye()).map(|x| way * x);
    let (sigma, width) = (1_f64, 1e-5);
    let area = through * 2. * PI * sigma * sigma;
    Particle {
        position: camera.eye().translated(gap),
        radius: (area * width / 1.5 * 0.75 / PI).cbrt() as f32,
        drop_diameter: width as f32,
        scatter: sigma as f32,
        haze: true,
        ..Default::default()
    }
}

#[test]
fn haze_sees_the_same_cloud_as_the_ground() {
    let mut stage = Stage::new();
    let style = Style {
        clouds: "fn style_clouds(ray:vec3f, clear:vec3f, cloud:vec4f)->vec3f {
            return select(clear,vec3f(0.,0.,1.),ray.y>0.);
        }".into(),
        light: "fn style_light(m:Material,p:vec3f,n:vec3f,sun:f32,env:vec3f)->vec3f { return vec3f(0.); }".into(),
        grain: "fn style_grain(albedo:vec3f, light:vec3f)->vec3f { return light; }".into(),
        ..black_dust_on_white()
    };
    stage.renderer.set_sun(
        &stage.gpu,
        Sun {
            elevation: -12.,
            azimuth: 45.,
        },
    );
    stage
        .renderer
        .set_style(&stage.gpu, style, &mut ())
        .unwrap();
    let camera = Orbit::chase(stage.world.pose());
    let sky = cloud_sky(&stage, &camera);
    stage.renderer.follow(&stage.gpu, Some(&sky), true);
    let seen = stage
        .seen(&camera, SIZE, &[cloud(&camera, 0.55, 1.)])
        .unwrap();
    let [r, g, b, _] = seen.get_pixel(240, 135).0;
    assert!(b > 100 && r < 25 && g < 25, "light in haze {r} {g} {b}");
}

#[test]
fn haze_hides_as_much_as_its_specks_cover() {
    // It used to count every metre of depth as 22, one over the near plane.
    let mut stage = Stage::new();
    stage
        .renderer
        .set_style(&stage.gpu, black_dust_on_white(), &mut ())
        .unwrap();
    let camera = Orbit::chase(stage.world.pose());
    for through in [0.3, 1.] {
        let image = stage.shown(SIZE, &[cloud(&camera, 0.55, through)]).unwrap();
        let [x, y] = SIZE.map(|n| n / 2);
        let middle = (x - 40..x + 40).flat_map(|x| (y - 25..y + 25).map(move |y| [x, y]));
        // The image is encoded for a display, sRGB.
        let passes = middle.map(|[x, y]| {
            let v = f64::from(image.get_pixel(x, y)[1]) / 255.;
            ((v + 0.055) / 1.055).powf(2.4)
        });
        let depth = -(passes.sum::<f64>() / 4000.).ln();
        // Billows and the slope of the cloud across the patch take some off.
        assert!(
            (0.6..1.3).contains(&(depth / through)),
            "{depth:.2} of {through}"
        );
    }
}

#[test]
fn haze_lies_once_over_stones_and_drops() {
    let mut stage = Stage::new();
    stage
        .renderer
        .set_style(&stage.gpu, black_dust_on_white(), &mut ())
        .unwrap();
    let camera = Orbit::chase(stage.world.pose());
    let haze = cloud(&camera, 0.4, 1.);
    let clear = stage.shown(SIZE, &[]).unwrap();
    let bare = stage.shown(SIZE, &[haze]).unwrap();
    let (stone, drop) = (0.25_f32, 0.1);
    let stone = Particle {
        solid_radius: stone,
        solid_count: 1.,
        radius: stone,
        ..Default::default()
    };
    let drop = Particle {
        water: true,
        radius: drop,
        drop_diameter: 2. * drop,
        ..Default::default()
    };
    for piece in [stone, drop] {
        // White on white, so that only haze could tell it from what is behind.
        let piece = Particle {
            position: camera.target,
            ..piece
        };
        let image = stage.shown(SIZE, &[haze, piece]).unwrap();
        let [x, y] = SIZE.map(|n| n / 2);
        let off = (x - 5..x + 5)
            .flat_map(|x| (y - 5..y + 5).map(move |y| (x, y)))
            .map(|(x, y)| bare.get_pixel(x, y)[1].abs_diff(image.get_pixel(x, y)[1]));
        let off = off.max().unwrap();
        let [white, dark] = [&clear, &bare].map(|image| image.get_pixel(x, y)[1]);
        assert!(
            dark + 25 < white && off < 12,
            "{off} levels off {dark}, {white} without haze, water {}",
            piece.water
        );
    }
}

#[test]
fn a_window_without_area_draws_nothing_and_recovers() {
    let mut stage = Stage::new();
    let before = stage.image();
    for size in [[0, 0], [0, 200], [300, 0]] {
        assert!(stage.sized(size).is_none());
    }
    assert!(stage.image() == before);
}

#[test]
fn another_world_replaces_ground_and_prints_without_being_asked() {
    let mut stage = Stage::new();
    let drive = |world: &mut Domain, throttle| {
        for _ in 0..60 {
            world.step(
                1. / 60.,
                Controls {
                    throttle,
                    ..Default::default()
                },
            );
        }
    };
    // The same number of steps gives both worlds the same revisions.
    let mut other = open(Scenario::ProvingGround, 7);
    drive(&mut stage.world, 0.8);
    drive(&mut other, 0.5);
    stage.image();
    std::mem::swap(&mut stage.world, &mut other);
    let carried = stage.image();
    stage.renderer.reset();
    assert!(stage.image() == carried);
}

/// Shows how strongly the ground is marked and nothing else.
fn marks() -> Style {
    Style {
        name: "Marks".into(),
        light: "fn style_light(m:Material,p:vec3f,n:vec3f,sun:f32,env:vec3f)->vec3f { return m.albedo; }".into(),
        ground: "fn style_ground(g:Ground)->Material {
            return material(vec3f(0.,step(0.2,print_at(g).y),0.),1.,0.,g.n); }"
            .into(),
        air: "fn style_air(p:vec3f,c:vec3f)->vec3f { return c; }".into(),
        finish: "fn style_finish(uv:vec2f)->vec3f { return behind_at(uv); }".into(),
        ..Style::natural()
    }
}

#[test]
fn prints_reach_the_image_behind_a_driven_truck() {
    let mut stage = Stage::new();
    stage
        .renderer
        .set_style(&stage.gpu, marks(), &mut ())
        .unwrap();
    let count = |i: &image::RgbaImage| i.pixels().filter(|p| p[1] > 200 && p[0] == 0).count();
    let before = count(&stage.image());
    // Gently: a wheel that slips smears what its blocks have pressed in.
    for _ in 0..180 {
        stage.world.step(
            1. / 60.,
            Controls {
                throttle: 0.15,
                ..Default::default()
            },
        );
    }
    let after = count(&stage.image());
    assert!(after > before + 300, "{before} then {after} marked pixels");
}

#[test]
fn tracks_go_on_where_their_lugs_are_too_far_to_see() {
    let mut stage = Stage::new();
    stage
        .renderer
        .set_style(&stage.gpu, marks(), &mut ())
        .unwrap();
    let start = stage.world.pose().position;
    for _ in 0..240 {
        stage.world.step(
            1. / 60.,
            Controls {
                throttle: 0.6,
                ..Default::default()
            },
        );
    }
    // All of the track is 20 m or more to one side of where the camera looks.
    let [x, _, z] = stage.world.pose().position.relative_to(start);
    let way = x.hypot(z);
    let target = start.translated([0.5 * x - 21. * z / way, 0., 0.5 * z + 21. * x / way]);
    let mut camera = Orbit {
        target,
        pitch: 0.35,
        range: 5.,
        ..Orbit::chase(stage.world.pose())
    };
    camera.target.local[1] = stage.world.sample(target).height;
    // Look all around, twice, since prints come to the card a few at a time.
    let marked = (0..16).filter_map(|k| {
        let image = stage.seen(
            &Orbit {
                yaw: PI / 4. * f64::from(k),
                ..camera
            },
            SIZE,
            &[],
        )?;
        Some(image.pixels().filter(|p| p[1] > 200 && p[0] == 0).count())
    });
    let marked = marked.max().unwrap();
    assert!(
        way > 10. && marked > 30,
        "{marked} marked pixels after {way:.0} m"
    );
}

/// The floor of any print was as dark as that of a hole, so that a plate of half a metre pressed
/// 1 cm into snow lay there as a black square. It sees all of the sky but for its walls.
#[test]
fn a_wide_print_is_as_bright_as_the_snow_beside_it() {
    use oxel_ground::{Contact, Ground, Underside};
    let mut stage = Stage::new();
    // What the sky alone sends there.
    let dull = Style {
        name: "Dull".into(),
        light: "fn style_light(m:Material,p:vec3f,n:vec3f,sun:f32,env:vec3f)->vec3f {
            return m.albedo*env; }"
            .into(),
        ..Style::natural()
    };
    stage.renderer.set_style(&stage.gpu, dull, &mut ()).unwrap();
    let snow = Column {
        snow_depth: 0.3,
        snow_density: 500.,
        soil: [0., 0.5, 0., 0.],
        ..Column::default()
    };
    // How bright the middle of a print is over the snow far beside it.
    let mut floor = |wide: f64, deep: f64| {
        stage.world = Domain::new_empty(move |_: [f64; 2]| snow);
        let block = Underside::block(wide, wide);
        stage.world.step_with(
            1. / 60.,
            Location::ZERO,
            |ground: &mut dyn Ground, origin, dt| {
                let [x, _, z] = Location::ZERO.relative_to(origin);
                let contact = Contact {
                    wheel: Some(4),
                    point: [x, ground.height(x, z) - deep, z],
                    normal: [0., 1., 0.],
                    forward: [0., 0., 1.],
                    impulse: [0., -100. * dt, 0.],
                    normal_load: 100.,
                    pressure: 100. / (wide * wide),
                    length: wide,
                    width: wide,
                    dt,
                    ..Contact::default()
                };
                ground.apply_shape(contact, &block);
            },
        );
        stage.world.step_empty(1. / 60., Location::ZERO);
        let relief = stage.world.imprints().relief(Location::ZERO);
        assert!(
            relief < -0.7 * deep,
            "a print of {relief} m instead of {deep} m"
        );
        let mut bright = |x: f64| {
            let camera = Orbit {
                target: Location::new(x, stage.world.sample(Location::new(x, 0., 0.)).height, 0.),
                yaw: 0.,
                pitch: 1.5,
                range: 1.5,
                following: false,
                align: false,
                glance: 0.,
                ..Orbit::default()
            };
            // Prints come to the card a few at a time.
            stage.seen(&camera, SIZE, &[]);
            let image = stage.seen(&camera, SIZE, &[]).unwrap();
            let [w, h] = SIZE;
            let middle =
                (h / 2 - 4..h / 2 + 4).flat_map(|y| (w / 2 - 4..w / 2 + 4).map(move |x| (x, y)));
            middle
                .map(|(x, y)| linear(image.get_pixel(x, y)[1]))
                .sum::<f64>()
        };
        bright(0.) / bright(3.)
    };
    let wide = floor(0.6, 0.01);
    let narrow = floor(0.1, 0.08);
    println!("a wide floor {wide:.2}, a narrow one {narrow:.2} as bright as the snow");
    // What was pressed is a little darker by itself.
    assert!(
        wide > 0.85,
        "the floor of a wide print is {wide:.2} as bright"
    );
    assert!(
        narrow < 0.8 * wide,
        "no walls shade a narrow hole: {narrow:.2}"
    );
}

/// The shape of a print went out 13 m from the focus, and its dark band went on alone.
#[test]
fn a_print_keeps_its_relief_for_thirty_metres() {
    use oxel_ground::{Contact, Ground, Underside};
    let mut stage = Stage::new();
    let depths = Style {
        name: "Depths".into(),
        ground: "fn style_ground(g:Ground)->Material {
            return material(vec3f(0.,clamp(-30.*print_at(g).x,0.,1.),0.),1.,0.,g.n); }"
            .into(),
        ..marks()
    };
    stage
        .renderer
        .set_style(&stage.gpu, depths, &mut ())
        .unwrap();
    let dirt = Column {
        soil: [0., 0., 0.5, 0.],
        moisture: 0.2,
        ..Column::default()
    };
    stage.world = Domain::new_empty(move |_: [f64; 2]| dirt);
    let block = Underside::block(0.4, 0.25);
    stage.world.step_with(
        1. / 60.,
        Location::ZERO,
        |ground: &mut dyn Ground, origin, dt| {
            let [x, _, z] = Location::ZERO.relative_to(origin);
            let contact = Contact {
                wheel: Some(4),
                point: [x, ground.height(x, z) - 0.02, z],
                normal: [0., 1., 0.],
                forward: [0.6, 0., 0.8],
                impulse: [0., -800. * dt, 0.],
                normal_load: 800.,
                pressure: 8000.,
                length: 0.4,
                width: 0.25,
                dt,
                ..Contact::default()
            };
            ground.apply_shape(contact, &block);
        },
    );
    stage.world.step_empty(1. / 60., Location::ZERO);
    let camera = Orbit {
        target: Location::ZERO,
        yaw: 0.,
        pitch: 1.5,
        range: 1.5,
        following: false,
        align: false,
        ..Orbit::default()
    };
    let mut shaped = |distance: f64, away: f64| {
        stage.picture.ground.prints.distance = distance;
        stage.observer = Some(Location::new(0.6 * away, 0., 0.8 * away));
        // Prints come to the card a few at a time.
        stage.seen(&camera, SIZE, &[]);
        let image = stage.seen(&camera, SIZE, &[]).unwrap();
        image.pixels().map(|p| linear(p[1])).sum::<f64>()
    };
    let usual = oxel_ground_render::Picture::default()
        .ground
        .prints
        .distance;
    let mut seen = |away: f64| shaped(usual, away);
    // The display adds some noise to black.
    let black = seen(60.);
    let near = seen(0.) - black;
    // Metre by metre where one map hands over to the next.
    let places = [0, 6, 12, 13, 14, 15, 16, 17, 25, 30, 31, 32, 33, 34, 35, 40];
    let all = places.map(|m| (m, (seen(f64::from(m)) - black) / near));
    println!("metres away and relief left: {all:.2?}");
    assert!(near > 1000., "{near} is no print to speak of");
    for (m, left) in all {
        assert!(
            m > 30 || (0.9..1.1).contains(&left),
            "{left:.2} of a print is left after {m} m"
        );
        assert!(m < 35 || left < 0.01, "{left:.2} of a print shows at {m} m");
    }
    for [(a, before), (b, after)] in all.windows(2).map(|w| [w[0], w[1]]) {
        assert!(
            b > a + 1 || (after - before).abs() < 0.45,
            "it jumps from {before:.2} to {after:.2} at {b} m"
        );
    }
    // A player can have it shorter. This is as short as it gets, and something between.
    for (distance, whole, gone) in [(2., 1.9, 2.5), (20., 19.5, 24.)] {
        let [whole, gone] = [whole, gone].map(|m| (shaped(distance, m) - black) / near);
        assert!(
            (0.9..1.1).contains(&whole) && gone < 0.01,
            "{whole:.2} and {gone:.2} of a print around {distance} m"
        );
    }
}

#[test]
fn waves_and_foam_show_on_the_water_and_leave_the_land_alone() {
    use oxel_ground::{
        Column, Location, foam,
        swell::{self, Waves},
    };
    use oxel_ground_render::{WAKE_SIDE, Wake};
    let mut stage = Stage::new();
    // Water on the left of the picture, a beach on the right.
    let world = Domain::new_empty(|[x, _]: [f64; 2]| Column {
        height: if x > 0. { -1.5 } else { 0.4 },
        soil: [0., 0.5, 0., 0.],
        water_level: Some(0.),
        ..Column::default()
    });
    let target = Location::ZERO;
    let camera = Orbit {
        target,
        yaw: 0.,
        pitch: 0.6,
        range: 20.,
        following: false,
        align: false,
        ..Orbit::default()
    };
    world.mesh(target, 1800., 2, &mut stage.mesh);
    let lens = camera.lens(stage.mesh.anchor, SIZE, f64::MIN);
    let height = |i: usize| 0.2 * ((i % WAKE_SIDE) as f32 * 0.4).sin();
    let cells: Vec<f32> = (0..WAKE_SIDE * WAKE_SIDE).map(height).collect();
    let mut draw = |wakes: &[Wake<'_>], foam: &[foam::Shown], swell: Option<&swell::Picture>| {
        let target = offscreen(&stage.gpu.device, SIZE);
        let mut commands = stage.gpu.device.create_command_encoder(&Default::default());
        let scene = Scene {
            mesh: &stage.mesh,
            particles: &[],
            imprints: None,
            foam,
            swell,
            wakes,
            churns: &[],
            flames: &[],
            globe: None,
            lens: &lens,
            settings: Settings::default(),
        };
        let view = target.create_view(&Default::default());
        stage
            .renderer
            .draw(&stage.gpu, &mut commands, &view, scene, &mut ());
        stage.gpu.queue.submit([commands.finish()]);
        stage.gpu.screenshot(&target).unwrap()
    };
    let calm = draw(&[], &[], None);
    let at = Location::new(-32., 0., -32.);
    let rough = draw(
        &[Wake {
            at,
            cell: 0.5,
            drift: [0.; 2],
            cells: &cells,
            stamp: 1,
        }],
        &[],
        None,
    );
    // Three layers of bubbles on all of it, also over the land.
    let mut lies = foam::Foam::default();
    let area = std::f64::consts::PI * 30f64.powi(2);
    lies.add(
        target,
        target,
        30.,
        oxel_ground::systems::Froth {
            foam: 3. * area,
            ..Default::default()
        },
    );
    let white = draw(&[], &lies.shown().collect::<Vec<_>>(), None);
    // The same waves on their own way.
    let (mut runs, mut swell) = (swell::Swell::default(), swell::Picture::default());
    let waves: Vec<[f32; 2]> = cells.iter().map(|h| [*h, 0.]).collect();
    runs.give(&swell::Gift {
        chart: 0,
        corner: [-64; 2],
        size: [WAKE_SIDE; 2],
        cells: &waves,
    });
    swell.take(&runs);
    let alone = draw(&[], &[], Some(&swell));
    // Looking along +Z, +X lies on the left.
    let changed = |rough: &image::RgbaImage, by: u8, from: u32, to: u32| {
        let near = (from..to).flat_map(|x| (SIZE[1] / 2..SIZE[1]).map(move |y| (x, y)));
        let differs = |&(x, y): &(u32, u32)| {
            (0..3).any(|k| calm.get_pixel(x, y)[k].abs_diff(rough.get_pixel(x, y)[k]) > by)
        };
        near.clone().filter(differs).count() as f64 / near.count() as f64
    };
    // Waves turn the mirror, which is dim at this angle.
    for (name, image, by) in [
        ("a wake", &rough, 3),
        ("waves", &alone, 3),
        ("foam", &white, 40),
    ] {
        let [water, land] = [changed(image, by, 20, 180), changed(image, by, 300, 460)];
        println!("{name}: {water:.3} of the water and {land:.3} of the land changed");
        assert!(
            water > 0.6 && land < 0.01,
            "{name}: {water} of the water and {land} of the land changed"
        );
    }
}

fn greens(i: &image::RgbaImage) -> usize {
    let green = |p: &&image::Rgba<u8>| i32::from(p.0[1]) > 40 + i32::from(p.0[0].max(p.0[2]));
    i.pixels().filter(green).count()
}

/// A boot in snow is seen down to the floor of its print. Below that, and beside
/// the print, the snow hides it.
#[test]
fn what_stands_in_a_deep_print_is_seen() {
    use oxel_ground::{Contact, Ground, Underside};
    let mut stage = Stage::new();
    let snow = Column {
        snow_depth: 0.4,
        snow_density: 100.,
        soil: [0., 0.5, 0., 0.],
        ..Column::default()
    };
    stage.world = Domain::new_empty(move |_: [f64; 2]| snow);
    // As long and as wide as a boot, which is narrower than a cell.
    let ([length, width], load, middle) = ([0.28, 0.1], 800., Location::ZERO);
    let block = Underside::block(length, width);
    for _ in 0..60 {
        stage
            .world
            .step_with(1. / 60., middle, |ground: &mut dyn Ground, origin, dt| {
                let [x, _, z] = middle.relative_to(origin);
                let pressure = load / (length * width);
                let contact = Contact {
                    wheel: Some(4),
                    point: [x, ground.loaded(x, z, pressure, width), z],
                    normal: [0., 1., 0.],
                    forward: [0., 0., 1.],
                    impulse: [0., -load * dt, 0.],
                    normal_load: load,
                    pressure,
                    length,
                    width,
                    dt,
                    ..Contact::default()
                };
                ground.apply_shape(contact, &block);
            });
    }
    let deep = stage.world.imprints().relief(middle);
    assert!(deep < -0.06, "a print of {deep} m is none to look into");
    // What lies in it is smaller than the print, and level.
    let corner = |x: f32, z: f32| SolidVertex {
        position: [0.3 * x, 0., z],
        normal: [0., 1., 0.],
        colour: [0., 1., 0.],
        rough: 1.,
        glow: 4.,
        ..Default::default()
    };
    let square = [
        corner(-0.1, -0.1),
        corner(0.1, -0.1),
        corner(0.1, 0.1),
        corner(-0.1, 0.1),
    ];
    let mut solids = Solids::default();
    let shape = solids.shape(&stage.gpu, &square, &[0, 1, 2, 0, 2, 3]);
    solids.restyle(&stage.renderer.kit(&stage.gpu)).unwrap();
    let mut greens = |x: f64, height: f64, pitch: f64| {
        // The triangles show the mean of a cell, and the print what is left to its floor.
        let target = Location::new(x, stage.world.sample(Location::new(x, 0., 0.)).height, 0.);
        let camera = Orbit {
            target,
            yaw: 0.,
            pitch,
            range: 1.2,
            following: false,
            align: false,
            ..Orbit::default()
        };
        solids.show([Part {
            key: 1,
            shape,
            at: target.translated([0., height, 0.]),
            turn: [0., 0., 0., 1.],
        }]);
        greens(&stage.among(&camera, SIZE, &[], &mut solids).unwrap())
    };
    for pitch in [1., 1.3] {
        let above = greens(0., 0.02, pitch);
        assert!(above > 300, "{above} green pixels of a square on the snow");
        let inside = greens(0., 0.5 * deep, pitch);
        assert!(
            inside * 3 > above * 2,
            "{inside} of {above} green pixels in the print"
        );
        let below = greens(0., deep - 0.05, pitch);
        assert!(
            below < above / 50,
            "{below} of {above} green pixels through the floor of the print"
        );
        let beside = greens(1., 0.5 * deep, pitch);
        assert_eq!(
            beside, 0,
            "green pixels through snow that nobody has pressed"
        );
    }
}

/// A board over a beach that goes down into a lake, under a low sun. Below the
/// surface its shadow used to go on as if there were no water.
#[test]
fn a_shadow_bends_where_it_meets_the_water() {
    let mut stage = Stage::new();
    stage.world = Domain::new_empty(|[_, z]: [f64; 2]| Column {
        height: (0.25 * z).clamp(-1., 0.3),
        soil: [0., 0.5, 0., 0.],
        water_level: Some(0.),
        ..Column::default()
    });
    // It hangs so high over the water, is that wide and lies along Z. The sun stands
    // over +X.
    let (high, half, elevation) = (0.5, 0.5, 20_f64);
    stage.renderer.set_sun(
        &stage.gpu,
        Sun {
            azimuth: 90.,
            elevation: elevation as f32,
        },
    );
    let (up, flat) = elevation.to_radians().sin_cos();
    let below = flat / 1.333;
    let slants = [flat / up, below / (1. - below * below).sqrt()];
    // Green and yellow is shade where it has to be, under water and over it. Red is
    // shade and blue is light in a wrong place.
    let style = Style {
        name: "Shade".into(),
        light: "fn style_light(m:Material,p:vec3f,n:vec3f,sun:f32,env:vec3f)->vec3f {
            if m.kind!=SURFACE_GROUND { return vec3f(0.); }
            let board=frame.tuning[0];
            let slants=frame.tuning[1].xy;
            let y=p.y+frame.phase.z;
            let away=select((board.y-y)*slants.x,board.y*slants.x-y*slants.y,y<0.);
            let off=abs(p.x-board.x+away)-board.z;
            if sun<0.02 {
                if off>0.16 { return vec3f(1.,0.,0.); }
                return vec3f(select(0.,1.,y>0.),1.,0.);
            }
            return vec3f(0.,0.,select(0.,1.,off<-0.16));
        }"
        .into(),
        ground: "fn style_ground(g:Ground)->Material {
            var m=material(vec3f(1.),1.,0.,g.n);
            m.kind=SURFACE_GROUND;
            return m;
        }"
        .into(),
        water: "fn style_water(w:Water)->vec3f { return behind_at(w.uv); }".into(),
        air: "fn style_air(p:vec3f,c:vec3f)->vec3f { return c; }".into(),
        finish: "fn style_finish(uv:vec2f)->vec3f { return behind_at(uv); }".into(),
        ..Style::natural()
    };
    stage
        .renderer
        .set_style(&stage.gpu, style, &mut ())
        .unwrap();
    let corner = |x: f64, z| SolidVertex {
        position: [(half * x) as f32, 0., z],
        normal: [0., 1., 0.],
        rough: 1.,
        ..Default::default()
    };
    let mut solids = Solids::default();
    let shape = solids.shape(
        &stage.gpu,
        &[
            corner(-1., -6.),
            corner(1., -6.),
            corner(1., 6.),
            corner(-1., 6.),
        ],
        &[0, 1, 2, 0, 2, 3],
    );
    solids.restyle(&stage.renderer.kit(&stage.gpu)).unwrap();
    let at = Location::new(0., high, -1.4);
    solids.show([Part {
        key: 1,
        shape,
        at,
        turn: [0., 0., 0., 1.],
    }]);
    let target = Location::new(-1.2, 0., -1.4);
    let camera = Orbit {
        target,
        yaw: 0.,
        pitch: 1.5,
        range: 8.,
        following: false,
        align: false,
        ..Orbit::default()
    };
    stage.world.mesh(target, 1800., 2, &mut stage.mesh);
    let x = at.relative_to(stage.mesh.anchor)[0];
    stage.renderer.tuning()[0] = [x, high, half, 0.].map(|v| v as f32);
    stage.renderer.tuning()[1] = [slants[0] as f32, slants[1] as f32, 0., 0.];
    for rays in stage.ways() {
        stage.rays = rays;
        let image = stage.among(&camera, SIZE, &[], &mut solids).unwrap();
        let count = |colour: [u8; 3]| image.pixels().filter(|p| p.0[..3] == colour).count();
        let [under, over] = [count([0, 255, 0]), count([255, 255, 0])];
        let wrong = [count([255, 0, 0]), count([0, 0, 255])];
        assert!(
            under > 2000 && over > 500,
            "{under} pixels of shade under water and {over} on the beach, rays {rays}"
        );
        assert!(
            wrong.iter().all(|n| n * 100 < under),
            "{wrong:?} pixels of shade and of light in the wrong place, rays {rays}"
        );
    }
}

/// The shadow of a board used to lie on the water as well as on the bed, sharp in both
/// places, as if two sheets of water lay over each other.
#[test]
fn a_shadow_lies_in_deep_water_and_not_on_top_of_it() {
    let mut stage = Stage::new();
    stage.world = Domain::new_empty(|_: [f64; 2]| Column {
        height: -30.,
        water_level: Some(0.),
        ..Column::default()
    });
    stage.renderer.set_sun(
        &stage.gpu,
        Sun {
            azimuth: 90.,
            elevation: 40.,
        },
    );
    // Nothing comes from the bed or the sky, so all light is that of the water itself.
    let style = Style {
        ground: "fn style_ground(g:Ground)->Material { return material(vec3f(0.),1.,0.,g.n); }"
            .into(),
        sky: "fn style_sky(ray:vec3f)->vec3f { return vec3f(0.); }".into(),
        air: "fn style_air(p:vec3f,c:vec3f)->vec3f { return c; }".into(),
        finish: "fn style_finish(uv:vec2f)->vec3f {
            return 12.*behind_at(uv)/(water_daylight()*0.318309886);
        }"
        .into(),
        ..Style::natural()
    };
    stage
        .renderer
        .set_style(&stage.gpu, style, &mut ())
        .unwrap();
    // The board hangs 3 m over the water, so its shadow lies 3.6 m beside it, in the middle
    // of the picture.
    let mut board = blocks(
        &stage,
        [1., 0.02, 12.],
        [0.; 3],
        [Location::new(3.575, 3., 0.)],
    );
    let camera = Orbit {
        target: Location::new(0., 0., 0.),
        yaw: 0.,
        pitch: 1.5,
        range: 8.,
        following: false,
        align: false,
        ..Orbit::default()
    };
    let image = stage.among(&camera, SIZE, &[], &mut board).unwrap();
    // Ripples and dice average out over the columns of the picture.
    let columns: Vec<f64> = (80..400)
        .map(|x| {
            (60..210)
                .map(|y| linear(image.get_pixel(x, y)[1]))
                .sum::<f64>()
                / 150.
        })
        .collect();
    let smooth: Vec<f64> = columns
        .windows(8)
        .map(|w| w.iter().sum::<f64>() / 8.)
        .collect();
    let light = smooth.iter().copied().fold(0., f64::max);
    let dark = smooth.iter().copied().fold(light, f64::min);
    let step = smooth
        .windows(9)
        .map(|w| (w[8] - w[0]).abs())
        .fold(0., f64::max);
    println!("{light:.3} in the light, {dark:.3} in the shadow, a step of {step:.3}");
    assert!(dark < 0.85 * light, "the board throws no shadow");
    assert!(light > 0.05, "no light comes from the water, {light}");
    // Within the half metre that this looks at, the edge of the shadow goes down to 0.7 m.
    // So much water sends back a fifth of the light. On a sheet it is all of it.
    assert!(
        step < 0.33 * light,
        "the shadow has an edge of {step:.3} of {light:.3} on the water"
    );
}

/// Each number of the water that a player can turn shows in the picture, at both ends of
/// its range, and leaves a picture.
#[test]
fn the_look_of_water_can_be_turned_to_both_ends() {
    use oxel_ground_render::{Picture, Water};
    let mut pond = Pond::new();
    pond.stage.wind = [3., 0.];
    let silt = Particle {
        position: Location::new(0., -0.7, 1.6),
        radius: 0.062,
        scatter: 0.4,
        drop_diameter: 2e-5,
        suspension: [0., 3e-4, 3e-4],
        haze: true,
        id: 7,
        within: oxel_ground::Medium::Water {
            over: 0.7,
            dips: 0.,
        },
        ..Default::default()
    };
    let mut draw = |water: Water, height: f64, pitch: f64| {
        pond.stage.picture = Picture {
            water,
            ..Picture::default()
        };
        pond.at(height, pitch, &[silt])
    };
    let plain = Water::default();
    type Turn = fn(&mut Water, f64);
    let turns: [(&str, [f64; 2], f64, Turn); 4] = [
        ("dissolved matter", [0., 10.], 1.5, |w, v| w.dissolved = v),
        ("dust", [0., 2.], 1.5, |w, v| w.dust = v),
        ("ripples", [0., 4.], 1.5, |w, v| w.ripples = v),
        ("light in clouds", [0., 1.], -0.7, |w, v| w.clouds = v),
    ];
    for (name, ends, height, turn) in turns {
        let pitch = if height > 0. { 0.6 } else { 0. };
        let usual = draw(plain, height, pitch);
        for end in ends {
            let mut water = plain;
            turn(&mut water, end);
            let image = draw(water, height, pitch);
            let shows = differ(&usual, &image);
            println!("{name} at {end}: {shows:.2}");
            assert!(shows > 0.05, "{name} at {end} changes nothing, {shows}");
            let light = image.pixels().map(|p| u64::from(p[1])).sum::<u64>();
            assert!(light > 0, "{name} at {end} leaves no picture");
        }
    }
}

/// All ripples of a lake used to get lower by a third and higher again every 0.8 s, on
/// water that nothing had touched.
#[test]
fn ripples_do_not_pulse_on_still_water() {
    let mut pond = Pond::new();
    pond.stage.wind = [3., 0.];
    let style = flat(
        "vec3f(0.)",
        "let r=water_ripples(w).slope; return vec3f(4.*dot(r,r));",
        "fn style_depths(d:Depths)->vec3f { return vec3f(0.); }",
    );
    pond.stage
        .renderer
        .set_style(&pond.stage.gpu, style, &mut ())
        .unwrap();
    let film: Vec<_> = (0..12)
        .map(|_| {
            pond.stage.time += 0.13;
            pond.at(2.5, 0.9, &[])
        })
        .collect();
    let moved = differ(&film[0], &film[1]);
    assert!(moved > 2., "ripples stand still, {moved}");
    let steep: Vec<f64> = film
        .iter()
        .map(|image| {
            let sum: f64 = image.pixels().map(|p| f64::from(p[1])).sum();
            sum / f64::from(SIZE[0] * SIZE[1])
        })
        .collect();
    let [low, high] = [f64::min, f64::max].map(|f| steep.iter().copied().reduce(f).unwrap());
    println!("mean square of the slopes {steep:.1?}");
    assert!(low > 2., "there are no ripples, {steep:.1?}");
    assert!(high < 1.2 * low, "ripples pulse, {steep:.1?}");
}

/// From within, a thick cloud of stirred silt shone brighter than the wet ground it came
/// from, and things in it looked dark on white.
#[test]
fn a_thick_cloud_of_silt_is_darker_than_its_ground() {
    let mut pond = Pond::new();
    let style = Style {
        finish: "fn style_finish(uv:vec2f)->vec3f {
            return 2.*behind_at(uv)/(water_daylight()*0.318309886);
        }"
        .into(),
        ..Style::natural()
    };
    pond.stage
        .renderer
        .set_style(&pond.stage.gpu, style, &mut ())
        .unwrap();
    // A third of a litre of silt right before the eye, or the water between would dye it.
    let cloud = Particle {
        position: Location::new(0., -0.7, 0.9),
        radius: 0.043,
        scatter: 0.4,
        drop_diameter: 2e-5,
        suspension: [0., 1e-4, 1e-4],
        haze: true,
        id: 7,
        within: oxel_ground::Medium::Water {
            over: 0.7,
            dips: 0.,
        },
        ..Default::default()
    };
    let image = pond.at(-0.7, 0., &[cloud]);
    let mut sum = [0.; 3];
    for (x, y) in (200..280).flat_map(|x| (100..170).map(move |y| (x, y))) {
        (0..3).for_each(|k| sum[k] += 0.5 * linear(image.get_pixel(x, y)[k]) / 5600.);
    }
    println!("{sum:.3?} of the daylight");
    let [red, green, blue] = sum;
    // The water before it swallows some of the red.
    assert!(
        red > 0.8 * green && green > 1.2 * blue,
        "it is not brown, {sum:.3?}"
    );
    // Wet mud sends back 0.09 of red, see `mineral_albedo`, and the water above it and
    // before it leaves two thirds of that.
    assert!((0.01..0.06).contains(&red), "{sum:.3?} of the daylight");
}

/// Silt far behind white water used to darken it, but a truck there did not. So the truck
/// showed pale on mud, like in a negative.
#[test]
fn silt_far_behind_white_water_does_not_darken_it() {
    let mut pond = Pond::new();
    let style = Style {
        finish: "fn style_finish(uv:vec2f)->vec3f {
            return behind_at(uv)/(water_daylight()*0.318309886);
        }"
        .into(),
        ..Style::natural()
    };
    pond.stage
        .renderer
        .set_style(&pond.stage.gpu, style, &mut ())
        .unwrap();
    let at = |away: f64| Particle {
        position: Location::new(0., -0.7, away),
        scatter: 0.4,
        haze: true,
        id: 7,
        within: oxel_ground::Medium::Water {
            over: 0.7,
            dips: 0.,
        },
        ..Default::default()
    };
    // Thirty litres of air, and a litre of silt.
    let air = Particle {
        water: true,
        radius: 0.193,
        drop_diameter: 0.0025,
        ..at(1.6)
    };
    let silt = |away: f64| Particle {
        radius: 0.062,
        drop_diameter: 2e-5,
        suspension: [0., 3e-4, 3e-4],
        ..at(away)
    };
    let mut green = |particles: &[Particle]| {
        let image = pond.at(-0.7, 0., particles);
        let spots = (200..280).flat_map(|x| (100..170).map(move |y| (x, y)));
        let light = spots.map(|(x, y)| linear(image.get_pixel(x, y)[1]));
        light.sum::<f64>() / 5600.
    };
    let [white, behind, within] = [
        green(&[air]),
        green(&[silt(5.6), air]),
        green(&[silt(1.6), air]),
    ];
    println!("{white:.3}, silt behind it {behind:.3}, in it {within:.3}");
    assert!(white > 0.1, "the water is not white, {white:.3}");
    assert!(
        behind > 0.85 * white,
        "silt 4 m behind it darkens white water of {white:.3} to {behind:.3}"
    );
    assert!(
        within < 0.7 * white,
        "silt in it leaves white water of {white:.3} at {within:.3}"
    );
}

/// A slope that leans away from a sun of 20 degrees by 25 is dark on land. Under
/// water the light comes down at 45 degrees and reaches it.
#[test]
fn a_bank_that_leans_away_from_the_sun_is_lit_under_water() {
    let mut stage = Stage::new();
    stage.world = Domain::new_empty(|[x, _]: [f64; 2]| Column {
        height: (25_f64.to_radians().tan() * x).clamp(-2., 2.),
        soil: [0., 0.5, 0., 0.],
        water_level: Some(0.),
        ..Column::default()
    });
    stage.renderer.set_sun(
        &stage.gpu,
        Sun {
            azimuth: 90.,
            elevation: 20.,
        },
    );
    let style = Style {
        name: "Direct light".into(),
        ground: "fn style_ground(g:Ground)->Material {
            var m=material(vec3f(1.),1.,0.,g.n);
            m.open=0.;
            return m;
        }"
        .into(),
        water: "fn style_water(w:Water)->vec3f { return behind_at(w.uv); }".into(),
        sky: "fn style_sky(ray:vec3f)->vec3f { return vec3f(0.); }".into(),
        air: "fn style_air(p:vec3f,c:vec3f)->vec3f {
            let lit=c.g>0.002;
            let y=p.y+frame.phase.z;
            if abs(y+0.1)>0.15 && lit!=(y<0.) { return vec3f(1.,0.,0.); }
            return select(vec3f(0.,0.,1.),vec3f(0.,1.,0.),lit);
        }"
        .into(),
        finish: "fn style_finish(uv:vec2f)->vec3f { return behind_at(uv); }".into(),
        ..Style::natural()
    };
    stage
        .renderer
        .set_style(&stage.gpu, style, &mut ())
        .unwrap();
    let camera = Orbit {
        target: Location::ZERO,
        yaw: 0.,
        pitch: 1.5,
        range: 5.,
        following: false,
        align: false,
        ..Orbit::default()
    };
    for rays in stage.ways() {
        stage.rays = rays;
        let image = stage.seen(&camera, SIZE, &[]).unwrap();
        let [wrong, lit, dark] = [[255, 0, 0], [0, 255, 0], [0, 0, 255]]
            .map(|c: [u8; 3]| image.pixels().filter(|p| p.0[..3] == c).count());
        assert!(
            lit > 10_000 && dark > 10_000 && wrong < 300,
            "{lit} pixels lit, {dark} dark, {wrong} the wrong way round, rays {rays}"
        );
    }
}

/// Hills that are a formula, and a low sun. Each pixel of the ground follows its own way to
/// the sun over them in small steps, and says where a shadow is wrong.
#[test]
fn shadows_of_hills_lie_where_the_sun_puts_them() {
    let mut stage = Stage::new();
    stage.world = Domain::new_empty(|[x, z]: [f64; 2]| Column {
        height: 1.5 * (0.35 * x).sin() * (0.27 * z).cos() + 6. * (0.03 * x).sin(),
        soil: [0., 0.5, 0., 0.],
        ..Column::default()
    });
    // Red is shade and blue is light in a wrong place. What lies closer to an edge than
    // the last number of `frame.tuning[0]` as the slope of a way over it is black.
    let style = Style {
        name: "Shade of hills".into(),
        light: "fn hill(q:vec2f)->f32 { return 1.5*sin(0.35*q.x)*cos(0.27*q.y)+6.*sin(0.03*q.x); }
        fn style_light(m:Material,p:vec3f,n:vec3f,sun:f32,env:vec3f)->vec3f {
            let at=p-frame.tuning[0].xyz;
            let way=frame.sun.xyz;
            var over=1.;
            for(var t=0.5;t<90.;t*=1.04) { over=min(over,(at.y+t*way.y-hill(at.xz+t*way.xz))/t); }
            // Farther off rays hand over to the maps.
            let far=frame.lens.w>0. && distance(p,frame.eye.xyz)>0.8*frame.lens.w;
            if far || abs(over)<frame.tuning[0].w { return vec3f(0.); }
            let lit=sun>0.5;
            if lit==(over>0.) { return select(vec3f(0.,1.,0.),vec3f(1.,1.,0.),lit); }
            return select(vec3f(1.,0.,0.),vec3f(0.,0.,1.),lit);
        }"
        .into(),
        air: "fn style_air(p:vec3f,c:vec3f)->vec3f { return c; }".into(),
        finish: "fn style_finish(uv:vec2f)->vec3f { return behind_at(uv); }".into(),
        ..Style::natural()
    };
    stage
        .renderer
        .set_style(&stage.gpu, style, &mut ())
        .unwrap();
    stage.renderer.set_sun(
        &stage.gpu,
        Sun {
            azimuth: 70.,
            elevation: 12.,
        },
    );
    for range in [14., 60.] {
        let camera = Orbit {
            target: Location::new(0., 1., 0.),
            yaw: 0.6,
            pitch: 0.7,
            range,
            following: false,
            align: false,
            ..Orbit::default()
        };
        stage.world.mesh(camera.target, 1800., 2, &mut stage.mesh);
        let [x, y, z] = Location::ZERO
            .relative_to(stage.mesh.anchor)
            .map(|v| v as f32);
        stage.renderer.tuning()[0] = [x, y, z, 0.02];
        for rays in stage.ways() {
            stage.rays = rays;
            let image = stage.seen(&camera, SIZE, &[]).unwrap();
            let count = |colour: [u8; 3]| image.pixels().filter(|p| p.0[..3] == colour).count();
            let [shade, light, dark, bright] =
                [[0, 255, 0], [255, 255, 0], [255, 0, 0], [0, 0, 255]].map(count);
            let all = format!(
                "{shade} pixels in the shade, {light} in the light, {dark} wrongly dark, {bright} wrongly bright, range {range}, rays {rays}"
            );
            println!("{all}");
            assert!(shade > 50_000 && light > 5_000, "{all}");
            // The maps lift the ground out of its own shade, the farther off the more.
            let share = if rays { 60 } else { 8 };
            assert!((dark + bright) * share < shade + light, "{all}");
        }
    }
}

/// The ground gets coarser while the observer drives away from what a camera that stands
/// still looks at. The shadows on it must turn as slowly as the ground does.
#[test]
fn no_shadow_leaps_as_the_ground_gets_coarser() {
    let mut stage = Stage::new();
    let [false, true] = stage.ways()[..] else {
        return;
    };
    stage.world = Domain::new_empty(|[x, z]: [f64; 2]| Column {
        height: 0.5 * (2.1 * x).sin() * (1.7 * z).cos() + 1.5 * (0.35 * x).sin() * (0.27 * z).cos(),
        soil: [0., 0.5, 0., 0.],
        ..Column::default()
    });
    let shade = Style {
        name: "Shade".into(),
        light: "fn style_light(m:Material,p:vec3f,n:vec3f,sun:f32,env:vec3f)->vec3f { return vec3f(0.5*sun*max(dot(n,frame.sun.xyz),0.)/frame.sun.y); }".into(),
        air: "fn style_air(p:vec3f,c:vec3f)->vec3f { return c; }".into(),
        finish: "fn style_finish(uv:vec2f)->vec3f { return behind_at(uv); }".into(),
        ..Style::natural()
    };
    stage
        .renderer
        .set_style(&stage.gpu, shade, &mut ())
        .unwrap();
    stage.renderer.set_sun(
        &stage.gpu,
        Sun {
            azimuth: 70.,
            elevation: 14.,
        },
    );
    let camera = Orbit {
        target: Location::new(0., 1., 0.),
        yaw: 0.6,
        pitch: 0.5,
        range: 16.,
        following: false,
        align: false,
        ..Orbit::default()
    };
    let [maps, rays] = [false, true].map(|rays| {
        stage.rays = rays;
        // 15 m/s at 60 frames a second. On the way the mesh gets another anchor, and once the
        // maps have to stand in for some frames.
        let film = (0..240).map(|frame| {
            stage.observer = Some(Location::new(20. + 0.25 * f64::from(frame), 1., 0.));
            if (100..104).contains(&frame) {
                stage.rays = false;
                stage.seen(&camera, SIZE, &[]).unwrap();
                stage.rays = rays;
            }
            stage.seen(&camera, SIZE, &[]).unwrap()
        });
        film.collect::<Vec<_>>()
    });
    // By rays 3241 pixels changed at most, as they did before the grain of pressed soil stayed.
    film::as_steady([&maps, &rays], 500, 3300);
}

/// Water bends the light, so at the lower edge it shows a bed that lies below the picture, at a
/// place that it only estimates. The bed has no shade there either.
#[test]
fn no_shadow_slides_over_the_bed_below_the_picture() {
    let mut stage = Stage::new();
    let [false, true] = stage.ways()[..] else {
        return;
    };
    stage.world = Domain::new_empty(|[x, z]: [f64; 2]| Column {
        height: 0.4 * (0.5 * x).sin() * (0.4 * z).cos(),
        soil: [0., 0.5, 0., 0.],
        water_level: Some(3.),
        ..Column::default()
    });
    let shade = Style {
        name: "Shade".into(),
        light: "fn style_light(m:Material,p:vec3f,n:vec3f,sun:f32,env:vec3f)->vec3f { return vec3f(8.*sun); }".into(),
        ..Style::natural()
    };
    stage
        .renderer
        .set_style(&stage.gpu, shade, &mut ())
        .unwrap();
    stage.renderer.set_sun(
        &stage.gpu,
        Sun {
            azimuth: 70.,
            elevation: 30.,
        },
    );
    let [maps, rays] = [false, true].map(|rays| {
        stage.rays = rays;
        let film = (0..20).map(|frame| {
            let target = Location::new(0.25 * f64::from(frame), 3., 0.);
            stage
                .seen(
                    &Orbit {
                        target,
                        yaw: 0.6,
                        pitch: 0.45,
                        range: 9.,
                        following: false,
                        align: false,
                        ..Orbit::default()
                    },
                    SIZE,
                    &[],
                )
                .unwrap()
        });
        film.collect::<Vec<_>>()
    });
    for (frame, (maps, rays)) in maps.iter().zip(&rays).enumerate() {
        let darker = maps
            .pixels()
            .zip(rays.pixels())
            .filter(|(a, b)| a.0[1] > b.0[1].saturating_add(12))
            .count();
        assert!(
            darker < 200,
            "{darker} pixels of frame {frame} are darker than with shadow maps"
        );
    }
}

/// Blocks of one colour, so many metres from their middles to each side.
fn blocks(
    stage: &Stage,
    half: [f32; 3],
    colour: [f32; 3],
    at: impl IntoIterator<Item = Location>,
) -> Solids {
    let mut corners = Vec::new();
    let mut faces = Vec::new();
    for (axis, side) in (0..3).flat_map(|axis| [(axis, -1.), (axis, 1.)]) {
        let first = corners.len() as u32;
        for [a, b] in [[-1., -1.], [1., -1.], [1., 1.], [-1., 1.]] {
            let mut at = [0.; 3];
            [at[axis], at[(axis + 1) % 3], at[(axis + 2) % 3]] = [side, a, b];
            let mut normal = [0.; 3];
            normal[axis] = side;
            corners.push(SolidVertex {
                position: std::array::from_fn(|k| half[k] * at[k]),
                normal,
                colour,
                rough: 1.,
                ..Default::default()
            });
        }
        faces.extend([0, 1, 2, 0, 2, 3].map(|i| first + i));
    }
    let mut solids = Solids::default();
    let shape = solids.shape(&stage.gpu, &corners, &faces);
    solids
        .restyle(&stage.renderer.kit(&stage.gpu))
        .expect("this style compiles");
    solids.show((1..).zip(at).map(|(key, at)| Part {
        key,
        shape,
        at,
        turn: [0., 0., 0., 1.],
    }));
    solids
}
/// The shade of tree tops comes from a map whose texels are centimetres wide. Its edges must not
/// show them as steps: the shade of leaves was made of squares.
#[test]
fn an_edge_of_shade_from_high_up_has_no_steps() {
    let mut stage = Stage::new();
    stage.world = Domain::new_empty(|_: [f64; 2]| Column::default());
    let shade = Style {
        light: "fn style_light(m:Material,p:vec3f,n:vec3f,sun:f32,env:vec3f)->vec3f { return vec3f(sun); }".into(),
        ..matt([1.; 3], "return behind_at(uv);")
    };
    stage
        .renderer
        .set_style(&stage.gpu, shade, &mut ())
        .unwrap();
    // The texels lie along the way of the sun and so at an angle to the edge.
    let (azimuth, elevation) = (27_f64, 50_f64);
    stage.renderer.set_sun(
        &stage.gpu,
        Sun {
            azimuth: azimuth as f32,
            elevation: elevation as f32,
        },
    );
    let (up, flat) = elevation.to_radians().sin_cos();
    let (x, z) = azimuth.to_radians().sin_cos();
    let away = 20.;
    let board = Location::new(away * flat * x, away * up, away * flat * z);
    let mut board = blocks(&stage, [6., 0.05, 3.], [1.; 3], [board]);
    // Its shade ends near z = 3, in the middle of the picture.
    let camera = Orbit {
        target: Location::new(0., 0., 3.),
        yaw: 0.,
        pitch: 1.45,
        range: 8.,
        following: false,
        align: false,
        ..Orbit::default()
    };
    let image = stage.among(&camera, SIZE, &[], &mut board).unwrap();
    // Where each column of the picture turns from light to dark, in parts of a pixel.
    let edge: Vec<f64> = (40..SIZE[0] - 40)
        .map(|x| {
            let value = |y: u32| f64::from(image.get_pixel(x, y)[1]) - 127.5;
            let y = (1..SIZE[1])
                .find(|&y| value(y - 1) * value(y) <= 0. && value(y - 1) != value(y))
                .expect("an edge in each column");
            f64::from(y) - value(y) / (value(y) - value(y - 1))
        })
        .collect();
    let n = edge.len() as f64;
    let middle = edge.iter().sum::<f64>() / n;
    let along = |i: usize| i as f64 - 0.5 * (n - 1.);
    let slope = edge
        .iter()
        .enumerate()
        .map(|(i, y)| along(i) * y)
        .sum::<f64>()
        / (0..edge.len()).map(|i| along(i).powi(2)).sum::<f64>();
    let off = edge
        .iter()
        .enumerate()
        .map(|(i, y)| (y - middle - slope * along(i)).powi(2));
    let steps = (off.sum::<f64>() / n).sqrt();
    println!("an edge of shade is {steps:.3} pixels off a line");
    assert!(steps < 0.12, "steps of {steps:.3} pixels");
}
/// Mean linear green of level ground from above, by a finish that shows a quarter of the light.
fn light_of(stage: &mut Stage, style: Style) -> f64 {
    stage
        .renderer
        .set_style(&stage.gpu, style, &mut ())
        .expect("the style compiles");
    let camera = Orbit {
        target: Location::new(0., 0., 0.),
        yaw: 0.6,
        pitch: 1.2,
        range: 1.6,
        following: false,
        align: false,
        ..Orbit::default()
    };
    let image = stage
        .seen(&camera, SIZE, &[])
        .expect("a window with an area is drawn");
    image.pixels().map(|p| linear(p[1])).sum::<f64>() / f64::from(SIZE[0] * SIZE[1])
}
const QUARTER: &str = "fn style_finish(uv:vec2f)->vec3f { return 0.25*behind_at(uv); }";
/// Where lumps are too far to trace their shade, the ground has the mean of it. It was twice as
/// dark there under a low sun.
#[test]
fn ground_is_as_bright_far_away_as_with_its_shade_traced() {
    let mut stage = Stage::new();
    for (name, k) in [("gravel", 0), ("sand", 1), ("dirt", 2), ("mud", 3)] {
        let mut soil = [0.; 4];
        soil[k] = 0.5;
        stage.world = Domain::new_empty(move |_: [f64; 2]| Column {
            soil,
            ..Column::default()
        });
        for elevation in [20., 35.] {
            stage.renderer.set_sun(
                &stage.gpu,
                Sun {
                    azimuth: 40.,
                    elevation,
                },
            );
            let mut shown = |deep: f64| {
                stage.picture.ground.deep = deep;
                stage.picture.ground.flat = deep + 40.;
                let style = Style {
                    light: "fn style_light(m:Material,p:vec3f,n:vec3f,sun:f32,env:vec3f)->vec3f { return vec3f(4.*sun*max(0.,dot(n,frame.sun.xyz))); }".into(),
                    air: "fn style_air(p:vec3f,c:vec3f)->vec3f { return c; }".into(),
                    finish: QUARTER.into(),
                    ..Style::natural()
                };
                light_of(&mut stage, style)
            };
            let (near, far) = (shown(30.), shown(-60.));
            println!("{name}, sun at {elevation}: {near:.3} near and {far:.3} far");
            assert!((far / near - 1.).abs() < 0.1, "{name}: {near} {far}");
        }
    }
}
/// The colours of snow and soil are measured shares of the light that they send back. Rough
/// ground may send it elsewhere, but not lose a quarter of it.
#[test]
fn snow_and_dry_sand_send_back_the_light_of_their_colour() {
    let mut stage = Stage::new();
    stage.renderer.set_sun(
        &stage.gpu,
        Sun {
            azimuth: 40.,
            elevation: 50.,
        },
    );
    for (name, snow_depth) in [("snow", 0.3), ("sand", 0.)] {
        stage.world = Domain::new_empty(move |_: [f64; 2]| Column {
            soil: [0., 0.5, 0., 0.],
            snow_depth,
            snow_density: 100.,
            snow_grain_mm: 0.3,
            ..Column::default()
        });
        let real = Style {
            air: "fn style_air(p:vec3f,c:vec3f)->vec3f { return c; }".into(),
            finish: QUARTER.into(),
            ..Style::natural()
        };
        let plain = Style {
            light: matt([1.; 3], "").light,
            ..real.clone()
        };
        let share = light_of(&mut stage, real) / light_of(&mut stage, plain);
        println!("{name} sends back {share:.3} of a matt surface");
        assert!((0.85..1.15).contains(&share), "{name}: {share}");
    }
}
/// Snow is just below white on the screen at every height of the sun, and light grey in the
/// shade of a cloud, where it was at 60 % once. Dark soil stays dark all the same.
#[test]
fn snow_is_white_on_the_screen_and_soil_is_not() {
    let mut stage = Stage::new();
    let ground = |snow_depth: f64| {
        Domain::new_empty(move |_: [f64; 2]| Column {
            soil: [0., 0., 0.5, 0.],
            snow_depth,
            snow_density: 150.,
            snow_grain_mm: 0.3,
            ..Column::default()
        })
    };
    let above = |target| Orbit {
        target,
        yaw: 0.4,
        pitch: 1.2,
        range: 8.,
        following: false,
        align: false,
        glance: 0.,
        ..Orbit::default()
    };
    let middle = |image: image::RgbaImage| {
        let mut all: Vec<_> = image.pixels().map(|p| p.0[1]).collect();
        all.sort_unstable();
        all[all.len() / 2]
    };
    let sun = |elevation| Sun {
        azimuth: 40.,
        elevation,
    };
    for elevation in [21., 33., 60.] {
        stage.renderer.set_sun(&stage.gpu, sun(elevation));
        let [soil, snow] = [0., 0.3].map(|depth| {
            stage.world = ground(depth);
            let camera = above(Location::new(0.5, 0.5, 6.));
            middle(stage.seen(&camera, SIZE, &[]).expect("a picture"))
        });
        println!("sun at {elevation}: snow {snow}, soil {soil}");
        assert!((218..=245).contains(&snow), "{elevation}: snow at {snow}");
        assert!(soil < 160, "{elevation}: soil at {soil}");
    }
    stage.renderer.set_sun(&stage.gpu, sun(21.));
    stage.world.set_weather(0., -5., false);
    let clouds = stage.world.clouds();
    // Clouds stand in groups with clear lanes between them, so one line may miss them all.
    let shades = (0..160).find_map(|i| {
        let [x, z] = [i % 40, i / 40].map(f64::from);
        let camera = above(Location::new(x * 250. - 5000., 0.5, 6000. + z * 2500.));
        let sky = Skylight {
            day: None,
            clouds: clouds.clone(),
            pace: 1.,
            blows: vec![],
            changes: None,
            habit: Default::default(),
            look: Default::default(),
            snow: 0.,
            shroud: None,
            eye: camera.eye(),
            time: 0.,
        };
        stage.renderer.follow(&stage.gpu, Some(&sky), true);
        let dark = [-150., 0., 150.].iter().all(|x| {
            let near = camera.target.translated([*x, 0., 0.]);
            stage.renderer.sunlit(&clouds, near) < 0.05
        });
        dark.then(|| stage.seen(&camera, SIZE, &[]).expect("a picture"))
    });
    let shade = middle(shades.expect("a cloud between here and the sun"));
    println!("in the shade: snow {shade}");
    assert!((185..=222).contains(&shade), "snow at {shade} in the shade");
}
/// Clouds in the sun were white patches once the eye was used to the shade. They are held back
/// and show their folds, and the snow stays as it was right up to the horizon.
#[test]
fn bright_clouds_show_their_folds_and_snow_stays_as_bright() {
    let mut stage = Stage::new();
    stage.world = Domain::new_empty(|_: [f64; 2]| Column {
        soil: [0., 0.5, 0., 0.],
        snow_depth: 0.3,
        snow_density: 150.,
        snow_grain_mm: 0.3,
        ..Default::default()
    });
    stage.world.set_weather(0., 15., false);
    let clouds = stage.world.clouds();
    let usual = stage.picture.finish;
    // As for an eye in the shade.
    stage.picture.finish.exposure = 2. * usual.exposure;
    let mut shown = |yaw: f64, share: f64| {
        stage.picture.finish.holds = share * usual.holds;
        stage.picture.finish.folds = share * usual.folds;
        let camera = Orbit {
            target: Location::new(0., 3., 0.),
            yaw,
            pitch: -0.1,
            range: 8.,
            following: false,
            align: false,
            ..Orbit::default()
        };
        let sky = Skylight {
            day: None,
            clouds: clouds.clone(),
            pace: 1.,
            blows: vec![],
            changes: None,
            habit: Default::default(),
            look: Default::default(),
            snow: 0.,
            shroud: None,
            eye: camera.eye(),
            time: 0.,
        };
        stage.renderer.follow(&stage.gpu, Some(&sky), true);
        stage.seen(&camera, SIZE, &[]).expect("a picture")
    };
    let green = |image: &image::RgbaImage, x: u32, y: u32| i32::from(image.get_pixel(x, y)[1]);
    let (mut folds, mut pairs) = ([0.; 2], 0);
    for yaw in [0.4, 2.5, 4.6] {
        let [plain, held] = [0., 1.].map(|share| shown(yaw, share));
        for (x, y) in (0..SIZE[0]).flat_map(|x| (SIZE[1] * 13 / 20..SIZE[1]).map(move |y| (x, y))) {
            let [before, after] = [&plain, &held].map(|image| green(image, x, y));
            assert!(before > 150, "no snow at {x}, {y}: {before}");
            assert!(
                (before - after).abs() <= 1,
                "{x}, {y}: {before} and {after}"
            );
        }
        // Places of clouds a hand apart, that is in one cloud.
        for (x, y) in (0..SIZE[0] - 8).flat_map(|x| (0..SIZE[1] / 2).map(move |y| (x, y))) {
            let step = |image| green(image, x + 8, y) - green(image, x, y);
            if green(&plain, x, y).min(green(&plain, x + 8, y)) > 215 {
                pairs += 1;
                folds[0] += f64::from(step(&plain).pow(2));
                folds[1] += f64::from(step(&held).pow(2));
            }
        }
    }
    let [before, after] = folds.map(|sum| (sum / f64::from(pairs)).sqrt());
    println!("folds {before:.1} and {after:.1} when held back, {pairs} pairs");
    assert!(pairs > 10_000, "only {pairs} pairs on clouds");
    assert!(after > 1.4 * before, "{before} and {after}");
}
/// Half as deep as wide, and long.
fn trench() -> Domain {
    Domain::new_empty(|[x, _]: [f64; 2]| Column {
        height: 4. * ((x.abs() - 3.8) / 0.4).clamp(0., 1.),
        soil: [0., 0.5, 0., 0.],
        ..Column::default()
    })
}
/// Linear light of a colour in a picture.
fn linear(c: u8) -> f64 {
    ((f64::from(c) / 255. + 0.055) / 1.055).powf(2.4)
}
/// Matt ground in the light that gets there, and what `finish` makes of the picture.
fn matt(colour: [f64; 3], finish: &str) -> Style {
    let [r, g, b] = colour;
    Style {
        name: "Matt".into(),
        light: "fn style_light(m:Material,p:vec3f,n:vec3f,sun:f32,env:vec3f)->vec3f { return 0.318309886*m.albedo*(env+sun*max(dot(n,frame.sun.xyz),0.)*frame.insolation.rgb); }".into(),
        ground: format!("fn style_ground(g:Ground)->Material {{ return material(vec3f({r},{g},{b}),1.,0.,g.n); }}").into(),
        air: "fn style_air(p:vec3f,c:vec3f)->vec3f { return c; }".into(),
        finish: format!("fn style_finish(uv:vec2f)->vec3f {{ {finish} }}").into(),
        ..Style::natural()
    }
}
/// X positive has the red half of the sky and the wall. Both halves
/// contribute the same light to an open horizontal receiver.
#[test]
fn a_wall_blocks_the_cloud_light_on_its_side() {
    let mut stage = Stage::new();
    if !stage.gpu.rays {
        return;
    }
    stage.world = Domain::new_empty(|[x, _]: [f64; 2]| Column {
        height: 6. * ((x - 1.5) / 0.4).clamp(0., 1.),
        ..Column::default()
    });
    stage.rays = true;
    stage.picture.bounce = 0;
    let mut style = matt(
        [0.08; 3],
        "return 15.*behind_at(uv)/max(frame.ambient.rgb,vec3f(1e-6));",
    );
    style.light = "fn style_light(m:Material,p:vec3f,n:vec3f,sun:f32,env:vec3f)->vec3f {
        return m.albedo*env*0.318309886;
    }"
    .into();
    style.clouds = "fn style_clouds(ray:vec3f,clear:vec3f,cloud:vec4f)->vec3f {
        if ray.y<=0. { return clear; }
        let red=smoothstep(-0.1,0.1,ray.x);
        return vec3f(red,0.5,1.-red)*0.636619772;
    }"
    .into();
    stage
        .renderer
        .set_style(&stage.gpu, style, &mut ())
        .unwrap();
    let camera = Orbit {
        target: Location::ZERO,
        yaw: 0.,
        pitch: 1.5,
        range: 2.,
        following: false,
        align: false,
        ..Orbit::default()
    };
    let sky = cloud_sky(&stage, &camera);
    let mut sample = |light: Option<&Skylight>| {
        stage.renderer.follow(&stage.gpu, light, true);
        // Keep the time and viewpoint fixed until sampling stops.
        for _ in 0..25 {
            stage.seen(&camera, SIZE, &[]).unwrap();
        }
        let frame = stage.seen(&camera, SIZE, &[]).unwrap();
        [0, 1, 2].map(|k| {
            (0..1600)
                .map(|i| linear(frame.get_pixel(220 + i % 40, 115 + i / 40)[k]))
                .sum::<f64>()
                / 1600.
        })
    };
    let clear = sample(None);
    let [red, green, blue] = sample(Some(&sky));
    assert!(
        blue > 1.2 * green && green > 1.2 * red,
        "sheltered floor {red} {green} {blue}"
    );
    let back = sample(None);
    assert!(
        clear
            .into_iter()
            .zip(back)
            .all(|(a, b)| (a - b).abs() < 0.04),
        "paused {clear:?} vs {back:?}"
    );
}

/// The floor of a red trench sees some of the sky. The sun shines on one of the walls, on all of
/// it or only high up, and both walls send light back. That comes out the same whether they are
/// in the picture or beside it.
#[test]
fn a_floor_gets_light_from_the_sky_and_from_sunlit_walls() {
    let mut stage = Stage::new();
    let [false, true] = stage.ways()[..] else {
        return;
    };
    stage.world = Domain::new_empty(|[x, _]: [f64; 2]| Column {
        height: 4. * ((x.abs() - 3.8) / 0.4).clamp(0., 1.),
        ..Column::default()
    });
    stage.rays = true;
    let red = [0.5, 0.2, 0.1];
    // Of the middle of the picture: the mean of each colour, and how far the worst pixel is from it.
    let of = |image: &image::RgbaImage| {
        let all: Vec<_> = (0..40 * 40)
            .map(|i| image.get_pixel(220 + i % 40, 115 + i / 40).0.map(linear))
            .collect();
        let mean: [f64; 3] =
            std::array::from_fn(|k| all.iter().map(|v| v[k]).sum::<f64>() / all.len() as f64);
        (
            mean,
            all.iter()
                .map(|v| (v[1] / mean[1] - 1.).abs())
                .fold(0., f64::max),
        )
    };
    let mut seen = |elevation: f32, finish: &str, [x, high]: [f64; 2], range: f64| {
        stage.renderer.set_sun(
            &stage.gpu,
            Sun {
                azimuth: 90.,
                elevation,
            },
        );
        stage
            .renderer
            .set_style(&stage.gpu, matt(red, finish), &mut ())
            .unwrap();
        let camera = Orbit {
            target: Location::new(x, high, 0.),
            yaw: 0.,
            pitch: 1.5,
            range,
            following: false,
            align: false,
            ..Orbit::default()
        };
        let frames: Vec<_> = (0..40)
            .map(|_| {
                stage.time += 1. / 60.;
                stage.seen(&camera, SIZE, &[]).unwrap()
            })
            .collect();
        [of(&frames[39]), of(&frames[0])]
    };
    let shares = "return 0.5*behind_at(uv)/(0.318309886*vec3f(0.5,0.2,0.1)*frame.ambient.rgb);";
    // What a wall hides of the sky below so many metres. It leans back and begins 3.8 m away.
    let below = |high: f64| 0.5 * (1. - (3.8 + 0.1 * high) / high.hypot(3.8 + 0.1 * high));
    let edge = 1. - 2. * below(4.);
    let lean = 0.1_f64.atan();
    for elevation in [35_f32, 15.] {
        // How much more comes from the sun than from the sky, and how much sky is between the walls.
        let [(sunlight, _), _] = seen(
            elevation,
            "return frame.insolation.rgb*frame.ambient.w/(16.*frame.ambient.rgb);",
            [0., 1.],
            3.,
        );
        let [(sky, _), _] = seen(
            elevation,
            &format!(
                "var sum=vec3f(0.);
                for(var i=0;i<1024;i++) {{
                    let along=(f32(i/32)+0.5)/16.-1.;
                    let wide=sqrt(1.-along*along);
                    let across={edge}*wide*((f32(i%32)+0.5)/16.-1.);
                    sum+=sky_above(vec3f(across,sqrt(max(wide*wide-across*across,0.)),along))*wide;
                }}
                return 0.5*sum*{edge}*4./(1024.*frame.ambient.rgb);"
            ),
            [0., 1.],
            3.,
        );
        // The wall towards the sun throws a shadow so high up on the other one.
        let sun = f64::from(elevation).to_radians();
        let dark = ((4. - 8. * sun.tan()) / (1. + 0.1 * sun.tan())).max(0.);
        let expected: [f64; 3] = std::array::from_fn(|k| {
            2. * sky[k]
                + red[k]
                    * (below(4.) * (1. + lean.sin())
                        + (below(4.) - below(dark)) * 16. * sunlight[k] * (sun - lean).cos())
        });
        println!(
            "sun {elevation} degrees up with {:.2} times the light of the sky, shade {dark:.2} m up the wall",
            16. * sunlight[1]
        );
        for range in [3., 12.] {
            let [(floor, worst), (_, first)] = seen(elevation, shares, [0., 1.], range);
            let floor = floor.map(|v| 2. * v);
            println!(
                "{floor:.3?} of the light in the open reaches the floor, expected {expected:.3?}, the worst pixel is {:.1} % beside, {:.1} % in the first frame",
                100. * worst,
                100. * first
            );
            for (floor, expected) in floor.iter().zip(expected) {
                assert!(
                    (floor / expected - 1.).abs() < 0.03,
                    "{floor:.3} of the light reaches the floor, not {expected:.3}"
                );
            }
            // From farther up the patch is so wide that its light changes across it.
            if range > 3. {
                continue;
            }
            assert!(
                worst < 0.1,
                "a pixel is {:.0} % beside the others",
                100. * worst
            );
            // After a cut there are two rays for each. Chance may not show as dots, but where a wall
            // is part bright and part dark more of it is left for one frame.
            assert!(
                first < if dark > 0. { 0.25 } else { 0.12 },
                "a pixel is {:.0} % beside the others in the first frame",
                100. * first
            );
        }
    }
}

/// What comes back from the ground has the colours of the look that is on, also right after
/// another one, and after a change of its free numbers.
#[test]
fn a_new_look_sends_its_own_colours_back() {
    let mut stage = Stage::new();
    let [false, true] = stage.ways()[..] else {
        return;
    };
    stage.world = trench();
    stage.rays = true;
    stage.renderer.set_sun(
        &stage.gpu,
        Sun {
            azimuth: 90.,
            elevation: 35.,
        },
    );
    let camera = Orbit {
        target: Location::new(0., 1., 0.),
        yaw: 0.,
        pitch: 1.5,
        range: 3.,
        following: false,
        align: false,
        ..Orbit::default()
    };
    // The floor itself is white, and shows how much red and blue gets there.
    let look = Style {
        ground: "fn style_ground(g:Ground)->Material { return material(select(frame.tuning[0].xyz,vec3f(0.8),g.p.y+frame.phase.z<0.1),1.,0.,g.n); }".into(),
        ..matt([0.; 3], "return 0.2*behind_at(uv)/(0.318309886*0.8*frame.ambient.rgb);")
    };
    let red = Style {
        tuning: [[0.8, 0.05, 0.05, 0.]; 8],
        ..look.clone()
    };
    stage
        .renderer
        .set_style(&stage.gpu, red.clone(), &mut ())
        .unwrap();
    let seen = |stage: &mut Stage| {
        let last = (0..40)
            .map(|_| {
                stage.time += 1. / 60.;
                stage.seen(&camera, SIZE, &[]).unwrap()
            })
            .last()
            .unwrap();
        last.get_pixel(240, 135).0.map(linear)
    };
    let warm = seen(&mut stage);
    stage.renderer.tuning()[0] = [0.05, 0.05, 0.8, 0.];
    let cold = seen(&mut stage);
    stage.renderer.set_style(&stage.gpu, red, &mut ()).unwrap();
    let again = seen(&mut stage);
    // Another look with the same numbers.
    let other = Style {
        ground: look
            .ground
            .replace("frame.tuning[0].xyz", "frame.tuning[0].zyx")
            .into(),
        tuning: [[0.8, 0.05, 0.05, 0.]; 8],
        ..look
    };
    stage
        .renderer
        .set_style(&stage.gpu, other, &mut ())
        .unwrap();
    let turned = seen(&mut stage);
    println!("{warm:.3?} {cold:.3?} {again:.3?} {turned:.3?}");
    for (red, blue) in [(warm, cold), (again, turned)] {
        assert!(
            red[0] > 1.5 * blue[0] && blue[2] > 1.3 * red[2],
            "{red:.3?} between red walls and {blue:.3?} between blue ones"
        );
    }
}

/// The sun shines on one side of a thin red wall. On the ground behind it nobody may see that,
/// from whichever side and however far off.
#[test]
fn a_wall_in_the_sun_does_not_light_its_shady_side() {
    let mut stage = Stage::new();
    let [false, true] = stage.ways()[..] else {
        return;
    };
    stage.world = Domain::new_empty(|_: [f64; 2]| Column::default());
    stage.rays = true;
    stage.renderer.set_sun(
        &stage.gpu,
        Sun {
            azimuth: 90.,
            elevation: 30.,
        },
    );
    let grey = [0.2; 3];
    stage
        .renderer
        .set_style(
            &stage.gpu,
            matt(
                grey,
                "return 0.5*behind_at(uv)/(0.318309886*0.2*frame.ambient.rgb);",
            ),
            &mut (),
        )
        .unwrap();
    // 10 cm thick, 0.8 m high and 6 m long.
    let mut solids = blocks(
        &stage,
        [0.05, 0.4, 3.],
        [0.8, 0.05, 0.05],
        [Location::new(0., 0.4, 0.)],
    );
    // On the ground a metre behind it.
    let target = Location::new(-1., 0., 0.);
    let mut seen = |yaw: f64, range: f64| {
        let camera = Orbit {
            target,
            yaw,
            pitch: 0.95,
            range,
            following: false,
            align: false,
            ..Orbit::default()
        };
        stage.world.mesh(target, 1800., 2, &mut stage.mesh);
        let mut last = None;
        for _ in 0..40 {
            stage.time += 1. / 60.;
            last = Some(stage.among(&camera, SIZE, &[], &mut solids).unwrap());
        }
        let last = last.unwrap();
        let all: Vec<_> = (0..100)
            .map(|i| last.get_pixel(235 + i % 10, 130 + i / 10).0.map(linear))
            .collect();
        std::array::from_fn::<f64, 3, _>(|k| {
            2. * all.iter().map(|v| v[k]).sum::<f64>() / all.len() as f64
        })
    };
    // From the shady side one sees red paint in the light of the sky, and from the other nothing
    // of what the ground sees. The sunny side would send three times as much.
    for way in [0.5, 1.5] {
        let all = [5., 8., 12.].map(|range| seen(way * std::f64::consts::PI, range));
        println!("{all:.3?} of the light in the open");
        for light in all {
            assert!(
                light.iter().all(|v| (0.55..0.78).contains(v)),
                "{light:.3?} of the light in the open"
            );
            assert!(
                light.iter().zip(all[0]).all(|(a, b)| (a - b).abs() < 0.08),
                "{light:.3?} from farther off, {:.3?} from close by",
                all[0]
            );
        }
    }
}

/// Light of the sky alone, in the shares of what comes to level ground in the open.
fn skylit() -> Style {
    let light = "fn style_light(m:Material,p:vec3f,n:vec3f,sun:f32,env:vec3f)->vec3f { return 0.318309886*m.albedo*env; }";
    Style {
        light: light.into(),
        ..matt([0.17; 3], "return behind_at(uv)/frame.ambient.rgb;")
    }
}
/// How many pixels of white things are much darker with rays than with maps, in each frame.
fn dark_dots(
    stage: &mut Stage,
    solids: &mut Solids,
    frames: u32,
    camera: impl Fn(f64) -> Orbit,
) -> Vec<usize> {
    let [maps, rays] = [false, true].map(|rays| {
        stage.rays = rays;
        let film = (0..frames).map(|frame| {
            stage.time += 1. / 60.;
            stage
                .among(&camera(f64::from(frame)), SIZE, &[], solids)
                .expect("something is drawn")
        });
        film.collect::<Vec<_>>()
    });
    // Below the horizon they are three times as light as the ground.
    let white = |(y, p): (u32, f64)| y > 125 && p > 0.1;
    let green = |image: &image::RgbaImage| {
        image
            .enumerate_pixels()
            .map(|(_, y, p)| (y, linear(p.0[1])))
            .collect::<Vec<_>>()
    };
    let count = green(&maps[0]).into_iter().filter(|&p| white(p)).count();
    assert!(count > 300, "{count} white pixels");
    maps.iter()
        .zip(&rays)
        .map(|(maps, rays)| {
            green(maps)
                .into_iter()
                .zip(green(rays))
                .filter(|&(a, b)| white(a) && b.1 < 0.7 * a.1)
                .count()
        })
        .collect()
}
/// A pole as wide as a pixel has no slope that the picture shows. White ones in the open are
/// white all over, in each frame of an eye that passes them.
#[test]
fn poles_as_thin_as_a_pixel_have_no_dark_dots() {
    let mut stage = Stage::new();
    let [false, true] = stage.ways()[..] else {
        return;
    };
    stage.world = Domain::new_empty(|_: [f64; 2]| Column::default());
    stage
        .renderer
        .set_style(&stage.gpu, skylit(), &mut ())
        .unwrap();
    // From 5 to 28 m away, and so far apart that hardly a ray finds the next one.
    let places = (0..24).map(|i| Location::new(1.3 * f64::from(i % 5), 0.75, f64::from(i)));
    let mut poles = blocks(&stage, [0.012, 0.75, 0.012], [0.8; 3], places);
    let dots = dark_dots(&mut stage, &mut poles, 12, |frame| Orbit {
        target: Location::new(2. + 0.08 * frame, 0.8, 0.),
        yaw: 0.,
        pitch: 0.05,
        range: 5.,
        following: false,
        align: false,
        ..Orbit::default()
    });
    println!("dark pixels of poles {dots:?}");
    // After a cut there are two rays for each place, and one may find another pole.
    assert!(
        dots[0] < 40 && dots[1..].iter().all(|&n| n < 10),
        "dark pixels in each frame: {dots:?}"
    );
}
/// The top of a wide thing that shows as a few rows of pixels is not thin: it faces the sky, and
/// not the eye.
#[test]
fn a_flat_top_far_away_has_no_dark_rows() {
    let mut stage = Stage::new();
    let [false, true] = stage.ways()[..] else {
        return;
    };
    stage.world = Domain::new_empty(|_: [f64; 2]| Column::default());
    stage
        .renderer
        .set_style(&stage.gpu, skylit(), &mut ())
        .unwrap();
    let mut hood = blocks(
        &stage,
        [3., 0.01, 0.6],
        [0.8; 3],
        [Location::new(0., 1., 0.)],
    );
    let dots = dark_dots(&mut stage, &mut hood, 24, |frame| Orbit {
        target: Location::new(0., 1.5, -4. - 0.25 * frame),
        yaw: 0.,
        pitch: 0.,
        range: 0.5,
        following: false,
        align: false,
        ..Orbit::default()
    });
    println!("dark pixels of a flat top {dots:?}");
    assert!(
        dots.iter().all(|&n| n < 20),
        "dark pixels in each frame: {dots:?}"
    );
}

/// Water sends up what it mirrors of the sky, as Fresnel says, and of the sun if that gets there,
/// and what comes out of it: its own colour where it is deep, or its bed. To a level lid, and to
/// an upright side, which sees most of it where the way through the water ends nowhere.
#[test]
fn water_sends_light_up_to_the_side_that_faces_it() {
    let mut stage = Stage::new();
    let [false, true] = stage.ways()[..] else {
        return;
    };
    stage.rays = true;
    let light = "return SCALE*behind_at(uv)/(0.318309886*0.8*frame.ambient.rgb);";
    // The sum over all ways that a side facing `AXES` sees, by the cosine to it. What leaves the
    // water comes evenly from all ways but for what is mirrored back down.
    let expected = "let water=water_medium(0.,0.,0.);
        // The bed has the colour that the picture shows, dimmed on the way down and up.
        let through=exp(-2.*water.absorb*DEEP);
        let out=0.95*water_out(water.shine*(1.-through))+0.934*BED*through;
        let day=out*(frame.ambient.rgb+SUN*frame.sun.y*frame.insolation.rgb*frame.ambient.w);
        var sum=vec3f(0.);
        for(var i=0;i<1024;i++) {
            let high=sqrt((f32(i/32)+0.5)/32.);
            let turn=6.2831853*(f32(i%32)+0.5)/32.;
            let wide=sqrt(1.-high*high);
            let a=vec3f(wide*cos(turn),wide*sin(turn),high);
            let way=AXES;
            let mirrored=0.02+0.98*pow(1.-abs(way.y),5.);
            sum+=select(1.,mirrored,way.y<0.)*sky_above(vec3f(way.x,abs(way.y),way.z));
            if way.y<0. { sum+=0.318309886*day*(1.-mirrored)/0.934; }
        }
        let up=frame.sun.y;
        let sun=(0.02+0.98*pow(1.-up,5.))*up*frame.insolation.rgb*frame.ambient.w;
        return SCALE*(sum*3.14159265/1024.+SUN*sun)/frame.ambient.rgb;";
    for (name, half, elevation, pitch, axes, sun, scale, [deep, bed]) in [
        (
            "lid over deep water",
            [0.5, 0.02, 0.5],
            40.,
            -0.5,
            "vec3f(a.x,-a.z,a.y)",
            "1.",
            "2.",
            [60., 0.],
        ),
        (
            "lid over a bed",
            [0.5, 0.02, 0.5],
            40.,
            -0.5,
            "vec3f(a.x,-a.z,a.y)",
            "1.",
            "0.3",
            [2., 0.4],
        ),
        (
            "lid in the shade of a hill",
            [0.5, 0.02, 0.5],
            9.,
            -0.5,
            "vec3f(a.x,-a.z,a.y)",
            "0.",
            "2.",
            [60., 0.],
        ),
        (
            "upright side in the shade of a hill",
            [0.5, 0.5, 0.02],
            9.,
            0.,
            "vec3f(a.x,a.y,-a.z)",
            "0.",
            "0.7",
            [60., 0.],
        ),
    ] {
        // Both sides of the lake have a hill 80 m away. It hides a low sun, but a high one shines over it.
        stage.world = Domain::new_empty(move |[x, _]: [f64; 2]| Column {
            height: if x.abs() > 80. { 25. } else { -deep },
            water_level: Some(0.),
            ..Column::default()
        });
        stage.renderer.set_sun(
            &stage.gpu,
            Sun {
                azimuth: 90.,
                elevation,
            },
        );
        let mut block = blocks(&stage, half, [0.8; 3], [Location::new(0., 1.5, 0.)]);
        let mut seen = |finish: &str| {
            let finish = [
                ("SCALE", scale),
                ("AXES", axes),
                ("SUN", sun),
                ("BED", &format!("{bed:.1}")),
                ("DEEP", &format!("{deep:.1}")),
            ]
            .iter()
            .fold(finish.to_owned(), |f, (a, b)| f.replace(a, b));
            stage
                .renderer
                .set_style(&stage.gpu, matt([bed; 3], &finish), &mut ())
                .unwrap();
            block.restyle(&stage.renderer.kit(&stage.gpu)).unwrap();
            let camera = Orbit {
                target: Location::new(0., 1.5, 0.),
                yaw: 0.,
                pitch,
                range: 1.6,
                following: false,
                align: false,
                ..Orbit::default()
            };
            let last = (0..60)
                .map(|_| {
                    stage.time += 1. / 60.;
                    stage.among(&camera, SIZE, &[], &mut block).unwrap()
                })
                .last()
                .unwrap();
            let all: Vec<_> = (0..400)
                .map(|i| last.get_pixel(230 + i % 20, 125 + i / 20).0.map(linear))
                .collect();
            std::array::from_fn::<f64, 3, _>(|k| {
                all.iter().map(|v| v[k]).sum::<f64>() / all.len() as f64
            })
        };
        let [light, expected] = [light, expected].map(&mut seen);
        println!("{name}: {light:.3?}, expected {expected:.3?}");
        for (light, expected) in light.iter().zip(expected) {
            assert!(
                (light / expected - 1.).abs() < 0.07,
                "the {name} gets {light:.3} and not {expected:.3}"
            );
        }
    }
}

/// Asphalt sends little back, and most of what a car has below it lies in its shade. Half a metre
/// over a floor that the sun reaches beside its shadow, the underside of a plate gets no less than
/// the sum over that floor, and no more than if all of the floor saw all of the sky: a ray does not
/// ask how much of that is hidden from where it ends.
#[test]
fn the_underside_of_a_plate_gets_what_the_floor_sends_back() {
    let mut stage = Stage::new();
    let [false, true] = stage.ways()[..] else {
        return;
    };
    stage.world = Domain::new_empty(|_: [f64; 2]| Column::default());
    stage.rays = true;
    let shown = "return SCALE*behind_at(uv)/(0.318309886*0.8*frame.ambient.rgb);";
    // Ways down by the cosine to them. The floor there has the sun if the plate is not in its way,
    // and the sky that this does not hide: the share of a rectangle is the sum over its corners.
    let sum = "var sum=vec3f(0.);
        for(var i=0;i<4096;i++) {
            let high=sqrt((f32(i/64)+0.5)/64.);
            let turn=6.2831853*(f32(i%64)+0.5)/64.;
            let q=UP*sqrt(1.-high*high)/high*vec2f(cos(turn),sin(turn));
            let s=q+UP/frame.sun.y*frame.sun.xz;
            var hidden=0.;
            for(var k=0;k<4;k++) {
                let side=vec2f(f32(k&1),f32(k>>1))*2.-1.;
                let c=(vec2f(WIDE,LONG)-side*q)/UP;
                let r=sqrt(1.+c*c);
                hidden+=(c.x/r.x*atan(c.y/r.x)+c.y/r.y*atan(c.x/r.y))/6.2831853;
            }
            let lit=select(0.,1.,abs(s.x)>WIDE || abs(s.y)>LONG);
            sum+=FLOOR*((1.-HIDES*hidden)*frame.ambient.rgb+lit*frame.sun.y*frame.insolation.rgb*frame.ambient.w);
        }
        return SCALE*sum/(4096.*frame.ambient.rgb);";
    for (elevation, floor) in [(25., 0.05), (50., 0.05), (25., 0.4)] {
        stage.renderer.set_sun(
            &stage.gpu,
            Sun {
                azimuth: 90.,
                elevation,
            },
        );
        let mut plate = blocks(
            &stage,
            [1., 0.02, 2.5],
            [0.8; 3],
            [Location::new(0., 0.52, 0.)],
        );
        let mut seen = |finish: &str| {
            let finish = [
                ("SCALE", 0.1 / floor),
                ("UP", 0.5),
                ("WIDE", 1.),
                ("LONG", 2.5),
                ("FLOOR", floor),
            ]
            .iter()
            .fold(finish.to_owned(), |f, (a, b)| {
                f.replace(a, &format!("{b:.3}"))
            });
            stage
                .renderer
                .set_style(&stage.gpu, matt([floor; 3], &finish), &mut ())
                .unwrap();
            plate.restyle(&stage.renderer.kit(&stage.gpu)).unwrap();
            let camera = Orbit {
                target: Location::new(0., 0.5, 0.),
                yaw: 0.,
                pitch: -0.4,
                range: 0.8,
                following: false,
                align: false,
                ..Orbit::default()
            };
            let last = (0..60)
                .map(|_| {
                    stage.time += 1. / 60.;
                    stage.among(&camera, SIZE, &[], &mut plate).unwrap()
                })
                .last()
                .unwrap();
            let all: Vec<_> = (0..400)
                .map(|i| last.get_pixel(230 + i % 20, 125 + i / 20).0.map(linear))
                .collect();
            std::array::from_fn::<f64, 3, _>(|k| {
                floor / 0.1 * all.iter().map(|v| v[k]).sum::<f64>() / all.len() as f64
            })
        };
        let [light, least, most] = [
            shown,
            &sum.replace("HIDES", "1."),
            &sum.replace("HIDES", "0."),
        ]
        .map(&mut seen);
        println!("sun {elevation}, floor {floor}: {light:.4?}, expected {least:.4?} to {most:.4?}");
        for k in 0..3 {
            assert!(
                (0.95 * least[k]..1.05 * most[k]).contains(&light[k]),
                "sun {elevation}, floor {floor}: {light:.4?}, expected {least:.4?} to {most:.4?}"
            );
        }
    }
}

/// Rays into the sky go another way in each frame. While the game is paused nobody may see
/// that, whatever one does with the camera and the switch.
#[test]
fn a_paused_game_stands_still() {
    let mut stage = Stage::new();
    stage.world = trench();
    let from = |yaw| Orbit {
        target: Location::new(0., 1., 0.),
        yaw,
        pitch: 0.9,
        range: 5.,
        following: false,
        align: false,
        ..Orbit::default()
    };
    for rays in stage.ways() {
        stage.rays = rays;
        let mut frame = |rays: bool, yaw: f64, seconds: f64| {
            stage.rays = rays;
            stage.time += seconds;
            stage.seen(&from(yaw), SIZE, &[]).unwrap()
        };
        let running: Vec<_> = (0..40).map(|_| frame(rays, 0.4, 1. / 60.)).collect();
        assert!(
            !rays || running[38] != running[39],
            "nothing ever changes, so this shows nothing"
        );
        let paused = [(); 3].map(|_| frame(rays, 0.4, 0.));
        assert!(
            paused[0] == running[39] && paused[1] == paused[0] && paused[2] == paused[0],
            "{rays}: {:.4} levels",
            differ(&paused[0], &paused[2])
        );
        // Look elsewhere and back, and use the switch. Soon it stands still again.
        for (yaw, without) in [(0.7, 0), (0.4, 0), (0.4, 3)] {
            (0..without).for_each(|_| drop(frame(false, yaw, 0.)));
            (0..40).for_each(|_| drop(frame(rays, yaw, 0.)));
            let [first, second] = [(); 2].map(|_| frame(rays, yaw, 0.));
            assert!(
                first == second,
                "{rays}, {yaw}, {without}: {:.4} levels",
                differ(&first, &second)
            );
            let off = differ(&first, &paused[0]);
            assert!(
                yaw != 0.4 || off < 0.6,
                "{off:.2} levels beside the picture before"
            );
        }
    }
}

/// A card that follows no rays has shaders of its own, and draws the same picture as another
/// one with the switch off.
#[test]
fn a_card_without_rays_draws_the_same() {
    let mut stage = Stage::new();
    stage.renderer.follow_rays(&stage.gpu, &mut ()).unwrap();
    let image = stage.image();
    stage.gpu.rays = false;
    let format = wgpu::TextureFormat::Rgba8Unorm;
    stage.renderer = Renderer::new(
        &stage.gpu,
        SIZE,
        format,
        Style::natural(),
        Sun::default(),
        None,
    )
    .unwrap();
    let without = stage.image();
    assert!(
        image == without,
        "{:.3} levels between them",
        differ(&image, &without)
    );
}

/// Preparing a ray-traced look off-thread and applying it via `apply_prepared`
/// and `follow_style` must draw the same picture as synchronous `follow_rays`,
/// using the pre-compiled diffuse-bounce pipelines without recompiling on draw.
/// One after the other: without a card each renderer with rays takes 5 GB.
#[test]
fn prepared_ray_style_matches_synchronous_switch() {
    let settings = Settings {
        rays: true,
        picture: Picture {
            bounce: 1,
            reuse: true,
            filter: true,
            ..Default::default()
        },
        ..Settings::default()
    };

    let box_on = |gpu: &Gpu| {
        let corner = |x, y| SolidVertex {
            position: [x, y, 4.],
            normal: [0., 0., -1.],
            colour: [0.6, 0.25, 0.15],
            rough: 0.7,
            ..Default::default()
        };
        let verts = [
            corner(-0.6, 0.2),
            corner(0.6, 0.2),
            corner(0.6, 1.4),
            corner(-0.6, 1.4),
        ];
        let mut s = Solids::default();
        let shape = s.shape(gpu, &verts, &[0, 1, 2, 0, 2, 3]);
        s.show([Part {
            key: 1,
            shape,
            at: Location::ZERO,
            turn: [0., 0., 0., 1.],
        }]);
        s
    };
    let fourth = |stage: &mut Stage, solids: &mut Solids| {
        let camera = Orbit::chase(stage.world.pose());
        for _ in 0..3 {
            draw_settings(stage, &camera, SIZE, settings, solids);
        }
        draw_settings(stage, &camera, SIZE, settings, solids).0
    };
    let a = {
        let mut stage = Stage::new();
        let mut solids = box_on(&stage.gpu);
        stage
            .renderer
            .follow_rays(&stage.gpu, &mut solids)
            .expect("sync ray pipelines");
        fourth(&mut stage, &mut solids)
    };
    let b = {
        let mut stage = Stage::new();
        let prepared = stage
            .renderer
            .draft()
            .prepare(&stage.gpu, Style::natural(), true)
            .expect("prepared ray pipelines");
        let mut solids = box_on(&stage.gpu);
        let mut donor = Solids::default();
        donor
            .restyle(&prepared.kit(&stage.gpu))
            .expect("donor solids restyle");
        let rays = prepared.rays();
        stage.renderer.apply_prepared(&stage.gpu, prepared);
        solids.follow_style(&donor, rays);
        fourth(&mut stage, &mut solids)
    };
    let diff = differ(&a, &b);
    assert!(
        diff < 0.5,
        "prepared ray switch diverged by {diff:.3} levels"
    );
}

/// Once startup loading finishes, driving frames, resizes, resets, temporal
/// upscaling, undergrowth, distant wood streaming and off-thread ray switches
/// must build zero render or compute pipelines on the drawing thread.
#[test]
fn no_pipeline_is_made_on_the_draw_thread_after_load() {
    use oxel_ground_render::{
        Crowd, Floor, Upscale,
        crowd::{Coat, Corner, FarTree, Level},
    };

    let mut stage = Stage::new();
    let camera = Orbit::chase(stage.world.pose());
    let corner = |x, y| SolidVertex {
        position: [x, y, 4.],
        normal: [0., 0., -1.],
        colour: [0.6, 0.25, 0.15],
        rough: 0.7,
        ..Default::default()
    };
    let mut solids = Solids::default();
    let solid_shape = solids.shape(
        &stage.gpu,
        &[
            corner(-0.6, 0.2),
            corner(0.6, 0.2),
            corner(0.6, 1.4),
            corner(-0.6, 1.4),
        ],
        &[0, 1, 2, 0, 2, 3],
    );
    solids.show([Part {
        key: 1,
        shape: solid_shape,
        at: Location::ZERO,
        turn: [0., 0., 0., 1.],
    }]);
    let mut crowd = Crowd::default();
    let coat = crowd.coat(&Coat {
        colours: [[0.2, 0.4, 0.15]; 2],
        turns: None,
        rough: 0.8,
        sheet: None,
        skin: None,
    });
    let tri = |p: [f32; 3]| Corner {
        position: p,
        arm: [0.; 3],
        rank: 0.,
        grows: false,
        normal: [0., 1., 0.],
        uv: [0.; 2],
        tone: 0.5,
        open: 1.,
        cut: false,
        hangs: 0.,
        flutter: 0.,
        limb: 0.,
        coat,
        core: true,
        second: false,
        firm: true,
        lies: false,
    };
    let tree_shape = crowd.shape(
        &stage.gpu,
        &[Level {
            corners: vec![tri([0., 0., 0.]), tri([1., 0., 0.]), tri([0., 2., 0.])],
            indices: vec![0, 1, 2],
            until: f32::INFINITY,
            whole: f32::INFINITY,
            least: 1.,
        }],
    );
    let mut floor = Floor::default();
    let kit = stage.renderer.kit(&stage.gpu);
    solids.restyle(&kit).expect("solids load");
    crowd.restyle(&kit).expect("crowd load");
    floor.restyle(&kit).expect("floor load");
    assert!(floor.lay(&stage.gpu, [0; 2], &[[0; 3]]));

    // Loading is over: watch the drawing thread from here on.
    let watch = Gpu::watch_pipelines_on_thread();

    // Streaming distant wood tiles must reuse precompiled compute pipelines.
    crowd.set_far_tile_side(256.);
    let far_tree = FarTree::pack([32768, 32768], 0., [1., 1.], tree_shape, [0, 128, 255])
        .expect("far tree fits");
    crowd.set_far_tile(&stage.gpu, [0, 0], Location::new(0., 0., 300.), &[far_tree]);

    let mut base = Settings::default();
    base.culling.occlusion = true;
    // First draw with undergrowth + occlusion (4x MSAA).
    let _ = draw_settings(&mut stage, &camera, SIZE, base, &mut floor);
    // Toggle temporal upscaling (1-sample occlusion + Temporal compute) with distant wood.
    let mut upscaled = base;
    upscaled.picture.upscale = Upscale::Quality;
    let _ = draw_settings(&mut stage, &camera, SIZE, upscaled, &mut crowd);
    // Window resize and renderer reset must keep compiled occlusion & temporal pipelines.
    let smaller = [SIZE[0] - 32, SIZE[1] - 16];
    let _ = draw_settings(&mut stage, &camera, smaller, upscaled, &mut solids);
    stage.renderer.reset();
    let _ = draw_settings(&mut stage, &camera, SIZE, upscaled, &mut solids);

    // Off-thread ray switch: compile on a helper thread, swap and draw all bounce modes.
    let draft = stage.renderer.draft();
    let aside = stage.gpu.beside();
    let (prepared, donor) = std::thread::spawn(move || {
        let prepared = draft
            .prepare(&aside, Style::natural(), true)
            .expect("off-thread ray pipelines");
        let mut donor = Solids::default();
        donor
            .restyle(&prepared.kit(&aside))
            .expect("off-thread solids");
        (prepared, donor)
    })
    .join()
    .expect("helper thread finished");
    let active = prepared.rays();
    stage.renderer.apply_prepared(&stage.gpu, prepared);
    solids.follow_style(&donor, active);

    for (reuse, filter) in [(true, true), (true, false), (false, false)] {
        let mut ray_settings = base;
        ray_settings.rays = true;
        ray_settings.picture.bounce = 1;
        ray_settings.picture.reuse = reuse;
        ray_settings.picture.filter = filter;
        for _ in 0..2 {
            let _ = draw_settings(&mut stage, &camera, SIZE, ray_settings, &mut solids);
        }
    }
    // Resize while ray-tracing is active must reuse precompiled bounce pipelines.
    let mut ray_filtered = base;
    ray_filtered.rays = true;
    ray_filtered.picture.bounce = 1;
    let _ = draw_settings(&mut stage, &camera, smaller, ray_filtered, &mut solids);

    // Off-thread switch back to non-ray style.
    let draft = stage.renderer.draft();
    let aside = stage.gpu.beside();
    let (prepared, donor) = std::thread::spawn(move || {
        let prepared = draft
            .prepare(&aside, Style::natural(), false)
            .expect("off-thread non-ray pipelines");
        let mut donor = Solids::default();
        donor
            .restyle(&prepared.kit(&aside))
            .expect("off-thread solids");
        (prepared, donor)
    })
    .join()
    .expect("helper thread finished");
    let active = prepared.rays();
    stage.renderer.apply_prepared(&stage.gpu, prepared);
    solids.follow_style(&donor, active);
    let _ = draw_settings(&mut stage, &camera, SIZE, base, &mut solids);

    let built = watch.into_builds();
    assert!(
        built.is_empty(),
        "pipelines were built on the draw thread after load: {built:#?}"
    );
}

#[test]
fn a_solid_shows_and_a_lid_hides_only_what_lies_behind_it() {
    let mut stage = Stage::new();
    let camera = Orbit::chase(stage.world.pose());
    // A square that faces the camera, a metre wide, shining in one colour.
    let square = |colour| {
        let corner = |x, y| SolidVertex {
            position: [x, y, 0.],
            normal: [0., 0., 1.],
            colour,
            rough: 1.,
            glow: 4.,
            ..Default::default()
        };
        [
            corner(-0.5, -0.5),
            corner(0.5, -0.5),
            corner(0.5, 0.5),
            corner(-0.5, 0.5),
        ]
    };
    let indices = [0, 1, 2, 0, 2, 3];
    let mut solids = Solids::default();
    let green = solids.shape(&stage.gpu, &square([0., 1., 0.]), &indices);
    let lid = solids.lid(&stage.gpu, &square([1., 0., 0.]), &indices);
    solids.restyle(&stage.renderer.kit(&stage.gpu)).unwrap();
    let turn =
        glam::DQuat::from_rotation_y(camera.yaw) * glam::DQuat::from_rotation_x(camera.pitch);
    let part = |shape, near: f64| {
        let way = camera.eye().relative_to(camera.target).map(|v| v * near);
        Part {
            key: shape as u64 + 1,
            shape,
            at: camera.target.translated(way),
            turn: turn.to_array(),
        }
    };
    let mut image = |parts: Vec<Part>, occlusion| {
        solids.show(parts);
        let target = offscreen(&stage.gpu.device, SIZE);
        let mut commands = stage.gpu.device.create_command_encoder(&Default::default());
        stage.world.mesh(camera.target, 1800., 2, &mut stage.mesh);
        let lens = camera.lens(stage.mesh.anchor, SIZE, f64::MIN);
        let scene = Scene {
            mesh: &stage.mesh,
            particles: &[],
            imprints: None,
            foam: &[],
            swell: None,
            wakes: &[],
            churns: &[],
            flames: &[],
            globe: None,
            lens: &lens,
            settings: Settings {
                culling: oxel_ground_render::Culling {
                    occlusion,
                    ..Default::default()
                },
                ..Settings::default()
            },
        };
        let view = target.create_view(&Default::default());
        stage
            .renderer
            .draw(&stage.gpu, &mut commands, &view, scene, &mut solids);
        stage.gpu.queue.submit([commands.finish()]);
        stage.gpu.screenshot(&target).unwrap()
    };
    let alone = image(vec![part(green, 0.4)], false);
    assert!(greens(&alone) > 1500, "{} green pixels", greens(&alone));
    // The lid hides neither the green square behind it nor shows itself.
    let covered = image(vec![part(green, 0.4), part(lid, 0.5)], false);
    assert!(
        greens(&covered).abs_diff(greens(&alone)) < 30,
        "{} green pixels under a lid",
        greens(&covered)
    );
    // Reuse a near lid's depth twice. Its invisible plane must never
    // suppress a newly revealed patch of the solid behind it.
    let hidden = vec![part(green, 0.4), part(lid, 0.85)];
    let reference = image(hidden.clone(), false);
    for _ in 0..2 {
        assert!(image(hidden.clone(), true) == reference);
    }
    let empty = image(vec![], false);
    let lidded = image(vec![part(lid, 0.5)], false);
    let changed = empty
        .pixels()
        .zip(lidded.pixels())
        .filter(|(a, b)| a != b)
        .count();
    assert!(
        changed > 1500,
        "the ground shows through a lid, {changed} pixels differ"
    );
}

/// A lake 3 m deep under a camera that looks along it at a slope.
struct Pond {
    stage: Stage,
}
impl Pond {
    fn new() -> Self {
        let mut stage = Stage::new();
        stage.world = Domain::new_empty(|_: [f64; 2]| Column {
            height: -3.,
            soil: [0., 0.5, 0., 0.],
            water_level: Some(0.),
            ..Column::default()
        });
        Self { stage }
    }
    /// The picture with the middle of the lens at a height over the water.
    fn at(&mut self, height: f64, pitch: f64, particles: &[Particle]) -> image::RgbaImage {
        let (s, c) = f64::sin_cos(pitch);
        // The glass is 7 cm in front of the eye.
        let eye = height + 0.07 * s;
        let target = Location::new(0., eye - 4. * s, 4. * c);
        let camera = Orbit {
            target,
            yaw: 0.,
            pitch,
            range: 4.,
            following: false,
            align: false,
            ..Orbit::default()
        };
        self.stage
            .seen(&camera, SIZE, particles)
            .expect("a window with an area is drawn")
    }
}
fn differ(a: &image::RgbaImage, b: &image::RgbaImage) -> f64 {
    let sum: u32 = a
        .as_raw()
        .iter()
        .zip(b.as_raw())
        .map(|(a, b)| u32::from(a.abs_diff(*b)))
        .sum();
    f64::from(sum) / a.as_raw().len() as f64
}

#[test]
fn the_water_climbs_over_the_lens_without_a_jump() {
    let mut pond = Pond::new();
    // The lens is 62 mm high. Sink through it in steps of 2 mm.
    for pitch in [0., 0.5, -0.2] {
        let film: Vec<_> = (-25..=25)
            .map(|i| pond.at(-0.002 * f64::from(i), pitch, &[]))
            .collect();
        let steps: Vec<f64> = film.windows(2).map(|w| differ(&w[0], &w[1])).collect();
        let whole = differ(&film[0], &film[50]);
        let most = steps.iter().copied().fold(0., f64::max);
        // The bed looks much the same from below, only tinted and softer.
        assert!(whole > 10., "both worlds look alike at {pitch}, {whole}");
        // The bed close by moves with every step, and the line by 3 % of the
        // picture on top. The next step has to do about the same.
        let jerk = steps
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0., f64::max);
        assert!(
            most < steps[0] + 0.2 * whole && jerk < 0.1 * whole,
            "a jump at {pitch}: {steps:?}"
        );
    }
    // White sky over black water, which would mirror it too.
    let style = flat(
        "vec3f(0.)",
        "return vec3f(0.);",
        "fn style_depths(d:Depths)->vec3f { return vec3f(0.); }",
    );
    pond.stage
        .renderer
        .set_style(&pond.stage.gpu, style, &mut ())
        .unwrap();
    let rows: Vec<_> = (-3..=3)
        .map(|i| horizon(&pond.at(0.008 * f64::from(i), 0., &[]))[SIZE[0] as usize / 2])
        .collect();
    assert!(
        rows.windows(2).all(|w| w[1] >= w[0]) && rows[6] > rows[0] + 60,
        "{rows:?}"
    );
}

/// One colour for each thing, and nothing between it and the eye.
fn flat(ground: &str, water: &str, depths: &str) -> Style {
    Style {
        name: "Flat".into(),
        light: "fn style_light(m:Material,p:vec3f,n:vec3f,sun:f32,env:vec3f)->vec3f { return m.albedo; }".into(),
        ground: format!("fn style_ground(g:Ground)->Material {{ return material({ground},1.,0.,g.n); }}").into(),
        water: format!("fn style_water(w:Water)->vec3f {{ {water} }}").into(),
        depths: format!("{depths} fn style_roof(w:Water)->vec3f {{ return vec3f(0.); }}").into(),
        sky: "fn style_sky(ray:vec3f)->vec3f { return vec3f(1.); }".into(),
        air: "fn style_air(p:vec3f,c:vec3f)->vec3f { return c; }".into(),
        finish: "fn style_finish(uv:vec2f)->vec3f { return behind_at(uv); }".into(),
        ..Style::natural()
    }
}

/// While the lens crossed the surface, single pictures showed a lake without its
/// water, or a bank in the air as if it stood in the lake.
#[test]
fn nothing_shows_without_the_water_before_it() {
    let mut pond = Pond::new();
    // A bank rises out of the water 3 m ahead.
    pond.stage.world = Domain::new_empty(|[_, z]: [f64; 2]| Column {
        height: (1.5 * z - 4.5).clamp(-1., 1.5),
        soil: [0., 0.5, 0., 0.],
        water_level: Some(0.),
        ..Column::default()
    });
    // Red is the bed without water before it, and what stands in the air seen from
    // below without the surface before it.
    let style = flat(
        "select(vec3f(0.5),vec3f(1.,0.,0.),g.p.y+frame.phase.z<-0.05)",
        "return vec3f(0.,0.,1.);",
        "fn style_depths(d:Depths)->vec3f {
            return select(vec3f(0.,1.,0.),vec3f(1.,0.,0.),d.solid>0.5 && water_over(d.p)<-0.02);
        }",
    );
    pond.stage
        .renderer
        .set_style(&pond.stage.gpu, style, &mut ())
        .unwrap();
    let count = |image: &image::RgbaImage, k: usize| {
        image
            .pixels()
            .filter(|p| p[k] > 150 && p[(k + 1) % 3] < 90 && p[(k + 2) % 3] < 90)
            .count()
    };
    let mut both = 0;
    for pitch in [0., -0.25, 0.2] {
        for i in -18..=18 {
            // Ripples of another moment lap at the glass in each picture.
            pond.stage.time += 0.37;
            let height = 0.002 * f64::from(i);
            let image = pond.at(height, pitch, &[]);
            let [red, green, blue] = [0, 1, 2].map(|k| count(&image, k));
            assert_eq!(red, 0, "{red} red pixels at {height} m and {pitch}");
            both += usize::from(green > 500 && blue > 500);
        }
    }
    assert!(both > 10, "only {both} pictures show both sides");
}

/// Rows of sky over each column of the picture.
fn horizon(image: &image::RgbaImage) -> Vec<u32> {
    (0..SIZE[0])
        .map(|x| {
            (0..SIZE[1])
                .find(|&y| image.get_pixel(x, y)[2] <= 140)
                .unwrap_or(SIZE[1])
        })
        .collect()
}

#[test]
fn a_lens_that_has_come_up_shows_the_world_as_it_is() {
    let [mut wet, mut dry] = [Pond::new(), Pond::new()];
    // White sky over black water: ripples on it are no horizon.
    let black = "vec3f(0.)";
    for Pond { stage } in [&mut wet, &mut dry] {
        let style = flat(
            black,
            "return vec3f(0.);",
            "fn style_depths(d:Depths)->vec3f { return vec3f(0.); }",
        );
        stage
            .renderer
            .set_style(&stage.gpu, style, &mut ())
            .unwrap();
    }
    wet.at(-0.3, 0., &[]);
    let mut moved = 0.;
    for time in [0.1, 0.13, 0.2, 0.3, 0.5, 0.8, 1.3, 2.2] {
        (wet.stage.time, dry.stage.time) = (time, time);
        let [a, b] = [&mut wet, &mut dry].map(|pond| pond.at(0.3, 0., &[]));
        let mut off: Vec<u32> = horizon(&a)
            .into_iter()
            .zip(horizon(&b))
            .map(|(a, b)| a.abs_diff(b))
            .collect();
        off.sort_unstable();
        // But for a few drops, by less than one degree, which are five rows.
        let most = off[off.len() * 85 / 100];
        assert!(most <= 5, "the horizon is {most} rows off after {time} s");
        moved = f64::max(moved, differ(&a, &b));
    }
    assert!(moved > 0.05, "no water is left on the glass");
    (wet.stage.time, dry.stage.time) = (3., 3.);
    assert!(differ(&wet.at(0.3, 0., &[]), &dry.at(0.3, 0., &[])) < 1e-9);
}

/// Close to the eye the mirrored bed lies beside the picture, and a flat colour stood
/// in for it there.
#[test]
fn the_surface_mirrors_one_bed_from_near_to_far() {
    let mut pond = Pond::new();
    pond.stage.world = Domain::new_empty(|_: [f64; 2]| Column {
        height: -0.8,
        soil: [0., 0.5, 0., 0.],
        water_level: Some(0.),
        ..Column::default()
    });
    let tiles = Style {
        name: "Tiles".into(),
        light: "fn style_light(m:Material,p:vec3f,n:vec3f,sun:f32,env:vec3f)->vec3f { return m.albedo; }".into(),
        ground: "fn style_ground(g:Ground)->Material {
            return material(vec3f(step(0.,sin(8.*g.p.x)*sin(8.*g.p.z))),1.,0.,g.n);
        }".into(),
        finish: "fn style_finish(uv:vec2f)->vec3f { return behind_at(uv); }".into(),
        ..Style::natural()
    };
    pond.stage
        .renderer
        .set_style(&pond.stage.gpu, tiles, &mut ())
        .unwrap();
    // Up at the surface from below it, and nothing of the bed itself in the picture.
    let image = pond.at(-0.35, -0.3, &[]);
    for band in 0..4 {
        let rows = band * SIZE[1] / 8..(band + 1) * SIZE[1] / 8;
        let mut green: Vec<u8> = rows
            .flat_map(|y| (0..SIZE[0]).map(move |x| (x, y)))
            .map(|(x, y)| image.get_pixel(x, y)[1])
            .collect();
        green.sort_unstable();
        let [dark, bright] = [1, 9].map(|k| green[green.len() * k / 10]);
        assert!(
            bright > dark.saturating_add(25),
            "band {band} from the top has no tiles, {dark} to {bright}"
        );
    }
}

#[test]
fn red_goes_first_and_what_is_thrown_stays_in_the_air() {
    let mut pond = Pond::new();
    let under = pond.at(-1.2, 0.35, &[]);
    let mean = |image: &image::RgbaImage| {
        let mut sum = [0.; 3];
        image.pixels().for_each(|p| {
            (0..3).for_each(|k| sum[k] += f64::from(p[k]) / f64::from(SIZE[0] * SIZE[1]))
        });
        sum
    };
    let [red, green, blue] = mean(&under);
    assert!(green > 1.4 * red && blue > red, "{red} {green} {blue}");
    // Spray right in front of the eye, over and under the surface.
    let spray = |y| Particle {
        position: Location::new(0., y, 2.),
        drop_diameter: 0.01,
        radius: 0.2,
        scatter: 0.3,
        water: true,
        ..Default::default()
    };
    let shows = |a: &image::RgbaImage, b: &image::RgbaImage| {
        a.pixels().zip(b.pixels()).filter(|(a, b)| a != b).count()
    };
    let over = pond.at(0.6, 0., &[]);
    assert!(shows(&over, &pond.at(0.6, 0., &[spray(0.6)])) > 2000);
    assert_eq!(shows(&under, &pond.at(-1.2, 0.35, &[spray(-1.9)])), 0);
}

#[test]
fn churned_water_shows_where_it_lies_and_hands_over_at_its_rim() {
    use oxel_ground_render::Churn;
    let mut pond = Pond::new();
    let stage = &mut pond.stage;
    let camera = Orbit {
        target: Location::ZERO,
        yaw: 0.,
        pitch: 1.5,
        range: 12.,
        following: false,
        align: false,
        ..Orbit::default()
    };
    stage.world.mesh(camera.target, 1800., 2, &mut stage.mesh);
    let lens = camera.lens(stage.mesh.anchor, SIZE, f64::MIN);
    let side = 128;
    let foam = |share: f32| -> Vec<[f32; 4]> { vec![[0.01, share, 0., 0.]; side * side] };
    let mut draw = |churns: &[Churn<'_>]| {
        let target = offscreen(&stage.gpu.device, SIZE);
        let mut commands = stage.gpu.device.create_command_encoder(&Default::default());
        let scene = Scene {
            mesh: &stage.mesh,
            particles: &[],
            imprints: None,
            foam: &[],
            swell: None,
            wakes: &[],
            churns,
            flames: &[],
            globe: None,
            lens: &lens,
            settings: Settings::default(),
        };
        stage.renderer.draw(
            &stage.gpu,
            &mut commands,
            &target.create_view(&Default::default()),
            scene,
            &mut (),
        );
        stage.gpu.queue.submit([commands.finish()]);
        stage.gpu.screenshot(&target).unwrap()
    };
    let (white, half) = (foam(0.95), foam(0.95));
    let (clear, milky) = (
        vec![[0.; 4]; side * side],
        vec![[0., 0., 0., 13.]; side * side],
    );
    let block = |cell: f64, top, stamp, beyond| Churn {
        at: Location::ZERO.translated([-0.5 * cell * side as f64, 0., -0.5 * cell * side as f64]),
        cell,
        side,
        rim: 0.3,
        top,
        flow: &clear,
        stamp,
        beyond,
    };
    let bright = |i: &image::RgbaImage| i.pixels().filter(|p| p[0] > 120).count();
    let calm = bright(&draw(&[]));
    let one = bright(&draw(&[block(0.02, &white, 1, false)]));
    let both = bright(&draw(&[
        block(0.02, &white, 1, false),
        block(0.04, &half, 2, true),
    ]));
    // The picture is 10.7 m high, so the squares are 69 and 139 pixels wide.
    assert!(one > calm + 1500, "{calm} bright pixels, then {one}");
    assert!(
        both > calm + 3 * (one - calm),
        "{one} bright pixels, then {both}"
    );
    // Bubbles below show without any foam above them.
    let still = foam(0.);
    let below = bright(&draw(&[Churn {
        flow: &milky,
        ..block(0.02, &still, 4, false)
    }]));
    assert!(below > calm + 1500, "{calm} bright pixels, then {below}");
    // Two that lie on each other hand over instead of adding up.
    let twice = draw(&[block(0.02, &white, 1, false), block(0.02, &half, 3, true)]);
    assert!(differ(&twice, &draw(&[block(0.02, &white, 1, false)])) < 0.5);
}

/// The pond from straight above with foam on it, `range` metres away.
fn foamy(pond: &mut Pond, foam: &oxel_ground::foam::Foam, range: f64) -> image::RgbaImage {
    let stage = &mut pond.stage;
    let camera = Orbit {
        target: Location::ZERO,
        yaw: 0.,
        pitch: 1.5,
        range,
        following: false,
        align: false,
        ..Orbit::default()
    };
    stage.world.mesh(camera.target, 1800., 2, &mut stage.mesh);
    let lens = camera.lens(stage.mesh.anchor, SIZE, f64::MIN);
    let target = offscreen(&stage.gpu.device, SIZE);
    let mut commands = stage.gpu.device.create_command_encoder(&Default::default());
    let scene = Scene {
        mesh: &stage.mesh,
        particles: &[],
        imprints: None,
        foam: &foam.shown().collect::<Vec<_>>(),
        swell: None,
        wakes: &[],
        churns: &[],
        flames: &[],
        globe: None,
        lens: &lens,
        settings: Settings::default(),
    };
    let view = target.create_view(&Default::default());
    stage
        .renderer
        .draw(&stage.gpu, &mut commands, &view, scene, &mut ());
    stage.gpu.queue.submit([commands.finish()]);
    stage
        .gpu
        .screenshot(&target)
        .expect("the picture comes back from the card")
}
/// So many layers of foam all over the middle of the pond.
fn layers(count: f64) -> oxel_ground::foam::Foam {
    let mut foam = oxel_ground::foam::Foam::default();
    let radius = 40.;
    let froth = oxel_ground::systems::Froth {
        foam: count * PI * radius * radius,
        ..Default::default()
    };
    foam.add(Location::ZERO, Location::ZERO, radius, froth);
    foam
}
/// Mean brightness of squares of this many pixels in the middle of a picture.
fn squares(image: &image::RgbaImage, side: u32) -> Vec<f64> {
    let (across, down) = (320 / side, 200 / side);
    (0..across * down)
        .map(|i| {
            let (x, y) = (80 + i % across * side, 35 + i / across * side);
            let sum: f64 = (0..side * side)
                .map(|k| f64::from(image.get_pixel(x + k % side, y + k / side)[1]))
                .sum();
            sum / f64::from(side * side)
        })
        .collect()
}
fn mean_and_spread(all: &[f64]) -> (f64, f64) {
    let mean = all.iter().sum::<f64>() / all.len() as f64;
    let spread = all.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / all.len() as f64;
    (mean, spread.sqrt())
}

/// Dense foam is broken white with shade in it at the width of a finger and of an arm. It is
/// neither a sheet of paper nor cotton wool.
#[test]
fn dense_foam_is_no_smooth_slab() {
    let mut pond = Pond::new();
    // A pixel is 2 cm wide.
    let image = foamy(&mut pond, &layers(3.), 6.);
    let (fine, wide) = (squares(&image, 1), squares(&image, 16));
    let (mean, all) = mean_and_spread(&fine);
    let (_, broad) = mean_and_spread(&wide);
    println!("dense foam: {mean:.0} on average, spread {all:.1}, of squares {broad:.1}");
    assert!(mean > 120., "it is no longer white: {mean}");
    assert!(all > 14., "a slab: {all}");
    assert!(broad > 5., "the same everywhere: {broad}");
}

/// Its pattern may not make a wash paler or whiter as one comes nearer.
#[test]
fn foam_is_as_white_from_near_as_from_afar() {
    let mut pond = Pond::new();
    for count in [0.25, 1., 3.] {
        let foam = layers(count);
        let bare = oxel_ground::foam::Foam::default();
        let white: Vec<f64> = [3., 9., 30.]
            .map(|range| {
                let [with, without] = [&foam, &bare]
                    .map(|f| mean_and_spread(&squares(&foamy(&mut pond, f, range), 1)).0);
                with - without
            })
            .to_vec();
        println!("{count} layers add {white:.0?} from 3, 9 and 30 m");
        let far = white[2];
        assert!(far > 8., "{count} layers do not show: {white:?}");
        assert!(
            white.iter().all(|w| (w / far - 1.).abs() < 0.3),
            "{count} layers add {white:?} from 3, 9 and 30 m"
        );
    }
}

/// A tile knows how long it has waited for its next step. The bare water beside it has no tile
/// and does not wait, or it would show what drifts a metre upstream.
#[test]
fn bare_water_beside_a_tile_of_foam_stays_bare() {
    let mut pond = Pond::new();
    let mut foam = oxel_ground::foam::Foam::default();
    let lay = |foam: &mut oxel_ground::foam::Foam, x: f64, z: f64| {
        let at = Location::ZERO.translated([x, 0., z]);
        let froth = oxel_ground::systems::Froth {
            foam: 10.,
            ..Default::default()
        };
        foam.add(at, at, 0.4, froth);
    };
    let stream = |_: Location| [1.5, 0., 3.];
    // Some far away, so that the count of beats goes on.
    for _ in 0..60 {
        lay(&mut foam, 0., 60.);
        foam.follow(1. / 15., &stream);
    }
    // As far from the next tile that it does not wake it.
    lay(&mut foam, -0.9, 0.5);
    foam.follow(1. / 15., &stream);
    let bare = foamy(&mut pond, &oxel_ground::foam::Foam::default(), 5.);
    let with = foamy(&mut pond, &foam, 5.);
    // Looking along +Z, +X lies on the left, and the tile ends in the middle.
    let changed = |columns: std::ops::Range<u32>| {
        columns
            .flat_map(|x| (0..SIZE[1]).map(move |y| (x, y)))
            .filter(|&(x, y)| bare.get_pixel(x, y)[0].abs_diff(with.get_pixel(x, y)[0]) > 12)
            .count()
    };
    let [beside, on] = [changed(180..SIZE[0] / 2 - 1), changed(SIZE[0] / 2..SIZE[0])];
    println!("{on} pixels of foam, and {beside} beside its tile");
    assert!(on > 500 && beside == 0, "{on} of foam, {beside} beside it");
}

/// The world moves its foam 15 times a second. A picture between two steps shows it on its way.
#[test]
fn foam_goes_on_between_its_steps() {
    let mut pond = Pond::new();
    let mut foam = layers(0.7);
    let stream = |_: Location| [0.9, 0., 3.];
    for _ in 0..30 {
        foam.follow(1. / 15., &stream);
    }
    let mut last = foamy(&mut pond, &foam, 5.);
    let steps: Vec<f64> = (0..8)
        .map(|_| {
            foam.follow(1. / 60., &stream);
            let now = foamy(&mut pond, &foam, 5.);
            differ(&std::mem::replace(&mut last, now.clone()), &now)
        })
        .collect();
    let [least, most] = [f64::min, f64::max].map(|f| steps.iter().copied().reduce(f).unwrap());
    println!("levels from frame to frame: {steps:.2?}");
    assert!(
        least > 0.5 * most && most > 0.5,
        "it stands and leaps: {steps:.2?}"
    );
}

#[test]
fn a_dive_leaves_nothing_on_the_water() {
    // The pool seen from below stayed in the picture that the surface lays over its bed.
    let [mut wet, mut dry] = [Stage::new(), Stage::new()];
    let pool = |_: [f64; 2]| Column {
        soil: [0., 0.3, 0., 0.],
        water_level: Some(2.3),
        ..Default::default()
    };
    let target = Location::new(0., 1.6, 0.);
    let above = Orbit {
        target,
        yaw: 0.4,
        pitch: 0.7,
        range: 4.,
        following: false,
        align: false,
        ..Orbit::default()
    };
    let below = above.with_eye_at(1.4);
    let differs = |a: &image::RgbaImage, b: &image::RgbaImage| {
        a.as_raw()
            .iter()
            .zip(b.as_raw())
            .map(|(a, b)| a.abs_diff(*b))
            .max()
            .unwrap()
    };
    // Shadows and haze remember a few pictures.
    let still = |stage: &mut Stage, time: f64| {
        stage.time = time;
        (0..12)
            .map(|_| stage.seen(&above, SIZE, &[]).unwrap())
            .last()
            .unwrap()
    };
    for stage in [&mut wet, &mut dry] {
        stage.world = Domain::new_box(pool, [[-6., -6.], [6., 6.]]);
        still(stage, 0.);
    }
    let sunk = wet.seen(&below, SIZE, &[]).unwrap();
    // The last drops on the lens are gone by then.
    let [after, never] = [&mut wet, &mut dry].map(|stage| still(stage, 3.));
    assert!(differs(&never, &sunk) > 30, "the eye was not below");
    assert!(
        differs(&never, &after) <= 3,
        "{} of 255 is left of the dive",
        differs(&never, &after)
    );
}

fn draw_settings(
    stage: &mut Stage,
    camera: &Orbit,
    size: [u32; 2],
    settings: Settings,
    actors: &mut dyn Actors,
) -> (image::RgbaImage, oxel_ground_render::camera::Lens) {
    stage.world.mesh(camera.target, 1800., 2, &mut stage.mesh);
    draw_prepared(stage, camera, size, settings, actors, &[])
}

fn draw_prepared(
    stage: &mut Stage,
    camera: &Orbit,
    size: [u32; 2],
    settings: Settings,
    actors: &mut dyn Actors,
    particles: &[Particle],
) -> (image::RgbaImage, oxel_ground_render::camera::Lens) {
    let floor = stage.world.sample(camera.eye()).height;
    let lens = camera.lens(stage.mesh.anchor, size, floor);
    let target = offscreen(&stage.gpu.device, size);
    let mut commands = stage.gpu.device.create_command_encoder(&Default::default());
    stage.renderer.draw(
        &stage.gpu,
        &mut commands,
        &target.create_view(&Default::default()),
        Scene {
            mesh: &stage.mesh,
            particles,
            imprints: Some(stage.world.imprints()),
            foam: &[],
            swell: None,
            wakes: &[],
            churns: &[],
            flames: &stage.flames,
            globe: None,
            lens: &lens,
            settings,
        },
        actors,
    );
    stage.gpu.queue.submit([commands.finish()]);
    (
        stage
            .gpu
            .screenshot(&target)
            .expect("the pixels come back from the GPU"),
        lens,
    )
}

fn read_motion(gpu: &Gpu, texture: &wgpu::Texture) -> Vec<[f32; 2]> {
    let raw = gpu
        .read_pixels(texture)
        .expect("the pixels come back from the GPU");
    bytemuck::cast_slice::<u8, [f32; 2]>(&raw).to_vec()
}

fn read_depth(gpu: &Gpu, texture: &wgpu::Texture) -> Vec<f32> {
    let raw = gpu
        .read_pixels(texture)
        .expect("the pixels come back from the GPU");
    bytemuck::cast_slice::<u8, f32>(&raw).to_vec()
}

fn read_half4(gpu: &Gpu, texture: &wgpu::Texture) -> Vec<[f32; 4]> {
    let raw = gpu
        .read_pixels(texture)
        .expect("the pixels come back from the GPU");
    bytemuck::cast_slice::<u8, [u16; 4]>(&raw)
        .iter()
        .map(|q| q.map(|u| half::f16::from_bits(u).to_f32()))
        .collect()
}

fn project_px(vp: glam::DMat4, p: glam::DVec3, size: [u32; 2]) -> Option<glam::DVec2> {
    let c = vp * p.extend(1.);
    if c.w <= 1e-6 {
        return None;
    }
    let ndc = c.truncate() / c.w;
    Some(glam::DVec2::new(
        (ndc.x * 0.5 + 0.5) * f64::from(size[0]),
        (-ndc.y * 0.5 + 0.5) * f64::from(size[1]),
    ))
}

fn unproject_px(inv_vp: glam::DMat4, x: u32, y: u32, z: f32, size: [u32; 2]) -> glam::DVec3 {
    let ndc_x = (f64::from(x) + 0.5) / f64::from(size[0]) * 2. - 1.;
    let ndc_y = 1. - (f64::from(y) + 0.5) / f64::from(size[1]) * 2.;
    let w = inv_vp * glam::DVec4::new(ndc_x, ndc_y, f64::from(z), 1.);
    w.truncate() / w.w
}

#[test]
fn airborne_motion_returns_to_the_previous_picture() {
    let mut stage = Stage::new();
    stage.world = Domain::new_empty(|_: [f64; 2]| Column::default());
    let camera = Orbit {
        target: Location::new(0., 2., 0.),
        yaw: 0.,
        pitch: 0.,
        range: 8.,
        following: false,
        align: false,
        ..Default::default()
    };
    let settings = Settings {
        targets: true,
        ..Settings::default()
    };
    stage.world.mesh(camera.target, 1800., 2, &mut stage.mesh);
    for (kind, r) in [("stone", 0.4), ("grains", 0.02), ("flame", 0.)] {
        let mut first = None;
        for x in [-0.25, 0.25] {
            let particle = Particle {
                position: Location::new(x, 2., 0.),
                id: 7,
                solid_radius: r,
                radius: r,
                solid_count: if r < 0.1 { 100. } else { 1. },
                scatter: if r < 0.1 { 0.25 } else { 0. },
                orientation: [0., 0., 0., 1.],
                ..Default::default()
            };
            stage.flames.clear();
            if r == 0. {
                stage.flames.push(Flame {
                    at: Location::new(x, 3., 0.),
                    way: [0., -1., 0.],
                    exit: 0.5,
                    width: 0.6,
                    length: 2.,
                    opens: 0.05,
                    mouth: [30., 20., 10.],
                    body: [20., 10., 5.],
                    tail: [10., 5., 2.],
                    seed: 7,
                    ..Default::default()
                });
            }
            let (now, lens) = draw_prepared(
                &mut stage,
                &camera,
                SIZE,
                settings,
                &mut (),
                if r == 0. {
                    &[]
                } else {
                    std::slice::from_ref(&particle)
                },
            );
            let Some(old): Option<image::RgbaImage> = first.take() else {
                first = Some(now);
                continue;
            };
            let motion = read_motion(&stage.gpu, stage.renderer.targets().unwrap().motion);
            let centre = |x| project_px(lens.view_proj_f64, glam::dvec3(x, 2., 0.), SIZE).unwrap();
            let travel = (centre(x) - centre(-x)).x as f32;
            let mut count = 0;
            let mut hit = 0;
            for ((x, y, p), v) in now.enumerate_pixels().zip(motion) {
                if !oxel_ground_render::motion_known(v) || v[0].abs() < 1. {
                    continue;
                }
                count += 1;
                let [u, vv] = (glam::vec2(x as f32, y as f32) - glam::Vec2::from(v))
                    .round()
                    .as_uvec2()
                    .to_array();
                let err = |q: &image::Rgba<u8>| {
                    (0..3).map(|i| u32::from(p[i].abs_diff(q[i]))).sum::<u32>()
                };
                if let Some(was) = old.get_pixel_checked(u, vv)
                    && (v[0] - travel).abs() < travel.abs() * 0.2
                    && err(was) <= err(old.get_pixel(x, y)) + 30
                {
                    hit += 1;
                }
            }
            assert!(
                count >= 4 && hit * 2 > count,
                "{kind}: {hit}/{count} returned to the old picture, expected {travel} px"
            );
        }
    }
}

#[test]
fn drawn_ruts_and_waves_remove_jitter_at_half_resolution() {
    let mut stage = Stage::new();
    let camera = Orbit {
        target: Location::ZERO,
        yaw: 0.,
        pitch: 0.55,
        range: 12.,
        following: false,
        align: false,
        ..Default::default()
    };
    for wet in [false, true] {
        stage.world = Domain::new_empty(move |_: [f64; 2]| Column {
            height: if wet { -3. } else { 0. },
            water_level: wet.then_some(0.),
            ..Default::default()
        });
        let settings = Settings {
            targets: true,
            output_size: Some(SIZE.map(|x| 2 * x)),
            jitter: [-0.25, 0.25],
            ..Default::default()
        };
        let (_, before) = draw_settings(&mut stage, &camera, SIZE, settings, &mut ());
        let rise = if wet { 0.25 } else { -0.25 };
        for v in &mut stage.mesh.vertices {
            if wet {
                v.water += rise;
            } else {
                v.position[1] += rise;
            }
        }
        stage.mesh.changed.clear();
        stage.mesh.changed.push(0..stage.mesh.vertices.len());
        stage.mesh.revision += 1;
        for held in [false, true] {
            let settings = Settings {
                jitter: [0.25, -0.25],
                ..settings
            };
            let (_, after) = draw_prepared(&mut stage, &camera, SIZE, settings, &mut (), &[]);
            let got = read_motion(&stage.gpu, stage.renderer.targets().unwrap().motion);
            // Intersect the unjittered ray with the new plane, then trace
            // that patch of the plane back to its old pixel.
            let inv = after.view_proj_f64.inverse();
            let eye = after.eye.as_dvec3();
            let mut worst = 0_f64;
            for y in (100..200).step_by(5) {
                for x in (140..340).step_by(5) {
                    let pixel = glam::dvec2(x as f64 + 0.25, y as f64 + 0.75);
                    let ndc = pixel / glam::dvec2(SIZE[0] as f64, SIZE[1] as f64)
                        * glam::dvec2(2., -2.)
                        + glam::dvec2(-1., 1.);
                    let ray = inv.project_point3(ndc.extend(0.5)) - eye;
                    let mut point = eye + ray * ((f64::from(rise) - eye.y) / ray.y);
                    if !held {
                        point.y -= f64::from(rise);
                    }
                    let old = project_px(before.view_proj_f64, point, SIZE).unwrap();
                    let m = got[(y * SIZE[0] + x) as usize];
                    assert!(
                        oxel_ground_render::motion_known(m),
                        "wet {wet}, held {held}, {x},{y}: {m:?}"
                    );
                    worst =
                        worst.max((pixel - glam::Vec2::from(m).as_dvec2() * 0.5 - old).length());
                }
            }
            assert!(
                worst < 0.1,
                "wet {wet}, held {held}: reprojection missed by {worst} px"
            );
        }
    }
}

#[test]
fn turning_camera_on_standing_ground_gives_geometric_motion() {
    use oxel_ground_render::motion_known;
    let mut stage = Stage::new();
    stage.world = Domain::new_empty(|_: [f64; 2]| Column {
        height: 0.,
        soil: [0., 0.5, 0., 0.],
        ..Column::default()
    });
    let settings = Settings {
        targets: true,
        ..Settings::default()
    };
    let cam0 = Orbit {
        target: Location::ZERO,
        yaw: 0.2,
        pitch: 0.55,
        range: 12.,
        following: false,
        align: false,
        ..Orbit::default()
    };
    let cam1 = Orbit { yaw: 0.25, ..cam0 };
    let (_, lens0) = draw_settings(&mut stage, &cam0, SIZE, settings, &mut ());
    let (_, lens1) = draw_settings(&mut stage, &cam1, SIZE, settings, &mut ());
    let snap = stage
        .renderer
        .targets()
        .expect("targets should exist when requested");
    let motion = read_motion(&stage.gpu, snap.motion);
    let depth = read_depth(&stage.gpu, snap.depth);
    let normal = read_half4(&stage.gpu, snap.normal);
    let albedo = read_half4(&stage.gpu, snap.albedo);
    let inv1 = lens1.view_proj_f64.inverse();
    let shift = glam::DVec3::from_array(lens1.anchor.relative_to(lens0.anchor));
    let prev_vp = lens0.view_proj_f64 * glam::DMat4::from_translation(shift);
    let (mut tested, mut max_err, mut max_mag) = (0usize, 0.0_f64, 0.0_f64);
    for y in 4..SIZE[1] - 4 {
        for x in 4..SIZE[0] - 4 {
            let idx = (y * SIZE[0] + x) as usize;
            let z = depth[idx];
            if z <= 1e-4 {
                continue;
            }
            let got = motion[idx];
            assert!(
                motion_known(got),
                "ground pixel ({x},{y}) had unknown motion {got:?}"
            );
            let p = unproject_px(inv1, x, y, z, SIZE);
            let Some(prev_px) = project_px(prev_vp, p, SIZE) else {
                continue;
            };
            let curr_px = glam::DVec2::new(f64::from(x) + 0.5, f64::from(y) + 0.5);
            let expected = curr_px - prev_px;
            let err = (glam::DVec2::new(f64::from(got[0]), f64::from(got[1])) - expected).length();
            max_err = max_err.max(err);
            max_mag = max_mag.max(expected.length());
            let n = glam::Vec3::new(normal[idx][0], normal[idx][1], normal[idx][2]);
            assert!(
                (n.length() - 1.).abs() < 0.03,
                "non-unit normal {n:?} at ({x},{y})"
            );
            let a = albedo[idx];
            assert!(
                a.iter().all(|v| v.is_finite()) && (0.0..=1.01).contains(&a[3]),
                "bad albedo/rough {a:?}"
            );
            tested += 1;
        }
    }
    assert!(tested > 10_000, "only {tested} ground pixels tested");
    assert!(
        max_mag > 5.,
        "camera turn motion too small: {max_mag:.3} px"
    );
    assert!(
        max_err < 0.1,
        "turning camera ground motion error {max_err:.4} px (max motion {max_mag:.2} px)"
    );
}

#[test]
fn moving_solid_and_deforming_vertices_match_geometry() {
    use oxel_ground_render::motion_known;
    let mut stage = Stage::new();
    stage.world = Domain::new_empty(|_: [f64; 2]| Column {
        height: 0.,
        soil: [0., 0.5, 0., 0.],
        ..Column::default()
    });
    let camera = Orbit {
        target: Location::new(0., 1., 0.),
        yaw: 0.,
        pitch: 0.25,
        range: 8.,
        following: false,
        align: false,
        ..Orbit::default()
    };
    let quad = |dx: f32| {
        let c = |x: f32, y: f32| SolidVertex {
            position: [x + dx, y, 0.],
            normal: [0., 0., 1.],
            colour: [0.8, 0.2, 0.2],
            rough: 0.5,
            ..Default::default()
        };
        [c(-0.9, -0.6), c(0.9, -0.6), c(0.9, 0.6), c(-0.9, 0.6)]
    };
    let indices = [0, 1, 2, 0, 2, 3];
    let mut solids = Solids::default();
    let shape = solids.shape(&stage.gpu, &quad(0.), &indices);
    solids.restyle(&stage.renderer.kit(&stage.gpu)).unwrap();
    let settings = Settings {
        targets: true,
        ..Settings::default()
    };

    // Rigid 10 m/s translation along +X at 60 fps.
    let step = 10.0 / 60.0;
    solids.show([Part {
        key: 7,
        shape,
        at: Location::new(0., 1.2, 0.),
        turn: [0., 0., 0., 1.],
    }]);
    let (_, _) = draw_settings(&mut stage, &camera, SIZE, settings, &mut solids);
    solids.show([Part {
        key: 7,
        shape,
        at: Location::new(step, 1.2, 0.),
        turn: [0., 0., 0., 1.],
    }]);
    let (_, lens) = draw_settings(&mut stage, &camera, SIZE, settings, &mut solids);
    let snap = stage.renderer.targets().unwrap();
    let motion = read_motion(&stage.gpu, snap.motion);
    let depth = read_depth(&stage.gpu, snap.depth);
    let inv = lens.view_proj_f64.inverse();
    let (mut solid_px, mut max_solid_err, mut max_ground_err) = (0usize, 0.0_f64, 0.0_f64);
    for y in 2..SIZE[1] - 2 {
        for x in 2..SIZE[0] - 2 {
            let idx = (y * SIZE[0] + x) as usize;
            let z = depth[idx];
            if z <= 1e-4 {
                continue;
            }
            let p = unproject_px(inv, x, y, z, SIZE);
            let got = motion[idx];
            assert!(motion_known(got), "unknown motion at ({x},{y})");
            if p.y > 0.3 {
                let prev_px =
                    project_px(lens.view_proj_f64, p - glam::DVec3::new(step, 0., 0.), SIZE)
                        .unwrap();
                let expected = glam::DVec2::new(f64::from(x) + 0.5, f64::from(y) + 0.5) - prev_px;
                let err =
                    (glam::DVec2::new(f64::from(got[0]), f64::from(got[1])) - expected).length();
                max_solid_err = max_solid_err.max(err);
                solid_px += 1;
            } else if p.y < 0.05 {
                let err = glam::DVec2::new(f64::from(got[0]), f64::from(got[1])).length();
                max_ground_err = max_ground_err.max(err);
            }
        }
    }
    assert!(solid_px > 2000, "only {solid_px} solid pixels");
    assert!(
        max_solid_err < 0.1,
        "moving solid error {max_solid_err:.4} px"
    );
    assert!(
        max_ground_err < 0.01,
        "standing ground error {max_ground_err:.4} px"
    );

    // Moving vertices via reshape() while Part::at stays fixed.
    let deform = -0.12_f64;
    solids.reshape(&stage.gpu, shape, &quad(deform as f32), &indices);
    let (_, lens) = draw_settings(&mut stage, &camera, SIZE, settings, &mut solids);
    let snap = stage.renderer.targets().unwrap();
    let motion = read_motion(&stage.gpu, snap.motion);
    let depth = read_depth(&stage.gpu, snap.depth);
    let inv = lens.view_proj_f64.inverse();
    let (mut deform_px, mut max_deform_err) = (0usize, 0.0_f64);
    for y in 2..SIZE[1] - 2 {
        for x in 2..SIZE[0] - 2 {
            let idx = (y * SIZE[0] + x) as usize;
            let z = depth[idx];
            if z <= 1e-4 {
                continue;
            }
            let p = unproject_px(inv, x, y, z, SIZE);
            if p.y > 0.3 {
                let got = motion[idx];
                assert!(motion_known(got));
                let prev_px = project_px(
                    lens.view_proj_f64,
                    p - glam::DVec3::new(deform, 0., 0.),
                    SIZE,
                )
                .unwrap();
                let expected = glam::DVec2::new(f64::from(x) + 0.5, f64::from(y) + 0.5) - prev_px;
                let err =
                    (glam::DVec2::new(f64::from(got[0]), f64::from(got[1])) - expected).length();
                max_deform_err = max_deform_err.max(err);
                deform_px += 1;
            }
        }
    }
    assert!(deform_px > 2000, "only {deform_px} deformed pixels");
    assert!(
        max_deform_err < 0.1,
        "deforming vertex error {max_deform_err:.4} px"
    );
}

#[test]
fn unknown_motion_for_new_parts_jumps_resizes_and_off_by_default() {
    use oxel_ground_render::motion_known;
    let mut stage = Stage::new();
    stage.world = Domain::new_empty(|_: [f64; 2]| Column {
        height: 0.,
        soil: [0., 0.5, 0., 0.],
        ..Column::default()
    });
    let camera = Orbit {
        target: Location::new(0., 1., 0.),
        yaw: 0.,
        pitch: 0.25,
        range: 8.,
        following: false,
        align: false,
        ..Orbit::default()
    };

    // Nobody asking: targets() is None.
    draw_settings(&mut stage, &camera, SIZE, Settings::default(), &mut ());
    assert!(
        stage.renderer.targets().is_none(),
        "targets must be None when nobody asks"
    );

    // Reset so frame 0 has no previous frame.
    stage.renderer.reset();
    let on = Settings {
        targets: true,
        ..Settings::default()
    };
    draw_settings(&mut stage, &camera, SIZE, on, &mut ());
    let m0 = read_motion(&stage.gpu, stage.renderer.targets().unwrap().motion);
    assert!(
        m0.iter().all(|&v| !motion_known(v)),
        "first frame must be all unknown"
    );

    // Spawn a new solid absent in frame 0: its pixels must be unknown while ground is known.
    let c = |x: f32, y: f32| SolidVertex {
        position: [x, y, 0.],
        normal: [0., 0., 1.],
        colour: [0.2, 0.8, 0.2],
        rough: 0.5,
        ..Default::default()
    };
    let mut solids = Solids::default();
    let shape = solids.shape(
        &stage.gpu,
        &[c(-0.9, -0.6), c(0.9, -0.6), c(0.9, 0.6), c(-0.9, 0.6)],
        &[0, 1, 2, 0, 2, 3],
    );
    solids.restyle(&stage.renderer.kit(&stage.gpu)).unwrap();
    solids.show([Part {
        key: 99,
        shape,
        at: Location::new(0., 1.2, 0.),
        turn: [0., 0., 0., 1.],
    }]);
    let (_, lens) = draw_settings(&mut stage, &camera, SIZE, on, &mut solids);
    let snap = stage.renderer.targets().unwrap();
    let m1 = read_motion(&stage.gpu, snap.motion);
    let d1 = read_depth(&stage.gpu, snap.depth);
    let inv = lens.view_proj_f64.inverse();
    let (mut new_unknown, mut new_known, mut ground_known) = (0usize, 0usize, 0usize);
    for y in 2..SIZE[1] - 2 {
        for x in 2..SIZE[0] - 2 {
            let idx = (y * SIZE[0] + x) as usize;
            if d1[idx] <= 1e-4 {
                continue;
            }
            let p = unproject_px(inv, x, y, d1[idx], SIZE);
            if p.y > 0.3 {
                if motion_known(m1[idx]) {
                    new_known += 1;
                } else {
                    new_unknown += 1;
                }
            } else if p.y < 0.05 && motion_known(m1[idx]) {
                ground_known += 1;
            }
        }
    }
    assert!(
        new_unknown > 2000 && new_known == 0,
        "new part: {new_unknown} unknown, {new_known} known"
    );
    assert!(ground_known > 10_000, "ground only {ground_known} known");

    // Explicit camera cut -> all unknown.
    draw_settings(
        &mut stage,
        &camera,
        SIZE,
        Settings { cut: true, ..on },
        &mut solids,
    );
    let m_cut = read_motion(&stage.gpu, stage.renderer.targets().unwrap().motion);
    assert!(
        m_cut.iter().all(|&v| !motion_known(v)),
        "cut frame must be all unknown"
    );

    // Camera jump (teleport 25 m) -> all unknown.
    let jumped = Orbit {
        target: Location::new(25., 1., 0.),
        ..camera
    };
    draw_settings(&mut stage, &jumped, SIZE, on, &mut solids);
    let m_jump = read_motion(&stage.gpu, stage.renderer.targets().unwrap().motion);
    assert!(
        m_jump.iter().all(|&v| !motion_known(v)),
        "camera jump must be all unknown"
    );

    // Window resize -> all unknown.
    draw_settings(&mut stage, &jumped, [320, 180], on, &mut solids);
    let m_resize = read_motion(&stage.gpu, stage.renderer.targets().unwrap().motion);
    assert!(
        m_resize.iter().all(|&v| !motion_known(v)),
        "resized window must be all unknown"
    );
}

/// Half of the light behind a grey pane comes through, nearly all of it behind a clear one, and
/// black paint shows the sky once a clear coat lies over it.
#[test]
fn panes_let_light_through_and_clear_coat_mirrors() {
    let mut stage = Stage::new();
    stage.world = Domain::new_empty(|_: [f64; 2]| Column {
        height: 0.,
        soil: [0., 0.5, 0., 0.],
        ..Column::default()
    });
    let target = Location::new(0., 1., 0.);
    let camera = Orbit {
        target,
        yaw: 0.,
        pitch: 0.25,
        range: 8.,
        following: false,
        align: false,
        ..Orbit::default()
    };
    let near = camera.eye().relative_to(target)[2].signum() as f32;
    let look = |colour: [f32; 3], coat: f32| SolidVertex {
        colour,
        coat,
        rough: 0.6,
        ..Default::default()
    };
    // From x to x, standing upright at z.
    let upright = |[from, to]: [f32; 2], z: f32, look: SolidVertex| {
        [(from, 0.6), (to, 0.6), (to, 2.), (from, 2.)].map(|(x, y)| SolidVertex {
            position: [x, y, near * z],
            normal: [0., 0., near],
            ..look
        })
    };
    let level = |[from, to]: [f32; 2], look: SolidVertex| {
        [(from, 1.), (to, 1.), (to, 2.), (from, 2.)].map(|(x, z)| SolidVertex {
            position: [x, 0.4, near * z],
            normal: [0., 1., 0.],
            ..look
        })
    };
    let two = [0, 1, 2, 0, 2, 3];
    let mut solids = Solids::default();
    let gpu = &stage.gpu;
    let shapes = [
        solids.shape(
            gpu,
            &upright([-2., 2.], 0., look([0.5, 0.06, 0.03], 0.)),
            &two,
        ),
        solids.glass(gpu, &upright([-2., -0.7], 0.5, look([0.5; 3], 0.)), &two),
        solids.glass(gpu, &upright([0.7, 2.], 0.5, look([1.; 3], 0.)), &two),
        solids.shape(gpu, &level([-1.4, -0.2], look([0.; 3], 0.)), &two),
        solids.shape(gpu, &level([0.2, 1.4], look([0.; 3], 1.)), &two),
    ];
    solids.restyle(&stage.renderer.kit(&stage.gpu)).unwrap();
    solids.show(shapes.map(|shape| Part {
        key: 0,
        shape,
        at: Location::ZERO,
        turn: [0., 0., 0., 1.],
    }));
    let (image, lens) = draw_settings(&mut stage, &camera, SIZE, Settings::default(), &mut solids);
    let shown = |x: f64, y: f64, z: f64| {
        let at = Location::new(x, y, f64::from(near) * z).relative_to(stage.mesh.anchor);
        let px = project_px(lens.view_proj_f64, at.into(), SIZE).unwrap();
        let mut sum = [0_u32; 3];
        for (dx, dy) in (0..5).flat_map(|i| (0..5).map(move |k| (i, k))) {
            let p = image.get_pixel(px.x as u32 + dx - 2, px.y as u32 + dy - 2);
            sum = std::array::from_fn(|k| sum[k] + u32::from(p[k]));
        }
        sum.map(|s| s / 25)
    };
    let (open, grey, clear) = (
        shown(0., 1.4, 0.),
        shown(-1.3, 1.4, 0.),
        shown(1.3, 1.4, 0.),
    );
    assert!(open[0] > 2 * open[2], "the wall is red: {open:?}");
    assert!(
        grey[0] + 15 < open[0] && 3 * grey[0] > open[0] && grey[0] > grey[2] + 15,
        "{grey:?} behind a grey pane and {open:?} beside it"
    );
    assert!(
        (0..3).all(|k| clear[k].abs_diff(open[k]) < 25),
        "{clear:?} behind a clear pane and {open:?} beside it"
    );
    let (dull, coated) = (shown(-0.8, 0.4, 1.5), shown(0.8, 0.4, 1.5));
    assert!(
        coated[2] > dull[2] + 30,
        "coated black shows the sky: {coated:?}, dull {dull:?}"
    );
}

#[test]
fn debug_views_show_each_gbuffer_target() {
    let mut stage = Stage::new();
    let cam0 = Orbit::chase(stage.world.pose());
    let cam1 = Orbit {
        yaw: cam0.yaw + 0.04,
        ..cam0
    };
    // Frame 0 with Motion view shows unknown magenta (0.85, 0.05, 0.55 linear -> ~237, 63, 195 sRGB).
    let (m_unknown, _) = draw_settings(
        &mut stage,
        &cam0,
        SIZE,
        Settings {
            view: 3,
            ..Settings::default()
        },
        &mut (),
    );
    let unknown_px = |img: &image::RgbaImage| {
        img.pixels()
            .filter(|p| {
                p[0].abs_diff(237) <= 2 && p[1].abs_diff(63) <= 2 && p[2].abs_diff(195) <= 2
            })
            .count()
    };
    assert_eq!(
        unknown_px(&m_unknown),
        (SIZE[0] * SIZE[1]) as usize,
        "expected all unknown magenta on frame 0"
    );
    // Subsequent frames with camera turn show each target distinctly and non-black.
    let mut views = Vec::new();
    for view in 3..=7 {
        let cam = Orbit {
            yaw: cam1.yaw + 0.01 * f64::from(view),
            ..cam1
        };
        let (img, _) = draw_settings(
            &mut stage,
            &cam,
            SIZE,
            Settings {
                view,
                ..Settings::default()
            },
            &mut (),
        );
        if view == 3 {
            let m = read_motion(&stage.gpu, stage.renderer.targets().unwrap().motion);
            assert!(
                m.iter().all(|&v| oxel_ground_render::motion_known(v)),
                "expected known motion on frame 1"
            );
        }
        let non_black = img
            .pixels()
            .filter(|p| p[0] > 5 || p[1] > 5 || p[2] > 5)
            .count();
        assert!(
            non_black > 20_000,
            "debug view {view} looks empty ({non_black} non-black px)"
        );
        views.push(img);
    }
    for i in 0..views.len() {
        for j in (i + 1)..views.len() {
            assert!(
                differ(&views[i], &views[j]) > 2.,
                "debug views {} and {} look alike",
                i + 3,
                j + 3
            );
        }
    }
}

/// The natural ground, whose colour says how high what shows there lies, against the level
/// of the dirt, and whether it is dirt.
fn heights() -> Style {
    let natural = Style::natural();
    let own = natural
        .ground
        .replace("fn style_ground(", "fn natural_ground(");
    Style {
        name: "Heights".into(),
        ground: format!(
            "{own}
            fn style_ground(g:Ground)->Material {{
                let m=natural_ground(g);
                let high=g.p.y+frame.phase.z-0.5-ground_beyond*g.view.y;
                return material(vec3f(high,step(2.2*m.albedo.b,m.albedo.r),0.),1.,0.,g.n);
            }}"
        )
        .into(),
        ..natural
    }
}

/// The mesh has the top of the snow, and the dirt that showed through thin snow used to be
/// drawn on it: 1 cm of snow lifted a track by 1 cm, tread and all.
#[test]
fn dirt_stays_where_it_is_while_snow_falls_on_it() {
    use oxel_ground::Material;
    const LARGE: [u32; 2] = [1280, 720];
    let mut stage = Stage::new();
    stage
        .renderer
        .set_style(&stage.gpu, heights(), &mut ())
        .unwrap();
    stage.world = Domain::new_with_pickup(|_: [f64; 2]| Column {
        height: 0.5,
        soil: [0.02, 0., 0.48, 0.],
        moisture: 0.12,
        ..Column::default()
    });
    let track = stage.world.pose().position.translated([-0.8, 0., 3.]);
    for _ in 0..420 {
        stage.world.step(
            1. / 60.,
            Controls {
                throttle: 0.4,
                ..Controls::default()
            },
        );
    }
    // It looks at the level of the dirt, whatever comes to lie on it.
    let mut target = track;
    target.local[1] = 0.5;
    let camera = Orbit {
        target,
        yaw: 0.35,
        pitch: 0.6,
        range: 1.2,
        following: false,
        align: false,
        ..Orbit::default()
    };
    let mut fallen = 0.;
    let mut under = |depth: f64| {
        stage
            .world
            .release_column(track, 14., depth - fallen, Material::Snow);
        fallen = depth;
        for _ in 0..60 {
            stage.world.step(
                1. / 60.,
                Controls {
                    brake: true,
                    ..Controls::default()
                },
            );
        }
        // Prints come to the card a few at a time.
        for _ in 0..12 {
            draw_settings(
                &mut stage,
                &camera,
                LARGE,
                Settings {
                    targets: true,
                    ..Settings::default()
                },
                &mut (),
            );
        }
        read_half4(&stage.gpu, stage.renderer.targets().unwrap().albedo)
    };
    let bare = under(0.);
    let mut lifts = vec![];
    for depth in [0.005, 0.01, 0.03, 0.1] {
        let now = under(depth);
        let dirt: Vec<_> = now.iter().zip(&bare).filter(|(a, _)| a[1] > 0.5).collect();
        let lift = dirt
            .iter()
            .map(|(a, b)| f64::from(a[0] - b[0]))
            .sum::<f64>()
            / dirt.len().max(1) as f64;
        println!(
            "{:4} mm of snow: dirt shows in {:6} pixels, {:.1} mm higher than before",
            1e3 * depth,
            dirt.len(),
            1e3 * lift
        );
        lifts.push((depth, dirt.len(), lift));
    }
    // Thin snow leaves some bare, and that is where it was. Deep snow leaves nothing.
    // How much sticks out of 10 mm depends on how finely the driver samples the ridges
    // of a print: 1013 pixels on a card and 876 without one, along at most 16 samples.
    for (depth, pixels, lift) in lifts {
        assert!(
            depth > 0.02 || pixels > 500,
            "dirt shows in {pixels} pixels under {depth} m"
        );
        assert!(
            depth < 0.02 || pixels == 0,
            "dirt shows in {pixels} pixels under {depth} m"
        );
        assert!(
            pixels == 0 || lift.abs() < 0.001,
            "{depth} m of snow lift the dirt by {lift:.4} m"
        );
    }
}

/// A white block beside a flame at dusk is warmly lit on the side facing the flame
/// and unchanged on the opposite side, both with shadow maps and with rays.
#[test]
fn a_flame_lights_the_near_side_of_a_white_block_and_leaves_the_far_side_unchanged() {
    let mut stage = Stage::new();
    stage.world = Domain::new_empty(|_: [f64; 2]| Column {
        height: 0.,
        soil: [0., 0.5, 0., 0.],
        ..Column::default()
    });
    // Nautical twilight so the white block is cool and dim before the flame lights,
    // staying below tone-map saturation when lit.
    stage.renderer.set_sun(
        &stage.gpu,
        Sun {
            azimuth: 0.,
            elevation: -10.,
        },
    );

    let quad = |n: [f32; 3], corners: [[f32; 3]; 4]| {
        corners.map(|position| SolidVertex {
            position,
            normal: n,
            colour: [0.85; 3],
            rough: 0.85,
            metal: 0.,
            glow: 0.,
            coat: 0.,
        })
    };
    let mut verts = Vec::new();
    let mut indices = Vec::new();
    let faces = [
        (
            [1., 0., 0.],
            [[1., 0., 1.], [1., 0., -1.], [1., 2., -1.], [1., 2., 1.]],
        ),
        (
            [-1., 0., 0.],
            [[-1., 0., -1.], [-1., 0., 1.], [-1., 2., 1.], [-1., 2., -1.]],
        ),
        (
            [0., 1., 0.],
            [[-1., 2., 1.], [1., 2., 1.], [1., 2., -1.], [-1., 2., -1.]],
        ),
        (
            [0., 0., 1.],
            [[-1., 0., 1.], [1., 0., 1.], [1., 2., 1.], [-1., 2., 1.]],
        ),
        (
            [0., 0., -1.],
            [[1., 0., -1.], [-1., 0., -1.], [-1., 2., -1.], [1., 2., -1.]],
        ),
    ];
    for (n, corners) in faces {
        let base = verts.len() as u32;
        verts.extend_from_slice(&quad(n, corners));
        indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    let mut solids = Solids::default();
    let shape = solids.shape(&stage.gpu, &verts, &indices);
    solids.restyle(&stage.renderer.kit(&stage.gpu)).unwrap();
    solids.show([Part {
        key: 1,
        shape,
        at: Location::ZERO,
        turn: [0., 0., 0., 1.],
    }]);

    // Flame stands off to (+X, -Z) with no ground sheet so no flame pixels cross
    // either camera's sight line; the +X face receives direct warm light while the
    // opposite -X face stays strictly unchanged by the normal clamp.
    let flame = Flame {
        at: Location::new(3.5, 4.5, -2.5),
        way: [0., -1., 0.],
        exit: 0.6,
        width: 0.8,
        length: 6.,
        opens: 0.05,
        cell: 1.5,
        uneven: 0.2,
        disk: 0.,
        ground: 0.,
        bow: 0.,
        mouth: [5., 2., 0.5],
        body: [4., 1.5, 0.3],
        spots: [6., 2., 0.5],
        tail: [18., 5., 0.5],
        seed: 7,
    };

    // Orbit cameras aimed at the centre of the +X (near) and -X (far) faces from the +Z side.
    let near_cam = Orbit {
        target: Location::new(1.0, 1.0, 0.0),
        yaw: -2.1,
        pitch: 0.05,
        range: 3.2,
        following: false,
        align: false,
        ..Orbit::default()
    };
    let far_cam = Orbit {
        target: Location::new(-1.0, 1.0, 0.0),
        yaw: 2.1,
        pitch: 0.05,
        range: 3.2,
        following: false,
        align: false,
        ..Orbit::default()
    };

    let patch_mean = |img: &image::RgbaImage| -> [f64; 3] {
        let (cx, cy) = (img.width() / 2, img.height() / 2);
        let (mut sum, mut n) = ([0.; 3], 0.);
        for y in (cy - 12)..=(cy + 12) {
            for x in (cx - 12)..=(cx + 12) {
                let p = img.get_pixel(x, y).0;
                for c in 0..3 {
                    sum[c] += f64::from(p[c]);
                }
                n += 1.;
            }
        }
        sum.map(|v| v / n)
    };

    // An eye that is used to the dusk sees a white block nearly white, with a flame or without.
    stage.picture.finish.adapts = 0.;
    for rays in stage.ways() {
        stage.rays = rays;
        if rays {
            stage.renderer.follow_rays(&stage.gpu, &mut solids).unwrap();
        }
        stage.flames.clear();
        let near_dark = patch_mean(&stage.among(&near_cam, SIZE, &[], &mut solids).unwrap());
        let far_dark = patch_mean(&stage.among(&far_cam, SIZE, &[], &mut solids).unwrap());

        stage.flames = vec![flame];
        let near_lit = patch_mean(&stage.among(&near_cam, SIZE, &[], &mut solids).unwrap());
        let far_lit = patch_mean(&stage.among(&far_cam, SIZE, &[], &mut solids).unwrap());

        let dr = near_lit[0] - near_dark[0];
        let dg = near_lit[1] - near_dark[1];
        let db = near_lit[2] - near_dark[2];
        assert!(
            dr > 15. && dr > db * 1.4 && dg > db,
            "near side should be warmly lit (rays={rays}): dark={near_dark:?} lit={near_lit:?}"
        );
        for c in 0..3 {
            assert!(
                (far_lit[c] - far_dark[c]).abs() < 0.5,
                "far side channel {c} should be unchanged (rays={rays}): dark={far_dark:?} lit={far_lit:?}"
            );
        }
    }
}
/// From 3 km up a river in the woods was lost in blue haze: all the air on the way counted as
/// thick as at the ground. Red, green and blue are the share of the light from a dark wood
/// down there that comes from the air before it.
#[test]
fn a_look_down_from_a_plane_shows_the_land_and_not_the_air() {
    let mut stage = Stage::new();
    let style = Style {
        name: "Veil".into(),
        finish: "fn style_finish(uv:vec2f)->vec3f {
            // To the ground of the ball, which an orbit sees curved.
            let ray=normalize(vec3f(0.,-1.,1.2));
            let r=frame.globe.x+frame.globe.y;
            let c=frame.globe.y*(r+frame.globe.x);
            let p=frame.eye.xyz+ray*(c/(sqrt(max(r*r*ray.y*ray.y-c,0.))-r*ray.y));
            let air=style_air(p,vec3f(0.));
            let lit=ground_flux()/vec3f(0.183,0.166,0.144)*0.31830989;
            return air/style_air(p,lit*vec3f(0.035,0.055,0.022));
        }"
        .into(),
        ..Style::natural()
    };
    let (gpu, skin) = (stage.gpu.clone(), std::sync::Arc::new(Ball));
    stage.renderer.set_style(&gpu, style, &mut ()).unwrap();
    let mut veil = |over: f64| {
        stage.above = Some((skin.clone(), over));
        let image = stage.image();
        let [r, g, b, _] = image.get_pixel(SIZE[0] / 2, SIZE[1] / 2).0;
        // The screen gets it as sRGB.
        [r, g, b].map(|c| ((f64::from(c) / 255. + 0.055) / 1.055).powf(2.4))
    };
    let mut last = veil(20.);
    assert!(last[1] < 0.05, "{last:?} from a tree");
    let mut most = 0f64;
    for k in 1..=58 {
        // Up to an orbit of 450 km, a fifth higher each time.
        let over = 20. * 1000f64.powf(f64::from(k) / 40.);
        let now = veil(over);
        println!("{over:6.0} m {now:.2?}");
        // Nobody sees a border on the way.
        let step = (0..3).map(|c| (now[c] - last[c]).abs()).fold(0., f64::max);
        assert!(step < 0.15, "{last:?} and then {now:?} from {over} m");
        // Nothing at all came from so high once, not even a number.
        assert!(over < 1e3 || now[2] > 0.2, "{now:?} from {over} m");
        most = most.max(now[1]);
        assert!(over < 3e3 || now[1] < 0.3, "{now:?} from {over} m");
        last = now;
    }
    assert!(most < 0.4, "the air hides {most} of a green wood");
}

/// One height at which the air was no number any more, and the whole planet was black. Each
/// pixel looks another way, from straight down on the left to straight up on the right, and
/// up to a million km far from top to bottom. The colour says what is wrong.
#[test]
fn the_air_is_a_number_wherever_somebody_looks_from() {
    let mut stage = Stage::new();
    let style = Style {
        name: "Ends".into(),
        finish: "fn no_number(v:vec3f)->bool {
            let bits=bitcast<vec3u>(v)&vec3u(0x7f800000u);
            return any(bits==vec3u(0x7f800000u));
        }
        fn style_finish(uv:vec2f)->vec3f {
            let up=3.14159265*(uv.x-0.5);
            let ray=vec3f(0.6*cos(up),sin(up),0.8*cos(up));
            let d=ray*pow(10.,-2.+11.*uv.y);
            let air=air_before(d);
            let sky=style_sky(ray);
            if no_number(air.light) || no_number(air.through) || no_number(sky) { return vec3f(1.,0.,0.); }
            if any(air.light<vec3f(0.)) || any(sky<vec3f(0.)) { return vec3f(0.,0.,1.); }
            if any(air.through<vec3f(0.)) || any(air.through>vec3f(1.)) { return vec3f(1.,0.,1.); }
            return vec3f(0.,1.,0.);
        }"
        .into(),
        ..Style::natural()
    };
    let (gpu, skin) = (stage.gpu.clone(), std::sync::Arc::new(Ball));
    stage.renderer.set_style(&gpu, style, &mut ()).unwrap();
    // On the ground, below the sea, where the air of the ground hands over, and in space.
    for over in [
        0., -300., 0.01, 2., 300., 799., 801., 3.5e3, 5e3, 6e3, 8.9e4, 9.1e4, 1e5, 1.2e5, 1e6, 2e7,
    ] {
        stage.above = Some((skin.clone(), over));
        let image = stage.image();
        // The last step before the screen spreads the colours by one.
        let is = |p: &image::Rgba<u8>, c: [u8; 3]| (0..3).all(|k| p.0[k].abs_diff(c[k]) < 2);
        let count = |c| image.pixels().filter(|p| is(p, c)).count();
        let [none, dark, more] = [[255, 0, 0], [0, 0, 255], [255, 0, 255]].map(count);
        let good = count([0, 255, 0]);
        println!("{over:10} m: {good} good, {none} no number, {dark} below zero, {more} beyond 1");
        assert_eq!(good, image.pixels().len(), "from {over} m");
    }
}

/// Woods with inlets over pale sand that are too narrow for the coarser patches.
struct Inlets;
impl Skin for Inlets {
    fn radius(&self) -> f64 {
        6.4e6
    }
    fn point(&self, up: glam::DVec3, height: f64) -> glam::DVec3 {
        up * (self.radius() + height)
    }
    fn look(&self, up: glam::DVec3, detail: f64) -> Look {
        let across = (up.x * self.radius() / 700.).rem_euclid(1.);
        let wet = detail < 90. && across < 0.3;
        Look {
            height: 0.,
            colour: if wet {
                [0.17, 0.13, 0.09]
            } else {
                [0.05, 0.08, 0.03]
            },
            depth: if wet { 0.5 } else { -1. },
        }
    }
}
/// Beside such an inlet land had the colour of an orange: a fixed teal was taken out of what
/// lay between two patches, and that water never had it.
#[test]
fn land_beside_a_narrow_inlet_keeps_its_colour() {
    let mut stage = Stage::new();
    let style = Style {
        name: "No air".into(),
        air: "fn style_air(p:vec3f,c:vec3f)->vec3f { return c; }".into(),
        finish: "fn style_finish(uv:vec2f)->vec3f { return behind_at(uv); }".into(),
        ..Style::natural()
    };
    let gpu = stage.gpu.clone();
    stage.renderer.set_style(&gpu, style, &mut ()).unwrap();
    let over = 6000.;
    stage.above = Some((std::sync::Arc::new(Inlets), over));
    stage.whole = true;
    let camera = Orbit {
        target: Location {
            local: [0., over, 0.],
            ..Location::ZERO
        },
        yaw: 0.,
        pitch: 0.7,
        range: 1.,
        following: false,
        align: false,
        ..Orbit::default()
    };
    stage.targets = true;
    let image = stage.seen(&camera, SIZE, &[]).unwrap();
    let turned = stage
        .seen(
            &Orbit {
                yaw: 0.01,
                ..camera
            },
            SIZE,
            &[],
        )
        .unwrap();
    check_flow(&stage, &image, &turned, false);
    let linear = |c: u8| ((f64::from(c) / 255. + 0.055) / 1.055).powf(2.4);
    let mut most = 0f64;
    let mut seen = 0;
    for p in image.pixels() {
        let [r, _, b] = [0, 1, 2].map(|k| linear(p.0[k]));
        if r > 0.02 {
            seen += 1;
            most = most.max(r / b);
        }
    }
    println!("{seen} pixels, red at most {most:.1} times blue");
    assert!(
        seen > 20_000 && most < 4.,
        "{seen} pixels, red {most} times blue"
    );
}

/// Mean absolute channel difference between two RGB images over a rectangular region.
fn region_diff(
    a: &image::RgbaImage,
    b: &image::RgbaImage,
    xs: std::ops::Range<u32>,
    ys: std::ops::Range<u32>,
) -> (f64, u8) {
    let (mut sum, mut count, mut max_d) = (0.0, 0usize, 0u8);
    for y in ys {
        for x in xs.clone() {
            let pa = a.get_pixel(x, y).0;
            let pb = b.get_pixel(x, y).0;
            for k in 0..3 {
                let d = pa[k].abs_diff(pb[k]);
                sum += f64::from(d);
                max_d = max_d.max(d);
                count += 1;
            }
        }
    }
    (sum / count.max(1) as f64, max_d)
}

fn check_flow(stage: &Stage, before: &image::RgbaImage, image: &image::RgbaImage, sky: bool) {
    let flow = read_motion(
        &stage.gpu,
        stage
            .renderer
            .targets()
            .expect("motion was requested")
            .motion,
    );
    let (mut count, mut good) = (0, 0);
    for ((x, y, p), m) in image.enumerate_pixels().zip(flow) {
        if (sky && y >= SIZE[1] / 2)
            || !oxel_ground_render::motion_known(m)
            || glam::Vec2::from(m).length() < 0.01
        {
            continue;
        }
        let q = (glam::vec2(x as f32, y as f32) - glam::Vec2::from(m))
            .round()
            .as_uvec2();
        if let Some(prev) = before.get_pixel_checked(q.x, q.y) {
            count += 1;
            good += usize::from(p[1].abs_diff(prev[1]) < 25);
        }
    }
    assert!(
        count > 100 && good * 10 > count * 8,
        "{good}/{count} reprojected pixels"
    );
}

/// Reprojected clouds match a fresh half-res march, reject foreground disocclusion behind a
/// moving solid blocker without ghosts, and stay clean across fast camera turns and cuts.
#[test]
fn cloud_reprojection_matches_fresh_and_clears_disocclusions() {
    let mut stage = Stage::new();
    stage.world = Domain::new_empty(|_: [f64; 2]| Column {
        soil: [0., 0.5, 0., 0.],
        ..Default::default()
    });
    stage.world.set_weather(0., 15., false);
    let clouds = stage.world.clouds();
    let camera = Orbit {
        target: Location::new(0., 2., 0.),
        yaw: 0.4,
        pitch: -0.35,
        range: 8.,
        following: false,
        align: false,
        ..Orbit::default()
    };
    let sky_for = |cam: &Orbit, time: f64| Skylight {
        day: None,
        clouds: clouds.clone(),
        pace: 1.,
        blows: vec![],
        changes: None,
        habit: Default::default(),
        look: Default::default(),
        snow: 0.,
        shroud: None,
        eye: cam.eye(),
        time,
    };

    // Check the motion delivered to a consumer, independently of the
    // cloud pass's own temporal filter.
    let mut old = None;
    for time in [0., 0.5] {
        let mut sky = sky_for(&camera, time);
        sky.clouds.cover = 0.8;
        sky.clouds.pattern.drift([12., 0.], time);
        stage.renderer.follow(&stage.gpu, Some(&sky), true);
        let (image, _) = draw_settings(
            &mut stage,
            &camera,
            SIZE,
            Settings {
                targets: true,
                time,
                ..Default::default()
            },
            &mut (),
        );
        if let Some(before) = old.as_ref() {
            check_flow(&stage, before, &image, true);
        }
        old = Some(image);
    }
    // 1. Fresh baseline reference without any blocker.
    stage.renderer.reset();
    stage
        .renderer
        .follow(&stage.gpu, Some(&sky_for(&camera, 0.)), true);
    let fresh = stage.seen(&camera, SIZE, &[]).unwrap();

    // 2. Build steady temporal history for 4 frames with no blocker -> must match fresh closely.
    let mut steady = fresh.clone();
    for step in 1..=4 {
        stage.time = f64::from(step) / 60.;
        stage
            .renderer
            .follow(&stage.gpu, Some(&sky_for(&camera, stage.time)), true);
        steady = stage.seen(&camera, SIZE, &[]).unwrap();
    }
    let (steady_mean, steady_max) = region_diff(&fresh, &steady, 8..SIZE[0] - 8, 8..SIZE[1] / 2);
    println!("steady sky diff: mean {steady_mean:.2}, max {steady_max}");
    assert!(
        steady_mean < 4.0,
        "temporal drift too high: mean {steady_mean:.2}, max {steady_max}"
    );

    // 3. Place a dark blocker in front of the center of the sky for 4 frames, then remove it.
    let eye = camera.eye();
    let dir = glam::DVec3::from_array(camera.target.relative_to(eye)).normalize();
    let blocker_pos = eye.translated((dir * 12.0).to_array());
    let mut blocker = blocks(&stage, [2.2, 2.2, 0.5], [0.02, 0.02, 0.02], [blocker_pos]);
    let mut occluded = fresh.clone();
    for step in 5..=8 {
        stage.time = f64::from(step) / 60.;
        stage
            .renderer
            .follow(&stage.gpu, Some(&sky_for(&camera, stage.time)), true);
        occluded = stage.among(&camera, SIZE, &[], &mut blocker).unwrap();
    }
    // Confirm the blocker actually covered the center sky region.
    let (occ_mean, _) = region_diff(
        &fresh,
        &occluded,
        SIZE[0] / 3..SIZE[0] * 2 / 3,
        SIZE[1] / 5..SIZE[1] / 2,
    );
    assert!(occ_mean > 25.0, "blocker did not cover sky: {occ_mean:.1}");

    // Immediately remove blocker WITHOUT reset: disoccluded sky must recover on frame 1 with no ghost.
    stage.time = 9. / 60.;
    stage
        .renderer
        .follow(&stage.gpu, Some(&sky_for(&camera, stage.time)), true);
    let disoccluded = stage.seen(&camera, SIZE, &[]).unwrap();
    let (disocc_mean, disocc_max) = region_diff(
        &fresh,
        &disoccluded,
        SIZE[0] / 3..SIZE[0] * 2 / 3,
        SIZE[1] / 5..SIZE[1] / 2,
    );
    // Check signed brightness bias in the disoccluded box: a dark blocker ghost would drag mean negative.
    let (mut signed_sum, mut signed_n) = (0.0, 0usize);
    for y in SIZE[1] / 5..SIZE[1] / 2 {
        for x in SIZE[0] / 3..SIZE[0] * 2 / 3 {
            let a = disoccluded.get_pixel(x, y).0;
            let b = fresh.get_pixel(x, y).0;
            for k in 0..3 {
                signed_sum += f64::from(a[k]) - f64::from(b[k]);
                signed_n += 1;
            }
        }
    }
    let signed_bias = signed_sum / signed_n as f64;
    println!(
        "disocclusion frame-1 sky diff: mean {disocc_mean:.2}, signed bias {signed_bias:+.2}, max {disocc_max}"
    );
    assert!(
        disocc_mean < 4.0 && signed_bias.abs() < 2.0,
        "ghost left after blocker disocclusion: mean {disocc_mean:.2}, bias {signed_bias:+.2}, max {disocc_max}"
    );
    // Over 3 more frames every sub-pixel refreshes and converges back to steady quality.
    let mut recovered = disoccluded;
    for step in 10..=12 {
        stage.time = f64::from(step) / 60.;
        stage
            .renderer
            .follow(&stage.gpu, Some(&sky_for(&camera, stage.time)), true);
        recovered = stage.seen(&camera, SIZE, &[]).unwrap();
    }
    let (rec_mean, rec_max) = region_diff(
        &fresh,
        &recovered,
        SIZE[0] / 3..SIZE[0] * 2 / 3,
        SIZE[1] / 5..SIZE[1] / 2,
    );
    println!("disocclusion frame-4 sky diff: mean {rec_mean:.2}, max {rec_max}");
    assert!(
        rec_mean < 1.5,
        "disoccluded region did not converge: mean {rec_mean:.2}, max {rec_max}"
    );

    // 4. Fast yaw turn (10 deg/frame for 5 frames): compare final frame against fresh reference.
    let mut turned = camera.clone();
    let mut after_turn = fresh.clone();
    for step in 1..=5 {
        turned.yaw += 10.0_f64.to_radians();
        stage.time = f64::from(12 + step) / 60.;
        stage
            .renderer
            .follow(&stage.gpu, Some(&sky_for(&turned, stage.time)), true);
        after_turn = stage.seen(&turned, SIZE, &[]).unwrap();
    }
    stage.renderer.reset();
    stage
        .renderer
        .follow(&stage.gpu, Some(&sky_for(&turned, stage.time)), true);
    let fresh_turned = stage.seen(&turned, SIZE, &[]).unwrap();
    let (turn_mean, turn_max) =
        region_diff(&fresh_turned, &after_turn, 8..SIZE[0] - 8, 8..SIZE[1] / 2);
    println!("fast turn sky diff: mean {turn_mean:.2}, max {turn_max}");
    assert!(
        turn_mean < 7.0,
        "fast turn smeared/ghosted clouds: mean {turn_mean:.2}, max {turn_max}"
    );

    // 5. Sudden sun jump rejects stale cloud history immediately without reset().
    stage.renderer.set_sun(
        &stage.gpu,
        Sun {
            azimuth: 2.2,
            elevation: 0.25,
        },
    );
    stage.time = 18. / 60.;
    stage
        .renderer
        .follow(&stage.gpu, Some(&sky_for(&turned, stage.time)), true);
    let after_sun_jump = stage.seen(&turned, SIZE, &[]).unwrap();
    stage.renderer.reset();
    stage
        .renderer
        .follow(&stage.gpu, Some(&sky_for(&turned, stage.time)), true);
    let fresh_sun_jump = stage.seen(&turned, SIZE, &[]).unwrap();
    let (sun_mean, sun_max) = region_diff(
        &fresh_sun_jump,
        &after_sun_jump,
        8..SIZE[0] - 8,
        8..SIZE[1] / 2,
    );
    println!("sun jump sky diff: mean {sun_mean:.2}, max {sun_max}");
    assert!(
        sun_mean < 1.0,
        "stale cloud lighting survived sun jump: mean {sun_mean:.2}, max {sun_max}"
    );

    // 6. G-buffer single-sample depth path (`targets: true`) renders two cloudy frames cleanly.
    let target = offscreen(&stage.gpu.device, SIZE);
    let view = target.create_view(&Default::default());
    let floor = stage.world.sample(turned.eye()).height;
    let lens = turned.lens(stage.mesh.anchor, SIZE, floor);
    for step in 0..2 {
        let mut cmd = stage.gpu.device.create_command_encoder(&Default::default());
        stage.renderer.draw(
            &stage.gpu,
            &mut cmd,
            &view,
            Scene {
                mesh: &stage.mesh,
                particles: &[],
                imprints: None,
                foam: &[],
                swell: None,
                wakes: &[],
                churns: &[],
                flames: &[],
                globe: None,
                lens: &lens,
                settings: Settings {
                    targets: true,
                    time: f64::from(19 + step) / 60.,
                    ..Settings::default()
                },
            },
            &mut (),
        );
        stage.gpu.queue.submit([cmd.finish()]);
    }
    let gbuf_img = stage.gpu.screenshot(&target).unwrap();
    let (gbuf_mean, _) = region_diff(&fresh_sun_jump, &gbuf_img, 8..SIZE[0] - 8, 8..SIZE[1] / 2);
    println!("gbuffer sky diff: mean {gbuf_mean:.2}");
    assert!(
        gbuf_mean < 4.0,
        "gbuffer cloud path diverged: {gbuf_mean:.2}"
    );
}

/// Aloft and rainy views composite clouds in front of terrain from the depth-aware half-res
/// buffer without bleeding sky/distant clouds onto near foreground objects.
#[test]
fn cloud_reprojection_handles_aloft_depth_aware_compositing_and_rain() {
    let mut stage = Stage::new();
    stage.world = Domain::new_empty(|_: [f64; 2]| Column {
        soil: [0., 0.5, 0., 0.],
        ..Default::default()
    });
    stage.world.set_weather(0., 15., false);
    let clouds = stage.world.clouds();
    let aloft_cam = Orbit {
        target: Location::new(0., 2200., 0.),
        yaw: 0.6,
        pitch: 0.25,
        range: 120.,
        following: false,
        align: false,
        ..Orbit::default()
    };
    let sky_for = |cam: &Orbit, c: &oxel_ground::sky::outlook::Clouds, time: f64| Skylight {
        day: None,
        clouds: c.clone(),
        pace: 1.,
        blows: vec![],
        changes: None,
        habit: Default::default(),
        look: Default::default(),
        snow: 0.,
        shroud: None,
        eye: cam.eye(),
        time,
    };

    // Fresh aloft frame with a dark foreground solid right in front of the camera (12 m away).
    let eye = aloft_cam.eye();
    let dir = glam::DVec3::from_array(aloft_cam.target.relative_to(eye)).normalize();
    let near_box_pos = eye.translated((dir * 12.0).to_array());
    let mut near_box = blocks(&stage, [1.5, 1.5, 0.5], [0.01, 0.01, 0.01], [near_box_pos]);

    stage.renderer.reset();
    stage
        .renderer
        .follow(&stage.gpu, Some(&sky_for(&aloft_cam, &clouds, 0.)), true);
    let fresh_aloft = stage.among(&aloft_cam, SIZE, &[], &mut near_box).unwrap();

    // Advance 4 reprojected aloft frames with slight pan.
    let mut moved = aloft_cam.clone();
    let mut reproj_aloft = fresh_aloft.clone();
    for step in 1..=4 {
        moved.yaw += 1.5_f64.to_radians();
        stage.time = f64::from(step) / 60.;
        let e = moved.eye();
        let d = glam::DVec3::from_array(moved.target.relative_to(e)).normalize();
        near_box = blocks(
            &stage,
            [1.5, 1.5, 0.5],
            [0.01, 0.01, 0.01],
            [e.translated((d * 12.0).to_array())],
        );
        stage.renderer.follow(
            &stage.gpu,
            Some(&sky_for(&moved, &clouds, stage.time)),
            true,
        );
        reproj_aloft = stage.among(&moved, SIZE, &[], &mut near_box).unwrap();
    }
    stage.renderer.reset();
    stage.renderer.follow(
        &stage.gpu,
        Some(&sky_for(&moved, &clouds, stage.time)),
        true,
    );
    let fresh_moved = stage.among(&moved, SIZE, &[], &mut near_box).unwrap();
    let (aloft_mean, aloft_max) =
        region_diff(&fresh_moved, &reproj_aloft, 8..SIZE[0] - 8, 8..SIZE[1] - 8);
    println!("aloft depth-aware diff: mean {aloft_mean:.2}, max {aloft_max}");
    assert!(
        aloft_mean < 6.0,
        "aloft reprojection diverged: mean {aloft_mean:.2}, max {aloft_max}"
    );
    // Center pixel hits the 12 m dark foreground box: must stay dark (no cloud bleed).
    let center = reproj_aloft.get_pixel(SIZE[0] / 2, SIZE[1] / 2).0;
    println!("aloft foreground box center RGB: {center:?}");
    assert!(
        center[0] < 90 && center[1] < 90 && center[2] < 90,
        "clouds bled onto near foreground object: {center:?}"
    );

    // Rainy ground view: over_land activates for rain shafts; verify temporal stability.
    stage.world.set_weather(1.0, 10., false);
    let rain_clouds = stage.world.clouds();
    let ground_cam = Orbit {
        target: Location::new(0., 3., 0.),
        yaw: 0.4,
        pitch: -0.05,
        range: 10.,
        following: false,
        align: false,
        ..Orbit::default()
    };
    stage.renderer.reset();
    stage.renderer.follow(
        &stage.gpu,
        Some(&sky_for(&ground_cam, &rain_clouds, 0.)),
        true,
    );
    let mut rain_reproj = stage.seen(&ground_cam, SIZE, &[]).unwrap();
    for step in 1..=4 {
        stage.time = f64::from(step) / 60.;
        stage.renderer.follow(
            &stage.gpu,
            Some(&sky_for(&ground_cam, &rain_clouds, stage.time)),
            true,
        );
        rain_reproj = stage.seen(&ground_cam, SIZE, &[]).unwrap();
    }
    stage.renderer.reset();
    stage.renderer.follow(
        &stage.gpu,
        Some(&sky_for(&ground_cam, &rain_clouds, stage.time)),
        true,
    );
    let rain_fresh = stage.seen(&ground_cam, SIZE, &[]).unwrap();
    let (rain_mean, rain_max) =
        region_diff(&rain_fresh, &rain_reproj, 8..SIZE[0] - 8, 8..SIZE[1] - 8);
    println!("rainy diff: mean {rain_mean:.2}, max {rain_max}");
    assert!(
        rain_mean < 6.0,
        "rainy reprojection diverged: mean {rain_mean:.2}, max {rain_max}"
    );
}

/// Measure GPU cloud pass time at 5120x1440 on discrete GPUs (or fallback size on software
/// drivers) and verify steady temporal frames are materially faster than full half-res frames.
#[test]
fn cloud_reprojection_speeds_up_high_res_gpu_frames() {
    let mut stage = Stage::new();
    let discrete = stage.gpu.adapter.get_info().device_type == wgpu::DeviceType::DiscreteGpu;
    let res = if discrete { [5120, 1440] } else { SIZE };
    let Ok(meter) = oxel_ground_render::Meter::start(&stage.gpu) else {
        println!("adapter lacks timestamp queries, skipping GPU timing check");
        return;
    };
    stage.renderer.meter = meter;
    stage.world = Domain::new_empty(|_: [f64; 2]| Column {
        soil: [0., 0.5, 0., 0.],
        ..Default::default()
    });
    stage.world.set_weather(0., 15., false);
    let clouds = stage.world.clouds();
    let target = offscreen(&stage.gpu.device, res);
    let view = target.create_view(&Default::default());

    let mut measure = |cam: &Orbit, label: &str| -> (f64, f64) {
        stage.world.mesh(cam.target, 1800., 2, &mut stage.mesh);
        let floor = stage.world.sample(cam.eye()).height;
        let lens = cam.lens(stage.mesh.anchor, res, floor);
        let sky = Skylight {
            day: None,
            clouds: clouds.clone(),
            pace: 1.,
            blows: vec![],
            changes: None,
            habit: Default::default(),
            look: Default::default(),
            snow: 0.,
            shroud: None,
            eye: cam.eye(),
            time: stage.time,
        };
        let cloud_ms = |passes: &[(&'static str, f64)]| -> f64 {
            passes
                .iter()
                .filter(|(name, _)| {
                    matches!(
                        *name,
                        "Cloud depth (MSAA)"
                            | "Cloud depth"
                            | "Clouds"
                            | "Clouds reproject"
                            | "Clouds before the land"
                    )
                })
                .map(|(_, ms)| *ms)
                .sum()
        };

        // Warm up GPU clocks and shader caches once.
        stage.renderer.reset();
        stage.renderer.follow(&stage.gpu, Some(&sky), true);
        for _ in 0..2 {
            let mut cmd = stage.gpu.device.create_command_encoder(&Default::default());
            stage.renderer.draw(
                &stage.gpu,
                &mut cmd,
                &view,
                Scene {
                    mesh: &stage.mesh,
                    particles: &[],
                    imprints: None,
                    foam: &[],
                    swell: None,
                    wakes: &[],
                    churns: &[],
                    flames: &[],
                    globe: None,
                    lens: &lens,
                    settings: Settings::default(),
                },
                &mut (),
            );
            stage.gpu.queue.submit([cmd.finish()]);
            let _ = stage.renderer.meter.read(&stage.gpu).unwrap();
        }

        // Measure cut / full half-res frame (3 samples median).
        let mut full_samples = Vec::new();
        for _ in 0..3 {
            let mut cmd = stage.gpu.device.create_command_encoder(&Default::default());
            stage.renderer.draw(
                &stage.gpu,
                &mut cmd,
                &view,
                Scene {
                    mesh: &stage.mesh,
                    particles: &[],
                    imprints: None,
                    foam: &[],
                    swell: None,
                    wakes: &[],
                    churns: &[],
                    flames: &[],
                    globe: None,
                    lens: &lens,
                    settings: Settings {
                        cut: true,
                        ..Settings::default()
                    },
                },
                &mut (),
            );
            stage.gpu.queue.submit([cmd.finish()]);
            let passes = stage.renderer.meter.read(&stage.gpu).unwrap();
            full_samples.push(cloud_ms(&passes));
        }

        // Measure steady temporal frames (4 consecutive quarter-res frames).
        let mut reproj_samples = Vec::new();
        let mut last_passes = Vec::new();
        for _ in 0..4 {
            let mut cmd = stage.gpu.device.create_command_encoder(&Default::default());
            stage.renderer.draw(
                &stage.gpu,
                &mut cmd,
                &view,
                Scene {
                    mesh: &stage.mesh,
                    particles: &[],
                    imprints: None,
                    foam: &[],
                    swell: None,
                    wakes: &[],
                    churns: &[],
                    flames: &[],
                    globe: None,
                    lens: &lens,
                    settings: Settings::default(),
                },
                &mut (),
            );
            stage.gpu.queue.submit([cmd.finish()]);
            let passes = stage.renderer.meter.read(&stage.gpu).unwrap();
            reproj_samples.push(cloud_ms(&passes));
            last_passes = passes;
        }
        full_samples.sort_by(f64::total_cmp);
        reproj_samples.sort_by(f64::total_cmp);
        let full_med = full_samples[1];
        let reproj_med = reproj_samples[2];
        println!(
            "{label} @ {}x{}: full-half={full_med:.3} ms, reprojected={reproj_med:.3} ms ({:.2}x speedup)",
            res[0],
            res[1],
            full_med / reproj_med.max(1e-6)
        );
        for (name, ms) in &last_passes {
            if name.contains("Cloud") || *name == "Sky" || *name == "All" {
                println!("  {name:24}: {ms:.3} ms");
            }
        }
        (full_med, reproj_med)
    };

    let ground_sky = Orbit {
        target: Location::new(0., 3., 0.),
        yaw: 0.4,
        pitch: -0.25,
        range: 8.,
        following: false,
        align: false,
        ..Orbit::default()
    };
    let (ground_full, ground_reproj) = measure(&ground_sky, "ground-sky");

    let aloft = Orbit {
        target: Location::new(0., 2200., 0.),
        yaw: 0.6,
        pitch: 0.25,
        range: 120.,
        following: false,
        align: false,
        ..Orbit::default()
    };
    let (aloft_full, aloft_reproj) = measure(&aloft, "aloft-over-land");

    if discrete {
        assert!(
            ground_reproj < ground_full * 0.6,
            "expected tangible ground speedup at 5120x1440: full={ground_full:.3} ms, reproj={ground_reproj:.3} ms"
        );
        assert!(
            aloft_reproj < aloft_full * 0.6,
            "expected tangible aloft speedup at 5120x1440: full={aloft_full:.3} ms, reproj={aloft_reproj:.3} ms"
        );
    }
}

/// Shallow water ending on a paved ramp must not form a bright white mirror band, and
/// water meeting a dark vertical wall must not speckle with bright sky pixels.
#[test]
fn ramp_edge_and_wall_foot_have_no_bright_line_or_specks() {
    let mut stage = Stage::new();
    stage.wind = [2.5, 0.5];
    stage.world = Domain::new_empty(|[x, z]: [f64; 2]| {
        if x < -1.5 {
            Column {
                height: 1.4,
                hardness: 0.85,
                water_level: Some(0.),
                ..Column::default()
            }
        } else {
            let height = (1.25 - z / 8.).clamp(-1.5, 1.25);
            let drawn = 1. - ((height - 0.05) / 0.1).clamp(0., 1.);
            Column {
                height,
                asphalt: 1.,
                moisture: 0.05_f64.max(drawn),
                water_level: Some(0.),
                ..Column::default()
            }
        }
    });
    let camera = Orbit {
        target: Location::new(0.2, 0.0, 10.0),
        yaw: -0.35,
        pitch: 0.18,
        range: 5.5,
        following: false,
        align: false,
        ..Orbit::default()
    };
    let image = stage.seen(&camera, SIZE, &[]).unwrap();
    let lens = camera.lens(stage.mesh.anchor, SIZE, 0.);
    let luma_at = |x: f64, y: f64, z: f64| -> Option<f64> {
        let p = Location::new(x, y, z).relative_to(stage.mesh.anchor);
        let px = project_px(lens.view_proj_f64, p.into(), SIZE)?;
        let p = image.get_pixel(px.x as u32, px.y as u32);
        Some(0.2126 * f64::from(p[0]) + 0.7152 * f64::from(p[1]) + 0.0722 * f64::from(p[2]))
    };
    let strip = |z_range: &[f64]| -> f64 {
        let vals: Vec<f64> = z_range
            .iter()
            .filter_map(|&z| luma_at(0.5, (1.25 - z / 8.).max(0.), z))
            .collect();
        vals.iter().sum::<f64>() / vals.len().max(1) as f64
    };
    let dry = strip(&[7.5, 8.0, 8.5]);
    let edge = strip(&[9.7, 9.9, 10.1, 10.3]);
    let deeper = strip(&[11.5, 12.0, 12.5]);
    println!("ramp luma: dry={dry:.1}, edge={edge:.1}, deeper={deeper:.1}");
    // The waterline strip on asphalt must stay between dry asphalt and open water, never a bright stripe.
    assert!(
        edge <= dry.max(deeper) + 18.,
        "bright stripe at ramp edge: dry={dry:.1} edge={edge:.1} deeper={deeper:.1}"
    );
    // Along the dark wall foot in water (x = -1.35), no pixel should spike to bright sky specks.
    let mut wall_max = 0f64;
    let mut wall_sum = 0f64;
    let mut wall_n = 0;
    for k in 0..16 {
        let z = 10.2 + 0.12 * f64::from(k);
        if let Some(l) = luma_at(-1.35, 0.0, z) {
            wall_max = wall_max.max(l);
            wall_sum += l;
            wall_n += 1;
        }
    }
    let wall_mean = wall_sum / f64::from(wall_n.max(1));
    println!("wall foot luma: mean={wall_mean:.1}, max={wall_max:.1}");
    assert!(
        wall_n >= 8 && wall_max < wall_mean + 55.,
        "bright specks at dark wall foot: mean={wall_mean:.1} max={wall_max:.1}"
    );
}

/// Underwater exposure (`depths_opens`) must stay bounded in thick silt instead of blowing up
/// when the clear-water model over-attenuates compared to turbid backscatter.
#[test]
fn underwater_exposure_stays_bounded_in_thick_silt() {
    let mut stage = Stage::new();
    let style = Style {
        name: "Silt exposure".into(),
        finish: "fn style_finish(uv:vec2f)->vec3f {
            let luma = vec3f(0.2126, 0.7152, 0.0722);
            let clear_1 = dot(pool_daylight(vec4f(1.0, 0.0, 0.0, 0.0), 1.0), luma);
            let opens_c1 = depths_opens(vec4f(1.0, 0.0, 0.0, 0.0), 1.0);
            let opens_t1 = depths_opens(vec4f(1.0, 70.0, 56.0, 0.0), 1.0);
            let clear_2 = dot(pool_daylight(vec4f(2.0, 0.0, 0.0, 0.0), 2.0), luma);
            let opens_t2 = depths_opens(vec4f(2.0, 70.0, 56.0, 0.0), 2.0);
            let floor = frame.picture.water_light_in_clouds;
            let prod_c = clear_1 * opens_c1;
            let prod_t1 = floor * clear_1 * opens_t1;
            let prod_t2 = floor * clear_2 * opens_t2;
            let ok_c = f32(prod_c > 0.85 && prod_c < 1.25 && opens_c1 < 2.0);
            let ok_t1 = f32(prod_t1 > 0.20 && prod_t1 < 1.0 && opens_t1 < 5.0);
            let ok_t2 = f32(prod_t2 > 0.15 && prod_t2 < 1.0 && opens_t2 < 6.0);
            return vec3f(ok_t1, ok_t2, ok_c);
        }"
        .into(),
        ..Style::natural()
    };
    stage
        .renderer
        .set_style(&stage.gpu, style, &mut ())
        .unwrap();
    let image = stage.image();
    let p = image.get_pixel(SIZE[0] / 2, SIZE[1] / 2);
    assert!(
        p[0] > 200 && p[1] > 200 && p[2] > 200,
        "depths_opens failed bounds in thick silt: pixel={p:?}"
    );
}

/// Receding water on a sandy beach leaves a darker wet band that dries back over time.
#[test]
fn beach_wet_band_stays_dark_and_dries_over_time() {
    let mut stage = Stage::new();
    stage.picture.water.dries = 1.0;
    stage.picture.water.sheen = 0.5;
    let beach = |level: f64| {
        Domain::new_empty(move |[_, z]: [f64; 2]| Column {
            height: (-0.08 * z).clamp(-1.5, 1.5),
            soil: [0., 0.85, 0.05, 0.],
            moisture: 0.05,
            water_level: Some(level),
            ..Column::default()
        })
    };
    let camera = Orbit {
        target: Location::new(0., 0.0, 1.0),
        yaw: 0.0,
        pitch: 0.85,
        range: 4.5,
        following: false,
        align: false,
        ..Orbit::default()
    };
    // High tide covers z = 0..3; run two frames so the swash chart records the wet zone.
    stage.world = beach(0.0);
    for _ in 0..3 {
        stage.time += 0.1;
        stage.seen(&camera, SIZE, &[]).unwrap();
    }
    // Tide drops by 0.25 m, exposing freshly washed sand at z = 0.5..2.5.
    stage.world = beach(-0.25);
    stage.time += 0.05;
    let wet = stage.seen(&camera, SIZE, &[]).unwrap();
    // Advance time well past `dries = 1.0 s` in <= 0.25 s steps so swash dries back out.
    for _ in 0..24 {
        stage.time += 0.2;
        stage.seen(&camera, SIZE, &[]).unwrap();
    }
    let dry = stage.seen(&camera, SIZE, &[]).unwrap();
    let anchor = stage.mesh.anchor;
    let lens = camera.lens(anchor, SIZE, 0.);
    let band_luma = |img: &image::RgbaImage| -> f64 {
        let mut sum = 0.;
        let mut n = 0;
        for ix in -4..=4 {
            for iz in 4..=14 {
                let x = 0.2 * f64::from(ix);
                let z = 0.15 * f64::from(iz);
                let p = Location::new(x, -0.08 * z, z).relative_to(anchor);
                if let Some(px) = project_px(lens.view_proj_f64, p.into(), SIZE) {
                    let c = img.get_pixel(px.x as u32, px.y as u32);
                    sum += 0.2126 * f64::from(c[0])
                        + 0.7152 * f64::from(c[1])
                        + 0.0722 * f64::from(c[2]);
                    n += 1;
                }
            }
        }
        sum / f64::from(n.max(1))
    };
    let (wet_luma, dry_luma) = (band_luma(&wet), band_luma(&dry));
    println!("beach swash band luma: freshly exposed={wet_luma:.1}, dried={dry_luma:.1}");
    assert!(
        dry_luma > wet_luma + 4.,
        "wet sand band did not stay dark and dry back: wet={wet_luma:.1} dry={dry_luma:.1}"
    );
    // Verify drying continues smoothly at default dries = 45 s and 120 FPS (no f16 stall)
    // and persists after all local water disappears (`water_level: None`).
    stage.picture.water.dries = 45.0;
    stage.picture.water.sheen = 8.0;
    stage.world = beach(0.0);
    for _ in 0..3 {
        stage.time += 0.1;
        stage.seen(&camera, SIZE, &[]).unwrap();
    }
    stage.world = Domain::new_empty(|[_, z]: [f64; 2]| Column {
        height: (-0.08 * z).clamp(-1.5, 1.5),
        soil: [0., 0.85, 0.05, 0.],
        moisture: 0.05,
        water_level: None,
        ..Column::default()
    });
    let probe = Style {
        name: "Swash probe".into(),
        finish: "fn style_finish(uv:vec2f)->vec3f {
            let s = pool_swash(vec2f(0.0, 1.0));
            return vec3f(s.x, s.y, 0.0);
        }"
        .into(),
        ..Style::natural()
    };
    stage
        .renderer
        .set_style(&stage.gpu, probe, &mut ())
        .unwrap();
    stage.time += 1. / 120.;
    let wet_120 = stage.seen(&camera, SIZE, &[]).unwrap();
    for _ in 0..600 {
        stage.time += 1. / 120.;
        stage.seen(&camera, SIZE, &[]).unwrap();
    }
    let later_120 = stage.seen(&camera, SIZE, &[]).unwrap();
    let p0 = wet_120.get_pixel(SIZE[0] / 2, SIZE[1] / 2);
    let p1 = later_120.get_pixel(SIZE[0] / 2, SIZE[1] / 2);
    let (damp0, damp1) = (linear(p0[0]), linear(p1[0]));
    let (film0, film1) = (linear(p0[1]), linear(p1[1]));
    println!(
        "120 FPS default-45s swash with water gone: damp {damp0:.3}->{damp1:.3}, film {film0:.3}->{film1:.3}"
    );
    assert!(
        damp0 > 0.95 && (0.84..0.94).contains(&damp1) && film1 < 0.65 * film0,
        "swash drying stalled at 120 FPS or vanished when water left: damp {damp0:.3}->{damp1:.3}, film {film0:.3}->{film1:.3}"
    );
}

/// The mirrors-and-shadows quality switch supports Off (no water drawn), Simple, Fast and Full.
#[test]
fn water_look_levels_and_zero_cost_off() {
    use oxel_ground_render::WaterLook;
    let mut stage = Stage::new();
    let make = |wet: bool| {
        Domain::new_empty(move |[_, z]: [f64; 2]| Column {
            height: if z > 4. { 3.5 } else { -1.2 },
            hardness: 0.85,
            moisture: 1.0,
            water_level: wet.then_some(0.),
            ..Column::default()
        })
    };
    let camera = Orbit {
        target: Location::new(0., 0., 1.5),
        yaw: 0.0,
        pitch: 0.2,
        range: 5.0,
        following: false,
        align: false,
        ..Orbit::default()
    };
    let spray = Particle {
        position: Location::new(0., 0.4, 1.0),
        velocity: [0., 1., 0.],
        radius: 0.2,
        drop_diameter: 0.002,
        scatter: 0.5,
        id: 1,
        ..Default::default()
    };
    stage.world = make(false);
    stage.picture.water.look = WaterLook::Full;
    let dry_bed = stage.seen(&camera, SIZE, &[]).unwrap();

    stage.world = make(true);
    let mut draw = |look: WaterLook, particles: &[Particle]| {
        stage.picture.water.look = look;
        stage.seen(&camera, SIZE, particles).unwrap()
    };
    let off = draw(WaterLook::Off, &[spray]);
    let simple = draw(WaterLook::Simple, &[]);
    let fast = draw(WaterLook::Fast, &[]);
    let full = draw(WaterLook::Full, &[]);

    let off_vs_dry = differ(&off, &dry_bed);
    let off_vs_full = differ(&off, &full);
    let simple_vs_full = differ(&simple, &full);
    println!(
        "WaterLook diffs: off_vs_dry={off_vs_dry:.2}, off_vs_full={off_vs_full:.2}, simple_vs_full={simple_vs_full:.2}"
    );
    assert!(
        off_vs_dry < 1.5,
        "WaterLook::Off should skip water and spray to match dry bed, diff={off_vs_dry:.2}"
    );
    assert!(
        off_vs_full > 8.,
        "WaterLook::Full should draw water, diff={off_vs_full:.2}"
    );
    assert!(
        simple_vs_full > 1.5,
        "WaterLook::Simple should differ from Full shore reflections, diff={simple_vs_full:.2}"
    );
    assert!(
        fast.pixels().map(|p| u64::from(p[1])).sum::<u64>() > 0,
        "WaterLook::Fast left an empty image"
    );
    // Submerged Full -> Off -> dry Full must clear lens droplet history.
    let sub_cam = Orbit {
        target: Location::new(0., -0.5, 1.5),
        yaw: 0.0,
        pitch: 0.0,
        range: 1.0,
        following: false,
        align: false,
        ..Orbit::default()
    };
    stage.time += 0.1;
    stage.picture.water.look = WaterLook::Full;
    stage.seen(&sub_cam, SIZE, &[]).unwrap();
    stage.time += 0.1;
    stage.picture.water.look = WaterLook::Off;
    stage.seen(&camera, SIZE, &[]).unwrap();
    stage.world = make(false);
    stage.time += 0.1;
    stage.picture.water.look = WaterLook::Full;
    let recovered = stage.seen(&camera, SIZE, &[]).unwrap();
    let rec_diff = differ(&recovered, &dry_bed);
    assert!(
        rec_diff < 1.5,
        "submerged -> Off -> dry Full retained lens droplets, diff={rec_diff:.2}"
    );
}

/// Ripples driven by `Settings::gravity` drift more slowly under Moon gravity than Earth gravity.
#[test]
fn ripples_drift_slower_under_lunar_gravity_in_shader() {
    let drift_under = |gravity: f64| -> f64 {
        let mut pond = Pond::new();
        pond.stage.wind = [4., 0.];
        pond.stage.gravity = gravity;
        let style = flat(
            "vec3f(0.)",
            "let r=water_ripples(w).slope; return vec3f(0.5+4.*r.x,0.5+4.*r.y,0.);",
            "fn style_depths(d:Depths)->vec3f { return vec3f(0.); }",
        );
        pond.stage
            .renderer
            .set_style(&pond.stage.gpu, style, &mut ())
            .unwrap();
        let a = pond.at(2.5, 1.0, &[]);
        pond.stage.time += 0.08;
        let b = pond.at(2.5, 1.0, &[]);
        differ(&a, &b)
    };
    let earth = drift_under(9.81);
    let moon = drift_under(1.62);
    println!("ripple frame diff in 80 ms: earth={earth:.2}, moon={moon:.2}");
    assert!(
        earth > 2. && moon > 0.5 && moon < 0.85 * earth,
        "lunar ripples should drift noticeably slower than Earth ripples: earth={earth:.2} moon={moon:.2}"
    );
}

/// The mature wake belongs to one place, even after its live jets are gone.
#[test]
fn cloud_store_keeps_a_hole_on_a_forty_km_trip() {
    use oxel_ground_render::CloudMode;

    let mut stage = Stage::new();
    stage.world = Domain::new_empty(|_: [f64; 2]| Column {
        soil: [0., 0.5, 0., 0.],
        ..Default::default()
    });
    let mut clouds = stage.world.clouds();
    clouds.cover = 0.95;
    clouds.base = 2800.;
    let fresh_clouds = clouds.clone();
    let camera = |x| Orbit {
        target: Location::new(x, 3000., 0.),
        pitch: -1.55,
        range: 800.,
        following: false,
        align: false,
        ..Orbit::default()
    };
    let mut sky = Skylight {
        day: None,
        clouds,
        pace: 1.,
        blows: vec![],
        changes: None,
        habit: Default::default(),
        look: Default::default(),
        snow: 0.,
        shroud: None,
        eye: camera(0.).eye(),
        time: 0.,
    };
    assert_eq!(sky.look.mode, CloudMode::Store);
    let mut frames = 0;
    let mut draw = |sky: &mut Skylight, x: f64| {
        let cam = camera(x);
        sky.eye = cam.eye();
        stage.renderer.reset();
        stage.renderer.follow(&stage.gpu, Some(sky), true);
        let image = stage.seen(&cam, SIZE, &[]).expect("cloud picture");
        if let Some(dir) = std::env::var_os("CLOUD_TRIP") {
            image
                .save(std::path::Path::new(&dir).join(format!("frame-{frames:03}.png")))
                .unwrap();
            frames += 1;
        }
        image
    };
    // Advance past the live-puff stage in one sky-clock jump. All the
    // vapour and heat must now be in the local cells, with no live puff.
    let before = draw(&mut sky, 0.);
    sky.time = 1.;
    sky.clouds.pattern.drift([0.; 2], 21.);
    for i in 0..7 {
        let at = Location::new(0., 2640. + 200. * f64::from(i), 0.);
        sky.blows
            .push(sky.clouds.blow(at, [0., -4e6, 0.], 240., [9e10, 1500.]));
    }
    let mut local = oxel_ground::sky::billows::bricks::Changes::new(sky.clouds.pattern.age() - 21.);
    local.step(&sky.clouds, &sky.habit, 1., &sky.blows);
    assert_eq!(local.wakes.puffs().count(), 0);
    sky.changes = Some(std::sync::Arc::new(local));
    let hole = draw(&mut sky, 0.);
    sky.blows.clear();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("world");
    let open = || {
        let mut world = Domain::new_empty(|_: [f64; 2]| Column::default());
        world.open_store(&path, 77, 42, 1).unwrap();
        world
    };
    {
        let mut world = open();
        world.save_clouds(sky.changes.as_ref());
        world.flush_store().unwrap();
    }
    if std::env::var_os("CLOUD_TRIP").is_some() {
        for i in 1..25 {
            draw(&mut sky, 40_000. * (f64::from(i) / 25.).powi(2));
        }
    }
    let away = draw(&mut sky, 40_000.);
    if std::env::var_os("CLOUD_TRIP").is_some() {
        for i in (1..25).rev() {
            draw(&mut sky, 40_000. * (f64::from(i) / 25.).powi(2));
        }
    }
    let back = draw(&mut sky, 0.);
    let change = |a: &image::RgbaImage, b: &image::RgbaImage| {
        let mut sum = 0.;
        for y in 110..160 {
            for x in 215..265 {
                sum += f64::from(a.get_pixel(x, y)[1].abs_diff(b.get_pixel(x, y)[1]));
            }
        }
        sum / 2500.
    };
    println!(
        "return {} away {} before {}",
        change(&hole, &back),
        change(&away, &back),
        change(&before, &hole)
    );
    assert!(change(&hole, &back) < 1.);
    assert!(change(&away, &back) > 5.);
    // Evict the atlas, then ask for the same air in a fresh one.
    sky.look.mode = CloudMode::Box;
    draw(&mut sky, 0.);
    sky.look.mode = CloudMode::Store;
    let restored = draw(&mut sky, 0.);
    assert!(change(&restored, &back) < 1.);
    sky.changes = None;
    let clear = draw(&mut sky, 0.);
    println!("clear {}", change(&clear, &back));
    assert!(change(&clear, &back) > 5.);
    assert!(change(&before, &hole) > 5.);
    // The old writer, cubes and renderer cache have all gone away.
    let mut fresh = fresh_clouds;
    sky.changes = open().load_clouds(&fresh).unwrap();
    sky.changes.as_ref().unwrap().align(&mut fresh);
    sky.clouds = fresh;
    let loaded = draw(&mut sky, 0.);
    println!("reload {}", change(&loaded, &hole));
    assert!(change(&loaded, &hole) < 1.);
    assert!(change(&loaded, &clear) > 5.);
    let saved = sky.changes.take();
    // Wind carries the same cube 1.6 km. The old location closes.
    let [east, north, _] = sky.clouds.towards([80., 0., 0.]);
    sky.clouds.pattern.drift([east, north], 20.);
    let over = draw(&mut sky, 1600.);
    let old = draw(&mut sky, 0.);
    sky.changes = saved;
    let downstream = draw(&mut sky, 1600.);
    let behind = draw(&mut sky, 0.);
    assert!(change(&over, &downstream) > 5.);
    assert!(change(&old, &behind) < 1.);
    stage
        .renderer
        .follow_clouds(&stage.gpu, Some(&sky), true, false);
    let off = stage.seen(&camera(0.), SIZE, &[]).expect("clear sky");
    assert!(change(&off, &clear) > 5.);
    stage
        .renderer
        .follow_clouds(&stage.gpu, Some(&sky), true, true);
    let again = stage.seen(&camera(0.), SIZE, &[]).expect("clouds restored");
    assert!(change(&off, &again) > 5.);
}

/// Objects in a batch can be on opposite sides of the camera. A turn must show
/// them at once, and a hidden one can still cast a shadow into view.
#[test]
fn a_turn_shows_the_other_half_of_a_batch_at_once() {
    let mut stage = Stage::new();
    stage.world = Domain::new_empty(|_: [f64; 2]| Column::default());
    let target = Location::default().translated([0., 1., 0.]);
    let mut camera = Orbit {
        target,
        yaw: 0.,
        pitch: 0.,
        range: 2.,
        ..Orbit::default()
    };
    let mut objects = blocks(
        &stage,
        [0.5; 3],
        [1., 0., 0.],
        [-5., 0., 5., -11., 11.].map(|z| target.translated([0., 0., z])),
    );
    for yaw in [0., PI, 0.] {
        camera.yaw = yaw;
        stage.culling.view = true;
        let got = stage.among(&camera, SIZE, &[], &mut objects).unwrap();
        assert_eq!(objects.counts().eye.outside.pieces, 2);
        stage.culling.view = false;
        let full = stage.among(&camera, SIZE, &[], &mut objects).unwrap();
        assert_eq!(objects.counts().eye.outside.pieces, 0);
        assert!(got == full);
        assert_eq!(objects.counts().shadow.drawn.pieces, 20);
    }
}

#[test]
fn occlusion_rechecks_a_wall_before_hiding_the_crowd() {
    let mut stage = Stage::new();
    if !stage
        .gpu
        .device
        .features()
        .contains(wgpu::Features::INDIRECT_FIRST_INSTANCE)
    {
        return;
    }
    stage.world = Domain::new_empty(|_: [f64; 2]| Column::default());
    let target = Location::new(0., 4., 0.);
    let mut camera = Orbit {
        target,
        yaw: 0.,
        pitch: 0.,
        range: 4.,
        ..Orbit::default()
    };
    let crowd = (1..=24)
        .map(|i| target.translated([0., 0., i as f64 * 3.]))
        .collect::<Vec<_>>();
    let mut with_wall = blocks(
        &stage,
        [1.; 3],
        [1., 0., 0.],
        std::iter::once(target).chain(crowd.iter().copied()),
    );
    let mut alone = blocks(&stage, [1.; 3], [0., 1., 0.], crowd);
    let expected = stage.among(&camera, SIZE, &[], &mut alone).unwrap();
    let wall = stage.among(&camera, SIZE, &[], &mut with_wall).unwrap();
    stage.culling.occlusion = true;
    for _ in 0..2 {
        let got = stage.among(&camera, SIZE, &[], &mut with_wall).unwrap();
        assert!(got == wall);
    }
    assert!(
        stage.renderer.counts().eye.hidden.pieces >= 16,
        "{:?}",
        stage.renderer.counts()
    );
    let got = stage.among(&camera, SIZE, &[], &mut alone).unwrap();
    assert!(got == expected);
    camera.yaw = PI;
    let got = stage.among(&camera, SIZE, &[], &mut alone).unwrap();
    stage.culling.occlusion = false;
    assert!(got == stage.among(&camera, SIZE, &[], &mut alone).unwrap());

    // The same switch can also change depth formats between frames.
    camera.yaw = 0.;
    stage.view = 4;
    let expected = stage.among(&camera, SIZE, &[], &mut alone).unwrap();
    stage.culling = oxel_ground_render::Culling {
        view: true,
        occlusion: true,
        faces: true,
        near_first: true,
    };
    for _ in 0..2 {
        stage.among(&camera, SIZE, &[], &mut with_wall).unwrap();
    }
    assert!(stage.renderer.counts().eye.hidden.pieces >= 16);
    assert!(expected == stage.among(&camera, SIZE, &[], &mut alone).unwrap());
}

/// Fine stripes on the ground cover only a fraction of some pixels. Integrate
/// the same view over an 8 by 8 grid on the card, including the real projection,
/// material path, exposure and output conversion.
#[test]
fn calm_converges_to_a_supersampled_ground_and_forgets_cuts() {
    use oxel_ground_render::Upscale;
    let mut stage = Stage::new();
    let style = Style {
        name: "Stripes".into(),
        light: "fn style_light(m:Material,p:vec3f,n:vec3f,sun:f32,env:vec3f)->vec3f { return m.albedo; }".into(),
        ground: "fn style_ground(g:Ground)->Material {
            let ink = select(0.15,0.75,fract(dot(g.p.xz,vec2f(3.7,1.3)))<0.35);
            return material(vec3f(ink),1.,0.,g.n);
        }".into(),
        air: "fn style_air(p:vec3f,c:vec3f)->vec3f { return c; }".into(),
        finish: "fn style_finish(uv:vec2f)->vec3f { return behind_at(uv); }".into(),
        ..Style::natural()
    };
    stage
        .renderer
        .set_style(&stage.gpu, style, &mut ())
        .unwrap();
    stage.world = Domain::new_empty(|_: [f64; 2]| Column::default());
    let camera = Orbit {
        target: Location::ZERO,
        yaw: 0.,
        pitch: 0.8,
        range: 8.,
        ..Default::default()
    };
    stage.world.mesh(camera.target, 1800., 2, &mut stage.mesh);
    let size = [192, 108];
    let mut draw = |mode, jitter, cut| {
        let settings = Settings {
            targets: jitter != [0.; 2],
            jitter,
            cut,
            picture: Picture {
                upscale: mode,
                ..Default::default()
            },
            ..Default::default()
        };
        draw_prepared(&mut stage, &camera, size, settings, &mut (), &[]).0
    };
    let four = draw(Upscale::Off, [0.; 2], false);
    let mut truth = vec![0.; four.len()];
    for i in 0..64 {
        let offset = [i % 8, i / 8].map(|x| (x as f32 - 3.5) / 8.);
        let shot = draw(Upscale::Off, offset, true);
        for (v, &s) in truth.iter_mut().zip(shot.as_raw()) {
            *v += f64::from(s) / 64.;
        }
    }
    let first = draw(Upscale::Calm, [0.; 2], true);
    let mut calm = first.clone();
    for _ in 1..16 {
        calm = draw(Upscale::Calm, [0.; 2], false);
    }
    let error = |image: &image::RgbaImage| {
        truth
            .iter()
            .zip(image.as_raw())
            .step_by(4)
            .map(|(v, &s)| (v - f64::from(s)).abs())
            .sum::<f64>()
            / (truth.len() / 4) as f64
    };
    let (base, temporal) = (error(&four), error(&calm));
    eprintln!("Ground error to 64 samples in 8-bit levels, four {base:.3}, calm {temporal:.3}");
    assert!(temporal < 6. && temporal < base);
    for mode in [
        Upscale::UltraQuality,
        Upscale::Quality,
        Upscale::Balanced,
        Upscale::Performance,
    ] {
        let image = draw(mode, [0.; 2], false);
        assert_eq!(image.dimensions(), (size[0], size[1]));
        assert!(image.pixels().any(|p| p[0] > 100));
    }
    assert!(draw(Upscale::Calm, [0.; 2], true) == first);
    assert!(draw(Upscale::Off, [0.; 2], false) == four);
    assert!(stage.renderer.targets().is_none());
}

/// A stripe narrower than the mesh spacing, behind the camera. Only the
/// clear pane should resolve fresh paint between the cached vertices.
#[test]
fn a_near_window_reads_the_road_between_posts() {
    use oxel_ground_render::{Coat, Form, Mark};
    let mut stage = Stage::new();
    if !bounce::available(&stage.gpu) {
        return;
    }
    // One fully paved side and one shoulder. With a smooth road border
    // the latter shows asphalt on about half of each cached footprint.
    stage.world = Domain::new_empty(|p: [f64; 2]| Column {
        asphalt: if p[0] >= 0. { 1. } else { 0.51 },
        ..Column::default()
    });
    stage.picture.road.ragged = 0.;
    stage.picture.road.age = 0.;
    stage.rays = true;
    stage.picture.bounce = 1;
    stage.picture.finish.adapts = 0.;
    stage.picture.upscale = oxel_ground_render::Upscale::Off;
    let camera = Orbit {
        target: Location::new(0., 1.6, 0.),
        yaw: 0.,
        pitch: 0.,
        range: 2.,
        following: false,
        align: false,
        ..Orbit::default()
    };
    let side = camera.eye().relative_to(camera.target)[2].signum();
    let panel = |a, b| {
        [(a, 0.1), (b, 0.1), (b, 2.6), (a, 2.6)].map(|(x, y)| SolidVertex {
            position: [x, y, 0.],
            normal: [0., 0., side as f32],
            colour: [0.; 3],
            coat: 1.,
            rough: 0.06,
            ..Default::default()
        })
    };
    let indices = [0, 1, 2, 0, 2, 3];
    let mut solids = Solids::default();
    let pane = solids.glass(&stage.gpu, &panel(0., 2.), &indices);
    let paint = solids.shape(&stage.gpu, &panel(-2., 0.), &indices);
    let shoulder = solids.glass(&stage.gpu, &panel(-2., 0.), &indices);
    solids.restyle(&stage.renderer.kit(&stage.gpu)).unwrap();
    let panels = |other| {
        [pane, other].map(|shape| Part {
            key: shape as u64 + 1,
            shape,
            at: Location::ZERO,
            turn: [0., 0., 0., 1.],
        })
    };
    solids.show(panels(paint));
    for _ in 0..6 {
        stage.among(&camera, SIZE, &[], &mut solids).unwrap();
    }
    let image = |stage: &mut Stage, solids: &mut Solids, colour| {
        let marks = [-1., 1.].map(|sign| {
            let x = sign * 7.5 * oxel_ground::CELL;
            Mark {
                form: Form::Bar {
                    ends: [[x, 3. * side], [x, 6. * side]],
                    width: 0.08,
                },
                coat: Coat::Paint { colour, left: 1. },
            }
        });
        stage.renderer.mark(&stage.gpu, &marks);
        stage.among(&camera, SIZE, &[], solids).unwrap()
    };
    let red = image(&mut stage, &mut solids, [1., 0., 0.]);
    let blue = image(&mut stage, &mut solids, [0., 0., 1.]);
    // Rebuild just the actors as on a card without quad exchange. A
    // shared lookup must not erase or spread the stripe at its edges.
    let mut kit = stage.renderer.kit(&stage.gpu);
    let unpaired = if kit.gpu.device.features().contains(wgpu::Features::SUBGROUP) {
        let singles = kit
            .prelude
            .replace("quadSwapX(v)", "v")
            .replace("subgroupAny(needed)", "needed");
        assert!(
            singles.len() < kit.prelude.len(),
            "expected the sharing shader"
        );
        kit.prelude = &singles;
        solids.restyle(&kit).unwrap();
        Some(image(&mut stage, &mut solids, [0., 0., 1.]))
    } else {
        None
    };
    let lens = camera.lens(Location::ZERO, SIZE, 0.);
    let middle = lens.view_proj_f64.project_point3(glam::dvec3(1., 1.6, 0.));
    let glass = usize::from(middle.x > 0.);
    let mut changed = [0; 2];
    let mut disagreements = 0;
    for (x, y, p) in red.enumerate_pixels() {
        if y <= 145 {
            continue;
        }
        let stripe = |frame: &image::RgbaImage| {
            let q = frame.get_pixel(x, y);
            p[0].saturating_sub(q[0]) > 8 && q[2].saturating_sub(p[2]) > 8
        };
        let side = usize::from(x >= SIZE[0] / 2);
        let painted = stripe(&blue);
        changed[side] += usize::from(painted);
        if side == glass && unpaired.as_ref().is_some_and(|one| stripe(one) != painted) {
            disagreements += 1;
        }
    }
    assert!(changed[glass] > 24, "stripe on each half {changed:?}");
    assert_eq!(changed[1 - glass], 0, "the coat keeps its vertex colours");
    eprintln!("Stripe pixels per panel {changed:?}, {disagreements} disputed edges");
    assert!(
        5 * disagreements < changed[glass],
        "{disagreements} disputed stripe pixels"
    );

    // Replace the paint with a second window. A stripe crossing a
    // partly paved shoulder must be weaker there than on the road.
    solids.show(panels(shoulder));
    check_pane_sharing(&mut stage, &mut solids, &camera);
    let red = image(&mut stage, &mut solids, [1., 0., 0.]);
    let blue = image(&mut stage, &mut solids, [0., 0., 1.]);
    let mut signal = [0_u32; 2];
    for (x, y, p) in red.enumerate_pixels() {
        if y > 145 {
            let q = blue.get_pixel(x, y);
            let strength = p[0].saturating_sub(q[0]).min(q[2].saturating_sub(p[2]));
            signal[usize::from(x >= SIZE[0] / 2)] += u32::from(strength);
        }
    }
    let ratio = f64::from(signal[1 - glass]) / f64::from(signal[glass]);
    eprintln!("Shoulder/road {ratio:.3}, stripe {signal:?}");
    assert!(
        (0.15..0.82).contains(&ratio),
        "shoulder/road {ratio}, stripe {signal:?}"
    );
}

// Two rays hitting the same scan can still disagree on local colour,
// e.g. at the edge of a wet patch. Give them red and blue base colours
// so even a single shared colour is conspicuous.
fn check_pane_sharing(stage: &mut Stage, solids: &mut Solids, camera: &Orbit) {
    let mut kit = stage.renderer.kit(&stage.gpu);
    let pairs = kit.gpu.device.features().contains(wgpu::Features::SUBGROUP);
    let mut probe = kit
        .prelude
        .replace("fn pane_light(", "fn traced_pane(")
        .replace("fn nat_asphalt_on(", "fn traced_road(")
        .replace("fn nat_patch(", "fn source_patch(");
    probe.push_str(
        r"
        var<private> reads:u32;
        var<private> shoulder:bool;
        fn nat_asphalt_on(g:Ground,offsets:NatPatch)->NatLayer {
            var road=traced_road(g,offsets);
            if shoulder {road.color=nat_bitumen(frame.picture.road_age);}
            return road;
        }
        fn nat_patch(p:vec3f)->NatPatch {
            reads+=1u;
            return source_patch(p);
        }
        fn pane_light(p:vec3f,n:vec3f,way:vec3f)->vec3f {
            let right=ray_corner(p).x>0.;
            let clip=frame.view_proj*vec4f(p,1.);
            var mean=select(vec3f(0.25,0.,0.),vec3f(0.,0.,0.25),right);
            var code=192u+u32(NAT_EARTH+1);
            var at=vec3f(0.);
            shoulder=clip.y < -0.5*clip.w;
            if shoulder {
                mean=vec3f(0.1);
                code=nat_road_pattern(0.5,0.);
            } else if clip.x>0. {
                // Both sides of a painted stripe are brighter than dry bitumen.
                mean=select(vec3f(0.8),vec3f(0.32),right);
                code=nat_road_pattern(1.,select(0.,1.,right));
                at=vec3f(7.5*CELL,0.,4.*sign(frame.eye.z));
            }
            let base=Surface(vec3f(0.,1.,0.),mean);
            let triangle=RayGround(base,vec3u(code));
            var hit:RayIntersection;
            hit.t=1.;
            reads=0u;
            let ground=pane_ground(triangle,hit,at,-base.n,p,1.);
            if shoulder {return vec3f(select(0.,2.,all(abs(ground.colour-mean)<vec3f(1e-5))));}
            if clip.y>0. {return vec3f(select(0.,2.,reads==1u));}
            if clip.x>0. {return vec3f(ground.colour.b);}
            return 8.*ground.colour;
        }
    ",
    );
    kit.prelude = &probe;
    solids
        .restyle(&kit)
        .expect("compile the two-colour ground probe");
    let paired = stage
        .among(camera, SIZE, &[], solids)
        .expect("draw the probe");
    let mut alternating = 0;
    let mut wet = 0;
    let mut counted = 0;
    let mut unchanged = 0;
    for x in (64..208).step_by(2) {
        let a = paired.get_pixel(x, 160);
        let b = paired.get_pixel(x + 1, 160);
        if a[0] > a[2] && b[2] > b[0] {
            alternating += 1;
        }
        let dry = paired.get_pixel(x + 208, 160);
        let damp = paired.get_pixel(x + 209, 160);
        if dry[2].saturating_sub(damp[2]) > 8 {
            wet += 1;
        }
        let first = paired.get_pixel(x, 100)[1];
        let second = paired.get_pixel(x + 1, 100)[1];
        if first > 90 && (second < 40) == pairs {
            counted += 1;
        }
        if paired.get_pixel(x, 224)[1] > 90 && paired.get_pixel(x + 1, 224)[1] > 90 {
            unchanged += 1;
        }
    }
    eprintln!(
        "Of 72 pairs, {alternating} kept both colours, {wet} kept wet paint darker and {counted} made the expected reads (pairing {pairs})"
    );
    assert!(alternating > 65, "the two rays must keep their own colours");
    assert!(wet > 65, "the paint must stay darker on the wet side");
    assert!(counted > 65, "one scan per matching pair when supported");
    assert!(
        unchanged > 65,
        "{unchanged}/72 neutral shoulders kept the cached mean"
    );
    solids
        .restyle(&stage.renderer.kit(&stage.gpu))
        .expect("restore the glass shader");
}

/// The card is behind the camera. Its colour can only reach black paint and
/// glass in a reflection. Moving it away should restore the sky on that draw.
#[test]
fn a_card_behind_the_camera_shows_in_paint_and_glass() {
    let mut stage = Stage::new();
    if !bounce::available(&stage.gpu) {
        return;
    }
    stage.world = Domain::new_empty(|_: [f64; 2]| Column::default());
    stage.rays = true;
    stage.picture.bounce = 1;
    stage.picture.finish.adapts = 0.;
    let camera = Orbit {
        target: Location::new(0., 2., 0.),
        yaw: 0.,
        pitch: 0.,
        range: 5.,
        following: false,
        align: false,
        ..Orbit::default()
    };
    let side = camera.eye().relative_to(camera.target)[2].signum() as f32;
    let panel = |a, b, z, colour, coat, rough| {
        [(a, 0.5), (b, 0.5), (b, 3.5), (a, 3.5)].map(|(x, y)| SolidVertex {
            position: [x, y, z * side],
            normal: [0., 0., if z > 0. { -side } else { side }],
            colour,
            coat,
            rough,
            ..Default::default()
        })
    };
    let two = [0, 1, 2, 0, 2, 3];
    let mut solids = Solids::default();
    let gpu = &stage.gpu;
    let paint = solids.shape(gpu, &panel(-2., -0.5, 0., [0.; 3], 1., 0.6), &two);
    let dark = solids.shape(
        gpu,
        &panel(-0.5, 0.5, 0., [0.012, 0.018, 0.022], 0., 0.06),
        &two,
    );
    let pane = solids.glass(gpu, &panel(0.5, 2., 0., [0.; 3], 0., 0.6), &two);
    let card = solids.shape(gpu, &panel(-7., 7., 7., [0.95, 0., 0.], 0., 0.6), &two);
    // A rail and the gap above it subtend just over a pixel in the opaque wheelhouse glass.
    // A centre ray sees only red or sky and draws a false coarse pattern.
    let pixel = camera.lens(Location::ZERO, SIZE, 0.).pixel_at(12.);
    let mut rails = Vec::new();
    let mut triangles = Vec::new();
    for i in -29..=29 {
        let first = rails.len() as u32;
        let mut strip = panel(-7., 7., 7., [0.95, 0., 0.], 0., 0.6);
        for v in &mut strip {
            let y = if v.position[1] < 2. { -0.3 } else { 0.3 };
            v.position[1] = 2. + pixel * (1.2 * i as f32 + y);
        }
        rails.extend(strip);
        triangles.extend(two.map(|i| first + i));
    }
    let fence = solids.shape(gpu, &rails, &triangles);
    solids.restyle(&stage.renderer.kit(gpu)).unwrap();
    let mut image = |x, y| {
        solids.show(
            [(paint, 0.), (dark, 0.), (pane, 0.), (card, x), (fence, y)].map(|(shape, x)| Part {
                key: shape as u64 + 1,
                shape,
                at: Location::new(x, 0., 0.),
                turn: [0., 0., 0., 1.],
            }),
        );
        stage.among(&camera, SIZE, &[], &mut solids).unwrap()
    };
    for _ in 0..8 {
        image(0., 30.);
    }
    let red = image(0., 30.);
    let sky = image(30., 30.);
    let slats = image(30., 0.);
    for x in [205, 240, 275] {
        let [r, _, b, _] = red.get_pixel(x, 135).0;
        let [_, _, clear, _] = sky.get_pixel(x, 135).0;
        assert!(
            r.saturating_sub(b) > 10 && clear.saturating_sub(b) > 10,
            "x={x} red {r} blue {b} sky {clear}"
        );
    }
    let x = 240;
    let mixed = (111..159)
        .filter(|&y| {
            let blue = |im: &image::RgbaImage| im.get_pixel(x, y)[2];
            let b = blue(&slats);
            b > blue(&red).saturating_add(4) && b.saturating_add(4) < blue(&sky)
        })
        .count();
    assert!(
        mixed >= 32,
        "x={x}: only {mixed}/48 opaque glazing pixels see both rail and sky"
    );
}

/// A bit of gravel in the air hides the paint behind it, even on a ray
/// whose four actor samples all belong to the box.
#[test]
fn flying_gravel_keeps_its_colour_in_front_of_a_box() {
    let mut stage = Stage::new();
    if !bounce::available(&stage.gpu) {
        return;
    }
    stage.rays = true;
    stage.picture.bounce = 1;
    let style = Style {
        light: "fn style_light(m:Material,p:vec3f,n:vec3f,sun:f32,env:vec3f)->vec3f {
            return m.albedo;
        }"
        .into(),
        ..black_dust_on_white()
    };
    stage
        .renderer
        .set_style(&stage.gpu, style, &mut ())
        .unwrap();
    let at = Location::new(0., 8., 0.);
    let camera = Orbit {
        target: at,
        yaw: 0.,
        pitch: 0.,
        range: 12.,
        ..Default::default()
    };
    let mut block = blocks(&stage, [4., 1.8, 1.], [0., 1., 0.], [at]);
    let stone = Particle {
        position: at.translated([0., 0., -6.]),
        solid_radius: 0.5,
        solid_count: 1.,
        radius: 0.5,
        mineral_area: [1., 0., 0., 0.],
        orientation: [0., 0., 0., 1.],
        ..Default::default()
    };
    let image = stage.among(&camera, SIZE, &[stone], &mut block).unwrap();
    let [x, y] = SIZE.map(|n| n / 2);
    let [gravel, paint] = [x, x + 50].map(|x| image.get_pixel(x, y)[1]);
    assert!(
        gravel < 180 && paint > 230,
        "green reflected by gravel {gravel}, paint {paint}"
    );
}

/// White box halfway into a dust cloud. Compare the picture with the extinction
/// integrated along the same ray at small, evenly spaced intervals up to the box.
#[test]
fn dust_hides_a_box_only_as_far_as_its_face() {
    use oxel_ground::sky::billows::{Cargo, bricks::Changes};
    let mut stage = Stage::new();
    let style = Style {
        air: "fn style_air(p:vec3f,c:vec3f)->vec3f {
            if frame.tuning[0].x<1.5 { return vec3f(1.); }
            let d=distance(p,frame.eye.xyz);
            if d<4. { return vec3f(1.,0.,0.); }
            if d<8. { return vec3f(0.,0.,1.); }
            return vec3f(0.,1.,0.);
        }"
        .into(),
        clouds: "fn style_clouds(ray:vec3f,clear:vec3f,cloud:vec4f)->vec3f {
            return clear*cloud.a;
        }"
        .into(),
        finish: "fn style_finish(uv:vec2f)->vec3f {
            let z=behind_depth(uv);
            if frame.tuning[0].x>1.5 { return behind_at(uv); }
            if frame.tuning[0].x>0. {
                let dist=distance(unproject(uv,max(z,1e-8)),frame.eye.xyz);
                return vec3f(behind_at(uv).r,select(0.,1.,abs(dist-16.)<1.),behind_at(uv).b);
            }
            if z<=0. { return vec3f(0.); }
            let to=unproject(uv,z)-frame.eye.xyz;
            if length(to)>14. { return vec3f(0.); }
            let eye=vec3f(0.,frame.deck[0].w,0.);
            var sum=0.;
            for(var i=0;i<96;i++) {
                let at=eye+to*((f32(i)+0.5)/96.);
                sum+=trail_at(1u,at,1.).haze.y;
            }
            let shadow=behind_shows(uv);
            return vec3f(behind_at(uv).r,exp(-sum*length(to)/96.),0.5+0.5*shadow);
        }"
        .into(),
        ..black_dust_on_white()
    };
    stage
        .renderer
        .set_style(&stage.gpu, style, &mut ())
        .unwrap();
    let at = Location::new(0., 8., 0.);
    let mut block = blocks(&stage, [4., 1.8, 1.], [1.; 3], [at]);
    // The pane over one half of the box is as white as the paint.
    let face = |a, b, z| {
        [(a, -1.6), (b, -1.6), (b, 1.6), (a, 1.6)].map(|(x, y)| SolidVertex {
            position: [x, y, z],
            normal: [0., 0., -1.],
            colour: [0.5; 3],
            ..Default::default()
        })
    };
    let two = [0, 1, 2, 0, 2, 3];
    let pane = block.glass(&stage.gpu, &face(-3.8, -0.2, -1.01), &two);
    let part = |shape, at| Part {
        at,
        shape,
        key: shape as u64 + 1,
        turn: [0., 0., 0., 1.],
    };
    block.show([part(0, at), part(pane, at)]);
    let mut clouds = stage.world.clouds();
    clouds.cover = 0.;
    let mut local = Changes::new(clouds.pattern.age() - 0.01);
    let puff = clouds.blow(at.translated([-1.75, 0., 3.]), [0., 640., 0.], 3., [0.; 2]);
    local.stir(
        &clouds,
        &Default::default(),
        1.,
        std::iter::once((puff, Cargo::Dust(80.))),
    );
    let mut sky = Skylight {
        day: None,
        clouds,
        pace: 1.,
        blows: vec![],
        changes: Some(std::sync::Arc::new(local)),
        habit: Default::default(),
        look: Default::default(),
        snow: 0.,
        shroud: None,
        eye: Location::ZERO,
        time: 0.,
    };
    // One depth per ray, as in the G-buffer. A partly covered MSAA
    // pixel measures a mixture of faces. Exercise that case below.
    stage.targets = true;
    let mut worst = 0_f64;
    let mut camera = Orbit {
        pitch: 0.,
        yaw: 0.,
        range: 12.,
        following: false,
        align: false,
        ..Orbit::default()
    };
    for step in 0..5 {
        camera.target = at.translated([0.04 * f64::from(step), 0., 0.]);
        sky.eye = camera.eye();
        sky.time = f64::from(step) / 60.;
        stage.time = sky.time;
        stage.renderer.follow(&stage.gpu, Some(&sky), true);
        let image = stage.among(&camera, SIZE, &[], &mut block).unwrap();
        let (mut clear, mut hidden, mut partial) = (0, 0, 0);
        let mut errors = Vec::new();
        // Red carries transmitted light, green the reference. Blue marks
        // the box and how much of its screen-space shade survives the dust.
        for p in image.pixels().filter(|p| p[2] > 128) {
            let seen = linear(p[0]);
            let expected = linear(p[1]);
            let shadow = 2. * linear(p[2]) - 1.;
            clear += usize::from(expected > 0.95);
            hidden += usize::from(expected < 0.05);
            partial += usize::from((0.1..0.9).contains(&expected));
            errors.push((seen - expected).abs().max(shadow - expected));
        }
        assert!(
            clear > 200 && hidden > 1000 && partial > 1000,
            "clear {clear}, hidden {hidden}, partly covered {partial}"
        );
        errors.sort_unstable_by(f64::total_cmp);
        if let Some(dir) = std::env::var_os("CLOUD_SOURCE") {
            image
                .save(std::path::Path::new(&dir).join(format!("box-{step}.png")))
                .unwrap();
        }
        worst = worst.max(errors[errors.len() * 99 / 100]);
    }
    // Look through the pane alone. It must disappear in the dust even
    // without an opaque backing, and show again in front of the plume.
    stage.renderer.tuning()[0][0] = 1.;
    let [buried, near] = [at, at.translated([1.5, 0., -9.])].map(|place| {
        block.show([part(pane, place)]);
        let image = stage.among(&camera, SIZE, &[], &mut block).unwrap();
        linear(image.get_pixel(SIZE[0] / 2 + 40, SIZE[1] / 2)[0])
    });
    let lens = camera.lens(at, SIZE, 0.);
    let (_, ray) = lens.ray([280.5, 135.5]);
    let along = |z: f64| camera.eye().translated((ray * (z / ray.z)).to_array());
    let wall = |z| part(0, at.translated([-3., 0., z - camera.range + 1.]));
    // A one-pixel rail moves from clear air into the plume. Its depth
    // never reaches the cloud map. Compare to the same integral as above.
    stage.renderer.tuning()[0][0] = 0.;
    let half = 0.4 * lens.pixel_at(7.5);
    let thin = block.shape(&stage.gpu, &face(-half, half, 0.), &two);
    let mut rim = 0_f64;
    // With the backing just behind the rail, even the usual 10% and
    // 20% depth windows would pick up most of the dust behind it.
    let crossing = [7.5, 8., 8.5, 9., 9.5, 10., 10.5, 11., 11.5, 12.];
    for (z, back) in crossing
        .map(|z| (z, 27.))
        .into_iter()
        .chain([(8., 8.5), (8., 9.5)])
    {
        block.show([wall(back), part(thin, along(z))]);
        let image = stage.among(&camera, SIZE, &[], &mut block).unwrap();
        let p = image.get_pixel(280, 135);
        assert!(p[2] > 128, "missed the narrow face at {z}");
        println!(
            "rail at {z} m, wall at {back} m, through {:.3}, integral {:.3}",
            linear(p[0]),
            linear(p[1])
        );
        rim = rim.max((linear(p[0]) - linear(p[1])).abs());
    }

    // The brush away from the box must not bring its shade back.
    block.show([part(0, at)]);
    let (image, _) = draw_settings(
        &mut stage,
        &camera,
        SIZE,
        Settings {
            brush: Some((at.translated([6., -8., 0.]), 0.25)),
            ..Default::default()
        },
        &mut block,
    );
    let shade = 2. * linear(image.get_pixel(280, 135)[2]) - 1.;

    stage.renderer.tuning()[0][0] = 1.;
    stage.targets = false;
    // The narrow rail is in the dust at 16 m. Only the wall behind it
    // reaches the reduced depth buffer. Green marks the rail's pixels.
    let rail = block.shape(&stage.gpu, &face(-2.02, -1.98, 4.), &two);
    block.show([wall(27.), part(rail, at)]);
    let image = stage.among(&camera, SIZE, &[], &mut block).unwrap();
    let brightest = image
        .pixels()
        .filter(|p| p[1] > 128)
        .map(|p| p[0])
        .max()
        .expect("rail");

    // Cross two edges at the centre of one pixel. Its four samples see
    // red at 3 m, blue at 6 m and green at 27 m. Only green is buried.
    stage.renderer.tuning()[0][0] = 2.;
    let first = block.shape(&stage.gpu, &face(0., 0.2, 0.), &two);
    let second = block.shape(&stage.gpu, &face(0., 0.3, 0.), &two);
    let mut middle = part(second, along(6.));
    middle.turn = glam::DQuat::from_rotation_z(PI / 2.).to_array();
    block.show([wall(27.), part(first, along(3.)), middle]);
    let image = stage.among(&camera, SIZE, &[], &mut block).unwrap();
    let [red, green, blue, _] = image.get_pixel(280, 135).0;
    println!("near rail red {red}, green {green}, blue {blue}, rim {rim}, shade {shade}");

    // The edit brush is drawn over the picture, including the dust.
    stage.renderer.tuning()[0][0] = 1.;
    camera.target = at.translated([-1.75, -8., 3.]);
    camera.pitch = 1.5;
    camera.range = 16.;
    sky.eye = camera.eye();
    stage.renderer.follow(&stage.gpu, Some(&sky), true);
    let (image, _) = draw_settings(
        &mut stage,
        &camera,
        SIZE,
        Settings {
            brush: Some((camera.target, 2.)),
            ..Default::default()
        },
        &mut (),
    );
    let brush = image.get_pixel(SIZE[0] / 2, SIZE[1] / 2);
    println!("error {worst}, buried {buried}, near {near}, rail {brightest}, brush {brush:?}");
    assert!(worst < 0.10, "99th percentile transmission error {worst}");
    assert!(buried < 0.1 && near > 0.45, "buried {buried}, near {near}");
    assert!(linear(brightest) < 0.1, "rail shines through: {brightest}");
    assert!(
        red > 100 && blue > 80 && linear(green) < 0.1,
        "mixed pixel {red} {green} {blue}"
    );
    assert!(rim < 0.1, "foreground transmission error {rim}");
    assert!(shade.abs() < 0.1, "shade during editing {shade}");
    assert!(brush[0] > brush[2].saturating_add(30), "brush {brush:?}");
}

/// Ground smoke has no business moving the cloud base on the other side of the sky.
#[test]
fn cloud_store_keeps_smoke_local_to_its_column() {
    use oxel_ground::sky::billows::{Cargo, bricks::Changes};
    let mut stage = Stage::new();
    let at = Location::new(0., 125., 0.);
    let camera = Orbit {
        target: at,
        pitch: -0.25,
        range: 200.,
        following: false,
        align: false,
        ..Orbit::default()
    };
    let mut clouds = stage.world.clouds();
    clouds.cover = 0.95;
    clouds.base = 1800.;
    let mut sky = Skylight {
        day: None,
        clouds,
        pace: 1.,
        blows: vec![],
        changes: None,
        habit: Default::default(),
        look: Default::default(),
        snow: 0.,
        shroud: None,
        eye: camera.eye(),
        time: 0.,
    };
    let mut draw = |sky: &Skylight, name: &str| {
        stage.renderer.reset();
        stage.renderer.follow(&stage.gpu, Some(sky), true);
        let image = stage.seen(&camera, SIZE, &[]).expect("cloud picture");
        if let Some(dir) = std::env::var_os("CLOUD_SOURCE") {
            image
                .save(std::path::Path::new(&dir).join(format!("{name}.png")))
                .unwrap();
        }
        image
    };
    let clean = draw(&sky, "clear");
    for (name, cargo, heat) in [
        ("smoke", Cargo::Smoke(3.), 8e7),
        ("dust", Cargo::Dust(400.), 0.),
    ] {
        let mut local = Changes::new(sky.clouds.pattern.age() - 1.);
        let source = sky.clouds.blow(at, [0., 1e5, 0.], 30., [heat, 0.]);
        local.stir(
            &sky.clouds,
            &sky.habit,
            1.,
            std::iter::once((source, cargo)),
        );
        sky.changes = Some(std::sync::Arc::new(local));
        let plume = draw(&sky, name);
        let delta = |left, width| {
            let part = |im: &image::RgbaImage| {
                image::imageops::crop_imm(im, left, 0, width, SIZE[1]).to_image()
            };
            differ(&part(&clean), &part(&plume))
        };
        let middle = delta(200, 80);
        let side = delta(0, 90);
        println!("{name} centre {middle:.3}, outside {side:.3}");
        assert!(
            middle > 1. && side < 0.1,
            "{name} moved the sky or disappeared"
        );
    }
    // A trace of dust in a broad gust must leave enough samples for
    // the distant cloud deck. Keep the gust and its bounds identical.
    let (s, c) = camera.yaw.sin_cos();
    let from = at.translated([1200. * s, 0., 1200. * c]);
    let broad = sky.clouds.blow(from, [0., 5e10, 0.], 400., [0.; 2]);
    let mut gust = |kg, name| {
        let mut local = Changes::new(sky.clouds.pattern.age() - 1.);
        local.stir(
            &sky.clouds,
            &sky.habit,
            1.,
            std::iter::once((broad, Cargo::Dust(kg))),
        );
        assert!(local.wakes.puffs().any(|p| p.wide > 300.));
        sky.changes = Some(std::sync::Arc::new(local));
        draw(&sky, name)
    };
    let plain = gust(0., "broad");
    let trace = gust(1e-5, "trace");
    let change = differ(&plain, &trace);
    println!("trace of dust over a broad front {change:.3}");
    assert!(change < 1., "faint dust hid the clouds behind it");
}

#[test]
fn water_kinds_match_measured_spectral_hues() {
    use oxel_ground_render::{Water, WaterKind};
    let mut pond = Pond::new();
    // Sample deep-water water-leaving reflectance directly from `water_medium(0,0,0).shine`
    // in linear RGB so each body of water's published spectral hue is verified deterministically.
    let style = flat(
        "vec3f(0.)",
        "let m=water_medium(0.,0.,0.); return 4.*water_out(m.shine);",
        "fn style_depths(d:Depths)->vec3f { return vec3f(0.); }",
    );
    pond.stage
        .renderer
        .set_style(&pond.stage.gpu, style, &mut ())
        .unwrap();
    let mut mean_rgb = |kind: WaterKind| -> [f64; 3] {
        pond.stage.picture = Picture {
            water: Water {
                kind,
                ..Water::default()
            },
            ..Picture::default()
        };
        let img = pond.at(2.5, 0.8, &[]);
        let mut sum = [0.; 3];
        let n = f64::from(SIZE[0] * SIZE[1]);
        for p in img.pixels() {
            for c in 0..3 {
                sum[c] += f64::from(p[c]) / n;
            }
        }
        sum
    };
    let clear = mean_rgb(WaterKind::ClearMountain);
    let humic = mean_rgb(WaterKind::HumicForest);
    let glacial = mean_rgb(WaterKind::GlacialFlour);
    let muddy = mean_rgb(WaterKind::Muddy);
    println!(
        "WaterKind deep RGB: clear={clear:?} humic={humic:?} glacial={glacial:?} muddy={muddy:?}"
    );
    // Clear mountain: blue-dominated alpine water (B > G > R).
    assert!(
        clear[2] > clear[1] && clear[1] > clear[0],
        "clear not blue: {clear:?}"
    );
    // Humic forest: dark brown-green with blue strongly absorbed by CDOM (R,G > B, dark overall).
    assert!(
        humic[0] > humic[2] && humic[1] > humic[2] && humic[1] < 80.,
        "humic not dark forest brown-green: {humic:?}"
    );
    // Glacial flour: bright milky turquoise (G,B >> R and much brighter than clear/humic).
    assert!(
        glacial[1] > glacial[0] + 15.
            && glacial[2] > glacial[0] + 15.
            && glacial[1] > clear[1] + 50.,
        "glacial not luminous turquoise: {glacial:?}"
    );
    // Muddy: bright opaque silt-brown (R > G > B).
    assert!(
        muddy[0] > muddy[1] && muddy[1] > muddy[2] && muddy[0] > humic[0] + 40.,
        "muddy not warm brown: {muddy:?}"
    );
}

/// At 200 m the individual floor meshes have almost all gone. Test the
/// turf alone through a long lens, with a crest at the horizontal centre.
#[test]
fn wind_runs_across_a_meadow_and_its_skyline_two_hundred_metres_away() {
    let mut stage = Stage::new();
    stage.world = Domain::new_empty(|[_, z]: [f64; 2]| Column {
        height: -0.5 * z.max(0.),
        soil: [0., 0., 0.48, 0.],
        turf: [0.82, 0.13, 0., 0.],
        ..Column::default()
    });
    stage.wind = [8., -3.];
    let camera = Orbit {
        target: Location::ZERO,
        yaw: 0.,
        pitch: 0.08,
        range: 200.,
        fov: 0.08,
        following: false,
        align: false,
        ..Orbit::default()
    };
    let mut render = |dense: f64, time: f64| {
        stage.picture.undergrowth.dense = dense;
        stage.time = time;
        stage.seen(&camera, SIZE, &[]).expect("a picture")
    };
    let flat = render(0., 0.);
    let full = render(1., 0.);
    let breeze = render(1., 0.21);
    let mean = |a: &image::RgbaImage, b: &image::RgbaImage, rows: std::ops::Range<u32>| {
        let n = rows.len() as f64 * f64::from(SIZE[0]);
        let mut delta = 0.;
        for y in rows {
            for x in 0..SIZE[0] {
                delta += f64::from(a[(x, y)][1].abs_diff(b[(x, y)][1]));
            }
        }
        delta / n
    };
    // New coverage above the soil. The second strip is below the crest
    // and looks across the sunlit tops of the distant grass.
    let skyline = mean(&flat, &full, 128..134);
    let light = mean(&full, &breeze, 150..235);
    let contrast = |image: &image::RgbaImage, dx: u32, dy: u32| {
        let mut change = 0.;
        for y in 150..235 {
            for x in 0..SIZE[0] - 1 {
                change += f64::from(image[(x, y)][1].abs_diff(image[(x + dx, y + dy)][1]));
            }
        }
        change / (85. * f64::from(SIZE[0] - 1))
    };
    let stripes = |image| contrast(image, 0, 1) / contrast(image, 1, 0);
    println!(
        "skyline {skyline:.3}, moving light {light:.3}, stripes {:.3} to {:.3}",
        stripes(&flat),
        stripes(&full)
    );
    assert!(skyline > 2. && light > 0.8);
    assert!(
        stripes(&full) < 0.65 * stripes(&flat),
        "parallel bands in pasture"
    );
}

/// A steep face shares its upper vertices with the slope behind it.
/// Blades, distant tree cover and soil labels stop at that edge.
#[test]
fn turf_crowns_and_labels_stop_at_the_cut() {
    let mut stage = Stage::new();
    let style = Style {
        name: "Crowned pasture".into(),
        ground: "fn style_ground(g:Ground)->Material {
            return material(vec3f(g.turf.x,g.crowns,g.label_fit),1.,0.,g.n);
        }".into(),
        light: "fn style_light(m:Material,p:vec3f,n:vec3f,sun:f32,env:vec3f)->vec3f { return m.albedo; }".into(),
        air: "fn style_air(p:vec3f,c:vec3f)->vec3f { return c; }".into(),
        finish: "fn style_finish(uv:vec2f)->vec3f { return behind_at(uv); }".into(),
        ..Style::natural()
    };
    stage
        .renderer
        .set_style(&stage.gpu, style, &mut ())
        .unwrap();
    stage.picture.woods.far = 200.;
    stage.world = Domain::new_empty(|[x, _]: [f64; 2]| Column {
        height: if x > 0. { 1.2 + 0.22 * x.min(6.) } else { 0. },
        soil: [0., 0., 0.35, 0.],
        turf: [0.78, 0., 0., 0.],
        crowns: 0.87,
        ..Column::default()
    });
    let mut sample = |x, y, pitch| {
        let camera = Orbit {
            target: Location::new(x, y, 0.),
            yaw: 0.5 * PI,
            pitch,
            range: 224.,
            fov: 0.011,
            following: false,
            align: false,
            glance: 0.,
            ..Orbit::default()
        };
        let image = stage.seen(&camera, SIZE, &[]).expect("a picture");
        let mut sums = [0u32; 3];
        let [cx, cy] = SIZE.map(|n| n / 2);
        let (w, h) = (42, 15);
        for y in cy - h..cy + h {
            for x in cx - w..cx + w {
                let colour = image[(x, y)];
                for (total, channel) in sums.iter_mut().zip(colour.0) {
                    *total += u32::from(channel);
                }
            }
        }
        sums.map(|s| s / (4 * w * h))
    };
    let face = sample(0., 0.6, 0.04);
    let pasture = sample(3., 1.86, 0.27);
    eprintln!("turf crowns labels on rock {face:?}, on the slope {pasture:?}");
    assert!(face.iter().all(|&v| v < 20));
    assert!(pasture.iter().all(|&v| v > 120));
}

/// Custom ground styles can return emissive, transmissive, coated, wet or snowy materials.
/// With the G-buffer active, `ground_gbuffer_out` must fall back to `gbuffer_finish` so their
/// glow is preserved on both plain rock (`land_gbuf_fs`) and soil (`land_printed_gbuf_fs`).
#[test]
fn emissive_custom_ground_glows_with_gbuffer_on() {
    let mut stage = Stage::new();
    let style = Style {
        name: "Glowing ground".into(),
        // A custom look copied from Natural may define these helpers.
        // Glass shaders must not import duplicate names into the hook.
        ground: "struct NatLayer {tone:vec3f}
        fn nat_scan()->NatLayer {return NatLayer(vec3f(0.,0.8,0.));}
        fn nat_asphalt(g:Ground)->NatLayer {return nat_scan();}
        fn style_ground(g:Ground)->Material {
            var m=material(vec3f(0.),1.,0.,g.n);
            m.emissive=nat_asphalt(g).tone;
            return m;
        }"
        .into(),
        light: "fn style_light(m:Material,p:vec3f,n:vec3f,sun:f32,env:vec3f)->vec3f { return vec3f(0.); }"
            .into(),
        air: "fn style_air(p:vec3f,c:vec3f)->vec3f { return c; }".into(),
        finish: "fn style_finish(uv:vec2f)->vec3f { return behind_at(uv); }".into(),
        ..Style::natural()
    };
    stage
        .renderer
        .set_style(&stage.gpu, style, &mut ())
        .unwrap();
    stage.targets = true;
    let camera = Orbit {
        target: Location::ZERO,
        yaw: 0.,
        pitch: 0.7,
        range: 4.,
        following: false,
        align: false,
        ..Orbit::default()
    };
    for rays in stage.ways() {
        stage.rays = rays;
        for (label, soil) in [("rock", [0.; 4]), ("soil", [0., 0.5, 0., 0.])] {
            stage.world = Domain::new_empty(move |_: [f64; 2]| Column {
                height: 0.,
                soil,
                ..Column::default()
            });
            let image = stage.seen(&camera, SIZE, &[]).expect("a picture");
            let [cx, cy] = SIZE.map(|n| n / 2);
            let px = image[(cx, cy)];
            assert!(
                px[1] > 180 && px[0] < 20 && px[2] < 20,
                "{label} emissive ground lost its glow with G-buffer on (rays={rays}): {px:?}"
            );
        }
    }
}
