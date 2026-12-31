use super::{store::AREA, *};
use crate::divide::Scenario;
use crate::{Controls, Domain, Mesh, TerrainSample};
use oxel_systems::ground::Ground;

const DIRT: Response = Response {
    plastic: 1.,
    deep: f64::INFINITY,
    soft: 0.,
    wall: 4.,
    rim: 0.35,
    snow: false,
};

fn contact(forward: [f64; 2], speed: f64, slip: f64, angle: f64) -> (Contact, Rolling) {
    (
        Contact {
            wheel: Some(0),
            normal: [0., 1., 0.],
            forward: [forward[0], 0., forward[1]],
            normal_load: 3000.,
            length: 0.2,
            width: rig::rigid::WIDTH,
            dt: 1. / 60.,
            hub_speed: speed,
            slip_speed: slip,
            ..Default::default()
        },
        Rolling {
            tread_speed: speed + slip,
            patch_angle: angle,
            ..Default::default()
        },
    )
}
#[test]
fn an_evicted_load_no_longer_sets_the_time_of_a_wheel() {
    let (mut c, roll) = contact([0., 1.], 2., 0., 0.);
    let mut im = Imprints::default();
    c.wheel = Some(TRUCK);
    im.note(c, roll, Location::ZERO, 0., None);
    c.wheel = None;
    for _ in 0..NOTES {
        im.note(c, roll, Location::ZERO, 0., None);
    }
    c.wheel = Some(TRUCK);
    for expected in [c.dt, 2. * c.dt] {
        im.note(c, roll, Location::ZERO, 0., None);
        assert_eq!(im.notes.last().unwrap().at, expected);
    }
}

/// Roll wheel 0 along +z at 60 Hz. Without slip the contact angle
/// turns back by the distance travelled over the radius.
/// The rolling ends at the domain's current time.
fn roll(
    d: &Domain,
    im: &mut Imprints,
    start: Location,
    speed: f64,
    slip: f64,
    ticks: usize,
    respond: impl Fn(Location) -> Response + Sync,
) {
    let tread = d.tread(0);
    let end = d.diagnostics().time;
    for k in 0..ticks {
        let t = k as f64 / 60.;
        let angle = 0.3 - (speed + slip) * t / rig::rigid::RADIUS;
        let (load, wheel) = contact([0., 1.], speed, slip, angle);
        im.note(
            load,
            wheel,
            start.translated([0., 0., speed * t]),
            1. / 60.,
            None,
        );
        im.update(
            &d.bed.map,
            |_| Some(tread),
            &respond,
            [end - (ticks - 1 - k) as f64 / 60., 1. / 60.],
            0.,
        );
    }
}
fn texel_of(p: Location) -> [i128; 2] {
    let t = |c: i128, l: f64| {
        c * IMPRINT_TEXELS as i128 + ((l / TEXEL) as i128).min(IMPRINT_TEXELS as i128 - 1)
    };
    [t(p.cell[0], p.local[0]), t(p.cell[1], p.local[2])]
}
fn texel(im: &Imprints, x: i128, z: i128) -> Texel {
    im.store.texel([x, z])
}
/// Every texel that holds a print, tile by tile.
fn texels(im: &Imprints) -> Vec<Texel> {
    im.store
        .tiles
        .values()
        .flat_map(|t| t.cells.iter().flat_map(|c| c.texels))
        .collect()
}
/// Height in mm along +z of each texel column within `half` of the track.
fn columns(
    im: &Imprints,
    centre_x: Location,
    from: Location,
    to: Location,
    half: f64,
) -> Vec<Vec<f64>> {
    let [x, _] = texel_of(centre_x);
    let w = (half / TEXEL) as i128;
    let z = texel_of(from)[1]..texel_of(to)[1];
    (x - w..=x + w)
        .map(|x| {
            z.clone()
                .map(|z| 1e3 * f64::from(texel(im, x, z).height()))
                .collect()
        })
        .collect()
}
/// Lag of the strongest mean autocorrelation of the columns within
/// [lo, hi], refined by a parabola, and that correlation. Staggered
/// lug columns would cancel in a mean profile, so correlate each.
fn period(columns: &[Vec<f64>], lo: usize, hi: usize) -> (f64, f64) {
    let centred: Vec<(Vec<f64>, f64)> = columns
        .iter()
        .filter_map(|s| {
            let mean = s.iter().sum::<f64>() / s.len() as f64;
            let x: Vec<f64> = s.iter().map(|v| v - mean).collect();
            let var = x.iter().map(|v| v * v).sum::<f64>() / x.len() as f64;
            (var > 1e-9).then_some((x, var))
        })
        .collect();
    assert!(!centred.is_empty(), "no relief");
    let r = |lag: usize| {
        centred
            .iter()
            .map(|(x, var)| {
                x.iter().zip(&x[lag..]).map(|(a, b)| a * b).sum::<f64>()
                    / (x.len() - lag) as f64
                    / var
            })
            .sum::<f64>()
            / centred.len() as f64
    };
    let best = (lo..=hi).max_by(|&a, &b| r(a).total_cmp(&r(b))).unwrap();
    let (a, b, c) = (r(best - 1), r(best), r(best + 1));
    let shift = if a - 2. * b + c < 0. {
        0.5 * (a - c) / (a - 2. * b + c)
    } else {
        0.
    };
    (best as f64 + shift, b)
}
/// Angular lug pitch of the tyre's own ring, in radians.
fn ring_pitch(t: &Tread) -> f64 {
    let p = Pattern::new(t);
    let columns: Vec<Vec<f64>> = (0..p.across)
        .map(|i| {
            (0..2 * p.around)
                .map(|j| f64::from(p.full.gap[(j % p.around) * p.across + i]))
                .collect()
        })
        .collect();
    let (lag, corr) = period(&columns, 8, 40);
    assert!(corr > 0.5, "the measured tread repeats, {corr}");
    lag * TAU / p.around as f64
}

/// What one wheel leaves that is asked `rate` times a second where it is and
/// what it does there, `None` while it is in the air.
fn travel(
    d: &Domain,
    rate: f64,
    seconds: f64,
    place: impl Fn(f64) -> Option<(Location, (Contact, Rolling))>,
) -> Imprints {
    let mut im = Imprints::default();
    for k in 0..=(seconds * rate).round() as usize {
        let t = k as f64 / rate;
        if let Some((centre, (c, wheel))) = place(t) {
            im.note(
                Contact { dt: 1. / rate, ..c },
                wheel,
                centre,
                1. / rate,
                None,
            );
        }
        im.update(
            &d.bed.map,
            |_| Some(d.tread(0)),
            |_| DIRT,
            [t, 1. / rate],
            0.,
        );
    }
    im
}
/// A wheel on a circle about a place, `slide` radians off its way. It rolls
/// without slip.
fn round(
    middle: Location,
    radius: f64,
    speed: f64,
    slide: f64,
    t: f64,
) -> (Location, (Contact, Rolling)) {
    let turn = speed * t / radius;
    let (sin, cos) = turn.sin_cos();
    let heading = turn + slide;
    let (c, wheel) = contact(
        [heading.sin(), heading.cos()],
        speed * slide.cos(),
        0.,
        0.3 - speed * slide.cos() * t / rig::rigid::RADIUS,
    );
    (
        middle.translated([-radius * cos, 0., radius * sin]),
        (
            Contact {
                lateral_speed: -speed * slide.sin(),
                ..c
            },
            wheel,
        ),
    )
}
/// The greatest difference in height, and how many texels only one of them has.
/// `inside` picks places by their metres from another one.
fn compare(
    a: &Imprints,
    b: &Imprints,
    from: Location,
    inside: impl Fn(f64, f64) -> bool,
) -> (f64, usize, usize) {
    let (mut apart, mut single, mut both) = (0f64, 0, 0);
    let [x0, z0] = texel_of(from);
    let reach = (9. / TEXEL) as i128;
    for z in -reach..=reach {
        for x in -reach..=reach {
            if !inside((x as f64 + 0.5) * TEXEL, (z as f64 + 0.5) * TEXEL) {
                continue;
            }
            let [p, q] = [a, b].map(|im| texel(im, x0 + x, z0 + z));
            match (p.mark() > 0., q.mark() > 0.) {
                (true, true) => {
                    both += 1;
                    apart = apart.max(f64::from((p.height() - q.height()).abs()));
                }
                (false, false) => {}
                _ => single += 1,
            }
        }
    }
    (apart, single, both)
}

#[test]
fn a_track_in_a_curve_follows_the_arc_at_any_step_and_speed() {
    let d = crate::divide::open(Scenario::ProvingGround, 42);
    let middle = Location::at_cell(-(1 << 70), 1 << 80);
    let radius = 6.;
    let half = 0.5 * rig::rigid::WIDTH + LIP;
    // The rear corner of the patch draws the outer edge.
    let edges = [radius - half, (radius + half).hypot(0.1)];
    let mut all = Vec::new();
    for (speed, seconds) in [(2., 4.8), (8., 1.2), (25., 0.4)] {
        for rate in [15., 60., 240.] {
            let im = travel(&d, rate, seconds, |t| {
                Some(round(middle, radius, speed, 0., t))
            });
            let mark = |r: f64, turn: f64| {
                let [x, z] = texel_of(middle.translated([-r * turn.cos(), 0., r * turn.sin()]));
                texel(&im, x, z).mark() > 0.
            };
            let mut off = 0f64;
            for k in 0..1300 {
                let turn = 0.1 + 1e-3 * k as f64;
                let line = (-400..=400)
                    .map(|i| radius + f64::from(i) * 1e-3)
                    .filter(|&r| mark(r, turn));
                let [low, high] = line.fold([f64::MAX, 0f64], |[a, b], r| [a.min(r), b.max(r)]);
                off = off.max((low - edges[0]).abs()).max((high - edges[1]).abs());
            }
            assert!(
                off < TEXEL,
                "at {speed} m/s and {rate} steps a second the edge is {} mm off",
                1e3 * off
            );
            all.push(im);
        }
    }
    let arc = |x: f64, z: f64| (0.1..1.4).contains(&z.atan2(-x));
    for im in &all[1..] {
        let (apart, single, both) = compare(&all[0], im, middle, arc);
        assert!(both > 30_000);
        assert!(
            apart < 1e-3 && single < both / 1000,
            "{} mm apart, {single} texels in one alone",
            1e3 * apart
        );
    }
}

