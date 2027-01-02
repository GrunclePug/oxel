//! Draws real frames offscreen, on a graphics card or on Mesa's lavapipe.
mod bounce;
mod drops;
mod film;
mod relief;
mod wet;

use image::RgbaImage;
use oxel_ground::divide::{Scenario, open};
use oxel_ground::sky::outlook::Clouds;
use oxel_ground::{
    Column, Contact, Controls, Domain, Falling, Ground, Location, Mesh, Particle, Underside,
};
use oxel_ground_render::{
    Actors, Churn, Flame, Globe, Gpu, Look, MeshUpload, Part, Picture, Renderer, Scene, Settings,
    Skin, Skylight, SolidVertex, Solids, Style, Sun, Wake, camera::Lens, camera::Orbit, offscreen,
};
use std::f64::consts::PI;
use std::sync::Arc;

const SIZE: [u32; 2] = [480, 270];
const NO_CARD: &str = "a graphics driver, which may be Mesa's lavapipe";
/// Two triangles over four corners.
const QUAD: [u32; 6] = [0, 1, 2, 0, 2, 3];
const ALBEDO: &str =
    "fn style_light(m:Material,p:vec3f,n:vec3f,sun:f32,env:vec3f)->vec3f { return m.albedo; }";
const CLEAR_AIR: &str = "fn style_air(p:vec3f,c:vec3f)->vec3f { return c; }";
const SHOW: &str = "fn style_finish(uv:vec2f)->vec3f { return behind_at(uv); }";
const QUARTER: &str = "fn style_finish(uv:vec2f)->vec3f { return 0.25*behind_at(uv); }";
const NO_DEPTHS: &str = "fn style_depths(d:Depths)->vec3f { return vec3f(0.); }";

/// The natural look without air or finish: a pixel shows what was lit.
fn plain() -> Style {
    Style {
        air: CLEAR_AIR.into(),
        finish: SHOW.into(),
        ..Style::natural()
    }
}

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
    above: Option<(Arc<dyn Skin>, f64)>,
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
/// What a scene can hold beside the mesh, the flames and the planet of the stage.
#[derive(Default)]
struct Extra<'a> {
    particles: &'a [Particle],
    foam: &'a [oxel_ground::foam::Shown],
    swell: Option<&'a oxel_ground::swell::Picture>,
    wakes: &'a [Wake<'a>],
    churns: &'a [Churn<'a>],
}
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
    /// A stage on a card that follows rays, or none.
    fn traced() -> Option<Self> {
        Some(Self::new()).filter(|stage| stage.gpu.rays)
    }
    /// With shadow maps, and with rays where the card can.
    fn ways(&self) -> Vec<bool> {
        [false, true][..1 + usize::from(self.gpu.rays)].to_vec()
    }
    fn style(&mut self, style: Style) {
        self.renderer
            .set_style(&self.gpu, style, &mut ())
            .expect("the style compiles");
    }
    fn sun(&mut self, azimuth: f32, elevation: f32) {
        self.renderer.set_sun(&self.gpu, Sun { azimuth, elevation });
    }
    fn mesh_at(&mut self, focus: Location) {
        self.world.mesh(focus, 1800., 2, &mut self.mesh);
    }
    /// One frame of the mesh of the stage.
    fn submit(
        &mut self,
        view: &wgpu::TextureView,
        lens: &Lens,
        extra: Extra<'_>,
        settings: Settings,
        actors: &mut dyn Actors,
    ) -> MeshUpload {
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
        let scene = Scene {
            mesh: &self.mesh,
            particles: extra.particles,
            imprints: Some(self.world.imprints()),
            foam: extra.foam,
            swell: extra.swell,
            wakes: extra.wakes,
            churns: extra.churns,
            flames: &self.flames,
            globe,
            lens,
            settings,
        };
        let upload = self
            .renderer
            .draw(&self.gpu, &mut commands, view, scene, actors);
        self.gpu.queue.submit([commands.finish()]);
        upload
    }
    fn read(&self, target: &wgpu::Texture) -> RgbaImage {
        self.gpu
            .screenshot(target)
            .expect("the pixels come back from the GPU")
    }
    fn image(&mut self) -> RgbaImage {
        self.sized(SIZE).expect("a window with an area is drawn")
    }
    /// None when the renderer uploaded nothing for a window of this size.
    fn sized(&mut self, size: [u32; 2]) -> Option<RgbaImage> {
        let particles = self.world.particles().to_vec();
        self.shown(size, &particles)
    }
    fn shown(&mut self, size: [u32; 2], particles: &[Particle]) -> Option<RgbaImage> {
        self.seen(&Orbit::chase(self.world.pose()), size, particles)
    }
    fn seen(
        &mut self,
        camera: &Orbit,
        size: [u32; 2],
        particles: &[Particle],
    ) -> Option<RgbaImage> {
        self.among(camera, size, particles, &mut ())
    }
    fn among(
        &mut self,
        camera: &Orbit,
        size: [u32; 2],
        particles: &[Particle],
        actors: &mut dyn Actors,
    ) -> Option<RgbaImage> {
        self.mesh_at(self.observer.unwrap_or(camera.target));
        let floor = self.world.sample(camera.eye()).height;
        let mut lens = camera.lens(self.mesh.anchor, size, floor);
        if let Some(observer) = self.observer {
            lens.focus = glam::DVec3::from_array(observer.relative_to(self.mesh.anchor)).as_vec3();
        }
        let target = offscreen(&self.gpu.device, SIZE);
        let settings = Settings {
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
        };
        let extra = Extra {
            particles,
            ..Default::default()
        };
        let view = target.create_view(&Default::default());
        let upload = self.submit(&view, &lens, extra, settings, actors);
        (!size.contains(&0) || upload.writes > 0).then(|| self.read(&target))
    }
    /// A picture that takes nothing else from the stage, through a lens that may go under the ground.
    fn bare(
        &mut self,
        camera: &Orbit,
        extra: Extra<'_>,
        settings: Settings,
        actors: &mut dyn Actors,
    ) -> RgbaImage {
        self.mesh_at(camera.target);
        let lens = camera.lens(self.mesh.anchor, SIZE, f64::MIN);
        let target = offscreen(&self.gpu.device, SIZE);
        let view = target.create_view(&Default::default());
        self.submit(&view, &lens, extra, settings, actors);
        self.read(&target)
    }
    /// The last of so many pictures at 60 a second.
    fn settled(&mut self, camera: &Orbit, frames: u32, actors: &mut dyn Actors) -> RgbaImage {
        (0..frames)
            .map(|_| {
                self.time += 1. / 60.;
                self.among(camera, SIZE, &[], actors)
                    .expect("a window with an area is drawn")
            })
            .last()
            .expect("a picture or more")
    }
    /// A film by shadow maps and the same one by rays.
    fn films(
        &mut self,
        frames: u32,
        mut frame: impl FnMut(&mut Self, u32, bool) -> RgbaImage,
    ) -> [Vec<RgbaImage>; 2] {
        [false, true].map(|rays| {
            self.rays = rays;
            (0..frames).map(|k| frame(self, k, rays)).collect()
        })
    }
}

/// A camera that holds still.
fn orbit(target: Location, yaw: f64, pitch: f64, range: f64) -> Orbit {
    Orbit {
        target,
        yaw,
        pitch,
        range,
        following: false,
        align: false,
        ..Orbit::default()
    }
}
/// A sky without anything but these clouds.
fn skylight(clouds: Clouds, eye: Location) -> Skylight {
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
        eye,
        time: 0.,
    }
}
fn land(column: Column) -> Domain {
    Domain::new_empty(move |_: [f64; 2]| column)
}
/// Half a metre of sand.
fn sandy() -> Column {
    Column {
        soil: [0., 0.5, 0., 0.],
        ..Column::default()
    }
}
/// Snow on a soil.
fn snowed(soil: [f64; 4], snow_depth: f64, snow_density: f64) -> Column {
    Column {
        soil,
        snow_depth,
        snow_density,
        ..Column::default()
    }
}
/// A still pool up to `level` over sand, 12 m square.
fn pool(level: f64) -> Domain {
    let column = move |_: [f64; 2]| Column {
        soil: [0., 0.3, 0., 0.],
        water_level: Some(level),
        ..Default::default()
    };
    Domain::new_box(column, [[-6., -6.], [6., 6.]])
}
fn drive(world: &mut Domain, frames: u32, throttle: f64, brake: bool) {
    for _ in 0..frames {
        let controls = Controls {
            throttle,
            brake,
            ..Controls::default()
        };
        world.step(1. / 60., controls);
    }
}
/// Presses a block of `length` by `width` with `load` newtons into the ground under the middle.
fn press(
    world: &mut Domain,
    [length, width]: [f64; 2],
    load: f64,
    forward: [f64; 3],
    height: impl Fn(&mut dyn Ground, [f64; 2], f64) -> f64,
) {
    let block = Underside::block(length, width);
    let middle = Location::ZERO;
    world.step_with(1. / 60., middle, |ground: &mut dyn Ground, origin, dt| {
        let [x, _, z] = middle.relative_to(origin);
        let pressure = load / (length * width);
        let contact = Contact {
            wheel: Some(4),
            point: [x, height(ground, [x, z], pressure), z],
            normal: [0., 1., 0.],
            forward,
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

/// Four corners that look alike, in the order of `QUAD`.
fn quad(corners: [[f32; 3]; 4], normal: [f32; 3], look: SolidVertex) -> [SolidVertex; 4] {
    corners.map(|position| SolidVertex {
        position,
        normal,
        ..look
    })
}
/// An upright rectangle at `z` that faces along `facing`.
fn upright(
    [x0, x1]: [f32; 2],
    [y0, y1]: [f32; 2],
    z: f32,
    facing: f32,
    look: SolidVertex,
) -> [SolidVertex; 4] {
    let corners = [[x0, y0, z], [x1, y0, z], [x1, y1, z], [x0, y1, z]];
    quad(corners, [0., 0., facing], look)
}
/// A level rectangle at height `y` that faces up.
fn level([x0, x1]: [f32; 2], [z0, z1]: [f32; 2], y: f32, look: SolidVertex) -> [SolidVertex; 4] {
    let corners = [[x0, y, z0], [x1, y, z0], [x1, y, z1], [x0, y, z1]];
    quad(corners, [0., 1., 0.], look)
}
fn painted(colour: [f32; 3], rough: f32) -> SolidVertex {
    SolidVertex {
        colour,
        rough,
        ..Default::default()
    }
}
fn part(key: u64, shape: usize, at: Location) -> Part {
    Part {
        key,
        shape,
        at,
        turn: [0., 0., 0., 1.],
    }
}
/// Blocks of one look, so many metres from their middles to each side.
fn blocks_of(
    stage: &Stage,
    half: [f32; 3],
    look: SolidVertex,
    at: impl IntoIterator<Item = Location>,
) -> Solids {
    let mut corners = Vec::new();
    let mut faces = Vec::new();
    for (axis, side) in (0..3).flat_map(|axis| [(axis, -1.), (axis, 1.)]) {
        let first = corners.len() as u32;
        let mut normal = [0.; 3];
        normal[axis] = side;
        let face = [[-1., -1.], [1., -1.], [1., 1.], [-1., 1.]].map(|[a, b]| {
            let mut at = [0.; 3];
            [at[axis], at[(axis + 1) % 3], at[(axis + 2) % 3]] = [side, a, b];
            std::array::from_fn(|k| half[k] * at[k])
        });
        corners.extend(quad(face, normal, look));
        faces.extend(QUAD.map(|i| first + i));
    }
    let mut solids = Solids::default();
    let shape = solids.shape(&stage.gpu, &corners, &faces);
    solids
        .restyle(&stage.renderer.kit(&stage.gpu))
        .expect("this style compiles");
    solids.show((1..).zip(at).map(|(key, at)| part(key, shape, at)));
    solids
}
/// Dull blocks of one colour.
fn blocks(
    stage: &Stage,
    half: [f32; 3],
    colour: [f32; 3],
    at: impl IntoIterator<Item = Location>,
) -> Solids {
    blocks_of(stage, half, painted(colour, 1.), at)
}

/// Linear light of a colour in a picture.
fn linear(c: u8) -> f64 {
    ((f64::from(c) / 255. + 0.055) / 1.055).powf(2.4)
}
fn luma(p: [u8; 4]) -> f64 {
    0.2126 * f64::from(p[0]) + 0.7152 * f64::from(p[1]) + 0.0722 * f64::from(p[2])
}
/// The pixels of a rectangle, row by row, from a corner and its size.
fn patch(
    image: &RgbaImage,
    [left, top]: [u32; 2],
    [wide, high]: [u32; 2],
) -> impl Iterator<Item = [u8; 4]> {
    (0..wide * high).map(move |i| image.get_pixel(left + i % wide, top + i / wide).0)
}
/// Mean linear light of a rectangle.
fn light_in(image: &RgbaImage, corner: [u32; 2], size: [u32; 2]) -> [f64; 3] {
    let mut sum = [0.; 3];
    for p in patch(image, corner, size) {
        (0..3).for_each(|k| sum[k] += linear(p[k]));
    }
    sum.map(|s| s / f64::from(size[0] * size[1]))
}
/// Mean of each colour of a picture, in levels.
fn mean_colour(image: &RgbaImage) -> [f64; 3] {
    let mut sum = [0.; 3];
    let n = f64::from(image.width() * image.height());
    for p in image.pixels() {
        (0..3).for_each(|k| sum[k] += f64::from(p[k]) / n);
    }
    sum
}
/// Pixels of exactly this colour.
fn count(image: &RgbaImage, colour: [u8; 3]) -> usize {
    image.pixels().filter(|p| p.0[..3] == colour).count()
}
/// A finish that checks something paints green where it holds, within a level of the screen.
fn all_green(image: &RgbaImage, what: &str) {
    let good = image
        .pixels()
        .filter(|p| p.0[0] < 2 && p.0[1] > 253 && p.0[2] < 2)
        .count();
    assert_eq!(good, image.pixels().len(), "{what}");
}
fn differ(a: &RgbaImage, b: &RgbaImage) -> f64 {
    let pairs = a.as_raw().iter().zip(b.as_raw());
    let sum: u32 = pairs.map(|(a, b)| u32::from(a.abs_diff(*b))).sum();
    f64::from(sum) / a.as_raw().len() as f64
}
/// The largest difference of any colour of any pixel.
fn most_apart(a: &RgbaImage, b: &RgbaImage) -> u8 {
    let pairs = a.as_raw().iter().zip(b.as_raw());
    pairs.map(|(a, b)| a.abs_diff(*b)).max().expect("pixels")
}
/// The pixel where a lens shows a place.
fn pixel_of(image: &RgbaImage, lens: &Lens, anchor: Location, at: Location) -> [u8; 4] {
    let seen = at.relative_to(anchor).into();
    let px = project_px(lens.view_proj_f64, seen, image.dimensions().into()).expect("in view");
    image.get_pixel(px.x as u32, px.y as u32).0
}

fn cut_stage() -> Stage {
    let mut stage = Stage::new();
    stage.style(Style {
        light: "fn style_light(m:Material,p:vec3f,n:vec3f,sun:f32,env:vec3f)->vec3f {
            let slope=n/max(0.01,dot(n,m.outer))-m.outer;
            return vec3f(0.5*length(slope),m.albedo.r,m.albedo.b);
        }"
        .into(),
        ..plain()
    });
    stage
}

/// The slope of the relief, and the colour differences across and up a cut.
fn cut_readings(image: &RgbaImage) -> [f64; 3] {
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
    let [across, up] = sum.map(|a| (a / count).sqrt());
    [(slope / count).sqrt(), across, up]
}

/// A texture pulled down the face changes only along it, and a scan of sand has slopes around 0.2.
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
        let yaw = if axis == 0 { 0.5 * PI } else { 0. };
        let camera = orbit(Location::new(0., 0.6, 0.), yaw, 0.02, 1.4);
        let image = stage.seen(&camera, SIZE, &[]).expect("a picture");
        let [rms, across, up] = cut_readings(&image);
        assert!((0.04..0.32).contains(&rms), "sand slope {rms}");
        assert!(
            across > 2. && up > 2. && (0.55..1.8).contains(&(up / across)),
            "{up} / {across}"
        );
    }
}

/// A dug bank can face sideways although the soil labels of its lowered columns lie in a plane.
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
        let top = Column {
            height: 0.6,
            soil: [0., 0., 1.5, 0.],
            ..Column::default()
        };
        stage.world = Domain::new_box_of(
            Cells::Halved(0),
            move |_: [f64; 2]| top,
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
        let yaw = if axis == 0 { 0.5 * PI } else { 0. };
        let camera = orbit(Location::ZERO, yaw, grade.recip().atan(), 1.4);
        let image = stage.seen(&camera, SIZE, &[]).expect("excavated bank");
        let [_, across, up] = cut_readings(&image);
        assert!(
            across > 2. && up > 2. && (0.55..1.8).contains(&(up / across)),
            "axis {axis}: {up} / {across}"
        );
    }
}

