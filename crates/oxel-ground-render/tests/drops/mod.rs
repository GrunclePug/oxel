//! A free drop at a known distance, seen from the side.
use super::{Orbit, Particle, SIZE, Stage, Style, black_dust_on_white, linear};
use oxel_ground::{Column, Domain, Location};
use std::f64::consts::PI;

fn camera(distance: f64, pixels_per_m: f64) -> Orbit {
    Orbit {
        target: Location::new(0., 24., 0.),
        yaw: 0.,
        pitch: 0.,
        range: distance,
        fov: 2. * (0.5 * f64::from(SIZE[1]) / (pixels_per_m * distance)).atan(),
        ..Orbit::default()
    }
}

fn drip(camera: &Orbit, diameter: f32) -> Particle {
    Particle {
        id: 41,
        position: camera.target,
        water: true,
        radius: 0.5 * diameter,
        drop_diameter: diameter,
        ..Particle::default()
    }
}

#[test]
fn a_falling_drop_covers_its_disc_even_when_it_travels_or_fits_inside_a_pixel() {
    let mut stage = Stage::new();
    // White water against black measures the part of the exposure it covers.
    let style = Style {
        sky: "fn style_sky(ray:vec3f)->vec3f { return vec3f(0.); }".into(),
        light: "fn style_light(m:Material,p:vec3f,n:vec3f,sun:f32,env:vec3f)->vec3f { return vec3f(0.); }".into(),
        ..black_dust_on_white()
    };
    stage
        .renderer
        .set_style(&stage.gpu, style, &mut ())
        .unwrap();
    let mut measure = |distance, diameter, velocity, centred| {
        let camera = camera(distance, 1000. / distance);
        let clear = stage.seen(&camera, SIZE, &[]).unwrap();
        let mut drop = Particle {
            velocity,
            ..drip(&camera, diameter)
        };
        if centred {
            // Otherwise the optical axis lies between four pixels.
            drop.position = drop.position.translated([0.0005, 0.0005, 0.]);
        }
        let image = stage.seen(&camera, SIZE, &[drop]).unwrap();
        let mut area = 0.;
        let mut extent = [0.; 2];
        for (x, y, p) in image.enumerate_pixels() {
            let share = linear(p[1]) - linear(clear.get_pixel(x, y)[1]);
            if share > 0.002 {
                area += share;
                for (k, value) in [x, y].into_iter().enumerate() {
                    let offset = f64::from(value) + 0.5 - 0.5 * f64::from(SIZE[k]);
                    extent[k] = offset.abs().max(extent[k]);
                }
            }
        }
        (area, extent)
    };
    let still = measure(1., 0.004, [0.; 3], false);
    let centred = measure(1., 0.0015, [0.; 3], true);
    let between = measure(1., 0.0015, [0.; 3], false);
    eprintln!("1.5 px, centred {centred:?}, between {between:?}");
    assert!(
        (centred.0 / between.0 - 1.).abs() < 0.1,
        "{centred:?}, {between:?}"
    );
    let moving = measure(1., 0.004, [0., -3., 0.], false);
    let fine = measure(2., 0.001, [0.; 3], false);
    let slant = measure(2., 0.001, [1., -1., 0.], false);
    assert!(
        (slant.0 / fine.0 - 1.).abs() < 0.1 && slant.1[0] > 1. && slant.1[1] > 1.,
        "{fine:?} and {slant:?}"
    );
    eprintln!("still {still:?}, moving {moving:?}, fine {fine:?}");
    for ((area, [across, along]), diameter, travel) in [
        (still, 4., 0.),
        (moving, 4., 3000. * 0.036 / 8.7),
        (fine, 0.5, 0.),
    ] {
        let disc = PI * diameter * diameter / 4.;
        assert!((area / disc - 1.).abs() < 0.15, "{area} of {disc} px²");
        assert!(
            (across - diameter * 0.5).abs() <= 0.75,
            "{across} px across"
        );
        assert!(
            (along - (diameter + travel) * 0.5).abs() <= 1.,
            "{along} px along"
        );
    }
}

#[test]
fn a_clear_drop_inverts_the_light_and_dark_halves_of_the_view() {
    let mut stage = Stage::new();
    stage.world = Domain::new_empty(|_: [f64; 2]| Column::default());
    let mut camera = camera(1., 3000.);
    // A sharp edge through the middle of a 12-pixel drop. Its lens shows
    // the bright half on the dark side and the dark half on the bright side.
    let style = Style {
        sky: "fn style_sky(ray:vec3f)->vec3f { return vec3f(select(0.,1.,ray.x<0.)); }".into(),
        light: "fn style_light(m:Material,p:vec3f,n:vec3f,sun:f32,env:vec3f)->vec3f { return vec3f(select(0.,1.,p.x>frame.focus.x)); }".into(),
        spray: Style::natural().spray,
        ..black_dust_on_white()
    };
    stage
        .renderer
        .set_style(&stage.gpu, style, &mut ())
        .unwrap();
    // In the sky the light is on the right. On a surface just behind
    // the drop it is on the left. The bent ray must reach the nearer one.
    for (pitch, height, side) in [(-0.35, 24., 1), (0.75, 0.035, -1)] {
        camera.pitch = pitch;
        camera.target = Location::new(0., height, 0.);
        let clear = stage.seen(&camera, SIZE, &[]).unwrap();
        let image = stage.seen(&camera, SIZE, &[drip(&camera, 0.004)]).unwrap();
        let [x, y] = SIZE.map(|n| n / 2);
        let halves = |image: &image::RgbaImage| {
            let a = [x - 3, x + 2].map(|u| image.get_pixel(u, y)[1]);
            if side == 1 { a } else { [a[1], a[0]] }
        };
        let [a, b] = halves(&clear);
        let [c, d] = halves(&image);
        eprintln!("pitch {pitch} clear {a} {b} drop {c} {d}");
        assert!(a < 30 && b > 220, "background {a} {b}");
        assert!(c > 180 && d < 125, "through the drop {c} {d}");
    }
}