#[test]
fn a_rim_that_runs_across_the_grid_has_no_steps() {
    let d = crate::divide::open(Scenario::ProvingGround, 42);
    let start = Location::at_cell(1 << 70, 1 << 80);
    for turn in [0.03f64, 0.1, 0.4] {
        let mut im = Imprints::default();
        let forward = [turn.sin(), turn.cos()];
        for k in 0..60 {
            let way = 2. * k as f64 / 60.;
            let (load, wheel) = contact(forward, 2., 0., 0.);
            im.note(
                load,
                wheel,
                start.translated([way * forward[0], 0., way * forward[1]]),
                1. / 60.,
                None,
            );
            im.update(
                &d.bed.map,
                |_| None,
                |_| DIRT,
                [k as f64 / 60., 1. / 60.],
                0.,
            );
        }
        // How wide each row is, in texels of the darkest.
        let [x0, z0] = texel_of(start);
        let rows = (40..160).map(|z| {
            (-60..160)
                .map(|x| f64::from(texel(&im, x0 + x, z0 + z).mark()) / 0.7)
                .sum::<f64>()
        });
        let [least, most] = rows.fold([f64::MAX, 0.], |[a, b], w| [a.min(w), b.max(w)]);
        assert!(
            least > 40. && most - least < 0.35,
            "from {least} to {most} texels at {turn} rad"
        );
    }
}

/// Places along an outline and the way out of it there, metres.
type Outline = Vec<([f64; 2], [f64; 2])>;
/// Along the sides of a box that is turned by `turn`, but for its corners.
fn sides([length, width]: [f64; 2], turn: f64) -> Outline {
    let (sin, cos) = turn.sin_cos();
    let place = |ahead: f64, aside: f64| [ahead * sin + aside * cos, ahead * cos - aside * sin];
    (-100..=100)
        .flat_map(|k| {
            let k = f64::from(k) / 100.;
            let [ahead, aside] = [length, width].map(|v| k * (0.5 * v - 0.02));
            [
                (place(ahead, 0.5 * width), place(0., 1.)),
                (place(0.5 * length, aside), place(1., 0.)),
            ]
        })
        .collect()
}
/// How much a texel counts so many texels away: a quadratic spline, whose slope has no
/// jumps. `print_texels` in `surface.wgsl` has the same.
fn spline(away: f64) -> f64 {
    let d = away.abs();
    if d < 0.5 {
        0.75 - d * d
    } else {
        0.5 * (1.5 - d).max(0.).powi(2)
    }
}

/// Height of a print as a picture from close up shows it, metres.
fn close_up(im: &Imprints, at: Location) -> f64 {
    let [cx, cz] = texel_of(at);
    let near = (-1..=1).flat_map(|z| (-1..=1).map(move |x| [cx + x, cz + z]));
    near.map(|[x, z]| {
        const N: i128 = IMPRINT_TEXELS as i128;
        let [dx, _, dz] = Location::at_cell(x.div_euclid(N), z.div_euclid(N)).relative_to(at);
        let weight =
            [(dx, x), (dz, z)].map(|(d, t)| spline(d / TEXEL + t.rem_euclid(N) as f64 + 0.5));
        weight[0] * weight[1] * f64::from(texel(im, x, z).height())
    })
    .sum()
}
/// Where the ground stands halfway from its `level` down to the middle of a print, in mm
/// beyond where it should, from the least to the most.
fn strays(im: &Imprints, middle: Location, level: f64, outline: &Outline, beyond: f64) -> [f64; 2] {
    let height = |[x, z]: [f64; 2]| close_up(im, middle.translated([x, 0., z]));
    let half = 0.5 * (level + height([0.; 2]));
    assert!(
        half < level - 1e-3,
        "a print down to {} m",
        2. * half - level
    );
    let off = outline.iter().map(|&([x, z], [nx, nz])| {
        let (mut inside, mut beside) = (-0.016, 0.016);
        for _ in 0..10 {
            let s = 0.5 * (inside + beside);
            if height([x + s * nx, z + s * nz]) < half {
                inside = s;
            } else {
                beside = s;
            }
        }
        1e3 * (inside - beyond)
    });
    off.fold([f64::MAX, f64::MIN], |[a, b], v| [a.min(v), b.max(v)])
}
fn plain() -> Domain {
    Domain::new_empty(|_: [f64; 2]| crate::Column {
        soil: [0., 0., 0.6, 0.],
        ..Default::default()
    })
}

#[test]
fn restart_keeps_the_track_under_a_tyre_that_lifts_next_tick() {
    let d = crate::divide::open(Scenario::ProvingGround, 42);
    let mut live = Imprints::default();
    roll(&d, &mut live, Location::ZERO, 2., 0., 7, |_| DIRT);
    assert!(!live.is_empty());
    let saved = postcard::to_allocvec(&live).unwrap();
    let mut back: Imprints = postcard::from_bytes(&saved).unwrap();
    assert_ne!(back.owner(), live.owner());
    assert!(saved == postcard::to_allocvec(&back).unwrap());
    let (mut a, mut b) = (vec![Texel::default(); AREA], vec![Texel::default(); AREA]);
    for &key in live.store.tiles.keys() {
        assert!(live.read(key, &mut a) && back.read(key, &mut b) && a == b);
    }
    let before = texels(&live);
    for im in [&mut live, &mut back] {
        im.update(&d.bed.map, |_| None, |_| DIRT, [1. / 60.; 2], 0.);
    }
    assert!(before != texels(&live));
    assert!(postcard::to_allocvec(&live).unwrap() == postcard::to_allocvec(&back).unwrap());
}

/// Texels were cut hard where a wall ran through them, and a sole had stairs of 9 mm.
#[test]
fn the_edge_of_a_sole_is_as_smooth_as_the_sole() {
    let mut d = plain();
    let soil = Response { rim: 0., ..DIRT };
    let (box_, round) = ([0.28, 0.1], 0.043);
    let turned = |turn: f64| {
        let (sin, cos) = f64::sin_cos(turn);
        let shape = move |ahead: f64, aside: f64| {
            let [a, b] = [cos * ahead + sin * aside, cos * aside - sin * ahead];
            (a.abs() <= 0.5 * box_[0] && b.abs() <= 0.5 * box_[1]).then_some([0.; 2])
        };
        Underside::new([[-0.16, 0.16]; 2], shape)
    };
    let disc = Underside::new([[-round, round]; 2], |a, b| {
        (a.hypot(b) <= round).then_some([0.; 2])
    });
    let circle: Outline = (0..360)
        .map(|k| f64::from(k).to_radians().sin_cos())
        .map(|(x, z)| ([round * x, round * z], [x, z]))
        .collect();
    let area = box_[0] * box_[1];
    let mut shapes = vec![("disc".to_string(), disc, 0., circle, PI * round * round)];
    for turn in [0.05_f64, 0.4, 0.8] {
        let block = Underside::block(box_[0], box_[1]);
        shapes.push((
            format!("block at {turn}"),
            block,
            turn,
            sides(box_, turn),
            area,
        ));
        shapes.push((
            format!("box at {turn}"),
            turned(turn),
            0.,
            sides(box_, turn),
            area,
        ));
    }
    // Each also stands on what something wider has pressed in before.
    let slab = Underside::block(0.6, 0.6);
    let middle = Location::new(0.5, 0., 0.7);
    let level = d.bed.map.full(middle.cell).env.water.bed;
    let mut press = |im: &mut Imprints, wheel, shape: &Underside, turn: f64, deep: f64, time| {
        let mut centre = middle;
        centre.local[1] = level - deep;
        let contact = Contact {
            wheel: Some(wheel),
            normal: [0., 1., 0.],
            forward: [turn.sin(), 0., turn.cos()],
            normal_load: 800.,
            ..Default::default()
        };
        std::mem::swap(im, &mut d.bed.map.imprints);
        assert!(Imprints::note_shape(&mut d.bed.map, contact, centre, shape));
        std::mem::swap(im, &mut d.bed.map.imprints);
        im.update(&d.bed.map, |_| None, |_| soil, [time, 1. / 60.], 0.);
    };
    let volume = |im: &Imprints| {
        let all: f64 = texels(im).iter().map(|t| f64::from(t.height())).sum();
        -all * TEXEL * TEXEL
    };
    for (name, shape, turn, outline, area) in shapes {
        // Less than a millimetre in a tick is not drawn at once.
        for (depth, ticks, older) in [
            (0.004, 1, 0.),
            (0.01, 1, 0.),
            (0.01, 8, 0.),
            (0.022, 5, 0.),
            (0.004, 3, 0.01),
        ] {
            let mut im = Imprints::default();
            if older > 0. {
                press(&mut im, 8, &slab, 0., older, 0.);
            }
            let before = volume(&im);
            for k in 1..=ticks {
                let k = f64::from(k);
                let deep = older + depth * k / f64::from(ticks);
                press(&mut im, 9, &shape, turn, deep, k);
            }
            // The wall is steep, but not upright.
            let foot = depth / soil.wall;
            let [least, most] = strays(&im, middle, -older, &outline, 0.5 * foot);
            assert!(
                least > -1.2 && most < 1.2 && most - least < 1.5,
                "{name}, {depth} m in {ticks} ticks, {older} m down: the edge strays from {least:.1} to {most:.1} mm"
            );
            let around = if name == "disc" {
                2. * PI * round
            } else {
                2. * (box_[0] + box_[1])
            };
            let part = (volume(&im) - before) / (depth * (area + 0.5 * foot * around));
            assert!(
                (part - 1.).abs() < 0.03,
                "{name}, {depth} m in {ticks} ticks, {older} m down: {part} of its volume"
            );
        }
    }
}

