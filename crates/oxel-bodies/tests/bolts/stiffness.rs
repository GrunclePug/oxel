//! A joint against closed formulas.
use oxel_bodies::bolts::{Joint, joint::STEEL, m, stand::Stand};
use std::f64::consts::PI;

/// A cantilever of two sections with a head that tilts, pushed at the middle
/// of the nut. The nut may lean, so nothing holds its end.
#[test]
fn a_bolt_bends_as_a_beam() {
    for (size, grip) in [
        (m(10., 1.5), 0.028),
        (m(12., 1.5), 0.02),
        (m(24., 3.), 0.096),
    ] {
        let j = Joint::new(size, grip);
        let d = j.size.d;
        let half = 0.5 * j.height;
        let (thin, middle, end) = (2. * (j.area() / PI).sqrt(), half + j.free, half + j.grip);
        let bends =
            |d: f64, a: f64, b: f64| (b.powi(3) - a.powi(3)) / (3. * STEEL * PI / 64. * d.powi(4));
        let tilt = 33. / (STEEL * d.powi(3));
        let law = bends(thin, half, middle) + bends(d, middle, end) + tilt * end * end;

        let k = j.shank().stiff;
        // One newton along X at the middle of the nut, as the face feels it.
        let (force, moment) = (1., -half);
        let whole = k[0][0] * k[5][5] - k[0][5] * k[5][0];
        let x = (k[5][5] * force - k[0][5] * moment) / whole;
        let turn = (k[0][0] * moment - k[5][0] * force) / whole;
        let got = x - half * turn;
        assert!(
            (got / law - 1.).abs() < 1e-9,
            "M{}: {got:e} m/N, a beam has {law:e}",
            d * 1e3
        );
    }
}

/// The published stiffness is along the bolt.
#[test]
fn teeth_are_as_stiff_as_published() {
    let j = Joint {
        rub: [0.; 2],
        ..Joint::new(m(16., 2.), 0.03)
    };
    let mut s = Stand::new(&j, 0.);
    let bolt = s.bolt;
    s.all.links[bolt.seat].off = true;
    s.all.thread_mut(&bolt).strip = f64::INFINITY;
    let shank = s.all.shank_mut(&bolt);
    shank.metal = None;
    // It may stretch, but not twist or bend.
    for i in [0, 2, 3, 4, 5] {
        shank.stiff[i][i] = 1e12;
    }
    s.turn(Some((0., 1e7)));
    let mut apart = |load: f64| {
        s.nut_mut().force[1] = load;
        (0..400).for_each(|_| s.step());
        s.nut().at.y - s.all.parts[bolt.tip].at.y
    };
    // Heavy, so that the roughness lies flat.
    let (low, high) = (apart(400e3), apart(420e3));
    let t = j.size.cut();
    let helix = j.height / t.pitch * 2. * PI * t.middle;
    let got = 20e3 / (high - low) / helix;
    assert!(
        (got / 5.4e10 - 1.).abs() < 0.03,
        "{got:e} N/m^2, published 5.4e10"
    );
}
