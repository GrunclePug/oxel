//! What cloth costs and how well it holds, by the length of a step. The canvas
//! starts flat in the air, falls and snaps taut on two of its corners.
use glam::{DVec3, Vec3A};
use oxel_bodies::cloth::{piece::Cloth, sheet::*, weave::Weave};
fn cpu() -> f64 {
    let s = std::fs::read_to_string("/proc/thread-self/schedstat")
        .expect("read schedstat of this thread");
    s.split(' ')
        .next()
        .expect("a split gives at least one part")
        .parse::<f64>()
        .expect("a number of nanoseconds")
        * 1e-9
}
fn main() {
    let f = Fabric::canvas();
    let n = 32;
    let cell = 2.0 / 31.;
    for hz in [60., 120., 240., 480.] {
        let s = Sheet::rectangle([n, n], cell, &f);
        let w = Weave::new(s, f);
        let mut c = Cloth::new(w, |p| DVec3::new(p.x, 0., p.y));
        for k in [c.weave.at(0, 0), c.weave.at(n - 1, 0)] {
            c.weave.weigh(k, 0.);
            c.held.push((k, Vec3A::ZERO));
        }
        let (mut most, mut least) = (0f64, 0f64);
        let ticks = 480;
        let mut time = 0.;
        for t in 0..ticks {
            let start = cpu();
            c.tick(1. / 60., 1. / hz, Vec3A::new(0., -9.81, 0.), &mut []);
            time += cpu() - start;
            if t > 120 {
                for v in [
                    &mut c.weave.speed.x,
                    &mut c.weave.speed.y,
                    &mut c.weave.speed.z,
                ] {
                    v.iter_mut().for_each(|v| *v *= 0.97);
                }
            }
            for e in c.weave.strain(&c.x) {
                (most, least) = (most.max(e), least.min(e));
            }
        }
        let end = c.weave.strain(&c.x).fold(0f64, f64::max);
        let speed = (0..c.weave.len())
            .map(|k| c.weave.speed.get(k).length())
            .fold(0., f32::max);
        println!(
            "{hz:5} Hz: {:.1} ms a second, {:.3} ms per 1/60 s, strain {least:.3} {most:.3}, at the end {end:.4}, speed {speed:.3}, mid {:.3}",
            time / ticks as f64 * 6e4,
            time / ticks as f64 * 1e3,
            c.x[c.weave.at(n / 2, n - 1)]
        );
    }
}
