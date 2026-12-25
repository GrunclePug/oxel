//! What a ship of `terrain-space` looks like. Each piece belongs to a part of its
//! design and goes where that part goes: when a leg gives way, a stage drops or
//! a tank tears off, the picture follows by itself. Metres from the middle on
//! the ground below it, Y up through the nose, Z ahead, X left.
use glam::{DQuat, DVec3, dvec3};
use std::f64::consts::{PI, TAU};
use terrain_boat::look::{Paint, Shape};
use terrain_space::{Design, Form, Kind, Motor, Set, Ship};

const WHITE: Paint = Paint([0.70, 0.70, 0.68], 0.55, 0.);
const PANEL: Paint = Paint([0.52, 0.53, 0.53], 0.6, 0.);
const BLACK: Paint = Paint([0.022, 0.023, 0.026], 0.7, 0.);
const FOIL: Paint = Paint([0.70, 0.42, 0.13], 0.34, 0.85);
const STEEL: Paint = Paint([0.55, 0.55, 0.56], 0.3, 0.95);
const DARK: Paint = Paint([0.16, 0.16, 0.17], 0.5, 0.8);
const BELL: Paint = Paint([0.24, 0.20, 0.17], 0.32, 0.9);
const GLASS: Paint = Paint([0.012, 0.018, 0.024], 0.06, 0.);
const ORANGE: Paint = Paint([0.75, 0.16, 0.02], 0.45, 0.);

/// How a piece moves on its part.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Moves {
    Not,
    /// Swings with this engine about the middle of its part.
    Swings(usize),
    /// Slides with the foot of this leg.
    Foot(usize),
    /// Turns about the hinge of a ramp.
    Opens {
        hinge: DVec3,
        axis: DVec3,
        by: f64,
    },
}
/// One rigid piece of the picture, in the axes of the ship.
pub struct Piece {
    part: usize,
    moves: Moves,
    pub shape: Shape,
}