#[test]
fn a_part_of_the_hull_leaves_smooth_edges_on_all_four_sides() {
    let d = plain();
    let size = [0.3, 0.12];
    for turn in [0.05_f64, 0.4, 0.8] {
        let mut im = Imprints::default();
        let middle = Location::at_cell(1 << 60, 3).translated([0.05, 0., 0.02]);
        let contact = Contact {
            wheel: None,
            normal: [0., 1., 0.],
            forward: [turn.sin(), 0., turn.cos()],
            normal_load: 6000.,
            length: size[0],
            width: size[1],
            dt: 1. / 60.,
            ..Default::default()
        };
        im.note(contact, Rolling::default(), middle, 1. / 60., None);
        im.update(&d.bed.map, |_| None, |_| DIRT, [0., 1. / 60.], 0.);
        let [least, most] = strays(&im, middle, 0., &sides(size, turn), 0.);
        assert!(
            least > -1.2 && most < 1.2,
            "at {turn} rad the edge strays from {least:.1} to {most:.1} mm"
        );
    }
}

/// Each part of a hull left a plate with upright edges, and a load that came and went left a row
/// of them. A place that touches the ground stands for more of the hull than it knows.
#[test]
fn a_hull_that_drags_through_snow_leaves_no_steps_between_texels_or_tiles() {
    let d = plain();
    let snow = Response {
        snow: true,
        rim: 0.1,
        ..DIRT
    };
    // It goes over the corner of four tiles.
    let corner = Location::at_cell(1 << 60, 1 << 61);
    for (ahead, aside) in [(3., 0.), (3., 0.6), (0.4, -0.2)] {
        let mut im = Imprints::default();
        for k in 0..40 {
            let t = f64::from(k - 20) / 60.;
            let contact = Contact {
                wheel: None,
                normal: [0., 1., 0.],
                forward: [0., 0., 1.],
                normal_load: [400., 6000., 0., 1500.][k as usize % 4],
                length: 0.16,
                width: 0.16,
                hub_speed: ahead,
                lateral_speed: aside,
                dt: 1. / 60.,
                ..Default::default()
            };
            let at = corner.translated([aside * t, 0., ahead * t]);
            im.note(contact, Rolling::default(), at, 1. / 60., None);
            im.update(&d.bed.map, |_| None, |_| snow, [t, 1. / 60.], 0.);
        }
        let [x, z] = texel_of(corner);
        let height = |x, z| f64::from(texel(&im, x, z).height());
        let (mut deepest, mut steepest) = (0_f64, 0_f64);
        for (x, z) in (z - 160..z + 160).flat_map(|z| (x - 60..x + 60).map(move |x| (x, z))) {
            let here = height(x, z);
            deepest = deepest.min(here);
            for beside in [height(x + 1, z), height(x, z + 1)] {
                steepest = steepest.max((beside - here).abs() / TEXEL);
            }
        }
        assert!(deepest < -0.006, "a scrape only {deepest} m deep");
        assert!(
            steepest < 0.2,
            "at {ahead} and {aside} m/s a step as steep as {steepest:.2}"
        );
    }
}

#[test]
fn a_slide_a_turn_on_the_spot_and_a_hop_leave_the_same_at_any_step() {
    let d = crate::divide::open(Scenario::ProvingGround, 42);
    let middle = Location::at_cell(1 << 70, 1 << 80);
    // Sideways round a curve, the wheels steered where the truck stands, and a wheel
    // that is off the ground for a while.
    let slide = |t| Some(round(middle, 5., 6., 0.7, t));
    let steer = |t: f64| {
        let turn = 1.6 * t;
        Some((middle, contact([turn.sin(), turn.cos()], 0., 0., 0.3)))
    };
    // It leaves and lands at moments that both rates ask for. Between two steps nobody
    // knows whether it touches.
    let hop = |t: f64| (t <= 0.2 || t >= 0.4).then(|| round(middle, 6., 7., 0., t));
    type Way<'a> = (
        &'a str,
        &'a dyn Fn(f64) -> Option<(Location, (Contact, Rolling))>,
    );
    let ways: [Way<'_>; 3] = [("slide", &slide), ("steer", &steer), ("hop", &hop)];
    for (name, way) in ways {
        let [slow, fine] = [15., 240.].map(|rate| travel(&d, rate, 0.8, way));
        let (apart, single, both) = compare(&slow, &fine, middle, |_, _| true);
        assert!(
            both > 1000 && apart < 1e-3 && single < both / 100,
            "{name}: {} mm apart, {single} of {both} texels in one alone",
            1e3 * apart
        );
    }
    // Nothing is drawn where it did not touch.
    let im = travel(&d, 240., 0.8, hop);
    let (over, _) = round(middle, 6., 7., 0., 0.3);
    let [x, z] = texel_of(over);
    assert_eq!(texel(&im, x, z), Texel::default());
}

#[test]
fn rolling_lugs_repeat_at_the_tyre_pitch_and_full_slip_scrapes_a_groove() {
    let d = crate::divide::open(Scenario::ProvingGround, 42);
    let pitch = ring_pitch(d.tread(0)) * rig::rigid::RADIUS;
    let start = Location::at_cell(1 << 90, -(1 << 90)).translated([0.05, 0., 0.07]);
    let mut im = Imprints::default();
    roll(&d, &mut im, start, 2., 0., 90, |_| DIRT);
    let s = columns(
        &im,
        start,
        start.translated([0., 0., 0.4]),
        start.translated([0., 0., 2.6]),
        0.15,
    );
    let (lag, corr) = period(
        &s,
        (0.6 * pitch / TEXEL) as usize,
        (1.5 * pitch / TEXEL) as usize,
    );
    assert!(corr > 0.6, "crisp, evenly spaced prints {corr}");
    assert!(
        (lag * TEXEL / pitch - 1.).abs() < 0.02,
        "lug spacing {} m, tyre pitch {pitch} m",
        lag * TEXEL
    );
    let contrast = s.iter().flatten().fold(0f64, |m, v| m.max(v.abs()));
    assert!(contrast > 3.8, "{contrast}");
    // A spinning wheel creeping forward scrapes the same shape everywhere.
    let mut spun = Imprints::default();
    roll(&d, &mut spun, start, 0.3, 8., 90, |_| DIRT);
    let s = columns(
        &spun,
        start,
        start.translated([0., 0., 0.1]),
        start.translated([0., 0., 0.35]),
        0.15,
    );
    for c in &s {
        let (lo, hi) = c
            .iter()
            .fold((f64::MAX, f64::MIN), |(a, b), &v| (a.min(v), b.max(v)));
        assert!(hi - lo <= 0.3, "no lug contrast along a slide: {lo}..{hi}");
    }
    // Circumferential grooves leave ridges; the scrape is a groove overall.
    let mean = s.iter().flatten().sum::<f64>() / s.iter().flatten().count() as f64;
    assert!(
        mean < -1.,
        "a scraped groove below the smooth surface: {mean}"
    );
}

#[test]
fn a_driven_truck_prints_its_lugs_in_phase_with_the_wheel() {
    let mut d = crate::divide::open(Scenario::ProvingGround, 42);
    for _ in 0..30 {
        d.step(1. / 60., Controls::default());
    }
    let (from, spun) = (d.pose().wheels[0].position, d.pose().wheels[0].spin);
    for _ in 0..150 {
        d.step(
            1. / 60.,
            Controls {
                throttle: 0.17,
                ..Default::default()
            },
        );
    }
    let to = d.pose().wheels[0].position;
    let forward = to.relative_to(from);
    // Across the fall of this hill the tyres slip a little in the sand.
    assert!(
        forward[2] > 1.3 && forward[0].abs() < 0.07 * forward[2],
        "{forward:?}"
    );
    // The rigid wheel rolls on its loaded radius, not the nominal one, and slips by
    // a tenth or so in this sand.
    let rolling = forward[2] / (d.pose().wheels[0].spin - spun);
    assert!((0.35..0.44).contains(&rolling), "{rolling}");
    let pitch = ring_pitch(d.tread(0)) * rolling;
    let s = columns(
        d.imprints(),
        to,
        from.translated([0., 0., 0.5]),
        to.translated([0., 0., -0.5]),
        0.12,
    );
    let (lag, corr) = period(
        &s,
        (0.6 * pitch / TEXEL) as usize,
        (1.5 * pitch / TEXEL) as usize,
    );
    assert!(corr > 0.5, "evenly spaced prints {corr}");
    assert!(
        (lag * TEXEL / pitch - 1.).abs() < 0.03,
        "lug spacing {} m, tyre pitch {pitch} m",
        lag * TEXEL
    );
}

