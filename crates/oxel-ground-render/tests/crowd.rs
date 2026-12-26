//! Draws crowds offscreen. Skips quietly on a machine without a GPU.
mod film;

use oxel_ground::{Column, Domain, Location, Mesh};
use oxel_ground_render::{
    Actors, Crowd, Gpu, Renderer, Scene, Settings, Style, Sun,
    camera::Orbit,
    crowd::{Coat, Copy, Corner, Cut, Joint, Level, Plot, Sheet},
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
                uv: [0.5, 1.],
                coat,
                ..Corner::default()
            });
        }
        level.indices.extend([0, 1, 2, 0, 2, 3].map(|k| first + k));
    }
    level
}

/// A bush of triangles, some of them turned away a little, that stand for something or,
/// if it does not show, are plain. It has as much of them whatever their size.
fn twigs(
    crowd: &mut Crowd,
    (cut, [long, half]): (Cut, [f32; 2]),
    shows: bool,
    until: f32,
) -> Level {
    let count = (3.2 / (long * half)) as u32;
    let coat = Coat {
        colours: [[0., 1., 0.]; 2],
        turns: None,
        marks: None,
        rough: 1.,
        sheet: Some([1., 0.]),
        cut: shows.then_some(cut),
    };
    let coat = crowd.coat(&coat);
    let dice = |i: u32, k: usize| (i as f32 * [0.819_173, 0.671_044, 0.549_7][k]).fract();
    let mut level = Level {
        corners: vec![],
        indices: vec![],
        until,
        whole: f32::INFINITY,
        least: 1.,
    };
    for i in 0..count {
        let middle = [0, 1, 2].map(|k| 3. * (dice(i, k) - 0.5) + if k == 1 { 1.7 } else { 0. });
        let (sin, cos) = (1.2 * (dice(i, 1) - 0.5)).sin_cos();
        let up = if i % 2 == 1 { -1. } else { 1. };
        let from_middle = [
            [0., 2. / 3. * long],
            [half, -long / 3.],
            [-half, -long / 3.],
        ]
        .map(|[x, y]| [cos * x, up * y, sin * x]);
        // Leaves grow from their points, so that they stay on the twig.
        let still = if matches!(cut, Cut::Shoots(_)) {
            [0.; 3]
        } else {
            from_middle[0]
        };
        for (corner, way) in from_middle.into_iter().enumerate() {
            level.indices.push(level.corners.len() as u32);
            level.corners.push(Corner {
                position: [0, 1, 2].map(|k| middle[k] + way[k]),
                arm: [0, 1, 2].map(|k| way[k] - still[k]),
                rank: (i as f32 + 0.5) / count as f32,
                normal: [0., 0., -1.],
                uv: [0.5, 1.],
                sheet: shows.then_some(Sheet {
                    size: [long, half],
                    corner: corner as u8,
                }),
                coat,
                ..Corner::default()
            });
        }
    }
    level
}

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
impl Stage {
    fn new() -> Option<Self> {
        let gpu = Gpu::new(&wgpu::Instance::default(), None).ok()?;
        let format = wgpu::TextureFormat::Rgba8Unorm;
        // Nothing but the crowd has a colour, and it is the same in shade and sun.
        let style = Style {
            name: "Outline".into(),
            light: "fn style_light(m:Material, p:vec3f, n:vec3f, sun:f32, env:vec3f)->vec3f { return m.albedo; }".into(),
            ground: "fn style_ground(g:Ground)->Material { return material(vec3f(0.),1.,0.,g.n); }".into(),
            sky: "fn style_sky(ray:vec3f)->vec3f { return vec3f(0.); }".into(),
            air: "fn style_air(p:vec3f,c:vec3f)->vec3f { return c; }".into(),
            finish: "fn style_finish(uv:vec2f)->vec3f { return behind_at(uv); }".into(),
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
        let coat = Coat {
            colours: [[0., 1., 0.]; 2],
            turns: None,
            marks: None,
            rough: 1.,
            sheet: Some([1., 0.]),
            cut: None,
        };
        let coat = crowd.coat(&coat);
        crowd
            .restyle(&renderer.kit(&gpu))
            .expect("the crowd compiles with the style");
        Some(Self {
            gpu,
            renderer,
            world,
            mesh: Mesh::default(),
            crowd,
            coat,
            rays: false,
        })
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
    /// How often it goes from light to dark on the way across the picture, for each
    /// pixel that it covers.
    fn ragged(&mut self, range: f64) -> f64 {
        let (image, _) = self.picture(range, 0.);
        let green = |x, y| f64::from(image.get_pixel(x, y).0[1]) / 255.;
        let all = || (0..SIZE[1]).flat_map(|y| (1..SIZE[0]).map(move |x| (x, y)));
        all()
            .map(|(x, y)| (green(x, y) - green(x - 1, y)).abs())
            .sum::<f64>()
            / all().map(|(x, y)| green(x, y)).sum::<f64>()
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
    /// The same shape once as it is and once with something cut out of its sheets.
    fn plain_and_cut(&mut self, cut: (Cut, [f32; 2]), until: f32) -> [Vec<Arc<Plot>>; 2] {
        [false, true].map(|shows| {
            let mut levels = vec![twigs(&mut self.crowd, cut, shows, until)];
            if until.is_finite() {
                levels.push(twigs(&mut self.crowd, cut, false, f32::INFINITY));
            }
            let shape = self.crowd.shape(&self.gpu, &levels);
            vec![Arc::new(Plot::new(
                Location::ZERO,
                vec![Copy {
                    shape,
                    ..Copy::default()
                }],
                vec![],
            ))]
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
                rays: self.rays,
                ..Settings::default()
            },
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
    let Some(mut stage) = Stage::new() else {
        return;
    };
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

/// The shadow of a bush, as the eye goes away from it and one level turns into the next, is
/// never replaced all at once.
#[test]
fn no_shadow_leaps_as_a_level_ends() {
    let Some(mut stage) = Stage::new() else {
        return;
    };
    if !stage.gpu.rays {
        return;
    }
    // As light and as dark as the grass below a tree in the picture.
    let style = Style {
        name: "Shade".into(),
        light: "fn style_light(m:Material,p:vec3f,n:vec3f,sun:f32,env:vec3f)->vec3f { return select(m.albedo,vec3f(0.03+0.28*sun),m.albedo.g<0.5); }".into(),
        ground: "fn style_ground(g:Ground)->Material { return material(vec3f(0.),1.,0.,g.n); }".into(),
        sky: "fn style_sky(ray:vec3f)->vec3f { return vec3f(0.); }".into(),
        air: "fn style_air(p:vec3f,c:vec3f)->vec3f { return c; }".into(),
        finish: "fn style_finish(uv:vec2f)->vec3f { return behind_at(uv); }".into(),
        ..Style::natural()
    };
    stage
        .renderer
        .set_style(&stage.gpu, style, &mut stage.crowd)
        .unwrap();
    stage.renderer.set_sun(
        &stage.gpu,
        Sun {
            azimuth: 80.,
            elevation: 30.,
        },
    );
    let levels = [
        bush(stage.coat, 400, 0.18, 0.03),
        bush(stage.coat, 100, 0.36, f32::INFINITY),
    ];
    let shape = stage.crowd.shape(&stage.gpu, &levels);
    stage.crowd.plots = vec![Arc::new(Plot::new(
        Location::ZERO,
        vec![Copy {
            shape,
            ..Copy::default()
        }],
        vec![],
    ))];
    let [maps, rays] = [false, true].map(|rays| {
        stage.rays = rays;
        // From the first sheet of the second level to the last of the first.
        let film = (0..160).map(|frame| {
            let range = 8. * 1.01_f64.powi(frame);
            stage
                .seen(Orbit {
                    target: Location::new(0., 0., 0.),
                    yaw: 0.3,
                    pitch: 1.,
                    range,
                    following: false,
                    align: false,
                    glance: 0.,
                })
                .0
        });
        film.collect::<Vec<_>>()
    });
    film::as_steady([&maps, &rays], 500);
}

/// What sheets stand for, and how long they are and half as wide, m: oak- and
/// birch-sized sheets, and larger ones.
const CUTS: [(Cut, [f32; 2]); 5] = [
    (
        Cut::Leaves {
            long: 0.1,
            covers: 0.65,
        },
        [0.13, 0.047],
    ),
    (
        Cut::Leaves {
            long: 0.05,
            covers: 0.65,
        },
        [0.09, 0.057],
    ),
    (
        Cut::Leaves {
            long: 0.05,
            covers: 0.65,
        },
        [0.33, 0.12],
    ),
    (Cut::Shoots(0.045), [0.33, 0.12]),
    (Cut::Brush(0.015), [0.33, 0.12]),
];

/// What is cut out of a sheet covers about as much of the picture, more where it is
/// small so that no holes flicker, and nothing changes at once on the way.
#[test]
fn leaves_cover_as_much_as_their_sheets() {
    let Some(mut stage) = Stage::new() else {
        return;
    };
    // The least and most of it, and how much edge it has over that of its sheets.
    let bounds = [
        [0.75, 1.4, 1.1],
        [0.75, 1.4, 1.1],
        [0.75, 1.4, 1.2],
        [0.65, 1.5, 1.6],
        [0.75, 1.6, 1.6],
    ];
    for (cut, [least, most, edge]) in CUTS.into_iter().zip(bounds) {
        let ([plain, leaves], [long, _]) = (stage.plain_and_cut(cut, f32::INFINITY), cut.1);
        let mut last = None;
        for i in 0..56 {
            let range = 4. * 1.06_f64.powi(i);
            let [all, some] = [&plain, &leaves].map(|plots| {
                stage.crowd.plots.clone_from(plots);
                stage.covers(range).0
            });
            let share = some / all;
            println!("{cut:?} at {range:.1} m: {share:.2}");
            assert!(
                (least..most).contains(&share),
                "{cut:?} covers {share:.2} of its sheets at {range:.1} m"
            );
            let jump = last
                .replace(share)
                .map_or(0., |was| (share / was - 1.).abs());
            assert!(
                jump < 0.12,
                "{cut:?} changes by {:.0} % at {range:.1} m",
                100. * jump
            );
        }
        let [smooth, ragged] = [&plain, &leaves].map(|plots| {
            stage.crowd.plots.clone_from(plots);
            // Where the leaves of the small ones show.
            stage.ragged(if long < 0.2 { 2. } else { 8. })
        });
        println!("{cut:?} has {:.2} times as much edge", ragged / smooth);
        assert!(
            ragged > edge * smooth,
            "{cut:?} shows as {ragged:.2}, its sheets as {smooth:.2}"
        );
    }
}

/// Outlines flicker little more than the edges of plain sheets as the eye moves.
#[test]
fn leaves_do_not_flicker_as_the_eye_moves() {
    let Some(mut stage) = Stage::new() else {
        return;
    };
    for cut in CUTS {
        let sets = stage.plain_and_cut(cut, f32::INFINITY);
        for (range, most) in [(15., 1.8), (40., 1.3)] {
            let [plain, leaves] = [&sets[0], &sets[1]].map(|plots| {
                stage.crowd.plots.clone_from(plots);
                stage.flickers(range)
            });
            println!(
                "{cut:?} at {range} m: {plain:.3} of plain sheets changes, {leaves:.3} of these"
            );
            assert!(
                leaves < most * plain,
                "{cut:?} flickers at {range} m: {leaves:.3}, plain sheets {plain:.3}"
            );
        }
    }
}

/// The last of the outlines is gone before a level without any comes in, or one would
/// see a line across the forest. A pixel is 4.4 cm wide where that happens here.
#[test]
fn outlines_are_gone_where_a_plain_level_begins() {
    let Some(mut stage) = Stage::new() else {
        return;
    };
    for cut in CUTS {
        let sets = stage.plain_and_cut(cut, 0.06);
        let mut same = |range| {
            let [a, b] = [&sets[0], &sets[1]].map(|plots| {
                stage.crowd.plots.clone_from(plots);
                stage.picture(range, 0.).0
            });
            a == b
        };
        assert!(!same(10.), "{cut:?} does not show");
        for range in [21., 25., 35.] {
            assert!(same(range), "{cut:?} still shows at {range} m");
        }
    }
}

/// A tree that fell towards the eye shows its leaves from close by, however far
/// away its foot is.
#[test]
fn what_fell_shows_as_fine_as_what_stands_there() {
    let Some(mut stage) = Stage::new() else {
        return;
    };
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
        turn: [0., 0., 0., 1.],
        keeps: 1.,
        bow: [[0.; 2]; 2],
    };
    let (fell, _) = triangles(Location::ZERO.translated(far), vec![joint]);
    assert!(
        stands > 1500 && behind < 500,
        "{stands} near by, {behind} behind"
    );
    assert_eq!(fell, stands);
}