/// All pieces of a design. Their order is that of the shapes on its card.
pub fn pieces(d: &Design) -> Vec<Piece> {
    let mut all = vec![];
    let (mut motor, mut leg) = (0, 0);
    let booster = d.parts.iter().any(|p| p.name == "ring");
    for (part, p) in d.parts.iter().enumerate() {
        let mut s = Shape::default();
        let mut moves = Moves::Not;
        let mut more = vec![];
        match (p.name, p.kind) {
            ("frame", _) => frame(&mut s),
            ("walls", _) => walls(&mut s),
            ("cabin", _) => cabin(&mut s),
            ("jets", _) => s.block(p.at, DVec3::splat(0.21), 0.05, DQuat::IDENTITY, PANEL),
            ("ladder", Kind::Ladder { foot, door }) => ladder(&mut s, foot, door),
            ("ramp", Kind::Ramp { hinge, axis, open }) => {
                moves = Moves::Opens {
                    hinge,
                    axis,
                    by: open,
                };
                ramp(&mut s, p.at);
            }
            ("ring", _) => {
                s.turned(
                    dvec3(0., -0.2, 0.),
                    DVec3::Y,
                    &[[0., 3.12], [0.15, 3.16], [1.05, 3.92], [1.15, 3.92]],
                    BLACK,
                );
                s.turned(
                    dvec3(0., -0.2, 0.),
                    DVec3::Y,
                    &[[1.15, 3.92], [1.15, 0.]],
                    DARK,
                );
            }
            ("nose", _) => nose(&mut s),
            ("tail", _) => tail(&mut s),
            ("foot", Kind::Leg(k)) => {
                let up = dvec3(p.at.x, -14.6, p.at.z);
                s.tube(&[up, k.foot + DVec3::Y * 0.25], 0.3, STEEL);
                s.tube(
                    &[
                        dvec3(p.at.x * 0.55, -15., p.at.z * 0.55),
                        k.foot + DVec3::Y * 0.6,
                    ],
                    0.14,
                    DARK,
                );
                s.turned(
                    k.foot,
                    DVec3::Y,
                    &[[0., 0.], [0., 1.], [0.16, 1.], [0.34, 0.34]],
                    DARK,
                );
                leg += 1;
            }
            (_, Kind::Leg(k)) => {
                let out = dvec3(k.foot.x.signum(), 0., k.foot.z.signum());
                // The sleeve and its braces stay, the foot goes in and out.
                let top = dvec3(k.foot.x, 1.75, k.foot.z);
                s.tube(&[top, dvec3(k.foot.x, 0.95, k.foot.z)], 0.17, WHITE);
                for brace in [dvec3(-1.5, 0., 0.), dvec3(0., 0., -1.5)] {
                    s.tube(
                        &[top + brace * out, dvec3(k.foot.x, 1.0, k.foot.z)],
                        0.06,
                        DARK,
                    );
                }
                let mut foot = Shape::default();
                foot.tube(
                    &[k.foot + DVec3::Y * 0.12, k.foot + DVec3::Y * 1.55],
                    0.115,
                    STEEL,
                );
                foot.turned(
                    k.foot,
                    DVec3::Y,
                    &[
                        [0., 0.],
                        [0., k.radius * 0.8],
                        [0.07, k.radius],
                        [0.11, k.radius * 0.98],
                        [0.13, 0.3],
                        [0.26, 0.12],
                    ],
                    FOIL,
                );
                more.push(Piece {
                    part,
                    moves: Moves::Foot(leg),
                    shape: foot,
                });
                leg += 1;
            }
            (_, Kind::Tank { store, .. }) => tank(&mut s, p.form, p.at, p.turn, store, booster),
            (_, Kind::Motor(m)) => {
                moves = Moves::Swings(motor);
                bell(&mut s, p.form, p.at, &m);
                motor += 1;
            }
            // The rest is inside.
            _ => continue,
        }
        all.push(Piece {
            part,
            moves,
            shape: s,
        });
        all.extend(more);
    }
    all
}
/// Where the pieces of a ship are now, in its own axes: the place that their
/// origin goes to, and the turn. `None` for what it has lost.
pub fn places<'a>(
    pieces: &'a [Piece],
    ship: &'a Ship,
) -> impl Iterator<Item = (usize, DVec3, DQuat)> + 'a {
    pieces
        .iter()
        .enumerate()
        .filter(|(_, p)| ship.has[p.part])
        .map(|(i, p)| {
            let about = |middle: DVec3, turn: DQuat| (middle - turn * middle, turn);
            let (at, turn) = match p.moves {
                Moves::Not => (DVec3::ZERO, DQuat::IDENTITY),
                Moves::Swings(m) => {
                    let [x, z] = ship.motors[m].swung;
                    about(
                        ship.design.parts[p.part].at,
                        DQuat::from_rotation_x(x) * DQuat::from_rotation_z(z),
                    )
                }
                Moves::Foot(k) => {
                    let Kind::Leg(s) = ship.design.parts[p.part].kind else {
                        unreachable!("a leg is a leg")
                    };
                    (ship.foot(&ship.legs[k]) - s.foot, DQuat::IDENTITY)
                }
                Moves::Opens { hinge, axis, by } => {
                    about(hinge, DQuat::from_axis_angle(axis, by * ship.ramp[0]))
                }
            };
            (i, at, turn)
        })
}