#[test]
fn wet_mud_closes_a_print_until_nothing_is_kept_of_it() {
    let mud = |_: [f64; 2]| crate::Column {
        height: 1.,
        soil: [0., 0., 0.2, 0.8],
        moisture: 1.,
        ..Default::default()
    };
    let mut d = Domain::new_box(mud, [[-0.7; 2], [0.7; 2]]);
    let press = |ground: &mut dyn Ground, _: Location, dt: f64| {
        ground.apply(Contact {
            wheel: Some(9),
            normal: [0., 1., 0.],
            forward: [0., 0., 1.],
            impulse: [0., -3000. * dt, 0.],
            normal_load: 3000.,
            pressure: 3e4,
            length: 0.3,
            width: 0.3,
            sinkage: 0.05,
            dt,
            ..Default::default()
        })
    };
    d.step_with(1. / 60., Location::ZERO, press);
    d.step_empty(1. / 60., Location::ZERO);
    let strongest = |im: &Imprints| {
        im.store
            .tiles
            .values()
            .flat_map(|t| &t.cells)
            .map(|c| c.veil.relief.max(c.veil.mark))
            .max()
            .unwrap_or(0)
    };
    let mut im = std::mem::take(&mut d.bed.map.imprints);
    let mut last = strongest(&im);
    assert_eq!(last, 255);
    let mut time = 1.;
    for _ in 0..12 {
        time += 600.;
        im.update(&d.bed.map, |_| None, |_| DIRT, [time, 1. / 60.], 0.);
        let now = strongest(&im);
        assert!(now < last || now == 0, "the print stopped closing at {now}");
        last = now;
    }
    assert_eq!(
        (last, im.len(), im.store.held, im.store.waiting()),
        (0, 0, 0, 0)
    );
}

/// Waves over old tracks went on for minutes behind a truck that stood in a ford, and
/// each of them had every print looked at ten times a second.
#[test]
fn water_over_a_print_has_it_looked_at_less_often_than_work_on_its_ground() {
    let ford = |_: [f64; 2]| crate::Column {
        height: -0.2,
        soil: [0., 0.8, 0., 0.],
        water_level: Some(0.),
        ..Default::default()
    };
    let mut looks = [0; 2];
    for (works, looks) in [false, true].into_iter().zip(&mut looks) {
        let mut d = Domain::new_box(ford, [[-0.7; 2], [0.7; 2]]);
        d.step_with(
            1. / 60.,
            Location::ZERO,
            |ground: &mut dyn Ground, _: Location, dt: f64| {
                ground.apply(Contact {
                    wheel: Some(9),
                    point: [0., -0.2, 0.],
                    normal: [0., 1., 0.],
                    forward: [0., 0., 1.],
                    impulse: [0., -3000. * dt, 0.],
                    normal_load: 3000.,
                    pressure: 3e4,
                    length: 0.3,
                    width: 0.3,
                    sinkage: 0.05,
                    dt,
                    ..Default::default()
                })
            },
        );
        d.step_empty(1. / 60., Location::ZERO);
        let mut im = std::mem::take(&mut d.bed.map.imprints);
        let relief = |im: &Imprints| {
            im.store
                .tiles
                .values()
                .flat_map(|t| &t.cells)
                .map(|c| c.veil.relief)
                .max()
                .unwrap_or(0)
        };
        assert_eq!(relief(&im), 255);
        let map = &mut d.bed.map;
        let (mut time, mut last) = (1., im.store.looked());
        for _ in 0..600 {
            time += 1. / 60.;
            map.serial += 1;
            for t in &mut map.patches {
                for c in &mut t.data {
                    c.env.water.vx = 0.3;
                }
                if works {
                    t.touch_cells(map.serial, crate::atlas::CellMask::ALL);
                } else {
                    t.touch_water(map.serial, crate::atlas::CellMask::ALL);
                }
            }
            im.update(map, |_| None, |_| DIRT, [time, 1. / 60.], 0.);
            let now = im.store.looked();
            *looks += usize::from(now != last);
            last = now;
        }
        // It loses 3 % a second to this water, however often somebody looks.
        assert!(
            (180..=195).contains(&relief(&im)),
            "{} of 255 are left after ten seconds",
            relief(&im)
        );
    }
    assert!(
        looks[0] <= 21 && looks[1] >= 80,
        "{looks:?} looks in ten seconds"
    );
}

#[test]
fn a_guest_wheel_prints_the_same_however_it_divides_the_tick() {
    let marks = |parts: usize| {
        let soil = |_: [f64; 2]| crate::Column {
            soil: [0., 0., 0.6, 0.],
            ..Default::default()
        };
        let mut d = Domain::new_empty(soil);
        d.step_with(1. / 60., Location::ZERO, |ground, _, dt| {
            for _ in 0..parts {
                let dt = dt / parts as f64;
                ground.apply(Contact {
                    wheel: Some(5),
                    normal: [0., 1., 0.],
                    forward: [0., 0., 1.],
                    impulse: [0., -600. * dt, 0.],
                    normal_load: 600.,
                    pressure: 1e4,
                    length: 0.2,
                    width: 0.3,
                    sinkage: 0.03,
                    dt,
                    ..Default::default()
                });
            }
        });
        texels(d.imprints())
    };
    let whole = marks(1);
    assert!(whole.iter().any(|t| t.height() > 0.));
    assert!(marks(4) == whole);
}

#[test]
fn prints_are_continuous_across_tile_borders_at_any_address() {
    let d = crate::divide::open(Scenario::ProvingGround, 42);
    let pattern = Pattern::new(d.tread(1));
    let offset = [-0.031, 0., 0.052];
    let window = |cell: [i128; 2]| {
        let centre = Location::at_cell(cell[0], cell[1]).translated(offset);
        let mut im = Imprints::default();
        let (contact, wheel) = contact([0.6, 0.8], 2., 0.4, 1.1);
        let note = Note {
            contact,
            wheel,
            centre,
            at: 0.,
            radius: 0.42,
            shape: None,
        };
        let touch = touch(&note, Some(&pattern), DIRT);
        let mut print = Painting::default();
        super::roll(&mut print, &[touch], 0, false, Some(&pattern), true);
        im.press(
            &Sheet {
                map: &d.bed.map,
                time: 0.,
                next: 1,
            },
            &print,
            tread_on,
        );
        let [x, z] = texel_of(centre);
        let texels: Vec<Texel> = (-40..=40)
            .flat_map(|j| (-40..=40).map(move |i| (i, j)))
            .map(|(i, j)| texel(&im, x + i, z + j))
            .collect();
        (im.len(), texels)
    };
    let (n, inside) = window([8, 8]);
    assert_eq!(n, 1);
    assert!(inside.iter().filter(|t| t.height() != 0.).count() > 500);
    for corner in [
        [1 << 100, -(1 << 104)],
        [-(1 << 120), 1 << 119],
        [0, 0],
        [-16, 16],
    ] {
        let (n, across) = window(corner);
        assert_eq!(n, 4, "the print straddles a tile corner");
        assert!(across == inside, "seam at {corner:?}");
    }
}

fn fill(d: &mut Domain, centre: Location, radius: f64, f: impl Fn(&mut crate::ground::GroundCell)) {
    let r = (radius / CELL).ceil() as i128;
    for z in -r..=r {
        for x in -r..=r {
            let p = centre.translated([x as f64 * CELL, 0., z as f64 * CELL]);
            let Some((t, i)) = d.bed.map.index(p.cell) else {
                continue;
            };
            let patch = &mut d.bed.map.patches[t];
            f(&mut patch.data[i]);
            patch.data[i].sync();
            patch.touch(d.bed.map.serial);
        }
    }
}
/// How much relief shows in a cell, in millimetres.
fn magnitude(im: &Imprints, cell: [i128; 2]) -> f64 {
    let at = |i: usize| (i as f64 + 0.5) * CELL / 12.;
    let points = (0..12).flat_map(|j| (0..12).map(move |i| (i, j)));
    points
        .map(|(i, j)| {
            1e3 * im
                .relief(Location::at_cell(cell[0], cell[1]).translated([at(i), 0., at(j)]))
                .abs()
        })
        .sum::<f64>()
        / 144.
}