/// A snow-covered top must not paint the bank white, nor hide the mineral beneath the snow.
#[test]
fn a_cut_exposes_soil_below_the_snow_on_both_axes() {
    let mut stage = Stage::new();
    stage.view = 1;
    for axis in [0, 1] {
        let bank = move |p: [f64; 2]| {
            if p[axis] > 0. {
                Column {
                    height: 0.90,
                    ..snowed([0., 0., 0.55, 0.], 0.30, 150.)
                }
            } else {
                Column {
                    asphalt: 1.,
                    ..Column::default()
                }
            }
        };
        stage.world = Domain::new_box(bank, [[-2.; 2], [2.; 2]]);
        let yaw = if axis == 0 { 0.5 * PI } else { 0. };
        let camera = orbit(Location::new(0., 0.6, 0.), yaw, 0.05, 2.);
        let image = stage.seen(&camera, SIZE, &[]).expect("a picture");
        let lens = camera.lens(stage.mesh.anchor, SIZE, 0.);
        let colour = |height: f64, along| {
            let across = oxel_ground::CELL * (height / 1.2 - 0.5);
            let [x, z] = if axis == 0 {
                [across, along]
            } else {
                [along, across]
            };
            let at = Location::new(x, height, z);
            let [r, _, b, _] = pixel_of(&image, &lens, stage.mesh.anchor, at);
            [f64::from(r), f64::from(b)]
        };
        for i in -6..=6 {
            let along = f64::from(i) * 0.11;
            let [rock, buried, soil, snow] = [0.22, 0.52, 0.77, 1.02].map(|y| colour(y, along));
            // A finer piece has an extra vertex halfway down the face. No second cap starts there.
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

#[test]
fn a_style_replaces_colours_and_a_broken_one_changes_nothing() {
    let mut stage = Stage::new();
    let natural = stage.image();
    stage.style(Style {
        name: "Flat".into(),
        light: ALBEDO.into(),
        ground: "fn style_ground(g:Ground)->Material { return material(frame.tuning[0].rgb,1.,0.,g.n); }".into(),
        ..plain()
    });
    stage.renderer.tuning()[0] = [0., 1., 0., 0.];
    let green = stage.image();
    let pure = |i| count(i, [0, 255, 0]);
    assert_eq!(pure(&natural), 0);
    assert!(pure(&green) > 20_000, "{} green pixels", pure(&green));

    let broken = Style {
        name: "Broken".into(),
        ground: "fn style_ground(g:Ground)->Material { return material(g.nothing,1.,0.,g.n); }"
            .into(),
        ..Style::natural()
    };
    let refused = stage.renderer.set_style(&stage.gpu, broken, &mut ());
    let error = refused.unwrap_err().to_string();
    assert!(
        error.contains("Broken") && error.contains("nothing"),
        "{error}"
    );
    assert_eq!(stage.renderer.style().name, "Flat");
    assert_eq!(pure(&stage.image()), pure(&green));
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
            image: Arc::new(RgbaImage::new(3, 3)),
            roots: false,
        }]),
        ..magenta.clone()
    };
    assert!(stage.renderer.set_style(&stage.gpu, odd, &mut ()).is_err());
    assert!(stage.image() == before);

    struct Refuses;
    impl Actors for Refuses {
        fn restyle(&mut self, kit: &oxel_ground_render::Kit<'_>) -> anyhow::Result<()> {
            assert!(kit.prelude.contains("style_light"));
            anyhow::bail!("no such paint")
        }
    }
    let refused = stage.renderer.set_style(&stage.gpu, magenta, &mut Refuses);
    assert!(refused.is_err());
    assert_eq!(stage.renderer.style().name, "Natural");
    assert!(stage.image() == before);
}

fn cloud_sky(stage: &Stage, camera: &Orbit) -> Skylight {
    let mut clouds = stage.world.clouds();
    clouds.cover = 0.25;
    clouds.base = 1000.;
    skylight(clouds, camera.eye())
}

/// A level receiver gets the cosine integral of the mirrored sky, with the octahedron's weights.
#[test]
fn a_cloud_lights_the_water_as_brightly_as_it_shows() {
    let mut stage = Stage::new();
    stage.style(Style {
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
    });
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
    // Moving the blue pair to north and south keeps level and dipole, not what a wall shelters.
    assert!(sample(Some(&sky), false, 2.).2, "new bright walls");
    assert_eq!(
        sample(None, false, 1.),
        clear,
        "no cloud light left in a clear sky"
    );
}

/// Mirrored clouds once showed the steps of the walk as slices, and fine ripples left dots.
#[test]
fn mirrored_clouds_have_no_slices_and_no_grain() {
    let mut stage = Stage::new();
    stage.world = land(sandy());
    stage.world.set_weather(0., 15., false);
    let clouds = stage.world.clouds();
    // Still water, unresolvably fine ripples, and water getting rougher, the last two over clear sky.
    stage.style(Style {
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
        ..plain()
    });
    let mut looks = |water: f64, pitch: f64| {
        [0.4, 2.5, 4.6].map(|yaw| {
            let camera = orbit(Location::new(0., 0.5, 0.), yaw, pitch, 300.);
            let sky = skylight(clouds.clone(), camera.eye());
            stage.time = water;
            stage.renderer.follow(&stage.gpu, Some(&sky), true);
            stage.seen(&camera, SIZE, &[]).unwrap()
        })
    };
    // The share of steps between pixels that `counts` from row `top`, and the contrast.
    let share = |images: &[RgbaImage], top: u32, counts: fn([i32; 3]) -> bool| {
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
        // Cloud cells crease 6e-4 of the picture. When dice smeared it, 4e-1 were dots and 3e-2 rims.
        assert!(rims < 3e-3, "{rims:.1e} of the smeared picture are rims");
        assert!(grain < 5e-3, "{grain:.1e} of the smeared picture are grain");
    }
}

/// Haze to a cloud and the air itself were no numbers at some heights: a black planet.
#[test]
fn clouds_and_air_are_numbers_wherever_somebody_looks_from() {
    let mut stage = Stage::new();
    let skin = Arc::new(Ball);
    let no_number = "fn no_number(v:vec3f)->bool {
        let bits=bitcast<vec3u>(v)&vec3u(0x7f800000u);
        return any(bits==vec3u(0x7f800000u));
    }";
    let clouds = "fn style_finish(uv:vec2f)->vec3f {
        let up=3.14159265*(uv.x-0.5);
        let ray=vec3f(cos(up),sin(up),0.);
        let far=pow(10.,2.+4.5*uv.y);
        // Moving a bank from one pass to the other leaves the light through it unchanged.
        let cut=bank_cut(fract(17.*uv.y));
        let near=uv.x*uv.y*cut;
        let both=near+(1.-near)*bank_remainder(uv.x,uv.y,cut)*cut;
        if !(abs(both-uv.x*cut)<1e-5) { return vec3f(1.,0.,1.); }
        let clear=deck_clear(frame.globe.y,ray,far);
        if no_number(clear) { return vec3f(1.,0.,0.); }
        if any(clear<vec3f(0.)) || any(clear>vec3f(1.)) { return vec3f(0.,0.,1.); }
        return vec3f(0.,1.,0.);
    }";
    // Each pixel looks another way, from straight down to straight up, and up to a million km far.
    let air = "fn style_finish(uv:vec2f)->vec3f {
        let up=3.14159265*(uv.x-0.5);
        let ray=vec3f(0.6*cos(up),sin(up),0.8*cos(up));
        let d=ray*pow(10.,-2.+11.*uv.y);
        let air=air_before(d);
        let sky=style_sky(ray);
        if no_number(air.light) || no_number(air.through) || no_number(sky) { return vec3f(1.,0.,0.); }
        if any(air.light<vec3f(0.)) || any(sky<vec3f(0.)) { return vec3f(0.,0.,1.); }
        if any(air.through<vec3f(0.)) || any(air.through>vec3f(1.)) { return vec3f(1.,0.,1.); }
        return vec3f(0.,1.,0.);
    }";
    // On the ground, below the sea, where the air of the ground hands over, and in space.
    let cloud_heights: &[f64] = &[0., 2e3, 2e4, 1e5, 2.5e5, 4e5, 1e6, 6e6];
    let air_heights: &[f64] = &[
        0., -300., 0.01, 2., 300., 799., 801., 3.5e3, 5e3, 6e3, 8.9e4, 9.1e4, 1e5, 1.2e5, 1e6, 2e7,
    ];
    for (name, finish, heights) in [("clouds", clouds, cloud_heights), ("air", air, air_heights)] {
        stage.style(Style {
            finish: format!("{no_number}\n{finish}").into(),
            ..Style::natural()
        });
        for &over in heights {
            stage.above = Some((skin.clone(), over));
            all_green(&stage.image(), &format!("{name} from {over} m"));
        }
    }
}

/// Outer rims of clouds must not darken as creases do, and banks finer than a pixel must fade out.
#[test]
fn cloud_rims_stay_bright_and_band_limited() {
    let mut stage = Stage::new();
    stage.style(Style {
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
    });
    let sky = skylight(stage.world.clouds(), Location::ZERO);
    stage.renderer.follow(&stage.gpu, Some(&sky), true);
    all_green(&stage.image(), "rim or band-limit check failed");
}

/// Plumes must break up into clefts and lobes at their rim, inside their bounding ball of 2.5*wide.
#[test]
fn smoke_and_dust_edges_break_up_into_turbulent_billows() {
    use oxel_ground::sky::billows::{Cargo, bricks::Changes};
    let mut stage = Stage::new();
    stage.style(Style {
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
    });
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
            changes: Some(Arc::new(local)),
            ..skylight(clouds, Location::ZERO)
        };
        stage.renderer.follow(&stage.gpu, Some(&sky), true);
        let image = stage.image();
        let total = image.pixels().len();
        let leaks = image.pixels().filter(|p| p.0[2] > 0).count();
        let clefts = image.pixels().filter(|p| p.0[0] == 0).count();
        let lobes = image.pixels().filter(|p| p.0[0] > 80).count();
        let shades = image.pixels().filter(|p| p.0[0] > 0).map(|p| p.0[1]);
        let (least, most) = (
            shades.clone().min().unwrap_or(255),
            shades.max().unwrap_or(0),
        );
        assert_eq!(leaks, 0, "{name} leaked outside 2.5*wide bounding ball");
        assert!(
            clefts * 20 >= total && lobes * 20 >= total,
            "{name} rim did not break into clefts ({clefts}/{total}) and lobes ({lobes}/{total})"
        );
        assert!(
            most.saturating_sub(least) > 20,
            "{name} billow self-shadowing relief too flat: {least}..{most}"
        );
    }
}

/// Haze ended at the bed and shone through whatever water lay before it.
#[test]
fn a_cloud_shows_before_water_and_not_behind_it() {
    let mut stage = Stage::new();
    stage.world = pool(1.3);
    // Without any light, so that shadows change nothing.
    stage.style(Style {
        light: ALBEDO.into(),
        ground: "fn style_ground(g:Ground)->Material { return material(vec3f(0.5),1.,0.,g.n); }"
            .into(),
        water: "fn style_water(w:Water)->vec3f { return vec3f(1.); }".into(),
        grain: "fn style_grain(albedo:vec3f,light:vec3f)->vec3f { return vec3f(0.); }".into(),
        ..plain()
    });
    let camera = orbit(Location::new(0., 1.3, 0.), 0.4, 0.9, 5.);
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
        most_apart(&image, &clear)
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
        light: "fn style_light(m:Material,p:vec3f,n:vec3f,sun:f32,env:vec3f)->vec3f { return vec3f(1.); }".into(),
        ground: "fn style_ground(g:Ground)->Material { return material(vec3f(1.),1.,0.,g.n); }".into(),
        sky: "fn style_sky(ray:vec3f)->vec3f { return vec3f(1.); }".into(),
        grain: "fn style_grain(albedo:vec3f,light:vec3f)->vec3f { return vec3f(0.); }".into(),
        spray: "fn style_spray(tint:vec3f,light:vec3f)->vec3f { return vec3f(1.); }".into(),
        ..plain()
    }
}
/// A cloud `way` of the way to the target, with an optical depth of `through` along that line.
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

