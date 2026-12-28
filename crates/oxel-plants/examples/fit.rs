//! Finds four of the five numbers of the root law from the targets marked "fit" in
//! `data/expected.json`: `cargo run --release -p oxel-plants --example fit`. Copy
//! the result into `roots::LAW`.
use oxel_plants::{
    roots::*,
    soil::Ground,
    species::{SITKA, SPRUCE, Tree},
    strength::at,
};

fn free(depth: f64) -> Ground {
    Ground::new([0.1, 0.35, 0.55, 0.], depth, 0.3)
}
fn gley(depth: f64) -> Ground {
    Ground::new([0., 0.1, 0.5, 0.4], depth, 0.7).wet_below(0.3)
}
/// Above Davos: 5 to 40 cm of soil with many stones.
fn davos() -> Ground {
    Ground::new([0.3, 0.28, 0.42, 0.], 0.4, 0.3)
}
fn misfit(law: &Law) -> (f64, [f64; 9]) {
    let pull = |t: &Tree, g: Ground, rope: f64| {
        let p = g.strata();
        pull_over(t, &mut Roots::grow(t, &g, |_| p, law), rope * t.height, 1.2)
    };
    let sitka = Tree::new(&SITKA, 0.21, 14.6);
    let per_mass = |g| strongest(&pull(&sitka, g, 0.35)).holds / sitka.stem_mass();
    let c = pull(&Tree::new(&SPRUCE, 0.40, 31.2), free(1.2), 0.2);
    let peak = strongest(&c).angle;
    let there = |d: f64, h: f64| {
        let c = pull(&Tree::new(&SPRUCE, d, h), davos(), 0.2);
        strongest(&c).holds / 1e3 / (d * d * h)
    };
    let got = [
        per_mass(free(0.6)),
        per_mass(gley(0.6)),
        peak.to_degrees(),
        reaches(&c, 0.25) / peak,
        reaches(&c, 0.5) / peak,
        reaches(&c, 0.75) / peak,
        at(&c, 2. * peak) / strongest(&c).holds,
        there(0.25, 21.),
        there(0.35, 26.),
    ];
    let want = [
        (162., 24.),
        (110.6, 17.),
        (5., 1.),
        (0.077, 0.05),
        (0.218, 0.08),
        (0.444, 0.12),
        (0.78, 0.12),
        (26.3, 6.),
        (26.3, 6.),
    ];
    let sum = got
        .iter()
        .zip(want)
        .map(|(g, (v, t))| ((g - v) / t).powi(2));
    (sum.sum(), got)
}

/// Downhill simplex on the logarithms.
fn main() {
    // How far roots slide hardly shows in these targets: 0.07 m and 2 m fit as well. So that
    // stays where the first fit put it.
    let law = |x: &[f64; 4]| {
        let [section, slender, reach, widens] = x.map(f64::exp);
        Law {
            section,
            slender,
            reach,
            widens,
            ..LAW
        }
    };
    let cost = |x: [f64; 4]| (misfit(&law(&x)).0, x);
    let search = |start: [f64; 4]| {
        let first = start.map(f64::ln);
        let mut s: [_; 5] = std::array::from_fn(|i| {
            let mut x = first;
            if i > 0 {
                x[i - 1] += 0.3;
            }
            cost(x)
        });
        for _ in 0..200 {
            s.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mid: [f64; 4] =
                std::array::from_fn(|k| s[..4].iter().map(|p| p.1[k]).sum::<f64>() / 4.);
            let worst = s[4].1;
            let try_at = |f: f64| cost(std::array::from_fn(|k| mid[k] + f * (mid[k] - worst[k])));
            let mirror = try_at(1.);
            s[4] = if mirror.0 < s[0].0 {
                let far = try_at(2.);
                if far.0 < mirror.0 { far } else { mirror }
            } else if mirror.0 < s[3].0 {
                mirror
            } else {
                let near = try_at(-0.5);
                if near.0 < s[4].0 {
                    near
                } else {
                    let top = s[0].1;
                    for p in &mut s[1..] {
                        *p = cost(std::array::from_fn(|k| 0.5 * (p.1[k] + top[k])));
                    }
                    continue;
                }
            };
        }
        s.sort_by(|a, b| a.0.total_cmp(&b.0));
        let best = law(&s[0].1);
        println!("{:.3} {best:?} {:.3?}", s[0].0, misfit(&best).1);
    };
    std::thread::scope(|s| {
        for start in [
            [0.28, 640., 0.0126, 0.2],
            [0.2, 1000., 0.02, 0.1],
            [0.3, 500., 0.02, 0.4],
        ] {
            s.spawn(move || search(start));
        }
    });
}