#[test]
fn soil_covers_a_print_there_and_digging_brings_it_back() {
    let mut d = crate::divide::open(Scenario::ProvingGround, 42);
    for _ in 0..20 {
        d.step(1. / 60., Controls::default());
    }
    let start = d.pose().position.translated([3., 0., -1.]);
    // Soil under snow would lift the print in it.
    fill(&mut d, start.translated([0., 0., 1.]), 2., |c| {
        c.env.snow_depth = 0.;
        c.env.snow_swe = 0.;
    });
    let mut im = std::mem::take(&mut d.bed.map.imprints);
    roll(&d, &mut im, start, 2., 0., 70, |_| DIRT);
    d.bed.map.imprints = im;
    let buried = start.translated([0., 0., 0.6]);
    let control = start.translated([0., 0., 1.8]);
    let look = |d: &Domain| {
        [
            magnitude(d.imprints(), buried.cell),
            magnitude(d.imprints(), control.cell),
        ]
    };
    let before = look(&d);
    assert!(before.iter().all(|&m| m > 1.), "{before:?}");
    let revision = d.imprints().revision();
    let settle = |d: &mut Domain| {
        for _ in 0..12 {
            d.step(1. / 60., Controls::default());
        }
    };
    fill(&mut d, buried, 0.4, |c| c.layer.soil[2] += 0.12);
    settle(&mut d);
    let after = look(&d);
    assert!(
        after[0] < 0.25 * before[0],
        "12 cm of new soil cover the print: {before:?} -> {after:?}"
    );
    assert!(
        after[1] > 0.99 * before[1],
        "untouched ground keeps it: {before:?} -> {after:?}"
    );
    assert!(
        d.imprints()
            .changed_since(revision)
            .any(|k| k == crate::atlas::tile(buried.cell))
    );
    fill(&mut d, buried, 0.4, |c| c.layer.soil[2] -= 0.12);
    settle(&mut d);
    assert!(
        look(&d)[0] > 0.9 * before[0],
        "it is there again: {before:?} -> {:?}",
        look(&d)
    );
}

#[test]
fn rock_and_pavement_take_only_a_faint_mark() {
    let mut d = crate::divide::open(Scenario::ProvingGround, 42);
    let start = d.pose().position.translated([3., 0., -1.]);
    for asphalt in [false, true] {
        fill(&mut d, start.translated([0., 0., 0.5]), 1.2, |c| {
            if asphalt {
                c.asphalt = 1.;
            } else {
                c.layer.soil = [0.; 4];
            }
            c.env.snow_depth = 0.;
            c.env.snow_swe = 0.;
        });
        let mut im = Imprints::default();
        let map = &d.bed.map;
        roll(&d, &mut im, start, 2., 0.5, 30, |p| {
            Response::of(&map.sample(p))
        });
        let mut marks = 0;
        for x in texels(&im) {
            assert_eq!(
                x.height(),
                0.,
                "no relief on {}",
                if asphalt { "asphalt" } else { "rock" }
            );
            assert!(x.mark() <= 0.32, "{x:?}");
            marks += usize::from(x.mark() > 0.);
        }
        assert!(marks > 1000, "a faint mark remains: {marks}");
        // Where the tyre rolls and does not slide it leaves nothing, and asks for nothing.
        let mut im = Imprints::default();
        roll(&d, &mut im, start, 2., 0.02, 30, |p| {
            Response::of(&map.sample(p))
        });
        assert!(im.is_empty());
    }
}

#[test]
fn depth_follows_the_material() {
    let at = |material: [f64; 4], moisture: f64| {
        Response::of(&TerrainSample {
            material,
            moisture,
            overburden: 0.5,
            ..Default::default()
        })
    };
    let snow = |density: f64| {
        Response::of(&TerrainSample {
            snow: 0.2,
            snow_density: density,
            overburden: 0.5,
            ..Default::default()
        })
    };
    let mud = at([0., 0., 0., 1.], 0.5);
    let dirt = at([0., 0., 1., 0.], 0.25);
    let dry_sand = at([0., 1., 0., 0.], 0.02);
    let gravel = at([1., 0., 0., 0.], 0.05);
    assert!(mud.plastic >= dirt.plastic && dirt.plastic > 0.9);
    assert!(dry_sand.plastic < 0.4 && dry_sand.soft > 0.01);
    assert!(gravel.plastic < 0.1);
    // Any snow keeps an edge, and lugs of 18 mm go all the way into fresh snow only.
    let kinds = [100., 400., 600.].map(snow);
    assert!(kinds.iter().all(|s| s.plastic > 0.9 && s.soft < 0.005));
    assert!(
        kinds[0].deep > 0.018 && (0.005..0.018).contains(&kinds[1].deep) && kinds[2].deep < 0.005
    );
    assert_eq!(
        Response::of(&TerrainSample {
            overburden: 0.,
            ..Default::default()
        })
        .plastic,
        0.
    );
    assert_eq!(
        Response::of(&TerrainSample {
            asphalt: 1.,
            overburden: 0.5,
            material: [0., 0., 1., 0.],
            ..Default::default()
        })
        .plastic,
        0.
    );
}

#[test]
fn capacity_evicts_the_least_recently_changed_tile() {
    let d = crate::divide::open(Scenario::ProvingGround, 42);
    let tread = d.tread(0);
    let mut im = Imprints::default();
    let mut keys = Vec::new();
    for k in 0..5i128 {
        let centre = Location::at_cell(k * 1000 + (1 << 70), -(1 << 70)).translated([0.3, 0., 0.3]);
        keys.push(crate::atlas::tile(centre.cell));
        let (load, wheel) = contact([0., 1.], 2., 0., 0.);
        im.note(load, wheel, centre, 1. / 60., None);
        im.update(
            &d.bed.map,
            |_| Some(tread),
            |_| DIRT,
            [k as f64, 1. / 60.],
            0.,
        );
        assert_eq!(im.revision(), k as u64 + 1);
        // Each print takes as many cells as the first.
        if k == 0 {
            im.set_capacity(3 * im.store.held);
        }
    }
    assert_eq!(im.len(), 3);
    for (k, key) in keys.iter().enumerate() {
        assert_eq!(im.stamp(*key), (k >= 2).then_some(k as u64 + 1), "{k}");
    }
    let mut out = vec![Texel::new(0.01, 1.); AREA];
    assert!(!im.read(keys[0], &mut out) && out.iter().all(|t| *t == Texel::default()));
    assert!(im.read(keys[4], &mut out) && out.iter().any(|t| t.height() != 0.));
    let mut since: Vec<_> = im.changed_since(3).collect();
    since.sort();
    let mut expected = vec![keys[0], keys[1], keys[3], keys[4]];
    expected.sort();
    assert_eq!(since, expected);
    assert_eq!(im.changed_since(0).count(), 5);
}

#[test]
fn a_patched_copy_reads_the_same_through_eviction_reset_and_another_world() {
    let mut copy = Imprints::default();
    let mut follow = |d: &Domain, every_tile: bool| {
        let im = d.imprints();
        copy.apply(im.patch_since(copy.owner(), copy.revision()));
        assert_eq!(
            (copy.owner(), copy.revision(), copy.len()),
            (im.owner(), im.revision(), im.len())
        );
        let (mut a, mut b) = (vec![Texel::default(); AREA], vec![Texel::default(); AREA]);
        for (&k, t) in im.store.tiles.iter().filter(|_| every_tile) {
            assert_eq!(copy.stamp(k), Some(t.stamp));
            assert!(im.read(k, &mut a) && copy.read(k, &mut b) && a == b);
            let (mut v, mut w) = ([[0; 4]; SIDE * SIDE], [[0; 4]; SIDE * SIDE]);
            im.veil(k, &mut v);
            copy.veil(k, &mut w);
            assert_eq!(v, w);
        }
    };
    let mut world = crate::divide::open(Scenario::ProvingGround, 42);
    world.bed.map.imprints.set_capacity(150);
    for tick in 0..240 {
        world.step(
            1. / 60.,
            crate::Controls {
                throttle: 1.,
                ..Default::default()
            },
        );
        if tick % 3 != 1 {
            follow(&world, tick % 20 == 0);
        }
    }
    assert!(!world.imprints().is_empty());
    world.reset(crate::divide::Divide::new(Scenario::QuarryDig, 42));
    follow(&world, true);
    let mut other = crate::divide::open(Scenario::ProvingGround, 42);
    for _ in 0..60 {
        other.step(
            1. / 60.,
            crate::Controls {
                throttle: 1.,
                ..Default::default()
            },
        );
    }
    follow(&other, true);
}
#[test]
fn body_contact_scrapes_the_ground() {
    let d = crate::divide::open(Scenario::ProvingGround, 42);
    let tread = d.tread(0);
    let mut im = Imprints::default();
    let centre = Location::at_cell(-(1 << 60), 3);
    let c = Contact {
        wheel: None,
        normal: [0., 1., 0.],
        forward: [1., 0., 0.],
        normal_load: 6000.,
        length: 0.3,
        width: 0.2,
        dt: 1. / 240.,
        ..Default::default()
    };
    im.note(c, Rolling::default(), centre, 1. / 240., None);
    im.update(&d.bed.map, |_| Some(tread), |_| DIRT, [0., 1. / 60.], 0.);
    let [x, z] = texel_of(centre);
    let t = texel(&im, x, z);
    assert!(t.height() < -0.005 && t.mark() > 0.47, "{t:?}");
    // It fades out beside the patch over half of its width, and is gone from there on.
    let end = ((0.5 * c.length + 0.5 * c.width) / TEXEL).ceil() as i128;
    assert_eq!(texel(&im, x + end + 1, z), Texel::default());
    assert!(texel(&im, x + end / 2, z).height() < 0.);
}

