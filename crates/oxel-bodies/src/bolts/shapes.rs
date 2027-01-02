//! What the two benches look like, as triangles. Their numbers are in
//! [`crate::bolts::scene`].
use crate::bolts::flex::Ring;
use crate::bolts::mesh::{CHROME, DARK, Look, STEEL, Shape, ZINC, look};
use crate::bolts::scene::{EACH, Exhibit, Thing};
use crate::bolts::tool::Tool;
use glam::{DQuat as Q, DVec3 as V};
use std::f64::consts::{PI, TAU};

const PAINT: Look = look([0.035, 0.105, 0.135], 0.5, 0.);
const CAST: Look = look([0.10, 0.10, 0.11], 0.65, 0.4);
const RUBBER: Look = look([0.018, 0.018, 0.019], 0.92, 0.);
const RIM: Look = look([0.50, 0.51, 0.52], 0.32, 1.);
const SHEET: Look = look([0.03, 0.14, 0.09], 0.8, 0.);
const GRIP: Look = look([0.42, 0.09, 0.012], 0.5, 0.);
/// Turned steel that has been handled, and steel that was only rolled.
const TURNED: Look = look([0.46, 0.45, 0.43], 0.38, 1.);
const FORGED: Look = look([0.20, 0.20, 0.205], 0.55, 0.9);

/// All that the benches need, in the order of [`Thing::shape`].
pub fn shapes() -> Vec<Shape> {
    [Exhibit::Wheel, Exhibit::Flange]
        .into_iter()
        .flat_map(|kind| {
            let joint = kind.joint();
            let nut = |worn: f64| {
                let mut shape = Shape::default();
                shape.nut(&joint, worn, ZINC);
                shape
            };
            // Height zero of a bolt is the face below its nut, and the thread
            // goes a little further down than the nut ever does.
            let stands = kind.long() - joint.grip;
            let bolt = |low: f64, high: f64| {
                let mut shape = Shape::default();
                let cut = (-0.4 * joint.grip).clamp(low, high - joint.size.pitch);
                shape.thread(joint.size, [low, cut, high], ZINC);
                shape
            };
            let breaks = -0.3 * joint.grip;
            let mut torn = nut(0.3);
            torn.add(
                &bolt(breaks, 0.5 * joint.height + 2. * joint.size.pitch),
                V::Y * -0.5 * joint.height,
                Q::IDENTITY,
            );
            let [_, open, long, driver] = kind.tools();
            let mut out = vec![Shape::default(); EACH];
            for (thing, shape) in [
                (Thing::Stand, stand(kind)),
                (Thing::Plate, plate(kind)),
                (Thing::Gasket, gasket(kind)),
                (Thing::Ring, ring(kind)),
                (Thing::Machine, machine(kind)),
                (Thing::Bolt, bolt(-joint.grip, stands)),
                (Thing::Stump, bolt(-joint.grip, breaks)),
                (Thing::Nut(0), nut(0.)),
                (Thing::Nut(1), nut(0.55)),
                (Thing::Nut(2), nut(0.95)),
                (Thing::Torn, torn),
                (Thing::Tool(1), tool(kind, open.1)),
                (Thing::Tool(2), tool(kind, long.1)),
                (Thing::Tool(3), tool(kind, driver.1)),
            ] {
                out[thing.order()] = shape;
            }
            // What keeps a place in a list of pieces without being seen. A
            // tracer of rays wants a triangle, however small.
            for shape in out.iter_mut().filter(|s| s.indices.is_empty()) {
                shape.speck();
            }
            out
        })
        .collect()
}

