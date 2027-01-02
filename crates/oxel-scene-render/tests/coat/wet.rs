//! Exercise the transparent film on a real material as well as opaque dirt.
//! Set OXEL_WET_PANELS to a directory for the matching readbacks.
use oxel_coat::{Air, Coat, Finish, Motion, Stuff, Surface, shapes::Mesh};
use oxel_ground::{Column, Domain, Location};
use oxel_ground_render::{
    Actors, Gpu, Renderer, Scene, Settings, Style, Sun, camera::Orbit, offscreen,
};
use oxel_scene_render::coat::{Coats, Paint, Snapshot};
use std::sync::Arc;

/// Draws a coat on the panel: the luma of the pixels, and how much it varies.
type Shoot = Box<dyn FnMut(&str, &Coat, f64) -> (Vec<f64>, f64)>;

fn panel(finish: Finish, paint: Paint, angle: f64) -> (Arc<Surface>, Shoot) {
    const SIZE: u32 = 512;
    let gpu = Gpu::new(&wgpu::Instance::default(), None).expect("a graphics driver");
    let mut renderer = Renderer::new(
        &gpu,
        [SIZE; 2],
        wgpu::TextureFormat::Rgba8Unorm,
        Style::natural(),
        Sun {
            azimuth: 185.,
            elevation: 40.,
        },
        None,
    )
    .expect("renderer");
    let mut coats = Coats::default();
    coats.restyle(&renderer.kit(&gpu)).expect("coat pipelines");
    let pane = Mesh {
        corners: vec![
            [-0.4, -0.4, 0.],
            [-0.4, 0.4, 0.],
            [0.4, 0.4, 0.],
            [0.4, -0.4, 0.],
        ],
        normals: vec![[0., 0., -1.]; 4],
        triangles: vec![[0, 1, 2], [2, 3, 0]],
    };
    let surface = Arc::new(Surface::with_finishes(
        &pane.corners,
        &pane.triangles,
        0.02,
        vec![finish; 2],
    ));
    let shape = coats.shape(&gpu, &pane, &surface);
    let base = coats.thing(&gpu, shape, paint);
    let layer = coats.layer(&gpu, shape);
    let world = Domain::new_empty(|_: [f64; 2]| Column::default());
    let mut mesh = oxel_ground::Mesh::default();
    let orbit = Orbit {
        target: Location::new(0., 3., 0.),
        yaw: 0.,
        pitch: 0.,
        range: 0.42,
        ..Orbit::default()
    };
    world.mesh(orbit.target, 300., 2, &mut mesh);
    let lens = orbit.lens(mesh.anchor, [SIZE; 2], 0.);
    let target = offscreen(&gpu.device, [SIZE; 2]);
    let view = target.create_view(&Default::default());
    let turn = [(0.5 * angle).sin(), 0., 0., (0.5 * angle).cos()];
    let draw = move |label: &str, coat: &Coat, time: f64| {
        let snap = Snapshot::default().next(coat);
        coats.place(base, orbit.target, turn);
        coats.show_sample(&gpu, layer, snap.sample(), orbit.target, turn);
        let mut cmd = gpu.device.create_command_encoder(&Default::default());
        renderer.draw(
            &gpu,
            &mut cmd,
            &view,
            Scene {
                mesh: &mesh,
                lens: &lens,
                settings: Settings {
                    time,
                    rays: false,
                    ..Settings::default()
                },
                particles: &[],
                imprints: None,
                foam: &[],
                swell: None,
                wakes: &[],
                churns: &[],
                flames: &[],
                globe: None,
            },
            &mut coats,
        );
        gpu.queue.submit([cmd.finish()]);
        let rgba = gpu.read_pixels(&target).expect("read the panel");
        if let Some(dir) = std::env::var_os("OXEL_WET_PANELS") {
            image::RgbaImage::from_raw(SIZE, SIZE, rgba.clone())
                .expect("panel")
                .save(std::path::Path::new(&dir).join(format!("{label}.png")))
                .expect("save panel");
        }
        let luma: Vec<_> = rgba
            .as_chunks::<4>()
            .0
            .iter()
            .map(|rgb| {
                0.2126 * f64::from(rgb[0]) + 0.7152 * f64::from(rgb[1]) + 0.0722 * f64::from(rgb[2])
            })
            .collect();
        let mean = luma.iter().sum::<f64>() / luma.len() as f64;
        let variation =
            (luma.iter().map(|x| (x - mean) * (x - mean)).sum::<f64>() / luma.len() as f64).sqrt();
        println!("{label} luma {mean:.2} standard deviation {variation:.2}");
        (luma, mean)
    };
    (surface, Box::new(draw))
}