/// Whoever leaves something in a cell has to say so, or that cell settles late.
#[test]
fn a_hull_tells_how_far_its_print_goes() {
    let d = crate::divide::open(Scenario::ProvingGround, 42);
    let tread = d.tread(0);
    for (size, speed) in [([0.6, 0.6], 0.), ([0.2, 0.9], 0.), ([0.6, 0.6], 20.)] {
        let mut im = Imprints::default();
        let centre = Location::at_cell(4, 3);
        let c = Contact {
            wheel: None,
            normal: [0., 1., 0.],
            forward: [0.6, 0., 0.8],
            normal_load: 6000.,
            width: size[0],
            length: size[1],
            hub_speed: speed,
            dt: 1. / 60.,
            ..Default::default()
        };
        im.note(c, Rolling::default(), centre, 1. / 60., None);
        im.update(&d.bed.map, |_| Some(tread), |_| DIRT, [0., 1. / 60.], 0.);
        let cells = im.box_print.cells.iter().zip(&im.box_print.news);
        let far = cells.filter(|(_, new)| !new.is_empty()).map(|(cell, _)| {
            let [x, _, z] = Location::at_cell(cell[0], cell[1]).relative_to(centre);
            x.hypot(z)
        });
        let far = far.fold(0., f64::max);
        let says = hull_reach(&c) + CELL;
        assert!(far > 0.3 && far <= says, "{far} m and not {says} m");
    }
}
/// One shape has one note in a tick, also if it goes on into another tile meanwhile.
#[test]
fn a_shape_that_crosses_a_tile_within_a_tick_is_noted_once() {
    let mut d = crate::divide::open(Scenario::ProvingGround, 42);
    let shape = Underside::block(0.3, 0.3);
    let border = Location::at_cell(16, 3).translated([-0.5 * CELL, 0., 0.]);
    for x in [-0.01, 0.02, 0.06, 0.1, 0.14] {
        let c = Contact {
            wheel: Some(TRUCK),
            normal: [0., 1., 0.],
            forward: [1., 0., 0.],
            normal_load: 500.,
            dt: 1. / 240.,
            ..Default::default()
        };
        let at = border.translated([x, 0., 0.]);
        assert!(Imprints::note_shape(&mut d.bed.map, c, at, &shape));
    }
    assert_eq!(d.bed.map.imprints.notes.len(), 1);
}

#[test]
fn forces_and_cells_are_identical_with_the_layer_on_or_off() {
    let run = |on: bool| {
        let mut d = crate::divide::open(Scenario::ProvingGround, 42);
        d.set_imprints_enabled(on);
        for k in 0..240 {
            d.step(
                1. / 60.,
                Controls {
                    throttle: 0.45,
                    steer: if k > 120 { 0.7 } else { 0. },
                    ..Default::default()
                },
            );
        }
        d
    };
    let (a, b) = (run(true), run(false));
    assert!(a.imprints().len() > 4 && b.imprints().is_empty());
    assert_eq!(format!("{:?}", a.pose()), format!("{:?}", b.pose()));
    assert_eq!(
        format!("{:?}", a.diagnostics()),
        format!("{:?}", b.diagnostics())
    );
    assert_eq!(
        format!("{:?}", a.truck_momenta()),
        format!("{:?}", b.truck_momenta())
    );
    assert_eq!(a.bed.map.patches.len(), b.bed.map.patches.len());
    for (p, q) in a.bed.map.patches.iter().zip(&b.bed.map.patches) {
        assert_eq!(p.key, q.key);
        assert!(p.data == q.data, "cells differ in {:?}", p.key);
    }
}

/// Many boxes that stand 2 m apart.
struct Crowd {
    rows: [i32; 2],
    down: f64,
}
impl crate::Guest for Crowd {
    fn at(&self) -> Location {
        Location::ZERO
    }
    fn meet(&mut self, ground: &mut dyn Ground, origin: Location, dt: f64) {
        let block = Underside::block(0.3, 0.2);
        for (i, j) in (0..self.rows[0]).flat_map(|i| (0..self.rows[1]).map(move |j| (i, j))) {
            let at = [i - self.rows[0] / 2, j - self.rows[1] / 2].map(|k| 2. * f64::from(k));
            let [x, _, z] = Location::new(at[0], 0., at[1]).relative_to(origin);
            ground.apply_shape(
                Contact {
                    point: [x, ground.height(x, z) - self.down, z],
                    normal: [0., 1., 0.],
                    forward: [0., 0., 1.],
                    impulse: [0., -1200. * dt, 0.],
                    normal_load: 1200.,
                    pressure: 2e4,
                    length: 0.3,
                    width: 0.2,
                    dt,
                    ..Contact::default()
                },
                &block,
            );
        }
    }
}
/// Each cell once asked every shape in the world, so a crowd cost its square.
#[test]
fn a_shape_among_many_costs_no_more_than_among_few() {
    let asked = |rows: [i32; 2]| {
        let mut w = Domain::new_empty(|_: [f64; 2]| crate::Column {
            soil: [0., 0.4, 0., 0.],
            ..Default::default()
        });
        let mut crowd = Crowd { rows, down: 0.01 };
        for _ in 0..8 {
            w.step_among(1. / 60., Controls::default(), None, &mut [&mut crowd]);
        }
        let im = w.imprints();
        let shapes = (rows[0] * rows[1]) as usize;
        assert_eq!(im.pressed.len(), shapes, "not all of them print");
        let all = [&im.noted, &im.stood, &im.areas, &im.guarded];
        let asked = all.map(|p| p.asked.load(std::sync::atomic::Ordering::Relaxed));
        println!("{shapes} shapes: {asked:?} questions about notes, contacts, areas and guards");
        asked.iter().sum::<usize>() as f64 / shapes as f64
    };
    let (few, many) = (asked([5, 4]), asked([20, 10]));
    println!("{few:.0} questions for each of 20 shapes, {many:.0} for each of 200");
    assert!(few > 100., "nobody counts");
    assert!(
        many < 1.5 * few,
        "{few} questions for each of 20 shapes and {many} of 200"
    );
}

/// Something flat that presses with 20 kPa.
struct Weight {
    at: Location,
    shape: Underside,
    area: f64,
}
impl crate::Guest for Weight {
    fn at(&self) -> Location {
        self.at
    }
    fn meet(&mut self, ground: &mut dyn Ground, origin: Location, dt: f64) {
        let load = 2e4 * self.area;
        ground.apply_shape(
            Contact {
                point: self.at.relative_to(origin),
                normal: [0., 1., 0.],
                forward: [0., 0., 1.],
                impulse: [0., -load * dt, 0.],
                normal_load: load,
                pressure: 2e4,
                length: self.area.sqrt(),
                width: self.area.sqrt(),
                dt,
                ..Default::default()
            },
            &self.shape,
        );
    }
}

