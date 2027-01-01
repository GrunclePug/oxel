//! What crosses from one owner to another, and what a body reads.
use super::Rows;
use super::basin;
use oxel_hydro::sea::airy;
use oxel_hydro::sea::surf::{G, Surf};
use rustfft::{FftPlanner, num_complex::Complex64 as C};
use std::f64::consts::TAU;

/// A linear patch around a boat, whose rim hands what it fades to the tiles.
pub fn wake() -> Rows {
    let (depth, cell, n) = (5., 0.5, 128);
    let length = n as f64 * cell;
    let mut plan = FftPlanner::new();
    let (go, back) = (plan.plan_fft_forward(n), plan.plan_fft_inverse(n));
    let k = |i: usize| {
        TAU * if i <= n / 2 {
            i as f64
        } else {
            i as f64 - n as f64
        } / length
    };
    // Level and flow of a group of waves of 8 to 16 m that runs to the right.
    let turn = |k: f64| {
        if k == 0. {
            0.
        } else {
            airy_omega(k, depth) * k.signum()
        }
    };
    let mut level: Vec<C> = (0..n)
        .map(|i| {
            let x = i as f64 * cell - 0.4 * length;
            let sum: f64 = (0..9).map(|j| (TAU / (8. + j as f64) * x).cos()).sum();
            C::new(0.004 * sum * (-(x / 9.).powi(2)).exp(), 0.)
        })
        .collect();
    let mut flow = level.clone();
    go.process(&mut flow);
    for (i, f) in flow.iter_mut().enumerate() {
        *f *= if i == 0 {
            (G * depth).sqrt()
        } else {
            turn(k(i)) / k(i)
        } / n as f64;
    }
    back.process(&mut flow);
    // The tiles run on under the patch and past it.
    let from = 128;
    let mut t = Surf::new([640, 1], cell, |_, _| -depth);
    t.fill(|_, _| [0.; 3]);
    let size = |v: &mut dyn Iterator<Item = f64>| v.map(|e| e * e).sum::<f64>();
    let before = size(&mut level.iter().map(|l| l.re));
    let water = t.water();
    let (mut given, mut most) = (0., 0.);
    let rim = 12.;
    let mut kept = before;
    while kept > 0.01 * before {
        let dt = t.longest();
        // The patch takes a whole step of any length.
        go.process(&mut level);
        go.process(&mut flow);
        for i in 0..n {
            let (w, k) = (turn(k(i)), k(i));
            let c = if i == 0 { (G * depth).sqrt() } else { w / k };
            let (s, co) = (w * dt).sin_cos();
            let (z, q) = (level[i], flow[i] / c);
            // Waves to both sides: dz/dt = -ik q, dq/dt = -i w^2/k z.
            let i1 = C::new(0., 1.);
            level[i] = (z * co - i1 * s * q) / n as f64;
            flow[i] = (q * co - i1 * s * z) * c / n as f64;
        }
        back.process(&mut level);
        back.process(&mut flow);
        for i in 0..n {
            let near = (i as f64 + 0.5).min(n as f64 - i as f64 - 0.5) * cell;
            let share = -(-dt * 3. * (1. - near / rim).max(0.).powi(2)).exp_m1();
            let (z, q) = (level[i].re * share, flow[i].re * share);
            level[i] = C::new(level[i].re - z, 0.);
            flow[i] = C::new(flow[i].re - q, 0.);
            t.add(from + i, z, [q, 0.]);
            given += z * cell;
            most += z.abs() * cell;
        }
        t.step(dt, |_, _, _| [0.; 3]);
        kept = size(&mut level.iter().map(|l| l.re));
    }
    let after = size(&mut t.depth.iter().map(|h| h - depth));
    vec![
        (
            "book.wake.water".into(),
            (t.water() - water - given).abs() / most,
        ),
        ("book.wake.energy".into(), after / before),
    ]
}
fn airy_omega(k: f64, depth: f64) -> f64 {
    (G * k.abs() * (k.abs() * depth).tanh()).sqrt()
}

/// What a swimmer, a hull or a keel reads from tiles.
pub fn feel() -> Rows {
    let depth: f64 = 5.;
    let k = 1. / depth;
    let omega = airy_omega(k, depth);
    let height = 0.05;
    let run = |omega: f64, height: f64, end: f64, see: &mut dyn FnMut(&Surf, f64)| {
        let wave = basin::low(TAU / omega, depth, height, 0.);
        let mut t = Surf::new([400, 1], 0.75, |_, _| -depth);
        t.fill(|_, _| [0.; 3]);
        t.edge(60., 1.5 * omega, [true, true, false, false]);
        while t.time < end {
            let dt = t.longest();
            // Second row of the band beyond the free water follows the wave, too.
            t.step(dt, &wave);
            see(&t, dt);
        }
    };
    let i = 200;
    let mut sums = [0f64; 3];
    run(omega, height, 20. * TAU / omega, &mut |t, _| {
        if t.time > 10. * TAU / omega {
            let a = t.level(i);
            let [top, bed] = [t.depth[i], 0.].map(|y| t.feel(i, y)[0]);
            sums = [sums[0] + a * a, sums[1] + top * top, sums[2] + bed * bed];
        }
    });
    let speed = |s: f64| (s / sums[0]).sqrt() / omega;
    let mut out = vec![
        ("feel.top".into(), speed(sums[1]) * (k * depth).tanh()),
        ("feel.bed".into(), speed(sums[2]) * (k * depth).sinh()),
    ];
    // A speck that rides on the surface for sixteen waves.
    let (period, height) = (5., 0.6);
    let omega = TAU / period;
    let k = airy::number(omega, depth);
    let (from, end) = (20. * period, 36. * period);
    let mut place = 100.;
    run(omega, height, end, &mut |t, dt| {
        if t.time > from {
            let s = place / t.dx - 0.5;
            let i = s as usize;
            let part = s - i as f64;
            let [a, b] = [i, i + 1].map(|i| t.feel(i, t.depth[i])[0]);
            place += (a + part * (b - a)) * dt;
        }
    });
    let a = 0.5 * height;
    let x = k * depth;
    let stokes = a * a * omega * k * (2. * x).cosh() / (2. * x.sinh().powi(2))
        - a * a * omega / (2. * depth) / x.tanh();
    out.push(("feel.drift".into(), (place - 100.) / (end - from) / stokes));
    out
}
