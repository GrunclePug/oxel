//! Draws plants on the ground offscreen, on a graphics card or on Mesa's lavapipe.
use anyhow::Result;
use oxel_ground::{Column, Domain, Location, Mesh};
use oxel_ground_render::{
    Actors, Floor, Gpu, Kit, Part, Renderer, Scene, Settings, SolidVertex, Solids, Style, Sun,
    camera::Orbit,
    crowd::{Picture, Pictures},
    crowd_floor::{Cut, Growth, Kind, Plant, Stands},
    offscreen,
};
use wgpu::{CommandEncoder, RenderPass};

const SIZE: [u32; 2] = [480, 320];
/// Cells along a tile, and its width in metres.
const SIDE: i128 = 64;
const WIDE: f64 = 9.;

/// Plants, and a board that may lie on them.
struct Meadow {
    floor: Floor,
    board: Solids,
}
impl Actors for Meadow {
    fn restyle(&mut self, kit: &Kit<'_>) -> Result<()> {
        self.floor.restyle(kit)?;
        self.board.restyle(kit)
    }
    fn prepare(&mut self, gpu: &Gpu, scene: &Scene<'_>) {
        self.board.prepare(gpu, scene);
    }
    fn floored(&self) -> bool {
        self.floor.floored()
    }
    fn touch(&self, pass: &mut RenderPass<'_>, _: bool) {
        self.board.shadow(pass, 0);
    }
    fn grow(
        &mut self,
        gpu: &Gpu,
        cmd: &mut CommandEncoder,
        scene: &Scene<'_>,
        on: &mut Growth<'_>,
    ) {
        self.floor.grow(gpu, cmd, scene, on);
    }
    fn opaque(&self, pass: &mut RenderPass<'_>) {
        self.floor.opaque(pass);
    }
}