/// Both boots of somebody who stands: heel and toes of each press on their own.
struct Stands {
    at: Location,
    sunk: [f64; 4],
}
impl crate::Guest for Stands {
    fn at(&self) -> Location {
        self.at
    }
    fn meet(&mut self, ground: &mut dyn Ground, origin: Location, dt: f64) {
        let half = Underside::block(0.15, 0.09);
        let [x, _, z] = self.at.relative_to(origin);
        for (k, sunk) in self.sunk.iter_mut().enumerate() {
            let x = x + if k < 2 { -0.09 } else { 0.09 };
            let z = z + if k % 2 == 0 { -0.074 } else { 0.074 };
            let load = 200.;
            *sunk = sunk.min(ground.height(x, z));
            let contact = Contact {
                wheel: Some(4 + k),
                point: [x, *sunk, z],
                normal: [0., 1., 0.],
                forward: [0., 0., 1.],
                impulse: [0., -load * dt, 0.],
                normal_load: load,
                pressure: load / (0.15 * 0.09),
                length: 0.15,
                width: 0.09,
                dt,
                ..Contact::default()
            };
            ground.apply_shape(contact, &half);
        }
    }
}
/// Heel and toes of two boots touch some cells together. Each of the four once added all
/// that those had gone down to its print, so a block with straight edges stood up around
/// whoever stood in snow. Snow that falls on all of it does not leave a pit there either.
#[test]
fn the_ground_beside_two_boots_stays_where_it_was() {
    for (name, density, bond) in [("powder", 100., 0.), ("settled", 200., 0.6)] {
        let mut w = Domain::new_empty(move |_: [f64; 2]| crate::Column {
            snow_depth: 0.3,
            snow_density: density,
            snow_bond: bond,
            snow_grain_mm: 0.3,
            ..Default::default()
        });
        let at = Location::new(0.05, 0., 0.03);
        let level = w.sample(at).height;
        let mut who = Stands {
            at,
            sunk: [level; 4],
        };
        for _ in 0..60 {
            w.step_among(1. / 60., Controls::default(), None, &mut [&mut who]);
        }
        let deep = level - who.sunk.into_iter().fold(level, f64::min);
        let look = |w: &Domain| {
            let im = w.imprints();
            // The middle of a texel, and how high the ground shows there.
            let place = |k: [i128; 2]| {
                let [x, z] = k.map(|k| (k as f64 + 0.5) * TEXEL);
                Location::at_cell(0, 0).translated([x, 0., z])
            };
            let shows = |k: [i128; 2]| {
                w.sample(place(k)).height - level + f64::from(texel(im, k[0], k[1]).height())
            };
            // The lowest and the highest ground beside the holes, and the largest step.
            let (mut low, mut high, mut step) = (f64::INFINITY, f64::NEG_INFINITY, 0_f64);
            for (x, z) in (-80..80).flat_map(|z| (-80..80).map(move |x| (x, z))) {
                let [dx, _, dz] = place([x, z]).relative_to(at);
                if (dx.abs() - 0.135).max(dz.abs() - 0.15) < 0.03 {
                    continue;
                }
                let here = shows([x, z]);
                (low, high) = (low.min(here), high.max(here));
                for beside in [[x + 1, z], [x, z + 1]] {
                    step = step.max((shows(beside) - here).abs());
                }
            }
            [low, high, step]
        };
        let [low, high, step] = look(&w);
        println!("{name}: soles {deep} m deep, ground from {low} to {high} m, steps of {step} m");
        assert!(deep > 0.01, "{name}: nobody stood there");
        assert!(
            low > -0.0015 && high < 0.0015 && step < 0.0015,
            "{name}: the ground beside soles {deep} m deep stands {low} to {high} m high, with edges of {step} m"
        );
        // It comes down little by little, and here a tenth more than there.
        for _ in 0..100 {
            let falls = std::cell::Cell::new(0_u32);
            fill(&mut w, at, 2., |c| {
                falls.set(falls.get() + 1);
                let more = 2e-4 * (1. + 0.1 * (f64::from(falls.get() % 7) / 3. - 1.));
                c.env.snow_swe += more * c.env.snow_swe / c.env.snow_depth;
                c.env.snow_depth += more;
            });
            w.step_among(1. / 60., Controls::default(), None, &mut [&mut who]);
        }
        let [low, high, step] = look(&w);
        println!("{name}: with 20 mm of snow on it from {low} to {high} m, steps of {step} m");
        assert!(
            low > 0.017 && high < 0.023 && step < 0.0015,
            "{name}: under 20 mm of new snow it stands {low} to {high} m high, with edges of {step} m"
        );
    }
}
/// Height of the triangle of a mesh below a place, metres.
fn drawn(mesh: &Mesh, at: Location) -> f64 {
    let [x, _, z] = at.relative_to(mesh.anchor);
    mesh.triangles()
        .iter()
        .find_map(|t| {
            let [a, b, c] = t.map(|v| v.position.map(f64::from));
            let side =
                |p: [f64; 3], q: [f64; 3]| (q[0] - p[0]) * (z - p[2]) - (q[2] - p[2]) * (x - p[0]);
            let all = (b[0] - a[0]) * (c[2] - a[2]) - (b[2] - a[2]) * (c[0] - a[0]);
            let [u, v, w] = [side(b, c), side(c, a), side(a, b)].map(|s| s / all);
            (all != 0. && u >= -1e-9 && v >= -1e-9 && w >= -1e-9)
                .then(|| u * a[1] + v * b[1] + w * c[1])
        })
        .expect("the mesh covers it")
        + mesh.anchor.local[1]
}
/// A picture adds a print to its mesh, and that has other points near its middle
/// than farther out. Both must show the bottom of the hole where the shape stood,
/// and the same ground around it as whoever adds the print to a sample.
#[test]
fn the_print_of_a_shape_adds_up_to_it_in_a_picture_near_and_far() {
    // As long and wide as a boot, across the cells.
    let (length, width) = (0.3, 0.11);
    let mut found = vec![];
    for (offset, density) in [(0., 250.), (0.03, 180.), (0.06, 250.), (0.1, 180.)] {
        let snow = move |_: [f64; 2]| crate::Column {
            snow_depth: 0.4,
            snow_density: density,
            ..Default::default()
        };
        let mut w = Domain::new_empty(snow);
        let start = Location::new(offset, 0., 0.7 * offset);
        let level = w.sample(start).height;
        let mut weight = Weight {
            at: start,
            shape: Underside::block(length, width),
            area: length * width,
        };
        for _ in 0..40 {
            // It stands on the lowest ground there is.
            let map = &w.bed.map;
            let cells = map
                .patches
                .iter()
                .chain(&map.leaves)
                .flat_map(|t| t.data.iter());
            weight.at.local[1] = cells.map(|c| c.env.water.bed).fold(level, f64::min);
            w.step_among(1. / 60., Controls::default(), None, &mut [&mut weight]);
        }
        let bottom = weight.at.local[1];
        w.step_empty(1. / 60., start);
        assert!(!w.bed.map.leaves.is_empty(), "there are no finer cells");
        let (mut near, mut far) = (Mesh::default(), Mesh::default());
        w.mesh(start, 60., 2, &mut near);
        w.mesh(start.translated([6., 0., 0.]), 60., 2, &mut far);
        // How far each picture is off from the bottom, and from a sample anywhere.
        let (mut floor, mut around) = ([0_f64; 2], [0_f64; 2]);
        for i in -30..=30 {
            for ahead in [-0.09, -0.02, 0.05, 0.11] {
                let aside = 0.01 * f64::from(i);
                let at = start.translated([aside, 0., ahead]);
                let print = w.imprints().relief(at);
                let sample = w.sample(at).height + print;
                for (k, mesh) in [&near, &far].into_iter().enumerate() {
                    let h = drawn(mesh, at) + print;
                    around[k] = around[k].max((h - sample).abs());
                    if aside.abs() < 0.5 * width - 0.02 {
                        floor[k] = floor[k].max((h - bottom).abs());
                    }
                }
            }
        }
        eprintln!(
            "PRINT {offset} m, {density} kg/m3, {:.3} m deep: near off by {:.4} m on the floor and {:.4} m around, far by {:.4} and {:.4} m",
            level - bottom,
            floor[0],
            around[0],
            floor[1],
            around[1]
        );
        found.push((floor, around));
    }
    for (floor, around) in found {
        assert!(
            floor[0] < 0.02 && around[0] < 0.02,
            "near: {} m on the floor, {} m around it",
            floor[0],
            around[0]
        );
        // Out there a triangle spans cells of which one is in the hole, and misses
        // what the print was measured from. A gap: 37 mm on the floor, 64 mm beside it.
        assert!(
            floor[1] < 0.045 && around[1] < 0.07,
            "far: {} m on the floor, {} m around it",
            floor[1],
            around[1]
        );
    }
}

/// Time and memory on open ground: driving, standing, and with the pickup gone.
#[test]
#[ignore = "timing; run alone with --ignored --nocapture"]
fn cost_while_driving_and_at_rest() {
    let mut d = crate::divide::open(Scenario::ProvingGround, 42);
    let mut part = |name: &str, steps: usize, controls: &dyn Fn(usize) -> Controls| {
        let (spent, bytes, mut way) = (d.imprints().spent, d.imprints().bytes(), 0.);
        for k in 0..steps {
            d.step(1. / 60., controls(k));
            way += d.diagnostics().speed / 60.;
        }
        let im = d.imprints();
        let grown = im.bytes() - bytes;
        eprintln!(
            "{name}: {:.1} us per tick, {way:.0} m, {} cells in {} tiles, {:.1} kB per m",
            (im.spent - spent).as_secs_f64() * 1e6 / steps as f64,
            im.store.held,
            im.len(),
            grown as f64 / 1e3 / way.max(1.)
        );
    };
    let turning = |k: usize| Controls {
        throttle: 0.45,
        steer: [0., 0.6, 0., -0.6][k / 150 % 4],
        ..Default::default()
    };
    part("driving", 1200, &turning);
    part("braking", 240, &|_| Controls {
        brake: true,
        ..Default::default()
    });
    part("standing", 600, &|_| Controls {
        brake: true,
        ..Default::default()
    });
    // A boot and a crate that go down by a millimetre in every tick.
    for (name, length, width) in [("sole", 0.29, 0.1), ("crate", 1., 1.)] {
        let (spent, steps) = (d.imprints().spent, 60);
        let start = d.pose().position.translated([3., 0., 0.]);
        let mut weight = Weight {
            at: start,
            shape: Underside::block(length, width),
            area: length * width,
        };
        weight.at.local[1] = d.sample(start).height;
        for _ in 0..steps {
            weight.at.local[1] -= 1e-3;
            d.step_among(
                1. / 60.,
                Controls {
                    brake: true,
                    ..Default::default()
                },
                None,
                &mut [&mut weight],
            );
        }
        eprintln!(
            "{name}: {:.1} us per tick",
            (d.imprints().spent - spent).as_secs_f64() * 1e6 / steps as f64
        );
    }
    // The same store without anything that presses on it.
    let mut im = std::mem::take(&mut d.bed.map.imprints);
    im.tracks.clear();
    let start = std::time::Instant::now();
    for _ in 0..1000 {
        im.update(&d.bed.map, |_| None, |_| DIRT, [1e3, 1. / 60.], 0.);
    }
    eprintln!(
        "nothing near: {:.2} us per tick, {} waiting",
        start.elapsed().as_secs_f64() * 1e3,
        im.store.waiting()
    );
}

#[test]
fn distant_vehicles_read_only_their_own_wheel_contacts() {
    let reads = |vehicles: usize| {
        let d = Domain::new_empty(crate::TestBed::default());
        let mut im = Imprints::default();
        for step in 1..=4 {
            for car in 0..vehicles {
                for wheel in 0..4 {
                    let (mut c, mut rubber) = contact([0., 1.], 1., 0., 0.);
                    c.wheel = Some(TRUCK + 4 * car + wheel);
                    rubber.axle = [1., 0., 0.];
                    let at = Location::at_cell(1024 * car as i128, wheel as i128 * 16);
                    im.note(c, rubber, at, step as f64 / 240., None);
                }
            }
        }
        im.update(&d.bed.map, |_| None, |_| DIRT, [1., 1. / 60.], 0.);
        assert_eq!(im.tracks.len(), 4 * vehicles);
        im.wheel_reads
    };
    let one = reads(1);
    assert!(one >= 16);
    for cars in [2, 4, 8, 16] {
        assert_eq!(reads(cars), cars * one, "{cars} cars");
    }
}