/// It used to count every metre of depth as 22, one over the near plane.
#[test]
fn haze_hides_as_much_as_its_specks_cover() {
    let mut stage = Stage::new();
    stage.style(black_dust_on_white());
    let camera = Orbit::chase(stage.world.pose());
    for through in [0.3, 1.] {
        let image = stage.shown(SIZE, &[cloud(&camera, 0.55, through)]).unwrap();
        let [x, y] = SIZE.map(|n| n / 2);
        let passes = light_in(&image, [x - 40, y - 25], [80, 50])[1];
        let depth = -passes.ln();
        // Billows and the slope of the cloud across the patch take some off.
        assert!(
            (0.6..1.3).contains(&(depth / through)),
            "{depth:.2} of {through}"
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

/// Shows how strongly the ground is marked and nothing else.
fn marks() -> Style {
    Style {
        light: ALBEDO.into(),
        ground: "fn style_ground(g:Ground)->Material {
            return material(vec3f(0.,step(0.2,print_at(g).y),0.),1.,0.,g.n); }"
            .into(),
        ..plain()
    }
}

/// A wide print 1 cm deep lay in snow as a black square, as dark as the floor of a hole.
#[test]
fn a_wide_print_is_as_bright_as_the_snow_beside_it() {
    let mut stage = Stage::new();
    // What the sky alone sends there.
    stage.style(Style {
        light: "fn style_light(m:Material,p:vec3f,n:vec3f,sun:f32,env:vec3f)->vec3f {
            return m.albedo*env; }"
            .into(),
        ..Style::natural()
    });
    // How bright the middle of a print is over the snow far beside it.
    let mut floor = |wide: f64, deep: f64| {
        stage.world = land(snowed([0., 0.5, 0., 0.], 0.3, 500.));
        press(
            &mut stage.world,
            [wide, wide],
            100.,
            [0., 0., 1.],
            |ground, [x, z], _| ground.height(x, z) - deep,
        );
        stage.world.step_empty(1. / 60., Location::ZERO);
        let relief = stage.world.imprints().relief(Location::ZERO);
        assert!(
            relief < -0.7 * deep,
            "a print of {relief} m instead of {deep} m"
        );
        let mut bright = |x: f64| {
            let height = stage.world.sample(Location::new(x, 0., 0.)).height;
            let camera = orbit(Location::new(x, height, 0.), 0., 1.5, 1.5);
            // Prints come to the card a few at a time.
            stage.seen(&camera, SIZE, &[]);
            let image = stage.seen(&camera, SIZE, &[]).unwrap();
            light_in(&image, [SIZE[0] / 2 - 4, SIZE[1] / 2 - 4], [8, 8])[1]
        };
        bright(0.) / bright(3.)
    };
    let wide = floor(0.6, 0.01);
    let narrow = floor(0.1, 0.08);
    // What was pressed is a little darker by itself.
    assert!(
        wide > 0.85,
        "the floor of a wide print is {wide:.2} as bright"
    );
    assert!(
        narrow < 0.8 * wide,
        "no walls shade a narrow hole: {narrow:.2} against {wide:.2}"
    );
}

/// The shape of a print went out 13 m from the focus, and its dark band went on alone.
#[test]
fn a_print_keeps_its_relief_for_thirty_metres() {
    let mut stage = Stage::new();
    stage.style(Style {
        ground: "fn style_ground(g:Ground)->Material {
            return material(vec3f(0.,clamp(-30.*print_at(g).x,0.,1.),0.),1.,0.,g.n); }"
            .into(),
        ..marks()
    });
    stage.world = land(Column {
        soil: [0., 0., 0.5, 0.],
        moisture: 0.2,
        ..Column::default()
    });
    press(
        &mut stage.world,
        [0.4, 0.25],
        800.,
        [0.6, 0., 0.8],
        |ground, [x, z], _| ground.height(x, z) - 0.02,
    );
    stage.world.step_empty(1. / 60., Location::ZERO);
    let camera = orbit(Location::ZERO, 0., 1.5, 1.5);
    let mut shaped = |distance: f64, away: f64| {
        stage.picture.ground.prints.distance = distance;
        stage.observer = Some(Location::new(0.6 * away, 0., 0.8 * away));
        // Prints come to the card a few at a time.
        stage.seen(&camera, SIZE, &[]);
        let image = stage.seen(&camera, SIZE, &[]).unwrap();
        image.pixels().map(|p| linear(p[1])).sum::<f64>()
    };
    let usual = Picture::default().ground.prints.distance;
    let mut seen = |away: f64| shaped(usual, away);
    // The display adds some noise to black.
    let black = seen(60.);
    let near = seen(0.) - black;
    // Metre by metre where one map hands over to the next.
    let places = [0, 6, 12, 13, 14, 15, 16, 17, 25, 30, 31, 32, 33, 34, 35, 40];
    let all = places.map(|m| (m, (seen(f64::from(m)) - black) / near));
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

fn greens(i: &RgbaImage) -> usize {
    let green = |p: &&image::Rgba<u8>| i32::from(p.0[1]) > 40 + i32::from(p.0[0].max(p.0[2]));
    i.pixels().filter(green).count()
}

/// Below the surface, the shadow of a board over a beach used to go on as if there were no water.
#[test]
fn a_shadow_bends_where_it_meets_the_water() {
    let mut stage = Stage::new();
    stage.world = Domain::new_empty(|[_, z]: [f64; 2]| Column {
        height: (0.25 * z).clamp(-1., 0.3),
        water_level: Some(0.),
        ..sandy()
    });
    // It hangs so high over the water, is that wide and lies along Z. The sun stands over +X.
    let (high, half, elevation) = (0.5, 0.5, 20_f64);
    stage.sun(90., elevation as f32);
    let (up, flat) = elevation.to_radians().sin_cos();
    let below = flat / 1.333;
    let slants = [flat / up, below / (1. - below * below).sqrt()];
    // Green and yellow are shade in place, under water and over it; red and blue are wrong.
    stage.style(Style {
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
        ..plain()
    });
    let mut solids = Solids::default();
    let board = level(
        [-half as f32, half as f32],
        [-6., 6.],
        0.,
        painted([0.; 3], 1.),
    );
    let shape = solids.shape(&stage.gpu, &board, &QUAD);
    solids.restyle(&stage.renderer.kit(&stage.gpu)).unwrap();
    let at = Location::new(0., high, -1.4);
    solids.show([part(1, shape, at)]);
    let camera = orbit(Location::new(-1.2, 0., -1.4), 0., 1.5, 8.);
    stage.mesh_at(camera.target);
    let x = at.relative_to(stage.mesh.anchor)[0];
    stage.renderer.tuning()[0] = [x, high, half, 0.].map(|v| v as f32);
    stage.renderer.tuning()[1] = [slants[0] as f32, slants[1] as f32, 0., 0.];
    for rays in stage.ways() {
        stage.rays = rays;
        let image = stage.among(&camera, SIZE, &[], &mut solids).unwrap();
        let [under, over] = [[0, 255, 0], [255, 255, 0]].map(|c| count(&image, c));
        let wrong = [[255, 0, 0], [0, 0, 255]].map(|c| count(&image, c));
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

/// A board's shadow used to lie on the water as well as on the bed, as if on two sheets.
#[test]
fn a_shadow_lies_in_deep_water_and_not_on_top_of_it() {
    let mut stage = Stage::new();
    stage.world = land(Column {
        height: -30.,
        water_level: Some(0.),
        ..Column::default()
    });
    stage.sun(90., 40.);
    // Nothing comes from the bed or the sky, so all light is that of the water itself.
    stage.style(Style {
        ground: "fn style_ground(g:Ground)->Material { return material(vec3f(0.),1.,0.,g.n); }"
            .into(),
        sky: "fn style_sky(ray:vec3f)->vec3f { return vec3f(0.); }".into(),
        air: CLEAR_AIR.into(),
        finish: "fn style_finish(uv:vec2f)->vec3f {
            return 12.*behind_at(uv)/(water_daylight()*0.318309886);
        }"
        .into(),
        ..Style::natural()
    });
    // The board hangs 3 m up, so its shadow lies 3.6 m beside it, mid picture.
    let at = [Location::new(3.575, 3., 0.)];
    let mut board = blocks(&stage, [1., 0.02, 12.], [0.; 3], at);
    let camera = orbit(Location::ZERO, 0., 1.5, 8.);
    let image = stage.among(&camera, SIZE, &[], &mut board).unwrap();
    // Ripples and dice average out over the columns of the picture.
    let columns: Vec<f64> = (80..400)
        .map(|x| light_in(&image, [x, 60], [1, 150])[1])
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
    assert!(dark < 0.85 * light, "the board throws no shadow");
    assert!(light > 0.05, "no light comes from the water, {light}");
    // Deep water sends back a fifth of the light, a sheet all of it; the edge reaches 0.7 m down.
    assert!(
        step < 0.33 * light,
        "the shadow has an edge of {step:.3} of {light:.3} on the water"
    );
}

/// All ripples of untouched water used to sink by a third and rise again every 0.8 s.
#[test]
fn ripples_do_not_pulse_on_still_water() {
    let mut pond = Pond::new();
    pond.stage.wind = [3., 0.];
    pond.stage.style(flat(
        "vec3f(0.)",
        "let r=water_ripples(w).slope; return vec3f(4.*dot(r,r));",
        NO_DEPTHS,
    ));
    let film: Vec<_> = (0..12)
        .map(|_| {
            pond.stage.time += 0.13;
            pond.at(2.5, 0.9, &[])
        })
        .collect();
    let moved = differ(&film[0], &film[1]);
    assert!(moved > 2., "ripples stand still, {moved}");
    let steep: Vec<f64> = film.iter().map(|image| mean_colour(image)[1]).collect();
    let [low, high] = [f64::min, f64::max].map(|f| steep.iter().copied().reduce(f).unwrap());
    assert!(low > 2., "there are no ripples, {steep:.1?}");
    assert!(high < 1.2 * low, "ripples pulse, {steep:.1?}");
}

/// So much silt or air at a depth of 0.7 m, so far ahead of the pond's camera.
fn submerged(away: f64, radius: f32, silt: f32) -> Particle {
    Particle {
        position: Location::new(0., -0.7, away),
        radius,
        scatter: 0.4,
        drop_diameter: 2e-5,
        suspension: [0., silt, silt],
        haze: true,
        id: 7,
        within: oxel_ground::Medium::Water {
            over: 0.7,
            dips: 0.,
        },
        ..Default::default()
    }
}

/// A look whose finish shows the light as a share of the daylight that reaches water.
fn daylit(finish: &str) -> Style {
    Style {
        finish: format!("fn style_finish(uv:vec2f)->vec3f {{ return {finish}; }}").into(),
        ..Style::natural()
    }
}

/// From within, a thick cloud of stirred silt shone brighter than the wet ground it came from.
#[test]
fn a_thick_cloud_of_silt_is_darker_than_its_ground() {
    let mut pond = Pond::new();
    pond.stage
        .style(daylit("2.*behind_at(uv)/(water_daylight()*0.318309886)"));
    // A third of a litre of silt right before the eye, or the water between would dye it.
    let cloud = submerged(0.9, 0.043, 1e-4);
    let image = pond.at(-0.7, 0., &[cloud]);
    let sum = light_in(&image, [200, 100], [80, 70]).map(|v| 0.5 * v);
    let [red, green, blue] = sum;
    // The water before it swallows some of the red.
    assert!(
        red > 0.8 * green && green > 1.2 * blue,
        "it is not brown, {sum:.3?}"
    );
    // Wet mud sends back 0.09 of red (`mineral_albedo`), and the water around it keeps two thirds.
    assert!((0.01..0.06).contains(&red), "{sum:.3?} of the daylight");
}

/// Silt far behind white water used to darken it, but not a truck there, which showed pale on mud.
#[test]
fn silt_far_behind_white_water_does_not_darken_it() {
    let mut pond = Pond::new();
    pond.stage
        .style(daylit("behind_at(uv)/(water_daylight()*0.318309886)"));
    // Thirty litres of air, and a litre of silt.
    let air = Particle {
        water: true,
        radius: 0.193,
        drop_diameter: 0.0025,
        ..submerged(1.6, 0., 0.)
    };
    let silt = |away: f64| submerged(away, 0.062, 3e-4);
    let mut green = |particles: &[Particle]| {
        let image = pond.at(-0.7, 0., particles);
        light_in(&image, [200, 100], [80, 70])[1]
    };
    let [white, behind, within] = [
        green(&[air]),
        green(&[silt(5.6), air]),
        green(&[silt(1.6), air]),
    ];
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

/// Each pixel of formula hills follows its own way to a low sun and says where shade is wrong.
#[test]
fn shadows_of_hills_lie_where_the_sun_puts_them() {
    let mut stage = Stage::new();
    stage.world = Domain::new_empty(|[x, z]: [f64; 2]| Column {
        height: 1.5 * (0.35 * x).sin() * (0.27 * z).cos() + 6. * (0.03 * x).sin(),
        ..sandy()
    });
    // Red is wrong shade, blue wrong light; black is closer to an edge than `frame.tuning[0].w`.
    stage.style(Style {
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
        ..plain()
    });
    stage.sun(70., 12.);
    for range in [14., 60.] {
        let camera = orbit(Location::new(0., 1., 0.), 0.6, 0.7, range);
        stage.mesh_at(camera.target);
        let [x, y, z] = Location::ZERO
            .relative_to(stage.mesh.anchor)
            .map(|v| v as f32);
        stage.renderer.tuning()[0] = [x, y, z, 0.02];
        for rays in stage.ways() {
            stage.rays = rays;
            let image = stage.seen(&camera, SIZE, &[]).unwrap();
            let [shade, light, dark, bright] =
                [[0, 255, 0], [255, 255, 0], [255, 0, 0], [0, 0, 255]].map(|c| count(&image, c));
            let all = format!(
                "{shade} pixels in the shade, {light} in the light, {dark} wrongly dark, {bright} wrongly bright, range {range}, rays {rays}"
            );
            assert!(shade > 50_000 && light > 5_000, "{all}");
            // The maps lift the ground out of its own shade, the farther off the more.
            let share = if rays { 60 } else { 8 };
            assert!((dark + bright) * share < shade + light, "{all}");
        }
    }
}

/// Shadows may turn only as slowly as the ground gets coarser while the observer drives away.
#[test]
fn no_shadow_leaps_as_the_ground_gets_coarser() {
    let Some(mut stage) = Stage::traced() else {
        return;
    };
    stage.world = Domain::new_empty(|[x, z]: [f64; 2]| Column {
        height: 0.5 * (2.1 * x).sin() * (1.7 * z).cos() + 1.5 * (0.35 * x).sin() * (0.27 * z).cos(),
        ..sandy()
    });
    stage.style(Style {
        light: "fn style_light(m:Material,p:vec3f,n:vec3f,sun:f32,env:vec3f)->vec3f { return vec3f(0.5*sun*max(dot(n,frame.sun.xyz),0.)/frame.sun.y); }".into(),
        ..plain()
    });
    stage.sun(70., 14.);
    let camera = orbit(Location::new(0., 1., 0.), 0.6, 0.5, 16.);
    // 15 m/s at 60 a second, with a new mesh anchor and some frames by maps on the way.
    let [maps, rays] = stage.films(240, |stage, frame, rays| {
        stage.observer = Some(Location::new(20. + 0.25 * f64::from(frame), 1., 0.));
        if (100..104).contains(&frame) {
            stage.rays = false;
            stage.seen(&camera, SIZE, &[]).unwrap();
            stage.rays = rays;
        }
        stage.seen(&camera, SIZE, &[]).unwrap()
    });
    // By rays 3241 pixels changed at most, as they did before the grain of pressed soil stayed.
    film::as_steady([&maps, &rays], 500, 3300);
}

/// Tree tops' shade map has centimetre texels, which once showed as squares at its edges.
#[test]
fn an_edge_of_shade_from_high_up_has_no_steps() {
    let mut stage = Stage::new();
    stage.world = land(Column::default());
    stage.style(Style {
        light: "fn style_light(m:Material,p:vec3f,n:vec3f,sun:f32,env:vec3f)->vec3f { return vec3f(sun); }".into(),
        ..matt([1.; 3], "return behind_at(uv);")
    });
    // The texels lie along the way of the sun and so at an angle to the edge.
    let (azimuth, elevation) = (27_f64, 50_f64);
    stage.sun(azimuth as f32, elevation as f32);
    let (up, flat) = elevation.to_radians().sin_cos();
    let (x, z) = azimuth.to_radians().sin_cos();
    let away = 20.;
    let board = Location::new(away * flat * x, away * up, away * flat * z);
    let mut board = blocks(&stage, [6., 0.05, 3.], [1.; 3], [board]);
    // Its shade ends near z = 3, in the middle of the picture.
    let camera = orbit(Location::new(0., 0., 3.), 0., 1.45, 8.);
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
    let indexed = || edge.iter().enumerate();
    let slope = indexed().map(|(i, y)| along(i) * y).sum::<f64>()
        / (0..edge.len()).map(|i| along(i).powi(2)).sum::<f64>();
    let off = indexed().map(|(i, y)| (y - middle - slope * along(i)).powi(2));
    let steps = (off.sum::<f64>() / n).sqrt();
    assert!(steps < 0.12, "steps of {steps:.3} pixels");
}

/// Mean linear green of level ground from above, by a finish that shows a quarter of the light.
fn light_of(stage: &mut Stage, style: Style) -> f64 {
    stage.style(style);
    let camera = orbit(Location::ZERO, 0.6, 1.2, 1.6);
    let image = stage
        .seen(&camera, SIZE, &[])
        .expect("a window with an area is drawn");
    light_in(&image, [0, 0], SIZE)[1]
}
/// Lumps too far to trace get their mean shade; it was twice as dark under a low sun.
#[test]
fn ground_is_as_bright_far_away_as_with_its_shade_traced() {
    let mut stage = Stage::new();
    for (name, k) in [("gravel", 0), ("sand", 1), ("dirt", 2), ("mud", 3)] {
        let mut soil = [0.; 4];
        soil[k] = 0.5;
        stage.world = land(Column {
            soil,
            ..Column::default()
        });
        for elevation in [20., 35.] {
            stage.sun(40., elevation);
            let mut shown = |deep: f64| {
                stage.picture.ground.deep = deep;
                stage.picture.ground.flat = deep + 40.;
                let style = Style {
                    light: "fn style_light(m:Material,p:vec3f,n:vec3f,sun:f32,env:vec3f)->vec3f { return vec3f(4.*sun*max(0.,dot(n,frame.sun.xyz))); }".into(),
                    air: CLEAR_AIR.into(),
                    finish: QUARTER.into(),
                    ..Style::natural()
                };
                light_of(&mut stage, style)
            };
            let (near, far) = (shown(30.), shown(-60.));
            assert!(
                (far / near - 1.).abs() < 0.1,
                "{name}, sun at {elevation}: {near} {far}"
            );
        }
    }
}
/// Rough snow and soil may send light elsewhere, but not lose a quarter of it.
#[test]
fn snow_and_dry_sand_send_back_the_light_of_their_colour() {
    let mut stage = Stage::new();
    stage.sun(40., 50.);
    for (name, snow_depth) in [("snow", 0.3), ("sand", 0.)] {
        stage.world = land(snowed([0., 0.5, 0., 0.], snow_depth, 100.));
        let real = Style {
            air: CLEAR_AIR.into(),
            finish: QUARTER.into(),
            ..Style::natural()
        };
        let plain = Style {
            light: matt([1.; 3], "").light,
            ..real.clone()
        };
        let share = light_of(&mut stage, real) / light_of(&mut stage, plain);
        assert!((0.85..1.15).contains(&share), "{name}: {share}");
    }
}
/// Snow is just below white at any sun and light grey, once 60 %, in a cloud's shade.
#[test]
fn snow_is_white_on_the_screen_and_soil_is_not() {
    let mut stage = Stage::new();
    let ground = |snow_depth| land(snowed([0., 0., 0.5, 0.], snow_depth, 150.));
    let above = |target| orbit(target, 0.4, 1.2, 8.);
    let middle = |image: RgbaImage| {
        let mut all: Vec<_> = image.pixels().map(|p| p.0[1]).collect();
        all.sort_unstable();
        all[all.len() / 2]
    };
    for elevation in [21., 33., 60.] {
        stage.sun(40., elevation);
        let [soil, snow] = [0., 0.3].map(|depth| {
            stage.world = ground(depth);
            let camera = above(Location::new(0.5, 0.5, 6.));
            middle(stage.seen(&camera, SIZE, &[]).expect("a picture"))
        });
        assert!((218..=245).contains(&snow), "{elevation}: snow at {snow}");
        assert!(soil < 160, "{elevation}: soil at {soil}");
    }
    stage.sun(40., 21.);
    stage.world.set_weather(0., -5., false);
    let clouds = stage.world.clouds();
    // Clouds stand in groups with clear lanes between them, so one line may miss them all.
    let shades = (0..160).find_map(|i| {
        let [x, z] = [i % 40, i / 40].map(f64::from);
        let camera = above(Location::new(x * 250. - 5000., 0.5, 6000. + z * 2500.));
        let sky = skylight(clouds.clone(), camera.eye());
        stage.renderer.follow(&stage.gpu, Some(&sky), true);
        let dark = [-150., 0., 150.].iter().all(|x| {
            let near = camera.target.translated([*x, 0., 0.]);
            stage.renderer.sunlit(&clouds, near) < 0.05
        });
        dark.then(|| stage.seen(&camera, SIZE, &[]).expect("a picture"))
    });
    let shade = middle(shades.expect("a cloud between here and the sun"));
    assert!((185..=222).contains(&shade), "snow at {shade} in the shade");
}
/// Clouds were white patches to an eye used to shade; holding them back leaves snow alone.
#[test]
fn bright_clouds_show_their_folds_and_snow_stays_as_bright() {
    let mut stage = Stage::new();
    stage.world = land(snowed([0., 0.5, 0., 0.], 0.3, 150.));
    stage.world.set_weather(0., 15., false);
    let clouds = stage.world.clouds();
    let usual = stage.picture.finish;
    // As for an eye in the shade.
    stage.picture.finish.exposure = 2. * usual.exposure;
    let mut shown = |yaw: f64, share: f64| {
        stage.picture.finish.holds = share * usual.holds;
        stage.picture.finish.folds = share * usual.folds;
        let camera = orbit(Location::new(0., 3., 0.), yaw, -0.1, 8.);
        let sky = skylight(clouds.clone(), camera.eye());
        stage.renderer.follow(&stage.gpu, Some(&sky), true);
        stage.seen(&camera, SIZE, &[]).expect("a picture")
    };
    let green = |image: &RgbaImage, x: u32, y: u32| i32::from(image.get_pixel(x, y)[1]);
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
    assert!(pairs > 10_000, "only {pairs} pairs on clouds");
    assert!(after > 1.4 * before, "{before} and {after}");
}
/// Walls 4 m high, from 3.8 m to each side.
fn trench_column([x, _]: [f64; 2]) -> Column {
    Column {
        height: 4. * ((x.abs() - 3.8) / 0.4).clamp(0., 1.),
        ..Column::default()
    }
}
/// Matt ground in the light that gets there, and what `finish` makes of the picture.
fn matt(colour: [f64; 3], finish: &str) -> Style {
    let [r, g, b] = colour;
    Style {
        light: "fn style_light(m:Material,p:vec3f,n:vec3f,sun:f32,env:vec3f)->vec3f { return 0.318309886*m.albedo*(env+sun*max(dot(n,frame.sun.xyz),0.)*frame.insolation.rgb); }".into(),
        ground: format!("fn style_ground(g:Ground)->Material {{ return material(vec3f({r},{g},{b}),1.,0.,g.n); }}").into(),
        air: CLEAR_AIR.into(),
        finish: format!("fn style_finish(uv:vec2f)->vec3f {{ {finish} }}").into(),
        ..Style::natural()
    }
}

/// A red trench floor gets sky and both sunlit walls, whether or not they are in the picture.
#[test]
fn a_floor_gets_light_from_the_sky_and_from_sunlit_walls() {
    let Some(mut stage) = Stage::traced() else {
        return;
    };
    stage.world = Domain::new_empty(trench_column);
    stage.rays = true;
    let red = [0.5, 0.2, 0.1];
    // Of the middle of the picture: the mean of each colour, and how far the worst pixel is from it.
    let of = |image: &RgbaImage| {
        let mean = light_in(image, [220, 115], [40, 40]);
        let worst = patch(image, [220, 115], [40, 40])
            .map(|p| (linear(p[1]) / mean[1] - 1.).abs())
            .fold(0., f64::max);
        (mean, worst)
    };
    let mut seen = |elevation: f32, finish: &str, [x, high]: [f64; 2], range: f64| {
        stage.sun(90., elevation);
        stage.style(matt(red, finish));
        let camera = orbit(Location::new(x, high, 0.), 0., 1.5, range);
        let first = stage.settled(&camera, 1, &mut ());
        let last = stage.settled(&camera, 39, &mut ());
        [of(&last), of(&first)]
    };
    let shares = "return 0.5*behind_at(uv)/(0.318309886*vec3f(0.5,0.2,0.1)*frame.ambient.rgb);";
    // What a wall hides of the sky below so many metres. It leans back and begins 3.8 m away.
    let below = |high: f64| 0.5 * (1. - (3.8 + 0.1 * high) / high.hypot(3.8 + 0.1 * high));
    let edge = 1. - 2. * below(4.);
    let lean = 0.1_f64.atan();
    for elevation in [35_f32, 15.] {
        // How much more comes from the sun than from the sky, and how much sky is between the walls.
        let finish = "return frame.insolation.rgb*frame.ambient.w/(16.*frame.ambient.rgb);";
        let [(sunlight, _), _] = seen(elevation, finish, [0., 1.], 3.);
        let sum = format!(
            "var sum=vec3f(0.);
            for(var i=0;i<1024;i++) {{
                let along=(f32(i/32)+0.5)/16.-1.;
                let wide=sqrt(1.-along*along);
                let across={edge}*wide*((f32(i%32)+0.5)/16.-1.);
                sum+=sky_above(vec3f(across,sqrt(max(wide*wide-across*across,0.)),along))*wide;
            }}
            return 0.5*sum*{edge}*4./(1024.*frame.ambient.rgb);"
        );
        let [(sky, _), _] = seen(elevation, &sum, [0., 1.], 3.);
        // The wall towards the sun throws a shadow so high up on the other one.
        let sun = f64::from(elevation).to_radians();
        let dark = ((4. - 8. * sun.tan()) / (1. + 0.1 * sun.tan())).max(0.);
        let expected: [f64; 3] = std::array::from_fn(|k| {
            2. * sky[k]
                + red[k]
                    * (below(4.) * (1. + lean.sin())
                        + (below(4.) - below(dark)) * 16. * sunlight[k] * (sun - lean).cos())
        });
        for range in [3., 12.] {
            let [(floor, worst), (_, first)] = seen(elevation, shares, [0., 1.], range);
            let floor = floor.map(|v| 2. * v);
            for (floor, expected) in floor.iter().zip(expected) {
                assert!(
                    (floor / expected - 1.).abs() < 0.03,
                    "{floor:.3} of the light reaches the floor, not {expected:.3}, sun {elevation}"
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
            // Two rays each after a cut: a wall part bright and part dark may keep more noise one frame.
            assert!(
                first < if dark > 0. { 0.25 } else { 0.12 },
                "a pixel is {:.0} % beside the others in the first frame",
                100. * first
            );
        }
    }
}

/// The text of a finish with each word replaced.
fn filled(finish: &str, words: &[(&str, &str)]) -> String {
    let replace = |text: String, (word, with): &(&str, &str)| text.replace(word, with);
    words.iter().fold(finish.to_owned(), replace)
}

/// Water sends up the mirrored sky and sun by Fresnel and its own colour, to a lid or a side.
#[test]
fn water_sends_light_up_to_the_side_that_faces_it() {
    let Some(mut stage) = Stage::traced() else {
        return;
    };
    stage.rays = true;
    let light = "return SCALE*behind_at(uv)/(0.318309886*0.8*frame.ambient.rgb);";
    // All ways a side facing `AXES` sees, by cosine: what leaves water but for what mirrors down.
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
    let lid = ([0.5, 0.02, 0.5], -0.5, "vec3f(a.x,-a.z,a.y)");
    let side = ([0.5, 0.5, 0.02], 0., "vec3f(a.x,a.y,-a.z)");
    for (name, (half, pitch, axes), elevation, sun, scale, [deep, bed]) in [
        ("lid over deep water", lid, 40., "1.", "2.", [60., 0.]),
        ("lid over a bed", lid, 40., "1.", "0.3", [2., 0.4]),
        ("lid in the shade of a hill", lid, 9., "0.", "2.", [60., 0.]),
        (
            "upright side in the shade of a hill",
            side,
            9.,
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
        stage.sun(90., elevation);
        let mut block = blocks(&stage, half, [0.8; 3], [Location::new(0., 1.5, 0.)]);
        let mut seen = |finish: &str| {
            let words = [
                ("SCALE", scale),
                ("AXES", axes),
                ("SUN", sun),
                ("BED", &format!("{bed:.1}")),
                ("DEEP", &format!("{deep:.1}")),
            ];
            stage.style(matt([bed; 3], &filled(finish, &words)));
            block.restyle(&stage.renderer.kit(&stage.gpu)).unwrap();
            let camera = orbit(Location::new(0., 1.5, 0.), 0., pitch, 1.6);
            let last = stage.settled(&camera, 60, &mut block);
            light_in(&last, [230, 125], [20, 20])
        };
        let [light, expected] = [light, expected].map(&mut seen);
        for (light, expected) in light.iter().zip(expected) {
            assert!(
                (light / expected - 1.).abs() < 0.07,
                "the {name} gets {light:.3} and not {expected:.3}"
            );
        }
    }
}

/// A plate's underside gets between the floor's light with sky hidden and with all of it seen.
#[test]
fn the_underside_of_a_plate_gets_what_the_floor_sends_back() {
    let Some(mut stage) = Stage::traced() else {
        return;
    };
    stage.world = land(Column::default());
    stage.rays = true;
    let shown = "return SCALE*behind_at(uv)/(0.318309886*0.8*frame.ambient.rgb);";
    // Cosine ways down; the floor has unshadowed sun and the sky share the rectangle leaves.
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
        stage.sun(90., elevation);
        let at = [Location::new(0., 0.52, 0.)];
        let mut plate = blocks(&stage, [1., 0.02, 2.5], [0.8; 3], at);
        let mut seen = |finish: &str| {
            let scale = format!("{:.3}", 0.1 / floor);
            let words = [
                ("SCALE", scale.as_str()),
                ("UP", "0.500"),
                ("WIDE", "1.000"),
                ("LONG", "2.500"),
                ("FLOOR", &format!("{floor:.3}")),
            ];
            stage.style(matt([floor; 3], &filled(finish, &words)));
            plate.restyle(&stage.renderer.kit(&stage.gpu)).unwrap();
            let camera = orbit(Location::new(0., 0.5, 0.), 0., -0.4, 0.8);
            let last = stage.settled(&camera, 60, &mut plate);
            light_in(&last, [230, 125], [20, 20]).map(|v| floor / 0.1 * v)
        };
        let [light, least, most] = [
            shown,
            &sum.replace("HIDES", "1."),
            &sum.replace("HIDES", "0."),
        ]
        .map(&mut seen);
        for k in 0..3 {
            assert!(
                (0.95 * least[k]..1.05 * most[k]).contains(&light[k]),
                "sun {elevation}, floor {floor}: {light:.4?}, expected {least:.4?} to {most:.4?}"
            );
        }
    }
}

/// A square that faces the camera 4 m ahead, brown and dull.
fn brick(gpu: &Gpu) -> (Solids, usize) {
    let look = painted([0.6, 0.25, 0.15], 0.7);
    let square = upright([-0.6, 0.6], [0.2, 1.4], 4., -1., look);
    let mut solids = Solids::default();
    let shape = solids.shape(gpu, &square, &QUAD);
    solids.show([part(1, shape, Location::ZERO)]);
    (solids, shape)
}
/// Solids whose shaders come from a prepared style, as the lab builds them on a thread.
fn donor(gpu: &Gpu, prepared: &oxel_ground_render::Prepared) -> Solids {
    let mut donor = Solids::default();
    donor
        .restyle(&prepared.kit(gpu))
        .expect("donor solids restyle");
    donor
}

/// A look prepared aside draws as the synchronous switch; one stage at a time, as each takes 5 GB.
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
    let fourth = |stage: &mut Stage, solids: &mut Solids| {
        let camera = Orbit::chase(stage.world.pose());
        for _ in 0..3 {
            draw_settings(stage, &camera, SIZE, settings, solids);
        }
        draw_settings(stage, &camera, SIZE, settings, solids).0
    };
    let a = {
        let mut stage = Stage::new();
        let (mut solids, _) = brick(&stage.gpu);
        stage
            .renderer
            .follow_rays(&stage.gpu, &mut solids)
            .expect("sync ray pipelines");
        fourth(&mut stage, &mut solids)
    };
    let b = {
        let mut stage = Stage::new();
        let draft = stage.renderer.draft();
        let prepared = draft
            .prepare(&stage.gpu, Style::natural(), true)
            .expect("prepared ray pipelines");
        let (mut solids, _) = brick(&stage.gpu);
        let donor = donor(&stage.gpu, &prepared);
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

/// Compiles a style on a helper thread and swaps it in, as the lab does.
fn switch_aside(stage: &mut Stage, solids: &mut Solids, rays: bool) {
    let draft = stage.renderer.draft();
    let aside = stage.gpu.beside();
    let (prepared, donor) = std::thread::spawn(move || {
        let prepared = draft
            .prepare(&aside, Style::natural(), rays)
            .expect("off-thread pipelines");
        let donor = donor(&aside, &prepared);
        (prepared, donor)
    })
    .join()
    .expect("helper thread finished");
    let active = prepared.rays();
    stage.renderer.apply_prepared(&stage.gpu, prepared);
    solids.follow_style(&donor, active);
}

/// A look prepared with rays on is whole when it comes after they were switched off.
#[test]
fn a_look_prepared_with_rays_applies_after_they_are_off() {
    let mut stage = Stage::new();
    let camera = Orbit::chase(stage.world.pose());
    let (mut solids, _) = brick(&stage.gpu);
    let on = Settings {
        rays: true,
        ..Settings::default()
    };
    draw_settings(&mut stage, &camera, SIZE, on, &mut solids);
    let draft = stage.renderer.draft();
    let prepared = draft.prepare(&stage.gpu, Style::natural(), true).unwrap();
    let donor = donor(&stage.gpu, &prepared);
    draw_settings(&mut stage, &camera, SIZE, Settings::default(), &mut solids);
    assert!(!stage.renderer.follows_rays());
    let rays = prepared.rays();
    let watch = Gpu::watch_pipelines_on_thread();
    stage.renderer.apply_prepared(&stage.gpu, prepared);
    solids.follow_style(&donor, rays);
    assert_eq!(stage.renderer.follows_rays(), stage.gpu.rays);
    for bounce in [0, 1] {
        let mut settings = on;
        settings.picture.bounce = bounce;
        draw_settings(&mut stage, &camera, SIZE, settings, &mut solids);
    }
    let built = watch.into_builds();
    assert!(built.is_empty(), "built on the draw thread: {built:#?}");
}

/// After loading, nothing a player does may build a pipeline on the drawing thread.
#[test]
fn no_pipeline_is_made_on_the_draw_thread_after_load() {
    use oxel_ground_render::{
        Crowd, Floor, Upscale,
        crowd::{Coat, Corner, FarTree, Level},
    };

    let mut stage = Stage::new();
    let camera = Orbit::chase(stage.world.pose());
    let (mut solids, _) = brick(&stage.gpu);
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
    let tree = Level {
        corners: vec![tri([0., 0., 0.]), tri([1., 0., 0.]), tri([0., 2., 0.])],
        indices: vec![0, 1, 2],
        until: f32::INFINITY,
        whole: f32::INFINITY,
        least: 1.,
    };
    let tree_shape = crowd.shape(&stage.gpu, &[tree]);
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
    draw_settings(&mut stage, &camera, SIZE, base, &mut floor);
    // Toggle temporal upscaling (1-sample occlusion + Temporal compute) with distant wood.
    let mut upscaled = base;
    upscaled.picture.upscale = Upscale::Quality;
    draw_settings(&mut stage, &camera, SIZE, upscaled, &mut crowd);
    // Window resize and renderer reset must keep compiled occlusion & temporal pipelines.
    let smaller = [SIZE[0] - 32, SIZE[1] - 16];
    draw_settings(&mut stage, &camera, smaller, upscaled, &mut solids);
    stage.renderer.reset();
    draw_settings(&mut stage, &camera, SIZE, upscaled, &mut solids);

    // Off-thread ray switch: compile on a helper thread, swap and draw all bounce modes.
    switch_aside(&mut stage, &mut solids, true);
    let mut traced = base;
    traced.rays = true;
    traced.picture.bounce = 1;
    for (reuse, filter) in [(true, true), (true, false), (false, false)] {
        let mut settings = traced;
        settings.picture.reuse = reuse;
        settings.picture.filter = filter;
        for _ in 0..2 {
            draw_settings(&mut stage, &camera, SIZE, settings, &mut solids);
        }
    }
    // Resize while ray-tracing is active must reuse precompiled bounce pipelines.
    draw_settings(&mut stage, &camera, smaller, traced, &mut solids);
    // Off-thread switch back to non-ray style.
    switch_aside(&mut stage, &mut solids, false);
    draw_settings(&mut stage, &camera, SIZE, base, &mut solids);

    let built = watch.into_builds();
    assert!(
        built.is_empty(),
        "pipelines were built on the draw thread after load: {built:#?}"
    );
}

/// A lake 3 m deep under a camera that looks along it at a slope.
struct Pond {
    stage: Stage,
}
impl Pond {
    fn new() -> Self {
        let mut stage = Stage::new();
        stage.world = land(Column {
            height: -3.,
            water_level: Some(0.),
            ..sandy()
        });
        Self { stage }
    }
    /// The picture with the middle of the lens at a height over the water.
    fn at(&mut self, height: f64, pitch: f64, particles: &[Particle]) -> RgbaImage {
        let (s, c) = f64::sin_cos(pitch);
        // The glass is 7 cm in front of the eye.
        let eye = height + 0.07 * s;
        let target = Location::new(0., eye - 4. * s, 4. * c);
        self.stage
            .seen(&orbit(target, 0., pitch, 4.), SIZE, particles)
            .expect("a window with an area is drawn")
    }
}

/// One colour for each thing, and nothing between it and the eye.
fn flat(ground: &str, water: &str, depths: &str) -> Style {
    Style {
        name: "Flat".into(),
        light: ALBEDO.into(),
        ground: format!(
            "fn style_ground(g:Ground)->Material {{ return material({ground},1.,0.,g.n); }}"
        )
        .into(),
        water: format!("fn style_water(w:Water)->vec3f {{ {water} }}").into(),
        depths: format!("{depths} fn style_roof(w:Water)->vec3f {{ return vec3f(0.); }}").into(),
        sky: "fn style_sky(ray:vec3f)->vec3f { return vec3f(1.); }".into(),
        ..plain()
    }
}

/// A crossing lens once showed a lake without its water, or a bank in the air standing in it.
#[test]
fn nothing_shows_without_the_water_before_it() {
    let mut pond = Pond::new();
    // A bank rises out of the water 3 m ahead.
    pond.stage.world = Domain::new_empty(|[_, z]: [f64; 2]| Column {
        height: (1.5 * z - 4.5).clamp(-1., 1.5),
        water_level: Some(0.),
        ..sandy()
    });
    // Red is the bed without water before it, or the air from below without the surface.
    pond.stage.style(flat(
        "select(vec3f(0.5),vec3f(1.,0.,0.),g.p.y+frame.phase.z<-0.05)",
        "return vec3f(0.,0.,1.);",
        "fn style_depths(d:Depths)->vec3f {
            return select(vec3f(0.,1.,0.),vec3f(1.,0.,0.),d.solid>0.5 && water_over(d.p)<-0.02);
        }",
    ));
    let count = |image: &RgbaImage, k: usize| {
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

/// Close to the eye the mirrored bed is off the picture, where a flat colour stood in.
#[test]
fn the_surface_mirrors_one_bed_from_near_to_far() {
    let mut pond = Pond::new();
    pond.stage.world = land(Column {
        height: -0.8,
        water_level: Some(0.),
        ..sandy()
    });
    pond.stage.style(Style {
        light: ALBEDO.into(),
        ground: "fn style_ground(g:Ground)->Material {
            return material(vec3f(step(0.,sin(8.*g.p.x)*sin(8.*g.p.z))),1.,0.,g.n);
        }"
        .into(),
        finish: SHOW.into(),
        ..Style::natural()
    });
    // Up at the surface from below it, and nothing of the bed itself in the picture.
    let image = pond.at(-0.35, -0.3, &[]);
    for band in 0..4 {
        let [top, bottom] = [band, band + 1].map(|b| b * SIZE[1] / 8);
        let mut green: Vec<u8> = patch(&image, [0, top], [SIZE[0], bottom - top])
            .map(|p| p[1])
            .collect();
        green.sort_unstable();
        let [dark, bright] = [1, 9].map(|k| green[green.len() * k / 10]);
        assert!(
            bright > dark.saturating_add(25),
            "band {band} from the top has no tiles, {dark} to {bright}"
        );
    }
}

/// The pond from straight above with foam on it, `range` metres away.
fn foamy(pond: &mut Pond, foam: &oxel_ground::foam::Foam, range: f64) -> RgbaImage {
    let shown = foam.shown().collect::<Vec<_>>();
    let extra = Extra {
        foam: &shown,
        ..Default::default()
    };
    let camera = orbit(Location::ZERO, 0., 1.5, range);
    pond.stage
        .bare(&camera, extra, Settings::default(), &mut ())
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

/// The pool seen from below stayed in the picture that the surface lays over its bed.
#[test]
fn a_dive_leaves_nothing_on_the_water() {
    let [mut wet, mut dry] = [Stage::new(), Stage::new()];
    let above = orbit(Location::new(0., 1.6, 0.), 0.4, 0.7, 4.);
    let below = above.with_eye_at(1.4);
    // Shadows and haze remember a few pictures.
    let still = |stage: &mut Stage, time: f64| {
        stage.time = time;
        (0..12)
            .map(|_| stage.seen(&above, SIZE, &[]).unwrap())
            .last()
            .unwrap()
    };
    for stage in [&mut wet, &mut dry] {
        stage.world = pool(2.3);
        still(stage, 0.);
    }
    let sunk = wet.seen(&below, SIZE, &[]).unwrap();
    // The last drops on the lens are gone by then.
    let [after, never] = [&mut wet, &mut dry].map(|stage| still(stage, 3.));
    assert!(most_apart(&never, &sunk) > 30, "the eye was not below");
    assert!(
        most_apart(&never, &after) <= 3,
        "{} of 255 is left of the dive",
        most_apart(&never, &after)
    );
}

fn draw_settings(
    stage: &mut Stage,
    camera: &Orbit,
    size: [u32; 2],
    settings: Settings,
    actors: &mut dyn Actors,
) -> (RgbaImage, Lens) {
    stage.mesh_at(camera.target);
    draw_prepared(stage, camera, size, settings, actors, &[])
}

fn draw_prepared(
    stage: &mut Stage,
    camera: &Orbit,
    size: [u32; 2],
    settings: Settings,
    actors: &mut dyn Actors,
    particles: &[Particle],
) -> (RgbaImage, Lens) {
    let floor = stage.world.sample(camera.eye()).height;
    let lens = camera.lens(stage.mesh.anchor, size, floor);
    let target = offscreen(&stage.gpu.device, size);
    let extra = Extra {
        particles,
        ..Default::default()
    };
    let view = target.create_view(&Default::default());
    stage.submit(&view, &lens, extra, settings, actors);
    (stage.read(&target), lens)
}

fn read_as<T: bytemuck::Pod>(gpu: &Gpu, texture: &wgpu::Texture) -> Vec<T> {
    let raw = gpu
        .read_pixels(texture)
        .expect("the pixels come back from the GPU");
    bytemuck::cast_slice(&raw).to_vec()
}
fn read_motion(gpu: &Gpu, texture: &wgpu::Texture) -> Vec<[f32; 2]> {
    read_as(gpu, texture)
}
fn read_depth(gpu: &Gpu, texture: &wgpu::Texture) -> Vec<f32> {
    read_as(gpu, texture)
}
fn read_half4(gpu: &Gpu, texture: &wgpu::Texture) -> Vec<[f32; 4]> {
    let half = |u| half::f16::from_bits(u).to_f32();
    let raw = read_as::<[u16; 4]>(gpu, texture);
    raw.iter().map(|q| q.map(half)).collect()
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
    stage.world = land(Column::default());
    let camera = orbit(Location::new(0., 2., 0.), 0., 0., 8.);
    let settings = Settings {
        targets: true,
        ..Settings::default()
    };
    stage.mesh_at(camera.target);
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
            let particles = if r == 0. {
                &[]
            } else {
                std::slice::from_ref(&particle)
            };
            let (now, lens) =
                draw_prepared(&mut stage, &camera, SIZE, settings, &mut (), particles);
            let Some(old): Option<RgbaImage> = first.take() else {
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
    let camera = orbit(Location::ZERO, 0., 0.55, 12.);
    for wet in [false, true] {
        stage.world = land(Column {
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
            // Intersect the unjittered ray with the new plane and trace that patch back to its old pixel.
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

/// The centre of a pixel.
fn centre(x: u32, y: u32) -> glam::DVec2 {
    glam::dvec2(f64::from(x) + 0.5, f64::from(y) + 0.5)
}
/// How far a motion vector is from what it should be, in pixels.
fn missed(got: [f32; 2], expected: glam::DVec2) -> f64 {
    (glam::Vec2::from(got).as_dvec2() - expected).length()
}
/// Every pixel of the picture but its rim that has a depth: x, y, index and depth.
fn depths(depth: &[f32], rim: u32) -> impl Iterator<Item = (u32, u32, usize, f32)> {
    let all = (rim..SIZE[1] - rim).flat_map(move |y| (rim..SIZE[0] - rim).map(move |x| (x, y)));
    all.map(|(x, y)| {
        let index = (y * SIZE[0] + x) as usize;
        (x, y, index, depth[index])
    })
    .filter(|&(.., z)| z > 1e-4)
}

#[test]
fn turning_camera_on_standing_ground_gives_geometric_motion() {
    use oxel_ground_render::motion_known;
    let mut stage = Stage::new();
    stage.world = land(sandy());
    let settings = Settings {
        targets: true,
        ..Settings::default()
    };
    let cam0 = orbit(Location::ZERO, 0.2, 0.55, 12.);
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
    for (x, y, idx, z) in depths(&depth, 4) {
        let got = motion[idx];
        assert!(
            motion_known(got),
            "ground pixel ({x},{y}) had unknown motion {got:?}"
        );
        let p = unproject_px(inv1, x, y, z, SIZE);
        let Some(prev_px) = project_px(prev_vp, p, SIZE) else {
            continue;
        };
        let expected = centre(x, y) - prev_px;
        max_err = max_err.max(missed(got, expected));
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
    stage.world = land(sandy());
    let camera = orbit(Location::new(0., 1., 0.), 0., 0.25, 8.);
    let red = |dx: f32| {
        let look = painted([0.8, 0.2, 0.2], 0.5);
        upright([-0.9 + dx, 0.9 + dx], [-0.6, 0.6], 0., 1., look)
    };
    let mut solids = Solids::default();
    let shape = solids.shape(&stage.gpu, &red(0.), &QUAD);
    solids.restyle(&stage.renderer.kit(&stage.gpu)).unwrap();
    let settings = Settings {
        targets: true,
        ..Settings::default()
    };
    // The motion of each pixel with a depth after one more frame, and where its surface is.
    let moved = |stage: &mut Stage, solids: &mut Solids| {
        let (_, lens) = draw_settings(stage, &camera, SIZE, settings, solids);
        let snap = stage.renderer.targets().unwrap();
        let motion = read_motion(&stage.gpu, snap.motion);
        let depth = read_depth(&stage.gpu, snap.depth);
        let inv = lens.view_proj_f64.inverse();
        let pixels: Vec<_> = depths(&depth, 2)
            .map(|(x, y, idx, z)| (x, y, motion[idx], unproject_px(inv, x, y, z, SIZE)))
            .collect();
        (pixels, lens)
    };
    // How many pixels of the solid there are, and how far the worst misses a shift of `by` m.
    let solid = |pixels: &[(u32, u32, [f32; 2], glam::DVec3)], lens: &Lens, by: f64| {
        let shift = glam::DVec3::new(by, 0., 0.);
        let (mut count, mut worst) = (0usize, 0.0_f64);
        for &(x, y, got, p) in pixels.iter().filter(|(.., p)| p.y > 0.3) {
            assert!(motion_known(got), "unknown motion at ({x},{y})");
            let prev_px = project_px(lens.view_proj_f64, p - shift, SIZE).unwrap();
            worst = worst.max(missed(got, centre(x, y) - prev_px));
            count += 1;
        }
        (count, worst)
    };

    // Rigid 10 m/s translation along +X at 60 fps.
    let step = 10.0 / 60.0;
    solids.show([part(7, shape, Location::new(0., 1.2, 0.))]);
    draw_settings(&mut stage, &camera, SIZE, settings, &mut solids);
    solids.show([part(7, shape, Location::new(step, 1.2, 0.))]);
    let (pixels, lens) = moved(&mut stage, &mut solids);
    assert!(pixels.iter().all(|&(.., got, _)| motion_known(got)));
    let (solid_px, error) = solid(&pixels, &lens, step);
    assert!(solid_px > 2000, "only {solid_px} solid pixels");
    assert!(error < 0.1, "moving solid error {error:.4} px");
    let ground = pixels.iter().filter(|(.., p)| p.y < 0.05);
    let error = ground.map(|&(.., got, _)| missed(got, glam::DVec2::ZERO));
    let error = error.fold(0., f64::max);
    assert!(error < 0.01, "standing ground error {error:.4} px");

    // Moving vertices via reshape() while Part::at stays fixed.
    let deform = -0.12_f64;
    solids.reshape(&stage.gpu, shape, &red(deform as f32), &QUAD);
    let (pixels, lens) = moved(&mut stage, &mut solids);
    let (deform_px, error) = solid(&pixels, &lens, deform);
    assert!(deform_px > 2000, "only {deform_px} deformed pixels");
    assert!(error < 0.1, "deforming vertex error {error:.4} px");
}

/// The natural ground coloured by the height over the dirt of what shows, and whether it is dirt.
fn heights() -> Style {
    let natural = Style::natural();
    let own = natural
        .ground
        .replace("fn style_ground(", "fn natural_ground(");
    Style {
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

/// Thin snow used to lift the dirt showing through it: 1 cm of snow, 1 cm higher tracks.
#[test]
fn dirt_stays_where_it_is_while_snow_falls_on_it() {
    use oxel_ground::Material;
    const LARGE: [u32; 2] = [1280, 720];
    let mut stage = Stage::new();
    stage.style(heights());
    stage.world = Domain::new_with_pickup(|_: [f64; 2]| Column {
        height: 0.5,
        soil: [0.02, 0., 0.48, 0.],
        moisture: 0.12,
        ..Column::default()
    });
    let track = stage.world.pose().position.translated([-0.8, 0., 3.]);
    drive(&mut stage.world, 420, 0.4, false);
    // It looks at the level of the dirt, whatever comes to lie on it.
    let mut target = track;
    target.local[1] = 0.5;
    let camera = orbit(target, 0.35, 0.6, 1.2);
    let mut fallen = 0.;
    let mut under = |depth: f64| {
        stage
            .world
            .release_column(track, 14., depth - fallen, Material::Snow);
        fallen = depth;
        drive(&mut stage.world, 60, 0., true);
        let settings = Settings {
            targets: true,
            ..Settings::default()
        };
        // Prints come to the card a few at a time.
        for _ in 0..12 {
            draw_settings(&mut stage, &camera, LARGE, settings, &mut ());
        }
        read_half4(&stage.gpu, stage.renderer.targets().unwrap().albedo)
    };
    let bare = under(0.);
    let mut lifts = vec![];
    for depth in [0.005, 0.01, 0.03, 0.1] {
        let now = under(depth);
        let dirt: Vec<_> = now.iter().zip(&bare).filter(|(a, _)| a[1] > 0.5).collect();
        let lift: f64 = dirt.iter().map(|(a, b)| f64::from(a[0] - b[0])).sum();
        lifts.push((depth, dirt.len(), lift / dirt.len().max(1) as f64));
    }
    // Dirt showing at 10 mm depends on the driver's samples: 1013 pixels on a card, 876 without.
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

/// All the air counted as thick as at the ground: from 3 km a river was lost in blue haze.
#[test]
fn a_look_down_from_a_plane_shows_the_land_and_not_the_air() {
    let mut stage = Stage::new();
    stage.style(Style {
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
    });
    let skin = Arc::new(Ball);
    let mut veil = |over: f64| {
        stage.above = Some((skin.clone(), over));
        let image = stage.image();
        let [r, g, b, _] = image.get_pixel(SIZE[0] / 2, SIZE[1] / 2).0;
        // The screen gets it as sRGB.
        [r, g, b].map(linear)
    };
    let mut last = veil(20.);
    assert!(last[1] < 0.05, "{last:?} from a tree");
    let mut most = 0f64;
    for k in 1..=58 {
        // Up to an orbit of 450 km, a fifth higher each time.
        let over = 20. * 1000f64.powf(f64::from(k) / 40.);
        let now = veil(over);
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
/// Land beside a narrow inlet was orange: a teal its water never had was taken out.
#[test]
fn land_beside_a_narrow_inlet_keeps_its_colour() {
    let mut stage = Stage::new();
    stage.style(Style { ..plain() });
    let over = 6000.;
    stage.above = Some((Arc::new(Inlets), over));
    stage.whole = true;
    let there = Location {
        local: [0., over, 0.],
        ..Location::ZERO
    };
    let camera = orbit(there, 0., 0.7, 1.);
    stage.targets = true;
    let image = stage.seen(&camera, SIZE, &[]).unwrap();
    let camera = Orbit {
        yaw: 0.01,
        ..camera
    };
    let turned = stage.seen(&camera, SIZE, &[]).unwrap();
    check_flow(&stage, &image, &turned, false);
    let mut most = 0f64;
    let mut seen = 0;
    for p in image.pixels() {
        let [r, _, b] = [0, 1, 2].map(|k| linear(p.0[k]));
        if r > 0.02 {
            seen += 1;
            most = most.max(r / b);
        }
    }
    assert!(
        seen > 20_000 && most < 4.,
        "{seen} pixels, red {most} times blue"
    );
}

/// Mean and largest absolute difference of the colours in a rectangle.
fn region_diff(
    a: &RgbaImage,
    b: &RgbaImage,
    xs: std::ops::Range<u32>,
    ys: std::ops::Range<u32>,
) -> (f64, u8) {
    let corner = [xs.start, ys.start];
    let size = [xs.len() as u32, ys.len() as u32];
    let (mut sum, mut max_d) = (0.0, 0u8);
    for (pa, pb) in patch(a, corner, size).zip(patch(b, corner, size)) {
        for k in 0..3 {
            let d = pa[k].abs_diff(pb[k]);
            sum += f64::from(d);
            max_d = max_d.max(d);
        }
    }
    (sum / f64::from(3 * size[0] * size[1]).max(1.), max_d)
}
/// The upper half of the sky, but for a rim.
fn sky_diff(a: &RgbaImage, b: &RgbaImage) -> (f64, u8) {
    region_diff(a, b, 8..SIZE[0] - 8, 8..SIZE[1] / 2)
}

fn check_flow(stage: &Stage, before: &RgbaImage, image: &RgbaImage, sky: bool) {
    let targets = stage.renderer.targets().expect("motion was requested");
    let flow = read_motion(&stage.gpu, targets.motion);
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

/// A stage on flat sand with weather.
fn under_open_sky() -> Stage {
    let mut stage = Stage::new();
    stage.world = land(sandy());
    stage.world.set_weather(0., 15., false);
    stage
}
/// The picture at a time of the sky, which the renderer follows.
fn at_time(
    stage: &mut Stage,
    camera: &Orbit,
    clouds: &Clouds,
    time: f64,
    actors: &mut dyn Actors,
) -> RgbaImage {
    stage.time = time;
    let sky = Skylight {
        time,
        ..skylight(clouds.clone(), camera.eye())
    };
    stage.renderer.follow(&stage.gpu, Some(&sky), true);
    stage.among(camera, SIZE, &[], actors).expect("a picture")
}
/// A dark box 12 m in front of the camera.
fn blocker(stage: &Stage, camera: &Orbit, half: [f32; 3], colour: f32) -> Solids {
    let eye = camera.eye();
    let way = glam::DVec3::from_array(camera.target.relative_to(eye)).normalize();
    let at = eye.translated((way * 12.0).to_array());
    blocks(stage, half, [colour; 3], [at])
}

/// Reprojected clouds match a fresh march through a passing blocker, turns, jumps and cuts.
#[test]
fn cloud_reprojection_matches_fresh_and_clears_disocclusions() {
    let mut stage = under_open_sky();
    let clouds = stage.world.clouds();
    let camera = orbit(Location::new(0., 2., 0.), 0.4, -0.35, 8.);

    // The motion handed to a consumer, apart from the cloud pass's own filter.
    let mut old = None;
    for time in [0., 0.5] {
        let mut sky = Skylight {
            time,
            ..skylight(clouds.clone(), camera.eye())
        };
        sky.clouds.cover = 0.8;
        sky.clouds.pattern.drift([12., 0.], time);
        stage.renderer.follow(&stage.gpu, Some(&sky), true);
        let settings = Settings {
            targets: true,
            time,
            ..Default::default()
        };
        let (image, _) = draw_settings(&mut stage, &camera, SIZE, settings, &mut ());
        if let Some(before) = old.as_ref() {
            check_flow(&stage, before, &image, true);
        }
        old = Some(image);
    }
    let frame = |stage: &mut Stage, camera: &Orbit, step: u32, actors: &mut dyn Actors| {
        at_time(stage, camera, &clouds, f64::from(step) / 60., actors)
    };
    // 1. Fresh baseline reference without any blocker.
    stage.renderer.reset();
    let fresh = frame(&mut stage, &camera, 0, &mut ());

    // 2. Build steady temporal history for 4 frames with no blocker -> must match fresh closely.
    let mut steady = fresh.clone();
    for step in 1..=4 {
        steady = frame(&mut stage, &camera, step, &mut ());
    }
    let (mean, max) = sky_diff(&fresh, &steady);
    assert!(
        mean < 4.0,
        "temporal drift too high: mean {mean:.2}, max {max}"
    );

    // 3. Place a dark blocker in front of the center of the sky for 4 frames, then remove it.
    let mut wall = blocker(&stage, &camera, [2.2, 2.2, 0.5], 0.02);
    let mut occluded = fresh.clone();
    for step in 5..=8 {
        occluded = frame(&mut stage, &camera, step, &mut wall);
    }
    let hidden = |a: &RgbaImage| {
        let middle = (SIZE[0] / 3..SIZE[0] * 2 / 3, SIZE[1] / 5..SIZE[1] / 2);
        region_diff(&fresh, a, middle.0, middle.1)
    };
    // Confirm the blocker actually covered the center sky region.
    let (mean, _) = hidden(&occluded);
    assert!(mean > 25.0, "blocker did not cover sky: {mean:.1}");

    // Immediately remove blocker WITHOUT reset: disoccluded sky must recover on frame 1 with no ghost.
    let disoccluded = frame(&mut stage, &camera, 9, &mut ());
    let (mean, max) = hidden(&disoccluded);
    // Check signed brightness bias in the disoccluded box: a dark blocker ghost would drag mean negative.
    let corner = [SIZE[0] / 3, SIZE[1] / 5];
    let size = [SIZE[0] * 2 / 3 - corner[0], SIZE[1] / 2 - corner[1]];
    let pairs = patch(&disoccluded, corner, size).zip(patch(&fresh, corner, size));
    let signed: f64 = pairs
        .flat_map(|(a, b)| (0..3).map(move |k| f64::from(a[k]) - f64::from(b[k])))
        .sum();
    let bias = signed / f64::from(3 * size[0] * size[1]);
    assert!(
        mean < 4.0 && bias.abs() < 2.0,
        "ghost left after blocker disocclusion: mean {mean:.2}, bias {bias:+.2}, max {max}"
    );
    // Over 3 more frames every sub-pixel refreshes and converges back to steady quality.
    let mut recovered = disoccluded;
    for step in 10..=12 {
        recovered = frame(&mut stage, &camera, step, &mut ());
    }
    let (mean, max) = hidden(&recovered);
    assert!(
        mean < 1.5,
        "disoccluded region did not converge: mean {mean:.2}, max {max}"
    );

    // 4. Fast yaw turn (10 deg/frame for 5 frames): compare final frame against fresh reference.
    let mut turned = camera;
    let mut after_turn = fresh.clone();
    for step in 13..=17 {
        turned.yaw += 10.0_f64.to_radians();
        after_turn = frame(&mut stage, &turned, step, &mut ());
    }
    stage.renderer.reset();
    let fresh_turned = frame(&mut stage, &turned, 17, &mut ());
    let (mean, max) = sky_diff(&fresh_turned, &after_turn);
    assert!(
        mean < 7.0,
        "fast turn smeared/ghosted clouds: mean {mean:.2}, max {max}"
    );

    // 5. Sudden sun jump rejects stale cloud history immediately without reset().
    stage.sun(2.2, 0.25);
    let after_jump = frame(&mut stage, &turned, 18, &mut ());
    stage.renderer.reset();
    let fresh_jump = frame(&mut stage, &turned, 18, &mut ());
    let (mean, max) = sky_diff(&fresh_jump, &after_jump);
    assert!(
        mean < 1.0,
        "stale cloud lighting survived sun jump: mean {mean:.2}, max {max}"
    );

    // 6. G-buffer single-sample depth path (`targets: true`) renders two cloudy frames cleanly.
    let mut gbuffer = fresh_jump.clone();
    for step in 19..=20 {
        let settings = Settings {
            targets: true,
            time: f64::from(step) / 60.,
            ..Settings::default()
        };
        gbuffer = draw_settings(&mut stage, &turned, SIZE, settings, &mut ()).0;
    }
    let (mean, _) = sky_diff(&fresh_jump, &gbuffer);
    assert!(mean < 4.0, "gbuffer cloud path diverged: {mean:.2}");
}

/// Receding water on a sandy beach leaves a darker wet band that dries back over time.
#[test]
fn beach_wet_band_stays_dark_and_dries_over_time() {
    let mut stage = Stage::new();
    stage.picture.water.dries = 1.0;
    stage.picture.water.sheen = 0.5;
    let beach = |water_level: Option<f64>| {
        Domain::new_empty(move |[_, z]: [f64; 2]| Column {
            height: (-0.08 * z).clamp(-1.5, 1.5),
            soil: [0., 0.85, 0.05, 0.],
            moisture: 0.05,
            water_level,
            ..Column::default()
        })
    };
    let camera = orbit(Location::new(0., 0.0, 1.0), 0.0, 0.85, 4.5);
    // So many pictures, each `step` seconds after the one before. The last of them is returned.
    let run = |stage: &mut Stage, frames: u32, step: f64| {
        let shots = (0..frames).map(|_| {
            stage.time += step;
            stage.seen(&camera, SIZE, &[]).unwrap()
        });
        shots.last().unwrap()
    };
    // High tide covers z = 0..3; run two frames so the swash chart records the wet zone.
    stage.world = beach(Some(0.0));
    run(&mut stage, 3, 0.1);
    // Tide drops by 0.25 m, exposing freshly washed sand at z = 0.5..2.5.
    stage.world = beach(Some(-0.25));
    let wet = run(&mut stage, 1, 0.05);
    // Advance time well past `dries = 1.0 s` in <= 0.25 s steps so swash dries back out.
    run(&mut stage, 24, 0.2);
    let dry = run(&mut stage, 1, 0.);
    let anchor = stage.mesh.anchor;
    let lens = camera.lens(anchor, SIZE, 0.);
    let band_luma = |image: &RgbaImage| {
        let spots = (-4..=4).flat_map(|ix| (4..=14).map(move |iz| (ix, iz)));
        let seen = spots.map(|(ix, iz)| {
            let [x, z] = [0.2 * f64::from(ix), 0.15 * f64::from(iz)];
            luma(pixel_of(
                image,
                &lens,
                anchor,
                Location::new(x, -0.08 * z, z),
            ))
        });
        seen.sum::<f64>() / 99.
    };
    let (wet_luma, dry_luma) = (band_luma(&wet), band_luma(&dry));
    assert!(
        dry_luma > wet_luma + 4.,
        "wet sand band did not stay dark and dry back: wet={wet_luma:.1} dry={dry_luma:.1}"
    );
    // At the usual 45 s and 120 FPS drying goes on (no f16 stall), also once all water is gone.
    stage.picture.water.dries = 45.0;
    stage.picture.water.sheen = 8.0;
    stage.world = beach(Some(0.0));
    run(&mut stage, 3, 0.1);
    stage.world = beach(None);
    stage.style(Style {
        finish: "fn style_finish(uv:vec2f)->vec3f {
            let s = pool_swash(vec2f(0.0, 1.0));
            return vec3f(s.x, s.y, 0.0);
        }"
        .into(),
        ..Style::natural()
    });
    let wet_120 = run(&mut stage, 1, 1. / 120.);
    run(&mut stage, 600, 1. / 120.);
    let later_120 = run(&mut stage, 1, 0.);
    let [p0, p1] = [&wet_120, &later_120].map(|i| i.get_pixel(SIZE[0] / 2, SIZE[1] / 2));
    let (damp0, damp1) = (linear(p0[0]), linear(p1[0]));
    let (film0, film1) = (linear(p0[1]), linear(p1[1]));
    assert!(
        damp0 > 0.95 && (0.84..0.94).contains(&damp1) && film1 < 0.65 * film0,
        "swash drying stalled at 120 FPS or vanished when water left: damp {damp0:.3}->{damp1:.3}, film {film0:.3}->{film1:.3}"
    );
}

/// Ripples driven by `Settings::gravity` drift more slowly under Moon gravity than Earth gravity.
#[test]
fn ripples_drift_slower_under_lunar_gravity_in_shader() {
    let drift_under = |gravity: f64| {
        let mut pond = Pond::new();
        pond.stage.wind = [4., 0.];
        pond.stage.gravity = gravity;
        pond.stage.style(flat(
            "vec3f(0.)",
            "let r=water_ripples(w).slope; return vec3f(0.5+4.*r.x,0.5+4.*r.y,0.);",
            NO_DEPTHS,
        ));
        let a = pond.at(2.5, 1.0, &[]);
        pond.stage.time += 0.08;
        let b = pond.at(2.5, 1.0, &[]);
        differ(&a, &b)
    };
    let earth = drift_under(9.81);
    let moon = drift_under(1.62);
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
    stage.world = land(sandy());
    let mut clouds = stage.world.clouds();
    clouds.cover = 0.95;
    clouds.base = 2800.;
    let fresh_clouds = clouds.clone();
    let yaw = Orbit::default().yaw;
    let camera = |x| orbit(Location::new(x, 3000., 0.), yaw, -1.55, 800.);
    let mut sky = skylight(clouds, camera(0.).eye());
    assert_eq!(sky.look.mode, CloudMode::Store);
    let mut draw = |sky: &mut Skylight, x: f64| {
        let camera = camera(x);
        sky.eye = camera.eye();
        stage.renderer.reset();
        stage.renderer.follow(&stage.gpu, Some(sky), true);
        stage.seen(&camera, SIZE, &[]).expect("cloud picture")
    };
    // One jump of the sky's clock past the live puffs leaves all vapour and heat in the cells.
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
    sky.changes = Some(Arc::new(local));
    let hole = draw(&mut sky, 0.);
    sky.blows.clear();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("world");
    let open = || {
        let mut world = land(Column::default());
        world.open_store(&path, 77, 42, 1).unwrap();
        world
    };
    {
        let mut world = open();
        world.save_clouds(sky.changes.as_ref());
        world.flush_store().unwrap();
    }
    let away = draw(&mut sky, 40_000.);
    let back = draw(&mut sky, 0.);
    let change = |a: &RgbaImage, b: &RgbaImage| {
        let [a, b] = [a, b].map(|i| patch(i, [215, 110], [50, 50]));
        let all = a.zip(b).map(|(a, b)| f64::from(a[1].abs_diff(b[1])));
        all.sum::<f64>() / 2500.
    };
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
    assert!(change(&clear, &back) > 5.);
    assert!(change(&before, &hole) > 5.);
    // The old writer, cubes and renderer cache have all gone away.
    let mut fresh = fresh_clouds;
    sky.changes = open().load_clouds(&fresh).unwrap();
    sky.changes.as_ref().unwrap().align(&mut fresh);
    sky.clouds = fresh;
    let loaded = draw(&mut sky, 0.);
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
    let mut switched = |clouds: bool| {
        stage
            .renderer
            .follow_clouds(&stage.gpu, Some(&sky), true, clouds);
        stage.seen(&camera(0.), SIZE, &[]).expect("a sky")
    };
    let off = switched(false);
    assert!(change(&off, &clear) > 5.);
    assert!(change(&off, &switched(true)) > 5.);
}

/// Stripes finer than a pixel, against 64 samples on an 8 by 8 grid through the same passes.
#[test]
fn calm_converges_to_a_supersampled_ground_and_forgets_cuts() {
    use oxel_ground_render::Upscale;
    let mut stage = Stage::new();
    stage.style(Style {
        light: ALBEDO.into(),
        ground: "fn style_ground(g:Ground)->Material {
            let ink = select(0.15,0.75,fract(dot(g.p.xz,vec2f(3.7,1.3)))<0.35);
            return material(vec3f(ink),1.,0.,g.n);
        }"
        .into(),
        ..plain()
    });
    stage.world = land(Column::default());
    let camera = Orbit {
        target: Location::ZERO,
        yaw: 0.,
        pitch: 0.8,
        range: 8.,
        ..Default::default()
    };
    stage.mesh_at(camera.target);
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
    let error = |image: &RgbaImage| {
        let pairs = truth.iter().zip(image.as_raw()).step_by(4);
        let sum: f64 = pairs.map(|(v, &s)| (v - f64::from(s)).abs()).sum();
        sum / (truth.len() / 4) as f64
    };
    let (base, temporal) = (error(&four), error(&calm));
    assert!(
        temporal < 6. && temporal < base,
        "ground error to 64 samples in 8-bit levels, four {base:.3}, calm {temporal:.3}"
    );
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

/// A card behind the camera reaches black paint and glass only by reflection, on that draw.
#[test]
fn a_card_behind_the_camera_shows_in_paint_and_glass() {
    let mut stage = Stage::new();
    if !bounce::available(&stage.gpu) {
        return;
    }
    stage.world = land(Column::default());
    stage.rays = true;
    stage.picture.bounce = 1;
    stage.picture.finish.adapts = 0.;
    let camera = orbit(Location::new(0., 2., 0.), 0., 0., 5.);
    let side = camera.eye().relative_to(camera.target)[2].signum() as f32;
    let panel = |x, z: f32, colour, coat, rough| {
        let facing = if z > 0. { -side } else { side };
        let look = SolidVertex {
            coat,
            ..painted(colour, rough)
        };
        upright(x, [0.5, 3.5], z * side, facing, look)
    };
    let mut solids = Solids::default();
    let gpu = &stage.gpu;
    let black = panel([-2., -0.5], 0., [0.; 3], 1., 0.6);
    let paint = solids.shape(gpu, &black, &QUAD);
    let tinted = panel([-0.5, 0.5], 0., [0.012, 0.018, 0.022], 0., 0.06);
    let dark = solids.shape(gpu, &tinted, &QUAD);
    let pane = solids.glass(gpu, &panel([0.5, 2.], 0., [0.; 3], 0., 0.6), &QUAD);
    let red = panel([-7., 7.], 7., [0.95, 0., 0.], 0., 0.6);
    let card = solids.shape(gpu, &red, &QUAD);
    // A rail and gap just over a pixel wide: a centre ray sees a false coarse pattern.
    let pixel = camera.lens(Location::ZERO, SIZE, 0.).pixel_at(12.);
    let mut rails = Vec::new();
    let mut triangles = Vec::new();
    for i in -29..=29 {
        let first = rails.len() as u32;
        let mut strip = red;
        for v in &mut strip {
            let y = if v.position[1] < 2. { -0.3 } else { 0.3 };
            v.position[1] = 2. + pixel * (1.2 * i as f32 + y);
        }
        rails.extend(strip);
        triangles.extend(QUAD.map(|i| first + i));
    }
    let fence = solids.shape(gpu, &rails, &triangles);
    solids.restyle(&stage.renderer.kit(gpu)).unwrap();
    let mut image = |x, y| {
        let shown = [(paint, 0.), (dark, 0.), (pane, 0.), (card, x), (fence, y)];
        solids
            .show(shown.map(|(shape, x)| part(shape as u64 + 1, shape, Location::new(x, 0., 0.))));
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
            let blue = |im: &RgbaImage| im.get_pixel(x, y)[2];
            let b = blue(&slats);
            b > blue(&red).saturating_add(4) && b.saturating_add(4) < blue(&sky)
        })
        .count();
    assert!(
        mixed >= 32,
        "x={x}: only {mixed}/48 opaque glazing pixels see both rail and sky"
    );
}

/// Gravel in the air hides the paint, even where all four actor samples belong to the box.
#[test]
fn flying_gravel_keeps_its_colour_in_front_of_a_box() {
    let mut stage = Stage::new();
    if !bounce::available(&stage.gpu) {
        return;
    }
    stage.rays = true;
    stage.picture.bounce = 1;
    stage.style(Style {
        light: "fn style_light(m:Material,p:vec3f,n:vec3f,sun:f32,env:vec3f)->vec3f {
            return m.albedo;
        }"
        .into(),
        ..black_dust_on_white()
    });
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

/// A box halfway into dust, against the extinction integrated along each ray up to it.
#[test]
fn dust_hides_a_box_only_as_far_as_its_face() {
    use oxel_ground::sky::billows::{Cargo, bricks::Changes};
    let mut stage = Stage::new();
    stage.style(Style {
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
    });
    let at = Location::new(0., 8., 0.);
    let mut block = blocks(&stage, [4., 1.8, 1.], [1.; 3], [at]);
    // The pane over one half of the box is as white as the paint.
    let face = |x, z| upright(x, [-1.6, 1.6], z, -1., painted([0.5; 3], 0.));
    let pane = block.glass(&stage.gpu, &face([-3.8, -0.2], -1.01), &QUAD);
    let keyed = |shape: usize, at| part(shape as u64 + 1, shape, at);
    block.show([keyed(0, at), keyed(pane, at)]);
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
        changes: Some(Arc::new(local)),
        ..skylight(clouds, Location::ZERO)
    };
    // One depth per ray; a partly covered MSAA pixel mixes faces, as exercised below.
    stage.targets = true;
    let mut worst = 0_f64;
    let mut camera = orbit(at, 0., 0., 12.);
    for step in 0..5 {
        camera.target = at.translated([0.04 * f64::from(step), 0., 0.]);
        sky.eye = camera.eye();
        sky.time = f64::from(step) / 60.;
        stage.time = sky.time;
        stage.renderer.follow(&stage.gpu, Some(&sky), true);
        let image = stage.among(&camera, SIZE, &[], &mut block).unwrap();
        let (mut clear, mut hidden, mut partial) = (0, 0, 0);
        let mut errors = Vec::new();
        // Red is the light let through, green the reference, blue marks the box and its shade.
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
        worst = worst.max(errors[errors.len() * 99 / 100]);
    }
    // The pane alone disappears in the dust and shows again in front of the plume.
    stage.renderer.tuning()[0][0] = 1.;
    let [buried, near] = [at, at.translated([1.5, 0., -9.])].map(|place| {
        block.show([keyed(pane, place)]);
        let image = stage.among(&camera, SIZE, &[], &mut block).unwrap();
        linear(image.get_pixel(SIZE[0] / 2 + 40, SIZE[1] / 2)[0])
    });
    let lens = camera.lens(at, SIZE, 0.);
    let (_, ray) = lens.ray([280.5, 135.5]);
    let along = |z: f64| camera.eye().translated((ray * (z / ray.z)).to_array());
    let wall = |z| keyed(0, at.translated([-3., 0., z - camera.range + 1.]));
    // A one-pixel rail moves into the plume; its depth never reaches the cloud map.
    stage.renderer.tuning()[0][0] = 0.;
    let half = 0.4 * lens.pixel_at(7.5);
    let thin = block.shape(&stage.gpu, &face([-half, half], 0.), &QUAD);
    let mut rim = 0_f64;
    // A backing just behind it: 10 % and 20 % depth windows would take the dust behind.
    let crossing = [7.5, 8., 8.5, 9., 9.5, 10., 10.5, 11., 11.5, 12.];
    for (z, back) in crossing
        .map(|z| (z, 27.))
        .into_iter()
        .chain([(8., 8.5), (8., 9.5)])
    {
        block.show([wall(back), keyed(thin, along(z))]);
        let image = stage.among(&camera, SIZE, &[], &mut block).unwrap();
        let p = image.get_pixel(280, 135);
        assert!(p[2] > 128, "missed the narrow face at {z}");
        rim = rim.max((linear(p[0]) - linear(p[1])).abs());
    }

    // The brush away from the box must not bring its shade back.
    let brushed = |stage: &mut Stage, camera: &Orbit, at, radius, actors: &mut dyn Actors| {
        let settings = Settings {
            brush: Some((at, radius)),
            ..Default::default()
        };
        draw_settings(stage, camera, SIZE, settings, actors).0
    };
    block.show([keyed(0, at)]);
    let aside = at.translated([6., -8., 0.]);
    let image = brushed(&mut stage, &camera, aside, 0.25, &mut block);
    let shade = 2. * linear(image.get_pixel(280, 135)[2]) - 1.;

    stage.renderer.tuning()[0][0] = 1.;
    stage.targets = false;
    // Only the wall behind the rail, in dust at 16 m, reaches the reduced depth buffer.
    let rail = block.shape(&stage.gpu, &face([-2.02, -1.98], 4.), &QUAD);
    block.show([wall(27.), keyed(rail, at)]);
    let image = stage.among(&camera, SIZE, &[], &mut block).unwrap();
    let marked = image.pixels().filter(|p| p[1] > 128).map(|p| p[0]);
    let brightest = marked.max().expect("rail");

    // One pixel whose samples see red at 3 m, blue at 6 m and green, alone buried, at 27 m.
    stage.renderer.tuning()[0][0] = 2.;
    let first = block.shape(&stage.gpu, &face([0., 0.2], 0.), &QUAD);
    let second = block.shape(&stage.gpu, &face([0., 0.3], 0.), &QUAD);
    let mut middle = keyed(second, along(6.));
    middle.turn = glam::DQuat::from_rotation_z(PI / 2.).to_array();
    block.show([wall(27.), keyed(first, along(3.)), middle]);
    let image = stage.among(&camera, SIZE, &[], &mut block).unwrap();
    let [red, green, blue, _] = image.get_pixel(280, 135).0;

    // The edit brush is drawn over the picture, including the dust.
    stage.renderer.tuning()[0][0] = 1.;
    camera.target = at.translated([-1.75, -8., 3.]);
    camera.pitch = 1.5;
    camera.range = 16.;
    sky.eye = camera.eye();
    stage.renderer.follow(&stage.gpu, Some(&sky), true);
    let target = camera.target;
    let image = brushed(&mut stage, &camera, target, 2., &mut ());
    let brush = image.get_pixel(SIZE[0] / 2, SIZE[1] / 2);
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

#[test]
fn water_kinds_match_measured_spectral_hues() {
    use oxel_ground_render::{Water, WaterKind};
    let mut pond = Pond::new();
    // Each water's published hue, read from `water_medium(0,0,0).shine` in linear RGB.
    pond.stage.style(flat(
        "vec3f(0.)",
        "let m=water_medium(0.,0.,0.); return 4.*water_out(m.shine);",
        NO_DEPTHS,
    ));
    let mut mean_rgb = |kind: WaterKind| {
        pond.stage.picture = Picture {
            water: Water {
                kind,
                ..Water::default()
            },
            ..Picture::default()
        };
        mean_colour(&pond.at(2.5, 0.8, &[]))
    };
    let clear = mean_rgb(WaterKind::ClearMountain);
    let humic = mean_rgb(WaterKind::HumicForest);
    let glacial = mean_rgb(WaterKind::GlacialFlour);
    let muddy = mean_rgb(WaterKind::Muddy);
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

/// At 200 m the floor meshes are gone: turf alone, through a long lens, with a crest.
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
        fov: 0.08,
        ..orbit(Location::ZERO, 0., 0.08, 200.)
    };
    let mut render = |dense: f64, time: f64| {
        stage.picture.undergrowth.dense = dense;
        stage.time = time;
        stage.seen(&camera, SIZE, &[]).expect("a picture")
    };
    let flat = render(0., 0.);
    let full = render(1., 0.);
    let breeze = render(1., 0.21);
    let mean = |a: &RgbaImage, b: &RgbaImage, rows: std::ops::Range<u32>| {
        let n = rows.len() as f64 * f64::from(SIZE[0]);
        let mut delta = 0.;
        for y in rows {
            for x in 0..SIZE[0] {
                delta += f64::from(a[(x, y)][1].abs_diff(b[(x, y)][1]));
            }
        }
        delta / n
    };
    // New cover over the crest, and moving light on the sunlit tops below it.
    let skyline = mean(&flat, &full, 128..134);
    let light = mean(&full, &breeze, 150..235);
    let contrast = |image: &RgbaImage, dx: u32, dy: u32| {
        let mut change = 0.;
        for y in 150..235 {
            for x in 0..SIZE[0] - 1 {
                change += f64::from(image[(x, y)][1].abs_diff(image[(x + dx, y + dy)][1]));
            }
        }
        change / (85. * f64::from(SIZE[0] - 1))
    };
    let stripes = |image| contrast(image, 0, 1) / contrast(image, 1, 0);
    assert!(skyline > 2. && light > 0.8, "{skyline:.3}, {light:.3}");
    assert!(
        stripes(&full) < 0.65 * stripes(&flat),
        "parallel bands in pasture"
    );
}

/// Blades, tree cover and soil labels stop at a steep face sharing vertices with its slope.
#[test]
fn turf_crowns_and_labels_stop_at_the_cut() {
    let mut stage = Stage::new();
    stage.style(Style {
        ground: "fn style_ground(g:Ground)->Material {
            return material(vec3f(g.turf.x,g.crowns,g.label_fit),1.,0.,g.n);
        }"
        .into(),
        light: ALBEDO.into(),
        ..plain()
    });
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
            fov: 0.011,
            ..orbit(Location::new(x, y, 0.), 0.5 * PI, pitch, 224.)
        };
        let image = stage.seen(&camera, SIZE, &[]).expect("a picture");
        let mut sums = [0u32; 3];
        let (w, h) = (42, 15);
        for p in patch(&image, [SIZE[0] / 2 - w, SIZE[1] / 2 - h], [2 * w, 2 * h]) {
            (0..3).for_each(|k| sums[k] += u32::from(p[k]));
        }
        sums.map(|s| s / (4 * w * h))
    };
    let face = sample(0., 0.6, 0.04);
    let pasture = sample(3., 1.86, 0.27);
    let shown = format!("turf crowns labels on rock {face:?}, on the slope {pasture:?}");
    assert!(face.iter().all(|&v| v < 20), "{shown}");
    assert!(pasture.iter().all(|&v| v > 120), "{shown}");
}