/// A square sheet with a side of 0.5 m that stands on its foot, seen along Z.
fn sheet() -> (Vec<u8>, Vec<u16>) {
    let mut corners = vec![];
    for (x, y) in [
        (-0.25, 0.),
        (0.25, 0.),
        (0.25, 0.25),
        (-0.25, 0.25),
        (0.25, 0.5),
        (-0.25, 0.5),
    ] {
        let at = |v: f64| ((v * 8192.) as i16).to_le_bytes();
        for v in [x, y, 0.] {
            corners.extend(at(v));
        }
        // Among the first of its pieces.
        corners.extend(98_i16.to_le_bytes());
        corners.extend([0; 4]);
        corners.extend([0, 128, 0, 128]);
        corners.extend([0, 127, 0, 0]);
        corners.extend([0, 255, 128, 128]);
    }
    (corners, vec![0, 1, 2, 0, 2, 3, 3, 2, 4, 3, 4, 5])
}
fn sheets(shows: [f32; 2], whole: [f32; 2]) -> Kind {
    Kind {
        radius: 0.25,
        high: 0.5,
        stands: Stands::Plant,
        cuts: vec![Cut {
            first: 0,
            count: 12,
            base: 0,
            until: 1.,
        }],
        shows,
        whole,
        rough: 1.,
        through: 0.,
        shades: false,
        grows: 12.,
        dyes: [[0., 1., 0.]; 2],
        lush: [1.; 3],
    }
}
struct Stage {
    gpu: Gpu,
    renderer: Renderer,
    world: Domain,
    mesh: Mesh,
    meadow: Meadow,
    time: f64,
}
impl Stage {
    fn new(plants: &[Plant], shows: [f32; 2], tiles: std::ops::Range<i128>) -> Self {
        let gpu = Gpu::new(&wgpu::Instance::default(), None)
            .expect("a graphics driver, which may be Mesa's lavapipe");
        // Nothing but the plants has a colour, and it is the same in shade and sun.
        let style = Style {
            name: "Outline".into(),
            light: "fn style_light(m:Material, p:vec3f, n:vec3f, sun:f32, env:vec3f)->vec3f { return m.albedo; }".into(),
            ground: "fn style_ground(g:Ground)->Material { return material(vec3f(0.),1.,0.,g.n); }".into(),
            sky: "fn style_sky(ray:vec3f)->vec3f { return vec3f(0.); }".into(),
            air: "fn style_air(p:vec3f,c:vec3f)->vec3f { return c; }".into(),
            finish: "fn style_finish(uv:vec2f)->vec3f { return behind_at(uv); }".into(),
            ..Style::natural()
        };
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let renderer = Renderer::new(&gpu, SIZE, format, style, Sun::default(), None)
            .expect("the style compiles");
        let mut world = Domain::new_empty(|_: [f64; 2]| Column {
            soil: [0., 0.5, 0., 0.],
            ..Column::default()
        });
        world.step_empty(1. / 60., Location::ZERO);
        let mut floor = Floor::default();
        (floor.side, floor.dense, floor.reach) = (SIDE, 1., 1.);
        let white = |v| image::RgbImage::from_pixel(8, 8, image::Rgb([v, v, 255]));
        let page = Picture {
            colour: white(255),
            relief: white(128),
        };
        floor.wear(Pictures::new(&gpu.device, &gpu.queue, &[], &[page]).expect("a square"));
        let (corners, indices) = sheet();
        floor.shapes(&gpu, &corners, &indices, &[sheets(shows, [1000., 2000.])]);
        for z in tiles.clone() {
            for x in tiles.clone() {
                assert!(floor.lay(&gpu, [x, z], plants));
            }
        }
        let mut meadow = Meadow {
            floor,
            board: Solids::default(),
        };
        let corner = |x: f32, y: f32, z: f32| SolidVertex {
            position: [x, y, z],
            normal: [0., 1., 0.],
            colour: [0.; 3],
            rough: 1.,
            metal: 0.,
            glow: 0.,
            coat: 0.,
        };
        let board = [
            corner(-2., 0., -2.),
            corner(2., 0., -2.),
            corner(2., 0., 2.),
            corner(-2., 0., 2.),
        ];
        meadow.board.shape(&gpu, &board, &[0, 1, 2, 0, 2, 3]);
        meadow
            .restyle(&renderer.kit(&gpu))
            .expect("the plants compile with the style");
        Self {
            gpu,
            renderer,
            world,
            mesh: Mesh::default(),
            meadow,
            time: 0.,
        }
    }
    /// How green the picture is, as a share of it.
    fn green(&mut self, camera: &Orbit) -> f64 {
        self.world.mesh(camera.target, 1800., 2, &mut self.mesh);
        let lens = camera.lens(self.mesh.anchor, SIZE, f64::MIN);
        let target = offscreen(&self.gpu.device, SIZE);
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
            settings: Settings {
                time: self.time,
                ..Settings::default()
            },
        };
        self.renderer.draw(
            &self.gpu,
            &mut commands,
            &target.create_view(&Default::default()),
            scene,
            &mut self.meadow,
        );
        self.gpu.queue.submit([commands.finish()]);
        let image = self.gpu.screenshot(&target).expect("the pixels come back");
        let sum: f64 = image.pixels().map(|p| f64::from(p.0[1]) / 255.).sum();
        sum / f64::from(SIZE[0] * SIZE[1])
    }
    fn beside(&self) -> Orbit {
        Orbit {
            target: Location::new(4.5, 0.25, 4.5),
            yaw: 0.,
            pitch: 0.03,
            range: 6.,
            ..Orbit::chase(self.world.pose())
        }
    }
    /// Go on so many seconds in so many steps for each, with the board at a height or away.
    fn go_on(&mut self, seconds: f64, rate: f64, board: Option<f64>) {
        self.meadow.board.show(board.map(|high| Part {
            key: 1,
            shape: 0,
            at: Location::new(4.5, high, 4.5),
            turn: [0., 0., 0., 1.],
        }));
        for _ in 0..(seconds * rate).round() as usize {
            self.time += 1. / rate;
            self.green(&self.beside());
        }
    }
}
fn at(x: f64, z: f64, rank: f64) -> Plant {
    let place = |v: f64| (v / WIDE * 65536.) as u32;
    [
        place(x) | place(z) << 16,
        u32::from_le_bytes([0, 0, 100, 128]),
        (rank * 65535.) as u32 | 255 << 16,
    ]
}

/// Whatever comes down on plants presses them flat, and they rise again: quickly where they
/// were only bent, and hardly where they were crushed. How often pictures are drawn makes no
/// difference.
#[test]
fn plants_give_way_to_a_body_and_rise_again() {
    let row: Vec<Plant> = (0..5)
        .map(|i| at(3.5 + 0.5 * f64::from(i), 4.5, 0.1))
        .collect();
    let after = [15., 240.].map(|rate| {
        let mut stage = Stage::new(&row, [100., 200.], 0..1);
        stage.go_on(0.2, rate, None);
        let camera = stage.beside();
        let whole = stage.green(&camera);
        assert!(whole > 0.02, "nothing grew: {whole}");
        // Two hands above the ground: they bend, and rise within seconds.
        stage.go_on(0.4, rate, Some(0.25));
        stage.go_on(0.2, rate, None);
        let bent = stage.green(&camera) / whole;
        assert!((0.35..0.8).contains(&bent), "{bent} of it stands");
        stage.go_on(6., rate, None);
        let again = stage.green(&camera) / whole;
        assert!(again > 0.93, "only {again} rose");
        // On the ground: they are crushed, and lie for minutes.
        stage.go_on(0.4, rate, Some(0.));
        stage.go_on(2., rate, None);
        let soon = stage.green(&camera) / whole;
        stage.time += 60.;
        let minute = stage.green(&camera) / whole;
        assert!(soon < 0.45 && minute < 0.5, "{soon} and then {minute}");
        stage.time += 3000.;
        stage.green(&camera);
        let healed = stage.green(&camera) / whole;
        assert!(healed > 0.85, "{healed}");
        [bent, soon, minute]
    });
    for (few, many) in after[0].iter().zip(after[1]) {
        assert!((few - many).abs() < 0.06, "{after:?}");
    }
}