fn corners() -> [(f64, f64); 4] {
    [(1., 1.), (-1., 1.), (-1., -1.), (1., -1.)]
}
/// The lower deck: beams around the engines, foil below.
fn frame(s: &mut Shape) {
    for x in [-3.72, -1.55, 1.55, 3.72] {
        s.boxed(
            dvec3(x - 0.13, 1.28, -3.85),
            dvec3(x + 0.13, 1.68, 3.85),
            0.03,
            DARK,
        );
    }
    for z in [-3.72, -2.05, 0., 2.05, 3.72] {
        s.boxed(
            dvec3(-3.85, 1.30, z - 0.11),
            dvec3(3.85, 1.66, z + 0.11),
            0.03,
            DARK,
        );
    }
    // The floor of the garage and the belly below it.
    s.boxed(dvec3(-1.5, 1.0, -3.7), dvec3(1.5, 1.3, 3.9), 0.06, FOIL);
    s.boxed(
        dvec3(-3.85, 1.62, -3.85),
        dvec3(3.85, 1.72, 3.85),
        0.02,
        PANEL,
    );
    for side in [1., -1.] {
        for z in [-2.9, 0., 2.9] {
            s.boxed(
                dvec3(2.7 * side - 0.95, 1.12, z - 0.42),
                dvec3(2.7 * side + 0.95, 1.3, z + 0.42),
                0.05,
                FOIL,
            );
        }
    }
}
/// The garage between the tanks, the roof and what stands on it.
fn walls(s: &mut Shape) {
    for x in [1.42, -1.42] {
        s.boxed(
            dvec3(x - 0.05, 1.7, -3.7),
            dvec3(x + 0.05, 6.4, 3.5),
            0.02,
            PANEL,
        );
    }
    s.boxed(dvec3(-1.5, 1.7, -3.78), dvec3(1.5, 6.4, -3.62), 0.04, WHITE);
    // A radiator on the back, with its fins.
    for i in 0..9 {
        let y = 2.15 + 0.42 * f64::from(i);
        s.boxed(
            dvec3(-1.3, y, -3.9),
            dvec3(1.3, y + 0.05, -3.76),
            0.01,
            STEEL,
        );
    }
    // The roof slab with cut edges, and posts down to the deck.
    #[expect(
        clippy::approx_constant,
        reason = "roof underside height in metres, not tau"
    )]
    s.boxed(
        dvec3(-3.95, 6.28, -3.95),
        dvec3(3.95, 6.78, 3.95),
        0.16,
        WHITE,
    );
    s.boxed(dvec3(-3.3, 6.72, -3.3), dvec3(3.3, 6.84, 3.3), 0.05, PANEL);
    for (x, z) in corners() {
        s.tube(
            &[
                dvec3(3.84 * x, 1.6, 3.84 * z),
                dvec3(3.84 * x, 6.4, 3.84 * z),
            ],
            0.075,
            STEEL,
        );
    }
    for (x, z) in [
        (1.35_f64, 3.84),
        (-1.35, 3.84),
        (1.35, -3.84),
        (-1.35, -3.84),
    ] {
        s.tube(
            &[
                dvec3(3.84 * x.signum(), 1.7, z),
                dvec3(x, 4.0, z),
                dvec3(3.84 * x.signum(), 6.3, z),
            ],
            0.045,
            DARK,
        );
    }
    // The ring to dock at, and hatches.
    s.turned(
        dvec3(0., 6.8, -0.9),
        DVec3::Y,
        &[
            [0., 0.95],
            [0.34, 0.95],
            [0.42, 0.88],
            [0.42, 0.66],
            [0.2, 0.62],
            [0.2, 0.],
        ],
        STEEL,
    );
    s.turned(
        dvec3(0., 7.18, -0.9),
        DVec3::Y,
        &[[0., 0.86], [0.05, 0.84], [0.05, 0.72]],
        ORANGE,
    );
    s.boxed(dvec3(1.7, 6.8, -2.9), dvec3(2.9, 6.96, -1.7), 0.04, DARK);
    // A dish that looks up and back, and two whips.
    let (foot, look) = (dvec3(-2.5, 6.8, -2.4), dvec3(-0.35, 0.8, -0.5).normalize());
    s.tube(&[foot, foot + DVec3::Y * 0.55], 0.05, STEEL);
    s.turned(
        foot + DVec3::Y * 0.6,
        look,
        &[
            [0., 0.05],
            [0.05, 0.3],
            [0.16, 0.55],
            [0.3, 0.72],
            [0.31, 0.7],
            [0.17, 0.52],
            [0.07, 0.25],
            [0.06, 0.],
        ],
        WHITE,
    );
    s.tube(
        &[foot + DVec3::Y * 0.6, foot + DVec3::Y * 0.6 + look * 0.5],
        0.02,
        DARK,
    );
    for x in [3.4, -3.4] {
        s.tube(&[dvec3(x, 6.7, 3.4), dvec3(x, 7.9, 3.4)], 0.018, DARK);
    }
    // Rails for whoever walks up here.
    let rail = |y: f64| {
        [
            dvec3(3.6, y, 1.),
            dvec3(3.6, y, 3.6),
            dvec3(-3.6, y, 3.6),
            dvec3(-3.6, y, 1.),
        ]
    };
    s.tube(&rail(7.35), 0.022, STEEL);
    for p in rail(6.8) {
        s.tube(&[p, p + DVec3::Y * 0.55], 0.022, STEEL);
    }
}
fn cabin(s: &mut Shape) {
    // Upright below, leaning back above, where the windows are.
    let (low, mid, high) = (3.62, 4.72, 5.82);
    let (z0, z1, z2) = (3.86, 3.98, 3.42);
    s.boxed(dvec3(-1.4, low, 1.4), dvec3(1.4, mid, z0), 0.05, WHITE);
    let side = |x: f64| {
        [
            dvec3(x, mid, 1.4),
            dvec3(x, mid, z1),
            dvec3(x, high, z2),
            dvec3(x, high, 1.4),
        ]
    };
    let mut left = side(1.4);
    left.reverse();
    s.plate(&left, WHITE);
    s.plate(&side(-1.4), WHITE);
    s.plate(
        &[
            dvec3(-1.4, mid, z1),
            dvec3(1.4, mid, z1),
            dvec3(1.4, high, z2),
            dvec3(-1.4, high, z2),
        ],
        WHITE,
    );
    s.plate(
        &[
            dvec3(-1.4, high, z2),
            dvec3(1.4, high, z2),
            dvec3(1.4, high, 1.4),
            dvec3(-1.4, high, 1.4),
        ],
        WHITE,
    );
    // Panes a hand before the wall, with frames.
    let face = |x: f64, t: f64, out: f64| {
        let n = dvec3(0., z1 - z2, high - mid).normalize();
        dvec3(x, mid + (high - mid) * t, z1 + (z2 - z1) * t) + n * out
    };
    for (a, b) in [(-1.24, -0.46), (-0.38, 0.38), (0.46, 1.24)] {
        s.plate(
            &[
                face(a, 0.12, 0.012),
                face(b, 0.12, 0.012),
                face(b, 0.86, 0.012),
                face(a, 0.86, 0.012),
            ],
            GLASS,
        );
        let ring = [
            face(a, 0.12, 0.02),
            face(b, 0.12, 0.02),
            face(b, 0.86, 0.02),
            face(a, 0.86, 0.02),
            face(a, 0.12, 0.02),
        ];
        s.tube(&ring, 0.022, DARK);
    }
    // Windows down to the ground ahead of the feet.
    for x in [-0.95, 0.35] {
        s.boxed(
            dvec3(x, 3.95, z0 - 0.02),
            dvec3(x + 0.6, 4.4, z0 + 0.02),
            0.01,
            GLASS,
        );
    }
    // The door above the ladder.
    s.boxed(
        dvec3(-1.35, 3.75, z0 - 0.02),
        dvec3(-0.98, 4.62, z0 + 0.03),
        0.02,
        ORANGE,
    );
    // Lamps that look down at the ground.
    for x in [-1.25, 1.25] {
        s.turned(
            dvec3(x, 3.55, 3.9),
            dvec3(0., -0.6, 0.8).normalize(),
            &[[0., 0.], [0., 0.07], [0.12, 0.11], [0.12, 0.]],
            STEEL,
        );
    }
}
fn ramp(s: &mut Shape, at: DVec3) {
    s.block(at, dvec3(1.42, 1.25, 0.05), 0.02, DQuat::IDENTITY, WHITE);
    for i in 0..6 {
        let y = at.y - 1. + 0.4 * f64::from(i);
        s.boxed(
            dvec3(-1.3, y - 0.03, at.z + 0.045),
            dvec3(1.3, y + 0.03, at.z + 0.075),
            0.01,
            PANEL,
        );
    }
    for x in [-1.42, 1.42] {
        s.boxed(
            dvec3(x - 0.04, at.y - 1.2, at.z - 0.08),
            dvec3(x + 0.04, at.y + 1.2, at.z + 0.08),
            0.01,
            ORANGE,
        );
    }
}
fn ladder(s: &mut Shape, foot: DVec3, door: DVec3) {
    // It runs straight up beside the ramp and ends at the sill of the door.
    let top = dvec3(foot.x, door.y - 0.35, 4.02);
    let low = dvec3(foot.x, foot.y, 4.12);
    let side = DVec3::X * 0.22;
    for x in [side, -side] {
        s.tube(
            &[low + x, top + x, top + x + DVec3::Y * 0.9 - DVec3::Z * 0.1],
            0.026,
            STEEL,
        );
    }
    let rungs = ((top.y - low.y) / 0.3) as i32;
    for i in 0..=rungs {
        let p = low.lerp(top, f64::from(i) / f64::from(rungs));
        s.tube(&[p + side, p - side], 0.017, STEEL);
    }
    s.boxed(
        dvec3(-1.98, top.y - 0.06, 3.86),
        dvec3(door.x + 0.1, top.y, 4.3),
        0.01,
        DARK,
    );
}
/// A tank with round ends, bands and, on a booster, paint.
fn tank(s: &mut Shape, form: Form, at: DVec3, turn: DQuat, store: usize, booster: bool) {
    match form {
        Form::Round { below: r, half, .. } if store < 4 => {
            // The upper tank of a lander lies.
            let axis = turn * DVec3::Y;
            let paint = if store.is_multiple_of(2) { WHITE } else { FOIL };
            let dome = 0.42 * r;
            let low = |i: usize| {
                let (sin, cos) = (PI / 2. * i as f64 / 6.).sin_cos();
                [-half + dome * (1. - sin), (r * cos).max(0.02)]
            };
            let mut profile: Vec<_> = (0..=6).rev().map(low).collect();
            profile.extend((0..=6).map(low).map(|[y, r]| [-y, r]));
            s.turned(at, axis, &profile, paint);
            for y in [-0.55, 0., 0.55] {
                let y = y * half;
                s.turned(
                    at,
                    axis,
                    &[
                        [y - 0.05, r],
                        [y - 0.04, r + 0.02],
                        [y + 0.04, r + 0.02],
                        [y + 0.05, r],
                    ],
                    DARK,
                );
            }
            s.tube(&[at + axis * half, at + axis * (half + 0.25)], 0.07, STEEL);
        }
        Form::Round { below: r, half, .. } if booster => {
            let line = |a: f64, b: f64, out: f64| [[a, r], [a, r + out], [b, r + out], [b, r]];
            s.turned(at, DVec3::Y, &line(-half, half, 0.), WHITE);
            // Rings where the plates are welded, and a black collar between them.
            let steps = (2. * half / 1.9).round() as i32;
            for i in 0..=steps {
                let y = -half + 2. * half * f64::from(i) / f64::from(steps);
                s.turned(at, DVec3::Y, &line(y - 0.05, y + 0.05, 0.015), PANEL);
            }
            let end = if store.is_multiple_of(2) {
                half - 0.75
            } else {
                -half
            };
            s.turned(at, DVec3::Y, &line(end, end + 0.75, 0.02), BLACK);
            // Pipes down one side, and an orange stripe on two.
            for (a, wide, paint) in [(0.6, 0.16, PANEL), (0.72, 0.11, DARK)] {
                let out = dvec3(f64::sin(a), 0., f64::cos(a)) * (r + 0.1);
                s.tube(
                    &[at + out - DVec3::Y * half, at + out + DVec3::Y * half],
                    wide,
                    paint,
                );
            }
        }
        Form::Ball(r) => {
            let row = |i: usize| {
                let (sin, cos) = (PI * i as f64 / 10.).sin_cos();
                [-r * cos, (r * sin).max(1e-3)]
            };
            s.turned(
                at,
                DVec3::Y,
                &(0..=10).map(row).collect::<Vec<_>>(),
                if store.is_multiple_of(2) { STEEL } else { FOIL },
            );
        }
        _ => {}
    }
}
/// A bell with cooling pipes at its throat, and what carries it.
fn bell(s: &mut Shape, form: Form, at: DVec3, m: &Motor) {
    let Form::Round {
        below: exit,
        above: throat,
        half,
    } = form
    else {
        return;
    };
    let way = -m.way;
    let start = at - way * half;
    let row = |i: usize| {
        let t = i as f64 / 9.;
        [
            t * 2. * half,
            throat + (exit - throat) * (1.9 * t - 0.9 * t * t),
        ]
    };
    let outside: Vec<[f64; 2]> = (0..10).map(row).collect();
    s.turned(start, way, &outside, BELL);
    let inside: Vec<[f64; 2]> = outside
        .iter()
        .rev()
        .map(|[y, r]| [*y, (r - 0.015).max(0.02)])
        .chain([[0.02, 0.001]])
        .collect();
    s.turned(start, way, &inside, BLACK);
    s.turned(
        start,
        way,
        &[
            [2. * half - 0.03, exit + 0.004],
            [2. * half - 0.015, exit + 0.02],
            [2. * half, exit + 0.004],
        ],
        STEEL,
    );
    match m.set {
        Set::Jets => {}
        Set::Landing => {
            // It hangs out of the wall on a stout bracket.
            let wall = dvec3(at.x - 0.42 * at.x.signum(), start.y + 0.12, at.z);
            s.turned(
                start - way * 0.24,
                way,
                &[[0., 0.09], [0.02, 0.13], [0.2, 0.13], [0.26, throat + 0.01]],
                DARK,
            );
            s.tube(&[start - way * 0.14, wall], 0.06, STEEL);
            s.boxed(
                wall - dvec3(0.08, 0.2, 0.2),
                wall + dvec3(0.08, 0.2, 0.2),
                0.03,
                PANEL,
            );
        }
        Set::Main | Set::Booster => {
            // Pumps beside the chamber.
            s.turned(
                start - way * 0.3,
                way,
                &[
                    [0., 0.1],
                    [0.04, throat + 0.06],
                    [0.24, throat + 0.06],
                    [0.31, throat],
                ],
                DARK,
            );
            let side = way.any_orthonormal_vector();
            s.tube(
                &[
                    start - way * 0.2 + side * 0.36,
                    start + way * 0.25 + side * 0.36,
                ],
                0.11,
                STEEL,
            );
            s.tube(
                &[
                    start + way * 0.25 + side * 0.36,
                    start + way * 0.35 + side * (throat + 0.06),
                ],
                0.04,
                STEEL,
            );
        }
    }
}
fn nose(s: &mut Shape) {
    let (half, low, tip) = (4.0, 6.9, 17.);
    let (cap, share) = (0.12, 0.82);
    let base: Vec<DVec3> = corners()
        .iter()
        .rev()
        .map(|(x, z)| dvec3(half * x, low, half * z))
        .collect();
    let at = |p: DVec3, t: f64| dvec3(p.x * (1. - t), low + (tip - low) * t, p.z * (1. - t));
    for i in 0..4 {
        let (a, b) = (base[i], base[(i + 1) % 4]);
        let mut face = |from: f64, to: f64, paint: Paint| {
            s.plate(&[at(b, from), at(a, from), at(a, to), at(b, to)], paint);
        };
        face(0., cap, BLACK);
        face(cap, share, WHITE);
        face(share, 0.995, BLACK);
        s.tube(&[at(a, 0.), at(a, 0.99)], 0.07, PANEL);
    }
}
fn tail(s: &mut Shape) {
    let (low, high) = (-15.5, -13.7);
    s.turned(
        dvec3(0., low, 0.),
        DVec3::Y,
        &[[0., 3.3], [0.25, 3.32], [high - low, 3.1]],
        BLACK,
    );
    s.turned(
        dvec3(0., low, 0.),
        DVec3::Y,
        &[[0.05, 0.], [0.05, 3.3]],
        DARK,
    );
    for i in 0..4 {
        // Small fins that keep it straight in the air.
        let a = TAU * f64::from(i) / 4.;
        let (out, across) = (
            dvec3(a.cos(), 0., a.sin()),
            dvec3(-a.sin(), 0., a.cos()) * 0.05,
        );
        let edge = [
            out * 3.1 + DVec3::Y * high,
            out * 3.1 + DVec3::Y * low,
            out * 4.5 + DVec3::Y * (low - 0.2),
            out * 4.5 + DVec3::Y * (low + 0.7),
        ];
        let near: Vec<DVec3> = edge.iter().map(|p| *p + across).collect();
        let mut far: Vec<DVec3> = edge.iter().map(|p| *p - across).collect();
        far.reverse();
        s.plate(&near, WHITE);
        s.plate(&far, WHITE);
        s.plate(
            &[
                edge[2] - across,
                edge[2] + across,
                edge[3] + across,
                edge[3] - across,
            ],
            ORANGE,
        );
        s.plate(
            &[
                edge[3] - across,
                edge[3] + across,
                edge[0] + across,
                edge[0] - across,
            ],
            PANEL,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_piece_is_drawn_where_its_part_is() {
        for d in [Design::lander(), Design::on_booster()] {
            let (all, ship) = (pieces(&d), Ship::new(d.clone().into()));
            assert!(all.iter().all(|p| {
                !p.shape.triangles.is_empty()
                    && p.shape
                        .corners
                        .iter()
                        .all(|c| c.position.iter().all(|v| v.is_finite()))
            }));
            // Whole and on its feet, all is where it was drawn, and the soles
            // are the lowest of it.
            for (i, at, turn) in places(&all, &ship) {
                assert!(
                    at.length() < 1e-9 && turn.is_near_identity(),
                    "piece {i} of {}",
                    d.name
                );
            }
            let low = |p: &Piece| {
                p.shape
                    .corners
                    .iter()
                    .map(|c| f64::from(c.position[1]))
                    .fold(f64::INFINITY, f64::min)
            };
            let ground = ship
                .legs
                .iter()
                .map(|l| ship.foot(l).y)
                .fold(f64::INFINITY, f64::min);
            assert!(
                (all.iter().map(low).fold(f64::INFINITY, f64::min) - ground).abs() < 1e-3,
                "{}",
                d.name
            );
        }
    }

    #[test]
    fn what_is_lost_is_not_drawn() {
        let d = Design::on_booster();
        let all = pieces(&d);
        let mut ship = Ship::new(d.into());
        let whole = places(&all, &ship).count();
        let other = ship.drop_stage().expect("a stage");
        let (a, b) = (places(&all, &ship).count(), places(&all, &other).count());
        assert!(a > 20 && b > 10 && a + b == whole, "{a} and {b} of {whole}");
    }
}
