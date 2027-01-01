//! Draws plants on the ground offscreen, on a graphics card or on Mesa's lavapipe.
mod bounce;

use anyhow::Result;
use oxel_ground::{Column, Domain, Location, Mesh};
use oxel_ground_render::{
    Actors, Floor, Gpu, Kit, Part, Renderer, Scene, Settings, SolidVertex, Solids, Style, Sun,
    camera::Orbit,
    crowd::{Picture, Pictures},
    crowd_floor::{Cut, Growth, Kind, Plant, Stands},
    motion_known, offscreen,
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
    show_board: bool,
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
    fn floor_pressed(&self) -> bool {
        self.floor.pressed()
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
    fn candidates(&self, list: &mut oxel_ground_render::Candidates) {
        self.floor.candidates(list);
    }
    fn selected(
        &self,
        pass: &mut RenderPass<'_>,
        draws: &mut oxel_ground_render::Indirect<'_>,
        gbuffer: bool,
    ) {
        self.floor.selected(pass, draws, gbuffer);
    }
    fn opaque(&self, pass: &mut RenderPass<'_>) {
        if self.show_board {
            self.board.opaque(pass);
        }
        self.floor.opaque(pass);
    }
    fn opaque_gbuffer(&self, pass: &mut RenderPass<'_>) {
        if self.show_board {
            self.board.opaque_gbuffer(pass);
        }
        self.floor.opaque_gbuffer(pass);
    }
    fn finish_picture(&mut self, encoder: &mut CommandEncoder) {
        self.floor.finish_picture(encoder);
        self.board.finish_picture(encoder);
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
    around: Option<Location>,
    meadow: Meadow,
    occlusion: bool,
    time: f64,
}
impl Stage {
    fn new(plants: &[Plant], shows: [f32; 2], tiles: std::ops::Range<i128>) -> Self {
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
        Self::of(style, sheet(), sheets(shows, [1000., 2000.]), plants, tiles)
    }
    /// A meadow of one kind in some style.
    fn of(
        style: Style,
        (corners, indices): (Vec<u8>, Vec<u16>),
        kind: Kind,
        plants: &[Plant],
        tiles: std::ops::Range<i128>,
    ) -> Self {
        let gpu = Gpu::new(&wgpu::Instance::default(), None)
            .expect("a graphics driver, which may be Mesa's lavapipe");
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
        floor.shapes(&gpu, &corners, &indices, &[kind]);
        for z in tiles.clone() {
            for x in tiles.clone() {
                assert!(floor.lay(&gpu, [x, z], plants));
            }
        }
        let mut meadow = Meadow {
            floor,
            board: Solids::default(),
            show_board: false,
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
            around: None,
            meadow,
            occlusion: false,
            time: 0.,
        }
    }
    /// How green the picture is, as a share of it.
    fn green(&mut self, camera: &Orbit) -> f64 {
        let image = self.picture(camera);
        let sum: f64 = image.pixels().map(|p| f64::from(p.0[1]) / 255.).sum();
        sum / f64::from(SIZE[0] * SIZE[1])
    }
    fn picture(&mut self, camera: &Orbit) -> image::RgbaImage {
        let target = self.draw(camera);
        self.gpu.screenshot(&target).expect("the pixels come back")
    }
    fn draw(&mut self, camera: &Orbit) -> wgpu::Texture {
        self.draw_with_targets(camera, false)
    }
    fn draw_with_targets(&mut self, camera: &Orbit, targets: bool) -> wgpu::Texture {
        self.draw_with_light(camera, targets, false)
    }
    fn draw_with_light(&mut self, camera: &Orbit, targets: bool, rays: bool) -> wgpu::Texture {
        // The ground stays as it is.
        if self.around != Some(camera.target) {
            self.world.mesh(camera.target, 1800., 2, &mut self.mesh);
            self.around = Some(camera.target);
        }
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
                targets,
                rays,
                picture: oxel_ground_render::Picture {
                    bounce: u32::from(rays),
                    ..Default::default()
                },
                culling: oxel_ground_render::Culling {
                    occlusion: self.occlusion,
                    ..Default::default()
                },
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
        target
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
            self.draw(&self.beside());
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

/// The shaded side of a fallen branch, seen almost along the grain.
/// Change only the blue sky in the reflection to separate it from diffuse light.
#[test]
fn fallen_wood_reflects_the_sky_when_wet() {
    let style = Style {
        sky: "fn style_sky(ray:vec3f)->vec3f { return frame.tuning[0].rgb; }".into(),
        air: "fn style_air(p:vec3f,c:vec3f)->vec3f { return c; }".into(),
        finish: "fn style_finish(uv:vec2f)->vec3f { return behind_at(uv); }".into(),
        ..Style::natural()
    };
    let kind = Kind {
        stands: Stands::Solid,
        rough: 0.92,
        dyes: [[0.082, 0.072, 0.059]; 2],
        ..sheets([34., 110.], [1., 2.])
    };
    // Turn the face away from the sun, with its centre 25 cm above the soil.
    let (mut corners, indices) = sheet();
    for v in corners.as_chunks_mut::<24>().0 {
        let x = i16::from_le_bytes([v[0], v[1]]);
        let y = i16::from_le_bytes([v[2], v[3]]);
        v[0..2].copy_from_slice(&(3 * x / 5).to_le_bytes());
        v[2..4].copy_from_slice(&(2048 + 4 * x / 5).to_le_bytes());
        v[4..6].copy_from_slice(&(2048 - y).to_le_bytes());
        v[16..19].copy_from_slice(&[(-102_i8) as u8, 76, 0]);
    }
    let mut wood = at(4.5, 4.5, 0.);
    wood[2] = 0; // under the canopy
    let mut stage = Stage::of(style, (corners, indices), kind, &[wood], 0..1);
    let camera = Orbit {
        pitch: 0.21,
        range: 1.2,
        ..stage.beside()
    };
    for rays in [false, true] {
        if rays && !bounce::available(&stage.gpu) {
            continue;
        }
        let [dry, wet] = [0., 1.].map(|spots| {
            stage.renderer.weather(
                &stage.gpu,
                &oxel_ground::sky::Lately {
                    spots,
                    ..Default::default()
                },
            );
            let [dark, blue] = [0., 3.].map(|sky| {
                stage.renderer.tuning()[0][2] = sky;
                let target = stage.draw_with_light(&camera, rays, rays);
                let image = stage.gpu.screenshot(&target).unwrap();
                let centre = image::imageops::crop_imm(&image, 234, 157, 12, 6).to_image();
                centre
                    .pixels()
                    .map(|p| ((f64::from(p[2]) / 255. + 0.055) / 1.055).powf(2.4))
                    .sum::<f64>()
                    / 72.
            });
            (blue - dark) / 3.
        });
        println!("rays {rays}, reflected blue: dry {dry:.5}, wet {wet:.5}");
        assert!(
            wet > 0.01 && dry.abs() < 0.0015,
            "rays {rays}: dry {dry}, wet {wet}"
        );
    }
}

/// A patch behind the camera is visible only via the deferred compute mirror pass
/// on a glossy panel facing back at it. Removing its tile should clear that reflection too.
#[test]
fn a_mirror_sees_grass_until_its_tile_goes() {
    let style = Style {
        ground: "fn style_ground(g:Ground)->Material { return material(vec3f(0.),1.,0.,g.n); }"
            .into(),
        sky: "fn style_sky(ray:vec3f)->vec3f { return vec3f(0.); }".into(),
        clouds: "fn style_clouds(ray:vec3f,clear:vec3f,cloud:vec4f)->vec3f { return clear; }"
            .into(),
        air: "fn style_air(p:vec3f,c:vec3f)->vec3f { return c; }".into(),
        finish: "fn style_finish(uv:vec2f)->vec3f { return behind_at(uv); }".into(),
        ..Style::natural()
    };
    let (mut corners, indices) = sheet();
    for corner in corners.as_chunks_mut::<24>().0 {
        let high = i16::from_le_bytes([corner[2], corner[3]]);
        corner[4..6].copy_from_slice(&(high / 2).to_le_bytes());
    }
    let kind = Kind {
        shades: true,
        ..sheets([1000., 2000.], [1000., 2000.])
    };
    let mut stage = Stage::of(style, (corners, indices), kind, &[at(4.5, 4.5, 0.)], 0..1);
    // Keep one distant tile laid so lifting [0, 0] exercises the empty-pass clear
    // rather than shrinking the grass map to 1x1.
    assert!(
        stage
            .meadow
            .floor
            .lay(&stage.gpu, [20, 20], &[at(4.5, 4.5, 0.)])
    );
    if !bounce::available(&stage.gpu) {
        return;
    }
    let probe = Orbit {
        target: Location::new(4.5, 1.8, 4.5),
        yaw: 0.,
        pitch: 0.,
        range: 1.5,
        following: false,
        align: false,
        ..Orbit::default()
    };
    let side = probe.eye().relative_to(probe.target)[2].signum();
    let target_z = 4.5 - 3. * side;
    let camera = Orbit {
        target: Location::new(4.5, 1.8, target_z),
        ..probe
    };
    let normal = [0., -0.2425_f32, 0.9701 * side as f32];
    let panel = [(-3., 0.5), (3., 0.5), (3., 4.), (-3., 4.)].map(|(x, y)| SolidVertex {
        position: [x, y, 0.],
        normal,
        colour: [1.; 3],
        metal: 1.,
        rough: 0.06,
        ..Default::default()
    });
    let mirror = stage
        .meadow
        .board
        .shape(&stage.gpu, &panel, &[0, 1, 2, 0, 2, 3]);
    stage.meadow.show_board = true;
    stage.meadow.board.show([Part {
        key: 99,
        shape: mirror,
        at: Location::new(4.5, 0., target_z),
        turn: [0., 0., 0., 1.],
    }]);
    let green = |stage: &mut Stage| {
        let target = stage.draw_with_light(&camera, false, true);
        let image = stage.gpu.screenshot(&target).expect("colour");
        image
            .pixels()
            .filter(|p| p[1] > p[0].saturating_add(15))
            .count()
    };
    for _ in 0..4 {
        green(&mut stage);
    }
    let blades = green(&mut stage);
    assert!(blades > 200, "{blades} pixels of grass");
    stage.meadow.floor.lift([0, 0]);
    assert_eq!(green(&mut stage), 0);
}

/// Move the green sheet back onto the last picture. Its middle must land on the old
/// middle as well, even when the new sheet fits entirely inside the old one.
#[test]
fn floor_motion_follows_wind_pressure_and_new_tiles() {
    use glam::Vec2;
    let plant = [at(4.5, 4.5, 0.1)];
    let mut stage = Stage::new(&plant, [100., 200.], 0..1);
    let mut camera = stage.beside();
    camera.range = 3.;
    // One quad, so the centre of area follows the same point when the tip bends.
    let (mut corners, _) = sheet();
    let indices = [0, 1, 4, 0, 4, 5];
    for corner in corners.as_chunks_mut::<24>().0 {
        let y = i16::from_le_bytes([corner[2], corner[3]]);
        corner[20] = (i32::from(y) * 255 / 4096) as u8;
    }
    let draw = |stage: &mut Stage, previous: Option<&image::RgbaImage>| {
        let target = stage.draw_with_targets(&camera, true);
        let image = stage.gpu.screenshot(&target).expect("colour");
        let motion = stage
            .gpu
            .read_pixels(stage.renderer.targets().expect("targets").motion)
            .expect("motion");
        let green = |p: &image::Rgba<u8>| p[1] > 127;
        let mut count = 0;
        let mut misses = 0;
        let mut back = Vec2::ZERO;
        let mut movement = 0_f32;
        for ((x, y, p), &v) in image
            .enumerate_pixels()
            .zip(bytemuck::cast_slice::<_, [f32; 2]>(&motion))
        {
            if !green(p) {
                continue;
            }
            count += 1;
            assert_eq!(motion_known(v), previous.is_some(), "at {x},{y}: {v:?}");
            if let Some(old) = previous {
                let to = Vec2::new(x as f32, y as f32) - Vec2::from(v);
                back += to;
                movement = movement.max(Vec2::from(v).length());
                let [u, v] = to.round().as_uvec2().to_array();
                misses += usize::from(!old.get_pixel_checked(u, v).is_some_and(green));
            }
        }
        assert!(count > 500, "only {count} green pixels");
        if let Some(old) = previous {
            let mut centre = Vec2::ZERO;
            let mut was = 0;
            for (x, y, _) in old.enumerate_pixels().filter(|(_, _, p)| green(p)) {
                centre += Vec2::new(x as f32, y as f32);
                was += 1;
            }
            let error = (back / count as f32).distance(centre / was as f32);
            assert!(
                misses * 20 < count && error < 1.5,
                "{misses}/{count} misses, {error} px off"
            );
        }
        (image, movement)
    };
    let mut kind = sheets([100., 200.], [1000., 2000.]);
    kind.cuts[0].count = indices.len() as u32;
    for stands in [Stands::Plant, Stands::Blades, Stands::Cloth] {
        kind.stands = stands;
        stage
            .meadow
            .floor
            .shapes(&stage.gpu, &corners, &indices, std::slice::from_ref(&kind));
        stage.meadow.floor.wind = if stands != Stands::Cloth {
            [12., 0.]
        } else {
            [0.; 2]
        };
        stage.meadow.board.show([]);
        stage.time += 5.;
        let (standing, _) = draw(&mut stage, None);
        stage.meadow.floor.wind = [0.; 2];
        stage.time += 0.27;
        let (still, wind) = draw(&mut stage, Some(&standing));
        if stands != Stands::Cloth {
            assert!(wind > 10., "gust moved only {wind} px");
        }
        stage.meadow.board.show([Part {
            key: 1,
            shape: 0,
            at: Location::new(4.5, 0.25, 4.5),
            turn: [0., 0., 0., 1.],
        }]);
        stage.time += 0.02;
        let (pressed, down) = draw(&mut stage, Some(&still));
        assert!(down > 15., "pressed down only {down} px");
        let (_, held) = draw(&mut stage, Some(&pressed));
        assert!(held < 0.01, "held sheet moved {held} px");
        assert!(stage.meadow.floor.lay(&stage.gpu, [0, 0], &plant));
        draw(&mut stage, None);
    }
}

/// A leaf whose stem stands beside a tyre track may hang over it.
/// The track cannot catch just one corner of that leaf in mid-air.
#[test]
fn an_old_track_does_not_catch_an_overhanging_reed() {
    let mut stage = Stage::new(&[at(6.9, 4.5, 0.)], [100., 200.], 0..1);
    let mut camera = stage.beside();
    camera.target = Location::new(6.5, 2.16, 4.5);
    camera.pitch = 0.;
    camera.range = 1.5;
    // Isolate the tip. It crosses the edge of the board at x = 6.5,
    // forty centimetres away from the root.
    let (mut corners, indices) = sheet();
    for v in corners.as_chunks_mut::<24>().0 {
        let read = |k| f32::from(i16::from_le_bytes([v[k], v[k + 1]])) / 8192.;
        let x = -0.4 + 0.7 * read(0);
        let y = 2.1 + 0.24 * read(2);
        v[..2].copy_from_slice(&((x * 8192.) as i16).to_le_bytes());
        v[2..4].copy_from_slice(&((y * 8192.) as i16).to_le_bytes());
    }
    let mut kind = sheets([100., 200.], [1000., 2000.]);
    kind.high = 2.3;
    kind.radius = 0.6;
    stage
        .meadow
        .floor
        .shapes(&stage.gpu, &corners, &indices, &[kind]);
    let upright = stage.green(&camera);
    stage.go_on(0.2, 30., Some(0.03));
    let under = stage.green(&camera);
    stage.go_on(0.2, 30., None);
    let free = stage.green(&camera);
    eprintln!("overhanging leaf {upright:.4}, under the board {under:.4}, free {free:.4}");
    assert!(upright > 0.005 && under < upright * 0.8);
    assert!((free / upright - 1.).abs() < 0.05);
}

/// A metre of headroom is enough for grass, but most of a reed
/// stands above that. Its tip must stop at the actual underside.
#[test]
fn reeds_stand_above_a_metre_until_something_presses_them() {
    let mut stage = Stage::new(&[at(4.5, 4.5, 0.)], [100., 200.], 0..1);
    let mut camera = stage.beside();
    camera.target = Location::new(4.5, 1.15, 4.5);
    camera.pitch = 0.;
    let set = |stage: &mut Stage, height: f32| {
        let (mut corners, indices) = sheet();
        for v in corners.as_chunks_mut::<24>().0 {
            let h = f32::from(i16::from_le_bytes([v[2], v[3]]));
            v[2..4].copy_from_slice(&((2. * height * h) as i16).to_le_bytes());
        }
        let mut kind = sheets([100., 200.], [1000., 2000.]);
        kind.high = height;
        stage
            .meadow
            .floor
            .shapes(&stage.gpu, &corners, &indices, &[kind]);
    };
    // When bent the same plant also spreads, so measure the rows
    // containing green rather than their total area.
    let rows = |stage: &mut Stage| {
        stage
            .picture(&camera)
            .rows()
            .filter(|r| r.clone().any(|p| p[1] > 100))
            .count() as f64
    };
    set(&mut stage, 0.5);
    let unit = rows(&mut stage) * 2.;
    assert!(unit > 0.);
    set(&mut stage, 2.3);
    let tall = rows(&mut stage) / unit;
    stage.go_on(0.2, 30., Some(1.5));
    let bent = rows(&mut stage) / unit;
    stage.go_on(8., 5., None);
    let up = rows(&mut stage) / unit;
    eprintln!("reed height {tall:.2} m, pressed {bent:.2} m, free {up:.2} m");
    assert!((2.15..2.45).contains(&tall));
    assert!((1.36..1.64).contains(&bent));
    assert!((2.15..2.45).contains(&up));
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
/// Nor does anything stay where all soil was dug away.
#[test]
fn nothing_stands_on_bare_rock() {
    let row: Vec<Plant> = (0..5)
        .map(|i| at(3.5 + 0.5 * f64::from(i), 4.5, 0.1))
        .collect();
    let mut stage = Stage::new(&row, [100., 200.], 0..1);
    let camera = stage.beside();
    assert!(stage.green(&camera) > 0.02);
    stage.world = Domain::new_empty(|_: [f64; 2]| Column::default());
    stage.world.step_empty(1. / 60., Location::ZERO);
    stage.around = None;
    assert!(stage.green(&camera) < 0.001);
}
impl Stage {
    fn snow(&mut self, snow_depth: f64) {
        self.world = Domain::new_empty(move |_: [f64; 2]| Column {
            soil: [0., 0.5, 0., 0.],
            snow_depth,
            snow_density: 300.,
            ..Column::default()
        });
        self.world.step_empty(1. / 60., Location::ZERO);
        self.around = None;
    }
}

/// Compare an upright strip with the same one under snow. Even where
/// its tip stands out, the blade lies over and loses its summer green.
#[test]
fn snow_bends_the_grass_and_leaves_pale_straw() {
    let mut stage = Stage::new(&[at(4.5, 4.5, 0.)], [100., 200.], 0..1);
    let (mut corners, indices) = sheet();
    for v in corners.as_chunks_mut::<24>().0 {
        // Narrow, opaque blade, with no extra width for neighbours.
        let x = i16::from_le_bytes([v[0], v[1]]) / 6;
        v[..2].copy_from_slice(&x.to_le_bytes());
        v[23] = 255;
    }
    let mut kind = sheets([100., 200.], [1000., 2000.]);
    kind.stands = Stands::Blades;
    stage
        .meadow
        .floor
        .shapes(&stage.gpu, &corners, &indices, &[kind]);
    let camera = Orbit {
        range: 1.6,
        pitch: 0.,
        ..stage.beside()
    };
    let mut see = |depth| {
        stage.snow(depth);
        let view = stage.picture(&camera);
        let blade = |p: &image::Rgba<u8>| p[1] > 12;
        let height = view.rows().filter(|row| row.clone().any(blade)).count() as f64;
        let (mut count, mut x, mut red, mut green) = (0_f64, 0., 0., 0.);
        for (i, _, p) in view.enumerate_pixels().filter(|(_, _, p)| blade(p)) {
            count += 1.;
            x += f64::from(i);
            red += f64::from(p[0]);
            green += f64::from(p[1]);
        }
        [height, x / count.max(1_f64), red / green.max(1.)]
    };
    let [bare, thin, thick, buried] = [0., 0.02, 0.10, 0.22].map(&mut see);
    eprintln!("grass bare {bare:?}, thin {thin:?}, thick {thick:?}, buried {buried:?}");
    assert!(bare[0] > 60. && bare[2] < 0.02);
    assert!(thin[0] > 0.15 * bare[0] && thin[0] < 0.85 * bare[0]);
    assert!((thin[1] - bare[1]).abs() > 0.12 * bare[0] && thin[2] > 0.5);
    let top = 0.10 + 0.5 * thick[0] / bare[0];
    assert!((0.11..0.21).contains(&top) && buried[0] == 0.);
}

/// A low cushion with two sloping sides. Snow covers the sides first
/// and settles among the shoots that are still visible at the top.
#[test]
fn thin_snow_breaks_the_green_rim_of_moss() {
    let mut stage = Stage::new(&[at(4.5, 4.5, 0.)], [100., 200.], 0..1);
    let (mut corners, indices) = sheet();
    for v in corners.as_chunks_mut::<24>().0 {
        let z = i16::from_le_bytes([v[2], v[3]]) - 2048;
        let up = if z == 0 { 680_i16 } else { 0 };
        v[2..4].copy_from_slice(&up.to_le_bytes());
        v[4..6].copy_from_slice(&z.to_le_bytes());
        v[6..8].fill(0);
    }
    let mut kind = sheets([100., 200.], [1000., 2000.]);
    kind.high = 0.084;
    kind.stands = Stands::Cloth;
    stage
        .meadow
        .floor
        .shapes(&stage.gpu, &corners, &indices, &[kind]);
    let camera = Orbit {
        pitch: 1.53,
        range: 1.7,
        ..stage.beside()
    };
    let mut see = |depth| {
        stage.snow(depth);
        let view = stage.picture(&camera);
        let mut area = 0_f64;
        let mut blue = 0.;
        for p in view.pixels().filter(|p| p[1] > 20) {
            area += 1.;
            blue += f64::from(p[2]);
        }
        [area, blue / (255. * area.max(1.))]
    };
    let [bare, thin, thick] = [0., 0.012, 0.085].map(&mut see);
    eprintln!("moss bare {bare:?}, thin {thin:?}, thick {thick:?}");
    assert!(bare[0] > 100. && bare[1] < 0.02);
    assert!(thin[0] > 0.20 * bare[0] && thin[0] < 0.85 * bare[0]);
    assert!(thin[1] > 0.1 && thick[0] == 0.);
}

/// Tips of all grass looked out of a field of snow, as evenly as pins, and shards of moss. Snow
/// bends soft stems down long before it is as deep as they are high, and it fills moss.
#[test]
fn only_thin_snow_leaves_grass_standing() {
    let row: Vec<Plant> = (0..5)
        .map(|i| at(3.5 + 0.5 * f64::from(i), 4.5, 0.1))
        .collect();
    let mut stage = Stage::new(&row, [100., 200.], 0..1);
    let camera = stage.beside();
    let mut under = |stands, snow_depth| {
        let kind = Kind {
            stands,
            ..sheets([100., 200.], [100., 200.])
        };
        let (corners, indices) = sheet();
        let floor = &mut stage.meadow.floor;
        floor.shapes(&stage.gpu, &corners, &indices, &[kind]);
        stage.snow(snow_depth);
        stage.green(&camera)
    };
    for stands in [Stands::Plant, Stands::Cloth] {
        let [bare, thin, deep] = [0., 0.05, 0.4].map(|snow| under(stands, snow));
        assert!(bare > 0.02 && thin > 0.6 * bare, "{thin} of {bare}");
        // A fifth of each is still higher than that snow.
        assert!(deep < 0.02 * bare, "{deep} of {bare}");
    }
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

/// Far away each plant asks once for the ground and for what presses it, and no more for each of
/// its corners. On a slope they stay on it.
#[test]
fn nothing_jumps_where_plants_ask_less() {
    let dice = |i: u32, k: usize| (f64::from(i) * [0.819_173, 0.671_044, 0.549_7][k]).fract();
    let plants: Vec<Plant> = (0..120)
        .map(|i| at(WIDE * dice(i, 0), WIDE * dice(i, 1), dice(i, 2)))
        .collect();
    let mut stage = Stage::new(&plants, [100., 400.], -12..12);
    stage.world = Domain::new_empty(|[x, z]: [f64; 2]| Column {
        height: 0.35 * x + 0.8 * (0.4 * z).sin(),
        soil: [0., 0.5, 0., 0.],
        ..Column::default()
    });
    stage.world.step_empty(1. / 60., Location::ZERO);
    let mut green = |range| {
        stage.around = None;
        let camera = Orbit {
            target: Location::new(0.3, 0., 0.3),
            yaw: 0.,
            pitch: 0.6,
            range,
            ..Orbit::chase(stage.world.pose())
        };
        stage.green(&camera)
    };
    for range in [25., 60.] {
        let [near, far] = [0.97, 1.03].map(|by| green(by * range));
        assert!(near > 0.02, "{near}");
        assert!(
            (far / near - 1.).abs() < 0.05,
            "{near} became {far} at {range} m"
        );
    }
}

const HIGH: f64 = 0.42;
/// A tuft of blades that lean to all sides.
fn tuft() -> (Vec<u8>, Vec<u16>) {
    let (mut corners, mut indices) = (vec![], vec![]);
    for blade in 0..24_u16 {
        let dice = |k: f64| (f64::from(blade) * k + 0.31).fract();
        let turn = f64::from(blade) * 2.399_963;
        let (out, up) = (0.10 * dice(0.618_034), HIGH * (0.6 + 0.4 * dice(0.754_878)));
        let way = [turn.cos(), turn.sin()];
        for i in 0..4 {
            let t = f64::from(i) / 3.;
            let lean = out + 0.14 * t * t;
            for side in [-1., 1.] {
                let wide = side * 0.006 * (1. - 0.9 * t * t);
                let at = [
                    way[0] * lean - way[1] * wide,
                    up * t * (1. - 0.08 * t),
                    way[1] * lean + way[0] * wide,
                ];
                let short = |v: f64| ((v * 8192.) as i16).to_le_bytes();
                corners.extend(at.map(short).concat());
                corners.extend(98_i16.to_le_bytes());
                corners.extend([way[0] * out, way[1] * out].map(short).concat());
                corners.extend([0, 128, 0, 128]);
                let faces = way[1].atan2(way[0]) / std::f64::consts::PI;
                let normal = [0.5 * way[0], 0.86, 0.5 * way[1], faces];
                corners.extend(normal.map(|v| (v * 127.) as i8 as u8));
                corners.extend([0, (50. + 200. * t) as u8, (255. * dice(0.569_84)) as u8, 0]);
            }
            if i < 3 {
                let k = blade * 8 + i as u16 * 2;
                indices.extend([k, k + 1, k + 2, k + 2, k + 1, k + 3]);
            }
        }
    }
    (corners, indices)
}
/// Tall grass in daylight, 30 tufts on a square metre.
fn tall_grass(soil: [f64; 4]) -> Stage {
    let across = 49_u32;
    let plants: Vec<Plant> = (0..across * across)
        .map(|i| {
            let dice = |k: u32| {
                let h = (i * 8 + k).wrapping_mul(0x9e37_79b1);
                let h = (h ^ (h >> 15)).wrapping_mul(0x2c1b_3c6d);
                f64::from((h ^ (h >> 13)).wrapping_mul(0x297a_2d39) >> 16) / 65536.
            };
            let step = WIDE / f64::from(across);
            let place = |k: u32, d: f64| (f64::from(k) + d) * step * 0.999;
            let mut plant = at(place(i % across, dice(0)), place(i / across, dice(1)), 0.);
            plant[1] = u32::from_le_bytes([
                0,
                (255. * dice(2)) as u8,
                (85. + 30. * dice(3)) as u8,
                (255. * dice(4)) as u8,
            ]);
            plant
        })
        .collect();
    let (corners, indices) = tuft();
    let kind = Kind {
        radius: 0.25,
        high: HIGH as f32,
        cuts: vec![Cut {
            first: 0,
            count: indices.len() as u32,
            base: 0,
            until: 1.,
        }],
        rough: 0.7,
        through: 0.5,
        dyes: [[0.085, 0.13, 0.03], [0.13, 0.17, 0.045]],
        ..sheets([1000., 2000.], [1000., 2000.])
    };
    let mut stage = Stage::of(Style::natural(), (corners, indices), kind, &plants, 0..1);
    stage.world = Domain::new_empty(move |_: [f64; 2]| Column {
        soil,
        ..Column::default()
    });
    stage.world.step_empty(1. / 60., Location::ZERO);
    stage.shod();
    stage
}
const SAND: [f64; 4] = [0., 0.5, 0., 0.];
const LOAM: [f64; 4] = [0., 0., 0.5, 0.];
/// Half of the distance between the wheels of an axle, m.
const TRACK: f64 = 0.75;
impl Stage {
    /// The round of a wheel, and the sole of a shoe.
    fn shod(&mut self) {
        let corner = |[x, y, z]: [f64; 3]| SolidVertex {
            position: [x as f32, y as f32, z as f32],
            normal: [0., 1., 0.],
            colour: [0.; 3],
            rough: 1.,
            metal: 0.,
            glow: 0.,
            coat: 0.,
        };
        let round: Vec<_> = (0..=48)
            .flat_map(|i| {
                let (s, c) = (f64::from(i) * std::f64::consts::TAU / 48.).sin_cos();
                [-0.125, 0.125].map(|x| corner([x, 0.38 * c, 0.38 * s]))
            })
            .collect();
        let sides: Vec<u32> = (0..48)
            .flat_map(|i| [0, 1, 2, 2, 1, 3].map(|k| 2 * i + k))
            .collect();
        self.meadow.board.shape(&self.gpu, &round, &sides);
        let sole = [
            [-0.05, 0., -0.14],
            [0.05, 0., -0.14],
            [0.05, 0., 0.14],
            [-0.05, 0., 0.14],
        ]
        .map(corner);
        self.meadow
            .board
            .shape(&self.gpu, &sole, &[0, 1, 2, 0, 2, 3]);
    }
    fn go(&mut self, dt: f64, parts: Vec<Part>) {
        self.meadow.board.show(parts);
        self.time += dt;
        self.draw(&behind());
    }
    /// Whatever only bent stands up again.
    fn rest(&mut self) {
        for _ in 0..10 {
            self.go(0.2, vec![]);
        }
    }
    /// Two axles go by at a speed, m/s, and come back at one below 0.
    fn drive(&mut self, speed: f64, rate: f64) {
        let mut gone = 0.;
        while gone < 13. {
            let z = if speed > 0. { gone - 1. } else { 12. - gone };
            let wheels = [-TRACK, TRACK].into_iter().flat_map(|x| {
                [0., -2.6 * speed.signum()].map(|back| Part {
                    key: 1,
                    shape: 1,
                    at: Location::new(4.5 + x, 0.38, z + back),
                    turn: [0., 0., 0., 1.],
                })
            });
            let wheels = wheels.collect();
            self.go(1. / rate, wheels);
            gone += speed.abs() / rate;
        }
        self.go(1. / rate, vec![]);
    }
    /// Somebody walks by. A foot swings low over the ground, and stands while the other does.
    fn walk(&mut self) {
        const STEP: f64 = 0.68;
        for step in 1..10_i32 {
            let sole = |x: f64, y: f64, z: f64| Part {
                key: 2,
                shape: 2,
                at: Location::new(4.5 + 0.08 * x, y, z),
                turn: [0., 0., 0., 1.],
            };
            let side = f64::from(step % 2 * 2 - 1);
            let z = STEP * f64::from(step);
            for i in 0..5 {
                let t = (f64::from(i) + 0.5) / 5.;
                let high = 0.09 * (4. * t * (1. - t)).sqrt();
                let swings = sole(side, high, z + STEP * (2. * t - 1.));
                self.go(1. / 15., vec![sole(-side, 0., z), swings]);
            }
        }
        self.go(0.1, vec![]);
    }
    /// How bright it is on average along lines behind each other, from 0 to 1.
    fn bright(&mut self, lines: &[(f64, f64)]) -> Vec<f64> {
        let camera = behind();
        let image = self.picture(&camera);
        let lens = camera.lens(self.mesh.anchor, SIZE, f64::MIN);
        lines
            .iter()
            .map(|&(x, half)| {
                let (mut sum, mut count) = (0., 0.);
                for i in 0..60 {
                    for k in -2..=2 {
                        let at = [x + half * 0.5 * f64::from(k), 0.03, 1. + 0.1 * f64::from(i)];
                        let at = Location::new(at[0], at[1], at[2]).relative_to(lens.anchor);
                        let p = lens.view_proj_f64.project_point3(at.into());
                        let pixel = [0.5 + 0.5 * p.x, 0.5 - 0.5 * p.y];
                        let pixel = [0, 1].map(|k| (pixel[k] * f64::from(SIZE[k])) as u32);
                        if let Some(p) = image.get_pixel_checked(pixel[0], pixel[1]) {
                            sum += (f64::from(p.0[0]) + 2. * f64::from(p.0[1])) / 765.;
                            count += 1.;
                        }
                    }
                }
                sum / count
            })
            .collect()
    }
}
/// From 5 m behind the meadow, at the height of a driver's eye outside.
fn behind() -> Orbit {
    Orbit {
        target: Location::new(4.5, 0.3, 3.5),
        yaw: 0.,
        pitch: 0.32,
        range: 5.,
        following: false,
        align: false,
        glance: 0.,
        ..Orbit::default()
    }
}
/// Where the wheels went, between them, and beside them.
const LINES: [(f64, f64); 4] = [
    (4.5 - TRACK, 0.08),
    (4.5 + TRACK, 0.08),
    (4.5, 0.3),
    (2.9, 0.3),
];
/// Whoever looks along a track from behind sees two bright lanes, as on a mown lawn, and the
/// grass between them as it was. They stay for minutes and are gone within the hour. Pale soil
/// would show them by itself, and dark soil only by what grows there.
fn two_lanes(soil: [f64; 4], speed: f64, rate: f64) {
    let mut stage = tall_grass(soil);
    stage.go(0.1, vec![]);
    let was = stage.bright(&LINES);
    stage.drive(speed, rate);
    stage.rest();
    for (minutes, least, most) in [
        (0., 0.12, 0.4),
        (1., 0.12, 0.4),
        (9., 0.05, 0.4),
        (45., -0.05, 0.03),
    ] {
        stage.time += 60. * minutes;
        let now = stage.bright(&LINES);
        let more: Vec<f64> = now.iter().zip(&was).map(|(a, b)| a / b - 1.).collect();
        let told = format!("{more:.3?}, {minutes} min later");
        for lane in &more[..2] {
            assert!((least..most).contains(lane), "lanes: {told}");
        }
        for beside in &more[2..] {
            assert!(beside.abs() < 0.02, "beside them: {told}");
        }
    }
}
#[test]
fn slow_wheels_leave_two_lanes() {
    two_lanes(LOAM, 6., 15.);
}
#[test]
fn fast_wheels_leave_two_lanes() {
    two_lanes(LOAM, 20., 60.);
}
#[test]
fn wheels_leave_two_lanes_on_sand() {
    two_lanes(SAND, 20., 60.);
}
/// Whoever drives back on his own track lays it the other way, and sees it dark from there.
#[test]
fn grass_lies_as_the_last_wheel_went() {
    let mut stage = tall_grass(LOAM);
    stage.go(0.1, vec![]);
    let was = stage.bright(&LINES[..2]);
    let mut lanes = [6., -6.].map(|speed| {
        stage.drive(speed, 60.);
        stage.rest();
        let now = stage.bright(&LINES[..2]);
        [0, 1].map(|i| now[i] / was[i] - 1.)
    });
    lanes[0].sort_by(f64::total_cmp);
    lanes[1].sort_by(f64::total_cmp);
    assert!(lanes[1][1] < lanes[0][0] - 0.08, "{lanes:?}");
}
/// One walk through tall grass leaves a faint line, and more leave a path.
#[test]
fn walks_add_up_to_a_path() {
    let mut stage = tall_grass(LOAM);
    stage.go(0.1, vec![]);
    let line = [(4.5, 0.16)];
    let was = stage.bright(&line)[0];
    let mut after = |walks| {
        (0..walks).for_each(|_| stage.walk());
        stage.rest();
        stage.bright(&line)[0] / was - 1.
    };
    let [one, ten] = [1, 9].map(&mut after);
    let told = format!("{one:.3} after one and {ten:.3} after ten");
    assert!((0.01..0.08).contains(&one), "{told}");
    // 0.121 to 0.049. It was 0.125 before the ground between the grass got its colour from the
    // texture at any distance.
    assert!(ten > 0.12 && ten > 2.4 * one, "{told}");
}
/// The path is still there for whoever goes some steps on and looks back.
#[test]
fn a_path_stays_as_the_eye_goes_on() {
    let mut stage = tall_grass(LOAM);
    stage.go(0.1, vec![]);
    let line = [(4.5, 0.16)];
    let was = stage.bright(&line)[0];
    stage.walk();
    stage.walk();
    stage.rest();
    let before = stage.bright(&line)[0] / was - 1.;
    for step in [1., 2., 3., 4., 3., 2., 1.] {
        stage.time += 1. / 15.;
        stage.draw(&Orbit {
            target: behind().target.translated([0.4 * step, 0., 1.9 * step]),
            ..behind()
        });
    }
    let after = stage.bright(&line)[0] / was - 1.;
    assert!(
        before > 0.03 && (after / before - 1.).abs() < 0.1,
        "{before:.3} became {after:.3}"
    );
}

/// Small sheets in a row, each on a foot of its own, as wide as a tuft that covers for others.
fn wide_tuft(feet: &[f64]) -> ((Vec<u8>, Vec<u16>), Kind) {
    let (one, triangles) = sheet();
    let (mut corners, mut indices) = (vec![], vec![]);
    for (i, x) in feet.iter().enumerate() {
        for corner in one.as_chunks::<24>().0 {
            let mut corner = *corner;
            let old = i16::from_le_bytes([corner[0], corner[1]]);
            let foot = (x * 8192.) as i16;
            corner[0..2].copy_from_slice(&(old / 3 + foot).to_le_bytes());
            corner[8..10].copy_from_slice(&foot.to_le_bytes());
            corners.extend(corner);
        }
        indices.extend(triangles.iter().map(|k| k + 6 * i as u16));
    }
    let mut kind = sheets([1000., 2000.], [1000., 2000.]);
    kind.radius = feet.iter().fold(0., |a: f64, b| a.max(b.abs())) as f32 + 0.1;
    kind.cuts[0].count = indices.len() as u32;
    ((corners, indices), kind)
}
/// How much of a row of such tufts at `x` still stands after a drive, from near to far.
fn left_from_afar(feet: &[f64], x: f64) -> [f64; 3] {
    let (shape, kind) = wide_tuft(feet);
    let row: Vec<Plant> = (0..50)
        .map(|i| at(x, 1.5 + 0.1 * f64::from(i), 0.))
        .collect();
    let mut stage = Stage::new(&row, [1000., 2000.], 0..1);
    stage
        .meadow
        .floor
        .shapes(&stage.gpu, &shape.0, &shape.1, &[kind]);
    stage.shod();
    stage.go(0.1, vec![]);
    let from = |range| Orbit {
        range,
        pitch: 0.2,
        ..behind()
    };
    // In the fine map of what is pressed, and in the wide one.
    let ranges = [22., 28., 60.];
    let whole = ranges.map(|range| stage.green(&from(range)));
    assert!(whole[2] > 0.0001, "{whole:?}");
    stage.green(&behind());
    stage.drive(6., 30.);
    stage.rest();
    let left = ranges.map(|range| stage.green(&from(range)));
    [0, 1, 2].map(|i| left[i] / whole[i])
}
/// Tufts grow wide far away, to cover for those that went. A track that passed between the few
/// places where such a one asked for what presses it left it standing.
#[test]
fn a_track_shows_from_afar() {
    // One wheel goes over the third foot of each and the other one over the first.
    let left = left_from_afar(&[-1.12, -0.38, 0.38, 1.12], 4.5 + TRACK - 0.38);
    assert!(left[0] < 0.7, "{left:?}");
    // The wide map spreads a wheel over its larger texels.
    assert!(
        (left[1] - left[0]).abs() < 0.08 && left[2] < 0.85,
        "{left:?}"
    );
}
/// Nor may the widest ones miss what is pressed at their edge.
#[test]
fn the_widest_tufts_give_way_at_their_edge() {
    let left = left_from_afar(&[-3.4, -3.3], 4.5 + TRACK + 3.35);
    assert!(
        left[0] < 0.85 && (left[1] - left[0]).abs() < 0.08 && left[2] < 0.85,
        "{left:?}"
    );
}
/// Whoever walks off and comes back finds the faint line of a walk, and no track of a wheel.
#[test]
fn a_walk_stays_a_walk_and_a_track_a_track() {
    let mut stage = tall_grass(LOAM);
    stage.go(0.1, vec![]);
    let walk = [(4.5, 0.16)];
    let shown = |stage: &mut Stage, lines: &[(f64, f64)], was: &[f64]| {
        let now = stage.bright(lines);
        now.iter().zip(was).map(|(a, b)| a / b - 1.).sum::<f64>() / was.len() as f64
    };
    let leaves = |stage: &mut Stage| {
        for x in [30., 60., 90., 60., 30., 0.] {
            stage.time += 1. / 15.;
            stage.draw(&Orbit {
                target: behind().target.translated([x, 0., 0.]),
                ..behind()
            });
        }
        stage.rest();
    };
    let was = stage.bright(&walk);
    stage.walk();
    stage.walk();
    stage.rest();
    let fresh = shown(&mut stage, &walk, &was);
    leaves(&mut stage);
    let back = shown(&mut stage, &walk, &was);
    stage.time += 3. * 3600.;
    stage.rest();
    let was = stage.bright(&LINES[..2]);
    stage.drive(6., 30.);
    stage.rest();
    let track = shown(&mut stage, &LINES[..2], &was);
    leaves(&mut stage);
    let track_back = shown(&mut stage, &LINES[..2], &was);
    let told = format!("walk {fresh:.3}, then {back:.3}; track {track:.3}, then {track_back:.3}");
    assert!(back > 0.2 * fresh && back < 1.3 * fresh, "{told}");
    assert!(
        track_back > 0.45 * track && track_back < 1.3 * track,
        "{told}"
    );
}

/// Multiple waves of one camera bin compact without losing the last blades.
#[test]
fn occlusion_keeps_every_visible_blade() {
    let row: Vec<_> = (0..159)
        .map(|i| at(2.5 + 0.025 * f64::from(i), 4.5, 0.1))
        .collect();
    let mut stage = Stage::new(&row, [100., 200.], 0..1);
    let camera = stage.beside();
    assert!(stage.green(&camera) > 0.02);
    let full = stage.picture(&camera);
    stage.occlusion = true;
    for _ in 0..2 {
        assert!(stage.picture(&camera) == full);
    }
}

/// Tall grass under a flat footplate sunk into the ground (as a lander foot or fallen log)
/// must lie flat beneath it with no blades poking through its top or outer rim.
#[test]
fn grass_lies_flat_under_a_sunken_plate_and_rim() {
    let mut plants = vec![];
    for ix in 0..30 {
        for iz in 0..30 {
            plants.push(at(3.0 + 0.1 * f64::from(ix), 2.0 + 0.1 * f64::from(iz), 0.));
        }
    }
    let mut stage = Stage::new(&plants, [1000., 2000.], 0..1);
    let corner = |[x, y, z]: [f64; 3]| SolidVertex {
        position: [x as f32, y as f32, z as f32],
        normal: [0., 1., 0.],
        colour: [0.; 3],
        rough: 1.,
        metal: 0.,
        glow: 0.,
        coat: 0.,
    };
    // Circular saucer footplate (radius 0.55 m, 0.03 m thick, sunk 0.04 m at center, rim at 0.01 m).
    let mut verts = vec![corner([0., -0.04, 0.]), corner([0., -0.01, 0.])];
    let mut idx = vec![];
    let n = 24u32;
    for i in 0..n {
        let (s, c) = (f64::from(i) * std::f64::consts::TAU / f64::from(n)).sin_cos();
        verts.push(corner([0.55 * c, 0.0, 0.55 * s]));
        verts.push(corner([0.55 * c, 0.03, 0.55 * s]));
    }
    for i in 0..n {
        let next = (i + 1) % n;
        let (b0, t0) = (2 + 2 * i, 3 + 2 * i);
        let (b1, t1) = (2 + 2 * next, 3 + 2 * next);
        idx.extend([0, b0, b1, 1, t1, t0, b0, t0, b1, b1, t0, t1]);
    }
    let shape = stage.meadow.board.shape(&stage.gpu, &verts, &idx);
    let plate = Part {
        key: 7,
        shape,
        at: Location::new(4.5, 0., 3.5),
        turn: [0., 0., 0., 1.],
    };
    // Look straight down onto the plate so only blades poking above its surface show green.
    let above = Orbit {
        target: Location::new(4.5, 0.03, 3.5),
        yaw: 0.,
        pitch: 1.45,
        range: 1.6,
        following: false,
        align: false,
        glance: 0.,
        ..Orbit::default()
    };
    stage.meadow.show_board = true;
    stage.meadow.board.show(vec![plate]);
    stage.time += 0.1;
    let img = stage.picture(&above);
    let lens = above.lens(stage.mesh.anchor, SIZE, f64::MIN);
    let mut over_plate = 0u32;
    let mut poked = 0u32;
    for py in 0..SIZE[1] {
        for px in 0..SIZE[0] {
            // Check pixels inside 0.50 m radius of plate center (well inside rim).
            let mut inside = false;
            for r in [0.1, 0.25, 0.42, 0.48] {
                for a in 0..16 {
                    let (s, c) = (f64::from(a) * std::f64::consts::TAU / 16.).sin_cos();
                    let w = Location::new(4.5 + r * c, 0.03, 3.5 + r * s).relative_to(lens.anchor);
                    let clip = lens.view_proj_f64.project_point3(w.into());
                    let u = ((0.5 + 0.5 * clip.x) * f64::from(SIZE[0])) as i32;
                    let v = ((0.5 - 0.5 * clip.y) * f64::from(SIZE[1])) as i32;
                    if (u - px as i32).abs() <= 2 && (v - py as i32).abs() <= 2 {
                        inside = true;
                    }
                }
            }
            if inside {
                over_plate += 1;
                let p = img.get_pixel(px, py).0;
                if p[1] > 80 && p[1] > p[0] + 40 {
                    poked += 1;
                }
            }
        }
    }
    // Without the plate being drawn in opaque in Meadow, check grass height directly:
    // Every pixel inside the plate is black (y <= 0, no tall green blades standing up).
    assert!(over_plate > 50, "camera missed plate");
    let share = f64::from(poked) / f64::from(over_plate);
    assert!(
        share < 0.08,
        "grass poked through sunken plate/rim: {poked}/{over_plate} ({:.1}%)",
        100. * share
    );
}

/// Loose gravel stones render with bed-matched mineral colour on gravel, stay
/// deterministic across rebuilds, and clear out where the ground is torn down to rock
/// while larger boulders remain.
#[test]
fn loose_stones_sit_in_gravel_and_clear_when_ground_is_torn() {
    let style = Style {
        name: "StoneCheck".into(),
        light: "fn style_light(m:Material, p:vec3f, n:vec3f, sun:f32, env:vec3f)->vec3f { return m.albedo; }".into(),
        ground: "fn style_ground(g:Ground)->Material { return material(vec3f(0.),1.,0.,g.n); }".into(),
        sky: "fn style_sky(ray:vec3f)->vec3f { return vec3f(0.); }".into(),
        air: "fn style_air(p:vec3f,c:vec3f)->vec3f { return c; }".into(),
        finish: "fn style_finish(uv:vec2f)->vec3f { return behind_at(uv); }".into(),
        ..Style::natural()
    };
    let mut corners = vec![];
    for (x, y, z) in [
        (-0.15, -0.03, 0.),
        (0.15, -0.03, 0.),
        (0.15, 0.07, 0.),
        (-0.15, 0.07, 0.),
    ] {
        for v in [x, y, z] {
            corners.extend(((v * 8192.) as i16).to_le_bytes());
        }
        corners.extend(0_i16.to_le_bytes());
        corners.extend([0; 4]);
        corners.extend([0, 128, 0, 128]);
        corners.extend([0, 127, 0, 0]);
        corners.extend([0, 255, 128, 0]);
    }
    let indices = vec![0, 1, 2, 0, 2, 3];
    let kind = Kind {
        radius: 0.15,
        high: 0.07,
        stands: Stands::Stone,
        cuts: vec![Cut {
            first: 0,
            count: 6,
            base: 0,
            until: 1.,
        }],
        shows: [40., 80.],
        whole: [1000., 2000.],
        rough: 0.92,
        through: 0.,
        shades: true,
        grows: 1.,
        dyes: [[0.8; 3], [1.5, 1.5, 1.55]],
        lush: [0.48, 0.45, 0.42],
    };
    let stone = |x: f64, z: f64, scale: u8, tint: u8| -> Plant {
        let place = |v: f64| (v / WIDE * 65536.) as u32;
        [
            place(x) | place(z) << 16,
            u32::from_le_bytes([0, 0, scale, tint]),
            255 << 16,
        ]
    };
    // Row of loose 8–11 cm gravel stones across the camera view.
    let loose: Vec<Plant> = (0..18)
        .map(|i| stone(3.6 + 0.1 * f64::from(i), 4.5, 32, (i * 14) as u8))
        .collect();
    let mut stage = Stage::of(style, (corners, indices), kind, &loose, 0..1);
    stage.world = Domain::new_empty(|_: [f64; 2]| Column {
        soil: [0.88, 0.10, 0.02, 0.],
        ..Column::default()
    });
    stage.world.step_empty(1. / 60., Location::ZERO);
    stage.around = None;
    let camera = Orbit {
        target: Location::new(4.5, 0.02, 4.5),
        yaw: 0.,
        pitch: 0.25,
        range: 2.2,
        ..Orbit::chase(stage.world.pose())
    };
    let lit = |img: &image::RgbaImage| -> f64 {
        let count = img
            .pixels()
            .filter(|p| p.0[0] > 10 || p.0[1] > 10 || p.0[2] > 10)
            .count();
        count as f64 / f64::from(SIZE[0] * SIZE[1])
    };
    let first = stage.picture(&camera);
    let second = stage.picture(&camera);
    assert_eq!(first, second, "loose stone render must be deterministic");
    assert!(
        !stage.meadow.floor.pressed(),
        "stone-only floor should skip plant underside press passes"
    );
    let on_gravel = lit(&first);
    assert!(
        on_gravel > 0.005,
        "loose stones did not render on gravel ({on_gravel:.5})"
    );

    // Excavating/tearing down to bare rock sweeps loose stones away deterministically.
    stage.world = Domain::new_empty(|_: [f64; 2]| Column::default());
    stage.world.step_empty(1. / 60., Location::ZERO);
    stage.around = None;
    let on_torn = lit(&stage.picture(&camera));
    assert!(
        on_torn < 0.0005,
        "loose stones survived torn bare rock ({on_torn:.5} vs {on_gravel:.5})"
    );

    // Larger boulders (scale >= 48) remain on torn rock.
    let boulders = [stone(4.5, 4.5, 80, 128)];
    assert!(stage.meadow.floor.lay(&stage.gpu, [0, 0], &boulders));
    let boulder_on_torn = lit(&stage.picture(&camera));
    assert!(
        boulder_on_torn > 0.002,
        "larger boulder vanished on torn rock ({boulder_on_torn:.5})"
    );
}

/// `floor_count` iterates all 64 kind slots while `floor_kinds` only holds the active kinds
/// (52 in the wild, 1 in small scenes), so it must only load `floor_kinds[..]` when `many > 0u`.
#[test]
fn floor_count_guards_kind_lookup_behind_nonempty_bin() {
    let wgsl = include_str!("../shaders/crowd_floor.wgsl");
    let start = wgsl
        .find("fn floor_count()")
        .expect("floor_count entry point must exist");
    let body = &wgsl[start..];
    let end = body
        .find("\n@compute")
        .expect("floor_count must end before the next compute entry point");
    let fn_body = &body[..end];
    let branch = fn_body
        .find("if many>0u")
        .expect("floor_count must branch on many > 0u");
    let kind_load = fn_body
        .find("floor_kinds[")
        .expect("floor_count must look up floor_kinds");
    assert!(
        kind_load > branch,
        "floor_count loads floor_kinds before `if many>0u`, reading past the 52-kind buffer"
    );
    let before_branch = &fn_body[..branch];
    assert!(
        !before_branch.contains("floor_kinds"),
        "floor_count must not touch floor_kinds outside `if many>0u`"
    );
}