fn stand(kind: Exhibit) -> Shape {
    let mut s = Shape::default();
    let (seat, turn) = kind.seat();
    match kind {
        Exhibit::Wheel => {
            s.block(
                V::new(0., 0.02, 0.),
                V::new(Exhibit::WIDE, 0.02, Exhibit::FOOT),
                0.004,
                PAINT,
            );
            s.block(V::new(0., 0.33, 0.), V::new(0.05, 0.31, 0.05), 0.006, PAINT);
            for side in [-1., 1.] {
                // Braces from the foot to the post.
                s.rod(
                    V::new(side * 0.34, 0.04, 0.),
                    V::new(side * 0.04, 0.46, 0.),
                    0.018,
                    PAINT,
                );
                for z in [-1., 1.] {
                    let out = side * (Exhibit::WIDE - 0.05);
                    s.rod(
                        V::new(out, 0.03, z * 0.31),
                        V::new(out, 0.052, z * 0.31),
                        0.014,
                        ZINC,
                    );
                }
            }
            // Two posts with pegs for the tools.
            for (side, high) in [(-1., 0.53), (1., 0.49)] {
                let x = side * Exhibit::POST;
                s.block(
                    V::new(x, 0.5 * (0.04 + high), 0.035),
                    V::new(0.016, 0.5 * (high - 0.04), 0.012),
                    0.002,
                    PAINT,
                );
            }
            for (k, r) in [(1, 0.006), (2, 0.006), (3, 0.0075)] {
                let peg = seat + turn * kind.rack(k).at();
                // An open spanner hangs by its throat.
                let peg = if k == 1 {
                    peg - V::Y * 0.35 * kind.joint().flats
                } else {
                    peg
                };
                s.rod(peg.with_z(0.04), peg + V::Z * 0.016, r, ZINC);
            }
            let mut hub = Shape::default();
            let w = Exhibit::wheel();
            let [inner, outer] = w.face;
            hub.lathe(
                &[
                    (0., -0.19),
                    (0.04, -0.19),
                    (0.044, -0.186),
                    (0.044, -0.05),
                    (0.052, -0.04),
                    (0.052, -0.014),
                    (outer - 0.001, -0.014),
                    (outer, -0.013),
                    (outer, -0.001),
                    (outer - 0.001, 0.),
                    (inner, 0.),
                    (inner, w.spigot - 0.002),
                    (inner - 0.002, w.spigot),
                    (0.021, w.spigot),
                    (0.021, w.spigot + 0.012),
                    (0.018, w.spigot + 0.015),
                    (0., w.spigot + 0.015),
                ],
                64,
                CAST,
            );
            s.add(&hub, seat, turn);
        }
        Exhibit::Flange => {
            let half = Exhibit::FOOT;
            s.block(V::new(0., 0.02, 0.), V::new(half, 0.02, half), 0.004, PAINT);
            let [(r0, y0), (r1, y1)] = Exhibit::BRACE;
            for i in 0..4 {
                let turn = Q::from_rotation_y(f64::from(i) * PI / 2.);
                let [low, high] = [V::new(0., y0, r0), V::new(0., y1, r1)];
                s.rod(turn * low, turn * high, Exhibit::ROD, PAINT);
                // Bolts that hold the foot to the floor.
                let corner = turn * V::new(half - 0.04, 0.04, half - 0.04);
                s.bar_at(corner, 0.011, 0.007, ZINC);
            }
            // A cup in which the driver stands on its socket.
            let cup = seat + turn * kind.rack(3).at();
            let mut own = Shape::default();
            own.lathe(
                &[(0.026, 0.), (0.026, 0.045), (0.0225, 0.045), (0.0225, 0.)],
                40,
                PAINT,
            );
            s.add(&own, cup.with_y(0.04), Q::IDENTITY);
            // The pipe ends in a lip with a round neck, and that is all that
            // carries the flanges.
            let lap = Exhibit::lap();
            let (pipe, lip) = (lap.pipe, Exhibit::flange().gasket[1]);
            let mut whole = Shape::default();
            whole.lathe(
                &[(pipe + 0.006, 0.04 - seat.y), (pipe, 0.046 - seat.y)],
                64,
                PAINT,
            );
            whole.lathe(&[(pipe, 0.046 - seat.y), (pipe, -0.10)], 64, PAINT);
            whole.lathe(
                &[
                    (pipe, -0.10),
                    (pipe, -lap.lip - 0.001),
                    (lap.bore, -lap.lip),
                    (lip - 0.0006, -lap.lip),
                    (lip, 0.0006 - lap.lip),
                    (lip, -0.0006),
                    (lip - 0.0006, 0.),
                    (0.0525, 0.),
                    (0.0511, -0.0014),
                ],
                64,
                TURNED,
            );
            whole.lathe(&[(0.0511, -0.0014), (0.0511, -0.3)], 64, DARK);
            s.add(&whole, seat, turn);
            // A peg for the socket of the driver, and a rest for the handle of
            // the long spanner.
            let peg = seat + kind.rack(3).at();
            s.rod(peg.with_y(0.04), peg + V::Y * 0.004, 0.0085, ZINC);
            let long = seat + kind.rack(2).at();
            s.block(
                V::new(long.x, 0.0505, long.z + 0.40),
                V::new(0.02, 0.0105, 0.012),
                0.002,
                PAINT,
            );
        }
    }
    s
}
/// The lower flange with the heads of its bolts, about its middle.
fn ring(kind: Exhibit) -> Shape {
    let mut s = Shape::default();
    if kind == Exhibit::Wheel {
        return s;
    }
    let (f, bore) = (Exhibit::flange(), Exhibit::lap().bore);
    let (outer, half, hole) = (f.ring.outer, 0.5 * f.ring.thick, 0.5 * f.joint.hole);
    let holes = (f.bolts, f.circle, hole);
    let hub = 0.0675;
    rim(&mut s, outer, half);
    s.sieve([bore + 0.002, outer - 0.0015], holes, half, TURNED);
    let mut down = Shape::default();
    down.sieve([hub, outer - 0.0015], holes, half, TURNED);
    s.add(&down, V::ZERO, Q::from_rotation_z(PI));
    s.bores(f.bolts, f.circle, [(hole, half), (hole, -half)], DARK);
    // Round at the top, where it meets the neck of the lip.
    s.lathe(
        &[
            (bore + 0.002, half),
            (bore, half - 0.002),
            (bore, -half),
            (hub, -half),
        ],
        64,
        TURNED,
    );
    let mut head = Shape::default();
    head.head(&f.joint, ZINC);
    for i in 0..f.bolts {
        let at = Q::from_rotation_y(TAU * i as f64 / f.bolts as f64) * V::Z * f.circle;
        let low = at - V::Y * (half + 0.5 * f.joint.height);
        s.add(&head, low, Q::from_rotation_x(PI));
    }
    s
}
/// The edge of a flange, with both corners broken.
fn rim(s: &mut Shape, outer: f64, half: f64) {
    s.lathe(
        &[
            (outer - 0.0015, -half),
            (outer, 0.0015 - half),
            (outer, half - 0.0015),
            (outer - 0.0015, half),
        ],
        96,
        TURNED,
    );
}
fn plate(kind: Exhibit) -> Shape {
    let mut s = Shape::default();
    let top = kind.top();
    match kind {
        Exhibit::Wheel => {
            let w = Exhibit::wheel();
            let (bore, hole) = (w.face[0] + w.play, 0.5 * w.joint.hole);
            let (disc, back) = (top, top - w.joint.grip);
            // Tyre and rim, around the middle of the wheel.
            let round = |r: f64, y: f64, a: f64, b: f64, turn: f64| {
                (r + a * turn.sin(), y + b * turn.cos())
            };
            let mut tyre = vec![(0.196, -0.094), (0.215, -0.108), (0.262, -0.111)];
            tyre.extend(
                (0..=6).map(|i| round(0.292, -0.074, 0.035, 0.034, PI - f64::from(i) * PI / 12.)),
            );
            for k in 0..4 {
                // Grooves round the tread.
                let y = -0.045 + 0.03 * f64::from(k);
                tyre.extend([
                    (0.33, y - 0.004),
                    (0.321, y - 0.003),
                    (0.321, y + 0.003),
                    (0.33, y + 0.004),
                ]);
            }
            tyre.extend((0..=6).map(|i| {
                round(
                    0.292,
                    0.074,
                    0.035,
                    0.034,
                    0.5 * PI - f64::from(i) * PI / 12.,
                )
            }));
            tyre.extend([(0.262, 0.111), (0.215, 0.108), (0.196, 0.094)]);
            s.lathe(&tyre, 96, RUBBER);
            s.lathe(
                &[
                    (0.196, 0.094),
                    (0.205, 0.1),
                    (0.203, 0.104),
                    (0.192, 0.099),
                    (0.186, 0.08),
                    (0.163, 0.066),
                    (0.163, -0.02),
                    (0.150, disc + 0.002),
                    (0.118, disc + 0.016),
                    (0.094, disc + 0.012),
                    (0.085, disc),
                ],
                96,
                RIM,
            );
            s.lathe(
                &[
                    (0.085, back),
                    (0.096, back + 0.006),
                    (0.118, disc + 0.010),
                    (0.150, back + 0.004),
                    (0.170, -0.03),
                    (0.170, 0.05),
                    (0.196, 0.094),
                ],
                96,
                CAST,
            );
            s.lathe(&[(0.170, -0.03), (0.190, -0.08), (0.196, -0.094)], 96, CAST);
            // The disc with cone seats.
            let seat = hole + 0.0032;
            s.sieve([bore, 0.085], (w.bolts, w.circle, seat), disc, RIM);
            s.bores(
                w.bolts,
                w.circle,
                [(seat, disc), (hole, disc - 0.0032 * 3f64.sqrt())],
                STEEL,
            );
            s.bores(
                w.bolts,
                w.circle,
                [(hole, disc - 0.0032 * 3f64.sqrt()), (hole, back)],
                DARK,
            );
            s.lathe(&[(bore, disc), (bore, back)], 64, STEEL);
            let mut behind = Shape::default();
            behind.sieve([bore, 0.085], (w.bolts, w.circle, hole), -back, CAST);
            // Turned over about the first hole, so that the holes stay.
            s.add(&behind, V::ZERO, Q::from_rotation_z(PI));
        }
        Exhibit::Flange => {
            // A flange with a neck, and a short pipe welded on.
            let f = Exhibit::flange();
            let (Ring { inner, outer, .. }, hole) = (f.ring, 0.5 * f.joint.hole);
            let holes = (f.bolts, f.circle, hole);
            let pipe = Exhibit::lap().pipe;
            rim(&mut s, outer, top);
            s.sieve([0.069, outer - 0.0015], holes, top, TURNED);
            let mut down = Shape::default();
            down.sieve([inner - 0.0065, outer - 0.0015], holes, top, TURNED);
            s.add(&down, V::ZERO, Q::from_rotation_z(PI));
            s.bores(f.bolts, f.circle, [(hole, top), (hole, -top)], DARK);
            let end = top + Exhibit::PIPE;
            s.lathe(
                &[
                    (0.069, top),
                    (0.0665, top + 0.004),
                    (0.0585, top + 0.036),
                    (pipe, top + 0.044),
                ],
                64,
                TURNED,
            );
            // The bead of the weld.
            s.lathe(
                &[
                    (pipe, top + 0.044),
                    (pipe + 0.0016, top + 0.046),
                    (pipe + 0.0016, top + 0.050),
                    (pipe, top + 0.052),
                ],
                64,
                FORGED,
            );
            s.lathe(
                &[
                    (pipe, top + 0.052),
                    (pipe, end - 0.001),
                    (pipe - 0.001, end),
                    (0.052, end),
                    (0.0511, end - 0.001),
                ],
                64,
                PAINT,
            );
            s.lathe(&[(0.0511, end - 0.001), (0.0511, -top)], 64, DARK);
        }
    }
    s
}
fn gasket(kind: Exhibit) -> Shape {
    let mut s = Shape::default();
    if kind == Exhibit::Flange {
        let f = Exhibit::flange();
        let ([inner, outer], thick) = (f.gasket, f.sheet.thick);
        s.lathe(
            &[
                (inner, 0.),
                (outer, 0.),
                (outer, thick),
                (inner, thick),
                (inner, 0.),
            ],
            64,
            SHEET,
        );
    }
    s
}
/// In the axes of the body that `Assembly::bring` makes of it. Of the driver
/// only the socket.
fn tool(kind: Exhibit, tool: Tool) -> Shape {
    let mut s = Shape::default();
    match tool {
        Tool::Fingers => {}
        Tool::Spanner(t) => {
            let (w, half) = (t.wide, 0.5 * t.thick);
            let head = V::Z * -0.35 * t.length;
            let deep = kind == Exhibit::Wheel;
            let end = 1.06 * t.length;
            let axes = [V::X, V::Y];
            if deep {
                // A socket, or a claw, on a bent bar.
                let rod = 0.36 * w;
                let mut own = Shape::default();
                let neck = if t.open {
                    own.jaws(w, 0.55 * w, half, CHROME);
                    V::new(0., 0., 0.78 * w)
                } else {
                    own.socket(w, 0.78 * w, [-half, half + 0.03], 0.0015, CHROME);
                    own.bar_at(V::Y * (half + 0.028), 0.78 * w, 0.006, CHROME);
                    V::Y * (half + 0.03)
                };
                let knee = neck.with_y(t.lift);
                let bend = 0.022;
                let mut line = vec![(neck.with_y(neck.y - 0.002), [rod; 2])];
                line.push((knee - V::Y * bend, [rod; 2]));
                own.loft(&line, [V::X, V::NEG_Z], 1., CHROME);
                own.elbow(knee, bend, rod, CHROME);
                let grip = end - 0.13;
                own.loft(
                    &[
                        (knee + V::Z * bend, [rod; 2]),
                        (V::new(0., t.lift, grip), [rod; 2]),
                    ],
                    axes,
                    1.,
                    CHROME,
                );
                own.loft(
                    &[
                        (V::new(0., t.lift, grip), [1.25 * rod; 2]),
                        (V::new(0., t.lift, grip + 0.006), [1.6 * rod; 2]),
                        (V::new(0., t.lift, end - 0.006), [1.6 * rod; 2]),
                        (V::new(0., t.lift, end), [1.25 * rod; 2]),
                    ],
                    axes,
                    1.,
                    DARK,
                );
                s.add(&own, head, Q::IDENTITY);
                return s;
            }
            // Forged: a head that runs into a flat handle, which gets a little
            // wider and thicker towards its end.
            let mut own = Shape::default();
            let begins = if t.open {
                own.jaws(w, 0.55 * w, half, CHROME);
                0.95 * w
            } else {
                own.socket(w, 0.76 * w, [-half, half], 0.0022, CHROME);
                0.62 * w
            };
            // Only as far off the head as the crank says.
            let slope = t.lift / (0.2 * t.length);
            let line: Vec<_> = (0..=20)
                .map(|k| {
                    let share = f64::from(k) / 20.;
                    let z = begins + share * share * (end - begins);
                    let past = (z - begins).min(0.2 * t.length);
                    let soft = (past / (0.2 * t.length)).clamp(0., 1.);
                    let y = slope * 0.2 * t.length * soft * soft * (3. - 2. * soft);
                    let neck = (1. - 6. * share).max(0.);
                    let tip = if k == 20 { 0.55 } else { 1. };
                    let wide = (0.30 + 0.05 * share + 0.22 * neck) * w * tip;
                    let tall = (0.135 + 0.02 * share + 0.03 * neck) * w * tip;
                    (V::new(0., y, z), [wide, tall])
                })
                .collect();
            own.loft(&line, axes, 0.45, CHROME);
            s.add(&own, head, Q::IDENTITY);
        }
        Tool::Driver(d) => {
            let high = 0.5 * kind.joint().height;
            let neck = high + reach(kind);
            let wide = 0.72 * d.wide;
            s.socket(d.wide, wide, [-high, high + 0.022], 0.0015, FORGED);
            s.lathe(
                &[
                    (wide - 0.0015, high + 0.022),
                    (wide, high + 0.0235),
                    (wide, high + 0.028),
                    (0.0125, high + 0.034),
                    (0.0125, neck + 0.004),
                ],
                48,
                FORGED,
            );
            // The floor of the hole, where the square of the driver sits.
            s.lathe(
                &[(0.6 * d.wide, high + 0.021), (0., high + 0.021)],
                24,
                DARK,
            );
        }
    }
    s
}
/// From the nut to the nose of the driver.
fn reach(kind: Exhibit) -> f64 {
    if kind == Exhibit::Wheel { 0.13 } else { 0.052 }
}
/// The driver as the hand holds it, its handle towards +Z.
fn machine(kind: Exhibit) -> Shape {
    let mut s = Shape::default();
    let mut own = Shape::default();
    own.lathe(
        &[
            (0., 0.),
            (0.0145, 0.),
            (0.0165, 0.002),
            (0.0175, 0.012),
            (0.0245, 0.022),
            (0.0290, 0.040),
            (0.0300, 0.060),
            (0.0300, 0.064),
        ],
        56,
        CAST,
    );
    own.lathe(
        &[
            (0.0300, 0.064),
            (0.0330, 0.066),
            (0.0342, 0.072),
            (0.0342, 0.122),
            (0.0330, 0.126),
        ],
        56,
        GRIP,
    );
    own.lathe(
        &[
            (0.0330, 0.126),
            (0.0315, 0.127),
            (0.0315, 0.148),
            (0.0290, 0.156),
            (0.0220, 0.160),
            (0., 0.161),
        ],
        56,
        DARK,
    );
    // Slots for the air of the motor.
    for i in 0..10 {
        let turn = Q::from_rotation_y(0.35 + 0.28 * f64::from(i) + 0.5 * PI);
        let mut slot = Shape::default();
        slot.block(
            V::new(0., 0.138, 0.0312),
            V::new(0.0016, 0.007, 0.0008),
            0.0003,
            CAST,
        );
        own.add(&slot, V::ZERO, turn);
    }
    let axes = [V::X, V::Y];
    let handle = [
        (0.018, 0.106, 0.0175, 0.026),
        (0.034, 0.106, 0.0165, 0.022),
        (0.050, 0.107, 0.0155, 0.0195),
        (0.080, 0.108, 0.0155, 0.0185),
        (0.110, 0.109, 0.0160, 0.0190),
        (0.128, 0.110, 0.0185, 0.0230),
        (0.140, 0.108, 0.0270, 0.0360),
        (0.147, 0.104, 0.0345, 0.0500),
        (0.152, 0.102, 0.0350, 0.0530),
    ];
    let line = |part: std::ops::RangeInclusive<usize>, more: f64| -> Vec<_> {
        handle[part]
            .iter()
            .map(|(z, y, a, b)| (V::new(0., *y, *z), [a + more, b + more]))
            .collect()
    };
    own.loft(&line(0..=8, 0.), axes, 0.75, GRIP);
    // Rubber where the hand is.
    own.loft(&line(2..=5, 0.0012), axes, 0.75, RUBBER);
    // The trigger, before the finger.
    own.loft(
        &[
            (V::new(0., 0.082, 0.038), [0.006, 0.007]),
            (V::new(0., 0.081, 0.050), [0.0065, 0.0075]),
            (V::new(0., 0.084, 0.062), [0.006, 0.006]),
        ],
        axes,
        0.8,
        CAST,
    );
    // The battery.
    own.loft(
        &[
            (V::new(0., 0.100, 0.1525), [0.0335, 0.0520]),
            (V::new(0., 0.100, 0.1560), [0.0360, 0.0555]),
            (V::new(0., 0.100, 0.1880), [0.0360, 0.0555]),
            (V::new(0., 0.100, 0.1930), [0.0325, 0.0520]),
        ],
        axes,
        0.4,
        DARK,
    );
    own.loft(
        &[
            (V::new(0., 0.100, 0.1660), [0.0363, 0.0400]),
            (V::new(0., 0.100, 0.1780), [0.0363, 0.0400]),
        ],
        axes,
        0.4,
        GRIP,
    );
    let up = 0.5 * kind.joint().height + reach(kind);
    s.add(&own, V::Y * up, Q::IDENTITY);
    s
}