/// They rise by a ten-thousandth in a frame, which must not be lost when it is rounded.
#[test]
fn what_is_crushed_heals_in_small_steps() {
    let row: Vec<Plant> = (0..5)
        .map(|i| at(3.5 + 0.5 * f64::from(i), 4.5, 0.1))
        .collect();
    let mut stage = Stage::new(&row, [100., 200.], 0..1);
    stage.go_on(0.2, 15., None);
    let camera = stage.beside();
    stage.go_on(0.4, 15., Some(0.));
    stage.go_on(6., 5., None);
    let soon = stage.green(&camera);
    stage.go_on(250., 5., None);
    let later = stage.green(&camera);
    assert!(later > 1.25 * soon, "{soon} and after four minutes {later}");
}
/// A track is still there for whoever goes away and comes back.
#[test]
fn a_track_stays_behind() {
    let row: Vec<Plant> = (0..5)
        .map(|i| at(3.5 + 0.5 * f64::from(i), 4.5, 0.1))
        .collect();
    let mut stage = Stage::new(&row, [100., 200.], 0..1);
    stage.go_on(0.2, 15., None);
    let camera = stage.beside();
    let whole = stage.green(&camera);
    stage.go_on(0.4, 15., Some(0.));
    stage.go_on(1., 15., None);
    let crushed = stage.green(&camera);
    for x in [30., 60., 80., 40.] {
        stage.time += 1. / 15.;
        stage.green(&Orbit {
            target: camera.target.translated([x, 0., 0.]),
            ..stage.beside()
        });
    }
    let again = stage.green(&camera);
    assert!(
        crushed < 0.5 * whole && again < 0.65 * whole,
        "{again} of {whole}"
    );
}
/// Of a plant far away only some pieces are left, but those stay as long as it does.
#[test]
fn a_plant_keeps_its_first_pieces() {
    let dice = |i: u32, k: usize| (f64::from(i) * [0.819_173, 0.671_044][k]).fract();
    let plants: Vec<Plant> = (0..60)
        .map(|i| at(WIDE * dice(i, 0), WIDE * dice(i, 1), 0.))
        .collect();
    let mut stage = Stage::new(&plants, [100., 200.], -2..2);
    stage.meadow.floor.shapes(
        &stage.gpu,
        &sheet().0,
        &sheet().1,
        &[sheets([100., 200.], [5., 10.])],
    );
    let far = Orbit {
        range: 30.,
        pitch: 0.3,
        ..stage.beside()
    };
    assert!(stage.green(&far) > 0.02);
}

/// From near to far most plants go, one by one, and those that stay cover for them.
#[test]
fn thinning_keeps_the_cover() {
    let dice = |i: u32, k: usize| (f64::from(i) * [0.819_173, 0.671_044, 0.549_7][k]).fract();
    let plants: Vec<Plant> = (0..120)
        .map(|i| at(WIDE * dice(i, 0), WIDE * dice(i, 1), dice(i, 2)))
        .collect();
    let mut stage = Stage::new(&plants, [12., 400.], -12..12);
    let mut last: Option<f64> = None;
    let mut first = None;
    for step in 0..30 {
        let range = 9. * 1.055_f64.powi(step);
        let camera = Orbit {
            target: Location::new(0.3, 0., 0.3),
            yaw: 0.,
            pitch: 0.5,
            range,
            ..Orbit::chase(stage.world.pose())
        };
        let green = stage.green(&camera);
        if let Some(last) = last {
            assert!(
                (green / last - 1.).abs() < 0.12,
                "a jump at {range} m: {last} to {green}"
            );
        }
        last = Some(green);
        first.get_or_insert(green);
    }
    let (first, last) = (first.unwrap(), last.unwrap());
    // One in ten is left there, on average over the picture.
    assert!(
        (0.4..1.3).contains(&(last / first)),
        "{first} became {last}"
    );
}