fn fraction(a: &[f64], b: &[f64], by: f64) -> f64 {
    a.iter().zip(b).filter(|(a, b)| **a > **b + by).count() as f64 / a.len() as f64
}

const TRIM: Paint = Paint {
    colour: [0.072, 0.069, 0.066],
    rough: 0.85,
    metal: 0.,
};

/// A rain-soaked tailgate carries around 30 to 100 g/m². Above the
/// paint's pinning threshold, the excess must run visibly in the film.
#[test]
fn a_streak_on_paint_moves_before_a_deep_sheet_forms() {
    let paint = Paint {
        colour: [0.4, 0.035, 0.019],
        rough: 0.32,
        metal: 0.,
    };
    let (skin, mut draw) = panel(Finish::Paint, paint, 0.);
    let mut coat = Coat::new(skin, Finish::Paint.base());
    coat.spread(Stuff::Water, 0.075, 1., |_| true);
    let (first, _) = draw("paint", &coat, 0.2);
    let (later, _) = draw("paint_later", &coat, 0.32);
    let runs = fraction(&later, &first, 2.);
    println!("paint at 75 g/m², {runs:.6} lit up along moving tracks");
    assert!(runs > 0.001);
}

/// The underside of a rolled lip carries pendant beads. A thin film
/// between them should not turn a dark strip into a flat bright mirror.
#[test]
fn a_wet_underside_keeps_its_shape_at_grazing_angles() {
    let (skin, mut draw) = panel(Finish::Plastic, TRIM, -1.33);
    let mut coat = Coat::new(skin, Finish::Plastic.base());
    let (bare, _) = draw("lip", &coat, 0.2);
    coat.spread(Stuff::Water, 0.058, 1., |_| true);
    let (after, _) = draw("lip_wet", &coat, 0.2);
    let mirror = fraction(&after, &bare, 10.);
    println!("bright part of a wet lip {mirror:.6}");
    assert!(mirror < 0.06);
}

#[test]
fn rain_darkens_trim_before_it_glitters() {
    let (surface, mut draw) = panel(Finish::Plastic, TRIM, 0.);
    let coat = |water: f32, mud: f32| {
        let mut coat = Coat::new(surface.clone(), Finish::Plastic.base());
        coat.spread(Stuff::Mud, mud, 0.55, |_| true);
        coat.spread(Stuff::Water, water, 1., |_| true);
        coat
    };
    let (dry, plain) = draw("dry", &coat(0., 0.), 0.);
    let (wet, damp) = draw("wet", &coat(0.065, 0.), 0.);
    let (later, _) = draw("pinned", &coat(0.065, 0.), 0.1);
    let (runs, _) = draw("runs", &coat(0.23, 0.), 0.2);
    let (moved, _) = draw("later", &coat(0.23, 0.), 0.32);
    let (_, dirt) = draw("dust", &coat(0., 0.41), 0.4);
    let (_, mud) = draw("mud", &coat(0.24, 0.41), 0.5);
    let dark = fraction(&dry, &wet, 1.);
    let bright = fraction(&wet, &dry, 15.);
    let still = fraction(&later, &wet, 2.);
    let flowing = fraction(&moved, &runs, 2.);
    println!("dark {dark:.4} bright {bright:.4} still {still:.4} flowing {flowing:.4}");
    assert!(dark > 0.6 && bright < 0.04 && damp < 0.96 * plain);
    assert!(still < 0.001 && flowing > 0.001);
    assert!(mud < 0.83 * dirt);

    // Let the physical film expire. The picture must progressively
    // uncover the dry trim, including where caps were pinned at first.
    let mut patch = Coat::new(surface.clone(), Finish::Plastic.base());
    patch.spread(Stuff::Water, 0.035, 1., |p| p[0].hypot(p[1]) < 0.145);
    let first = patch.kg();
    let (_, start) = draw("patch", &patch, 1.);
    let air = Air {
        celsius: 28.,
        humidity: 0.34,
        wind: [3., 0., 0.],
        ..Air::default()
    };
    let mut gone = vec![];
    let mut half = None;
    let dt = 1. / 30.;
    for i in 1..=30 * 600 {
        patch.step(&Motion::default(), &air, dt, &mut gone);
        if i % 30 != 0 {
            continue;
        }
        let left = patch.kg() / first;
        if half.is_none() && left < 0.5 {
            half = Some(draw("half", &patch, 1. + i as f64 * dt).1);
        }
        if left < 0.001 {
            let (_, end) = draw("dry_again", &patch, 1. + i as f64 * dt);
            println!("trim dry in {} s", i / 30);
            assert!((plain - end).abs() < 0.25);
            assert!(half.is_some_and(|mid| mid > start + 0.5 && mid < end - 0.5));
            return;
        }
    }
    panic!("after ten minutes still wet, {} g", patch.kg() * 1e3);
}
