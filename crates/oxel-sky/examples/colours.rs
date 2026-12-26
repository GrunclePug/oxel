//! Colours of a clear sky with the sun at some heights, as shares of the
//! sunlight above the air: `colours <degrees C> <humidity>`.
use oxel_sky::{Paint, Planet, Site, Sky, Spell};

fn main() {
    let asks: Vec<f64> = std::env::args()
        .skip(1)
        .map(|a| a.parse().expect("both are numbers"))
        .collect();
    let [t, humidity] = asks[..] else {
        panic!("colours <degrees C> <humidity>")
    };
    let spell = Spell {
        cloud: 0.,
        humidity,
        ..Spell::fair(0., t)
    };
    let sky = Sky::new(Planet::earth(), Site::default(), 172.5 * 86_400., spell);
    let moment = sky.moment();
    let began = std::time::Instant::now();
    let paint = Paint::new(&moment.veil);
    println!("{:?} to make, {:?}", began.elapsed(), moment.veil);
    let mut later = sky.clone();
    for _ in 0..288 {
        later.step(&spell, 300.);
        let l = later.moment().light;
        let degrees = l.sun[1].asin().to_degrees();
        if degrees.abs() < 12. {
            println!("{degrees:5.1} beam {:8.3} sky {:8.4}", l.beam, l.sky);
        }
    }
    let bright = |c: [f64; 3]| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    let show = |c: [f64; 3]| {
        format!(
            "{:9.2e} ({:4.2} 1 {:4.2})",
            bright(c),
            c[0] / c[1],
            c[2] / c[1]
        )
    };
    for degrees in [
        90., 60., 40., 20., 10., 8., 6., 5., 4., 2., 0., -2., -4., -6., -8., -10., -12f64,
    ] {
        let (up, far) = degrees.to_radians().sin_cos();
        let sun = [far, up, 0.];
        let look = |high: f64, turn: f64| {
            let ((s, c), (z, x)) = (high.to_radians().sin_cos(), turn.to_radians().sin_cos());
            paint.sky(2., [c * x, s, c * z], sun)
        };
        let mean = paint.level(up).iter().sum::<f64>() / 3.;
        println!("{degrees} log {:.3}", mean.log10());
        println!(
            "{degrees:4}: sun {} level {} zenith {} by the sun {} behind {}",
            show(paint.sun(0., up)),
            show(paint.level(up)),
            show(look(90., 0.)),
            show(look(3., 0.)),
            show(look(3., 180.)),
        );
    }
}