#[test]
fn a_leaning_motorcycle_prints_only_the_loaded_strip() {
    let v = rig::Vehicle::new(rig::fleet::motorcycle());
    let wheel = &v.wheels[0].mount.tyre;
    let (mut c, mut w) = contact([0., 1.], 6., 0., 0.);
    c.width = 0.052;
    w.size = *wheel;
    w.across = 0.015;
    w.axle = [0.8, -0.6, 0.];
    w.hub = [0., 0.273, 0.];
    c.point = [-0.186, 0., 0.];
    let n = Note {
        contact: c,
        wheel: w,
        centre: Location::ZERO.translated(c.point),
        at: c.dt,
        radius: wheel.radius,
        shape: None,
    };
    let joined = merge(&[&n], true);
    assert!(
        (joined.contact.width - c.width).abs() < 1e-6,
        "{} m",
        joined.contact.width
    );
    let [x, _, _] = joined.centre.relative_to(n.centre);
    assert!(x.abs() < 0.005, "centre moved by {x} m");
}

#[test]
fn packed_grooves_cannot_stamp_the_clean_pattern() {
    let v = rig::Vehicle::default();
    let (c, mut w) = contact([0., 1.], 6., 0., 0.);
    w.coverage = 1.;
    let n = Note {
        contact: c,
        wheel: w,
        centre: Location::ZERO,
        at: c.dt,
        radius: w.size.radius,
        shape: None,
    };
    let p = Pattern::new(v.tread(0));
    let print = touch(&n, Some(&p), DIRT);
    assert!(print.mark > 0.);
    assert_eq!(print.amp, 0.);
}

/// Send a mounted guest wheel through the same journal and track cache as
/// the game. Its unrolled, unsmoothed rubber should line up with the print
/// in world coordinates independently of the size of a tick.
#[test]
fn the_fitted_rings_line_up_with_their_prints_in_soil() {
    use rig::build::TreadDesign;
    use rig::fleet;
    use std::sync::Arc;

    let domain = crate::divide::open(Scenario::ProvingGround, 42);
    let mut trailer = fleet::sedan();
    // The only boat trailer stands in a parking bay. Put its 165 R 13
    // on a rolling rig here, using the section in tools/places/trailer.py.
    let tyre = &mut Arc::make_mut(&mut trailer).mounts[0].tyre;
    tyre.design = TreadDesign::Trailer;
    tyre.radius = 0.30;
    tyre.width = 0.165;
    tyre.flat = 0.016;
    tyre.core = 0.27;
    tyre.rim = [[0.1651, 0.001], [0.001, 0.058]];
    for (build, i) in [
        (fleet::motorcycle(), 0),
        (fleet::motorcycle(), 1),
        (fleet::buggy(), 0),
        (fleet::buggy(), 3),
        (fleet::sixwheeler(), 0),
        (fleet::rally(), 1),
        (fleet::sedan(), 0),
        (trailer, 0),
    ] {
        let mut v = rig::Vehicle::new(build);
        v.tyre = rig::TyreKind::AllTerrain;
        let tyre = v.wheels[i].mount.tyre;
        let ring = v.tread(i);
        let (_, void) = tyre.tread(v.tyre);
        let mean = ring
            .cells
            .iter()
            .map(|c| f64::from(c.recess_m))
            .sum::<f64>()
            / ring.cells.len() as f64;
        assert!((mean - tyre.tread(v.tyre).0 * void).abs() < 1e-8);
        for hz in [30, 60, 144] {
            let mut im = Imprints::default();
            let dt = 1. / f64::from(hz);
            for k in 0..hz {
                let t = f64::from(k) * dt;
                let z = 2. * t;
                let (mut c, mut w) = contact([0., 1.], 2., 0., -z / tyre.radius);
                c.wheel = Some(TRUCK);
                c.point = [0., 0., z];
                c.width = tyre.width;
                c.dt = dt;
                w.tyre = v.tyre;
                w.size = tyre;
                w.hub = [0., tyre.radius, z];
                w.axle = [1., 0., 0.];
                im.note(c, w, Location::ZERO.translated(c.point), dt, Some(ring));
                im.update(&domain.bed.map, |_| None, |_| DIRT, [t, dt], 0.);
            }
            let mut cross = 0.;
            let mut soil = 0.;
            let mut rubber = 0.;
            let half = (0.42 * tyre.width / TEXEL) as i128;
            for x in -half..half {
                let u = ((x as f64 + 0.5) * TEXEL / tyre.width + 0.5) * ring.across as f64;
                for z in 36..172 {
                    let angle = -(z as f64 + 0.5) * TEXEL / tyre.radius;
                    let j = (angle.rem_euclid(TAU) * ring.around as f64 / TAU) as usize;
                    let gap = f64::from(ring.cells[j * ring.across + u as usize].recess_m) - mean;
                    let h = f64::from(texel(&im, x, z).height());
                    cross += h * gap;
                    soil += h * h;
                    rubber += gap * gap;
                }
            }
            let corr = cross / (soil * rubber).sqrt();
            assert!(
                corr > 0.7,
                "{:?} at {hz} Hz, correlation {corr}",
                tyre.design
            );
        }
    }
}

#[cfg(feature = "store")]
mod print_bytes;

#[cfg(feature = "store")]
#[test]
fn moving_contacts_repeat_in_time_then_yield_to_exact_texels() -> std::io::Result<()> {
    let domain = Domain::new_with_pickup(|_: [f64; 2]| crate::Column::default());
    let speed = 60. / 3.6;
    let start = Location::new(1., 0., -0.3);
    for hz in [30, 60, 144] {
        let dt = 1. / f64::from(hz);
        let mut im = Imprints::default();
        let mut a = (Strokes::default(), PrintReader::default());
        let mut b = (Strokes::default(), PrintReader::default());
        let mut expected = Vec::new();
        let mut shown = Vec::new();
        let mut frames = 0;
        let mut end = 0.;
        for k in 0..=hz {
            let t = dt * f64::from(k);
            let angle = 0.3 - speed * t / rig::rigid::RADIUS;
            let (mut c, r) = contact([0., 1.], speed, 0., angle);
            c.dt = dt;
            im.note(c, r, start.translated([0., 0., speed * t]), dt, None);
            im.update(
                &domain.bed.map,
                |_| Some(domain.tread(0)),
                |_| DIRT,
                [t, dt],
                0.,
            );
            if t + 1e-9 < end {
                continue;
            }
            end += 0.05;
            let ends = im.contact_ends().collect::<Vec<_>>();
            assert_eq!(ends.len(), 1);
            let bytes = postcard::to_allocvec(&ends).unwrap();
            let wire: Vec<ContactEnd> = postcard::from_bytes(&bytes).unwrap();
            // A second client misses two endpoints.
            a.0.replay(&mut a.1, &wire, |key| key[1] >= 0)?;
            if ![4, 5].contains(&frames) {
                b.0.replay(&mut b.1, &wire, |key| key[1] >= 0)?;
            }
            frames += 1;
        }
        assert_eq!(frames, 21);
        for reader in [&mut a.1, &mut b.1] {
            let preview = reader.picture();
            assert!(preview.stamp([0, -1]).is_none());
            assert!(preview.len() >= 5, "only {} visible tiles", preview.len());
            for key in im.changed_since(0).filter(|k| k[1] >= 0) {
                let Some(tile) = im.print_tile(key) else {
                    continue;
                };
                reader.install(key, &tile.changes(0))?;
                let mut source = vec![Texel::default(); AREA];
                let mut copy = source.clone();
                assert!(im.read(key, &mut source));
                assert!(reader.picture().read(key, &mut copy));
                assert_eq!(copy, source);
                copy.fill(Texel::default());
                preview.read(key, &mut copy);
                expected.extend(source);
                shown.extend(copy);
            }
        }
        let marks = expected.iter().filter(|&&p| p != Texel::default()).count();
        let common = expected
            .iter()
            .zip(&shown)
            .filter(|(a, b)| **a != Texel::default() && **b != Texel::default())
            .count();
        let error = expected
            .iter()
            .zip(&shown)
            .map(|(a, b)| (a.height() - b.height()).abs() as f64)
            .sum::<f64>()
            / marks as f64;
        println!(
            "{hz} Hz, {common}/{marks} marked texels reached by replay before repair, mean absolute relief error {:.3} mm",
            error * 1000.
        );
        assert!(common * 100 > 99 * marks);
        assert!(error < 0.00025);
    }
    Ok(())
}
/// A rigid shape may overlap the ground solver's contact margin after an impact.
/// Its visible indentation has only the loose material above the bed to press aside.
#[test]
fn a_shape_cannot_press_through_the_bed() {
    for depth in [0.02, 0.35] {
        let mut world = Domain::new_empty(move |_: [f64; 2]| crate::Column {
            soil: [depth, 0., 0., 0.],
            hardness: 0.95,
            ..Default::default()
        });
        let at = Location::new(0.03, 0., 0.04);
        let mut block = Weight {
            at: at.translated([0., -0.27, 0.]),
            shape: Underside::block(0.35, 0.25),
            area: 0.35 * 0.25,
        };
        for _ in 0..2 {
            world.step_among(1. / 60., Controls::default(), None, &mut [&mut block]);
        }
        let key = texel_of(at);
        let depth_drawn = -f64::from(texel(world.imprints(), key[0], key[1]).height());
        let cell = world.physics_cell(at.cell);
        assert!(
            (0.8 * depth.min(0.27)..=cell.layer.depth() + f64::from(Texel::STEP))
                .contains(&depth_drawn),
            "print {depth_drawn} m in {depth} m of cover (bed {:?})",
            cell.layer.bed
        );
    }
}
