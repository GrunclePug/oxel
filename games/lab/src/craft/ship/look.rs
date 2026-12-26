//! What a ship of `oxel-space` looks like. Each piece belongs to a part of its
//! design and goes where that part goes: when a leg gives way, a stage drops or
//! a tank tears off, the picture follows by itself. Metres from the middle on
//! the ground below it, Y up through the nose, Z ahead, X left.
use glam::{DQuat, DVec3, Vec3, dvec3};
use oxel_boat::look::{Corner, Paint, Shape};
use oxel_ground::burn::flame::glow;
use oxel_space::{Design, Form, Kind, Motor, Set, Ship};
use std::f64::consts::{PI, TAU};

const WHITE: Paint = Paint([0.70, 0.70, 0.68], 0.55, 0.);
const PANEL: Paint = Paint([0.52, 0.53, 0.53], 0.6, 0.);
const BLACK: Paint = Paint([0.022, 0.023, 0.026], 0.7, 0.);
const FOIL: Paint = Paint([0.70, 0.42, 0.13], 0.34, 0.85);
const STEEL: Paint = Paint([0.55, 0.55, 0.56], 0.3, 0.95);
const DARK: Paint = Paint([0.16, 0.16, 0.17], 0.5, 0.8);
const BELL: Paint = Paint([0.24, 0.20, 0.17], 0.32, 0.9);
const GLASS: Paint = Paint([0.012, 0.018, 0.024], 0.06, 0.);
const ORANGE: Paint = Paint([0.75, 0.16, 0.02], 0.45, 0.);
const LAMP: Paint = Paint([1., 0.93, 0.80], 0.3, 0.);
const AMBER: Paint = Paint([1., 0.45, 0.08], 0.4, 0.);
const CYAN: Paint = Paint([0.15, 0.75, 0.95], 0.4, 0.);
const RED: Paint = Paint([1., 0.04, 0.02], 0.4, 0.);
const GREEN: Paint = Paint([0.03, 0.9, 0.15], 0.4, 0.);

/// Around a booster, and around what is as wide.
const WIDE: usize = 48;
/// Outside of the booster, m.
const GIRTH: f64 = 3.1;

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
/// Temperature bands for radiative nozzle skirts: `(temperature_k, peak_hdr_glow)`.
/// Band 0 is cool metal (< 900 K); bands 1..=4 glow via Planck black-body chromaticity.
const SKIRT_BANDS: [(f64, f32); 5] = [
    (0., 0.),
    (1150., 0.35),
    (1400., 1.1),
    (1650., 2.8),
    (1900., 6.0),
];

/// Map a radiative nozzle skirt temperature (K) to its static shape band `0..5`.
fn skirt_band(temp_k: f64) -> usize {
    if temp_k < 900. {
        0
    } else if temp_k < 1275. {
        1
    } else if temp_k < 1525. {
        2
    } else if temp_k < 1775. {
        3
    } else {
        4
    }
}

/// One rigid piece of the picture, in the axes of the ship.
pub struct Piece {
    part: usize,
    moves: Moves,
    /// For radiative engine bells: `(motor_index, band_index)` selected in `places`.
    glow: Option<(usize, usize)>,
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
        let mut glow_band = None;
        let mut more = vec![];
        match (p.name, p.kind) {
            ("frame", _) => frame(&mut s),
            ("walls", _) => walls(&mut s),
            ("cabin", _) => cabin(&mut s),
            ("jets", _) => pod(&mut s, p.at),
            ("ladder", Kind::Ladder { foot, door }) => ladder(&mut s, foot, door),
            ("ramp", Kind::Ramp { hinge, axis, open }) => {
                moves = Moves::Opens {
                    hinge,
                    axis,
                    by: open,
                };
                ramp(&mut s, p.at);
            }
            ("ring", _) => ring(&mut s),
            ("nose", _) => nose(&mut s),
            ("tail", _) => tail(&mut s),
            ("foot", Kind::Leg(k)) => {
                sheath(&mut s, k.foot);
                let mut foot = Shape::default();
                stamp(&mut foot, k.foot, k.radius);
                more.push(Piece {
                    part,
                    moves: Moves::Foot(leg),
                    glow: None,
                    shape: foot,
                });
                leg += 1;
            }
            (_, Kind::Leg(k)) => {
                hip(&mut s, k.foot);
                let mut foot = Shape::default();
                // Short enough to stay under the cap on the deck when it is folded.
                spin(
                    &mut foot,
                    16,
                    k.foot,
                    DVec3::Y,
                    &[[0.12, 0.115], [1., 0.115], [1., 1e-3]],
                    STEEL,
                );
                spin(
                    &mut foot,
                    32,
                    k.foot,
                    DVec3::Y,
                    &[
                        [0., 1e-3],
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
                    glow: None,
                    shape: foot,
                });
                leg += 1;
            }
            (_, Kind::Tank { store, .. }) => tank(&mut s, p.form, p.at, p.turn, store, booster),
            (_, Kind::Motor(m)) => {
                moves = Moves::Swings(motor);
                if m.set == Set::Booster {
                    bell_shell(&mut s, p.form, p.at, &m, 0);
                    bell_mount(&mut s, p.form, p.at, &m);
                } else if m.set == Set::Jets {
                    bell_shell(&mut s, p.form, p.at, &m, 0);
                    glow_band = Some((motor, 0));
                    for band in 1..SKIRT_BANDS.len() {
                        let mut hot = Shape::default();
                        bell_shell(&mut hot, p.form, p.at, &m, band);
                        more.push(Piece {
                            part,
                            moves,
                            glow: Some((motor, band)),
                            shape: hot,
                        });
                    }
                } else {
                    // Keep non-glowing chamber/mounts once and register 5 bell bands.
                    bell_mount(&mut s, p.form, p.at, &m);
                    for band in 0..SKIRT_BANDS.len() {
                        let mut hot = Shape::default();
                        bell_shell(&mut hot, p.form, p.at, &m, band);
                        more.push(Piece {
                            part,
                            moves,
                            glow: Some((motor, band)),
                            shape: hot,
                        });
                    }
                }
                motor += 1;
            }
            // The rest is inside.
            _ => continue,
        }
        all.push(Piece {
            part,
            moves,
            glow: glow_band,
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
        .filter(|(_, p)| {
            ship.has[p.part]
                && p.glow
                    .is_none_or(|(m, band)| skirt_band(ship.motors[m].engine.skirt) == band)
        })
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
fn point(s: &mut Shape, p: DVec3, normal: DVec3, paint: Paint) -> u32 {
    let Paint(colour, rough, metal) = paint;
    s.corners.push(Corner {
        position: p.as_vec3().to_array(),
        normal: normal.as_vec3().to_array(),
        colour,
        rough,
        metal,
        glow: 0.,
    });
    s.corners.len() as u32 - 1
}
/// Lets all that was added to a shape since then shine by itself.
fn lit(s: &mut Shape, since: usize, glow: f32) {
    for c in &mut s.corners[since..] {
        c.glow = glow;
    }
}
/// A part of a body turned about an axis, between two angles: way along the axis and
/// radius. Seen from outside, the profile runs up along the axis. It is smooth where the
/// profile bends a little and has an edge where it turns.
fn sweep(
    s: &mut Shape,
    [from, to]: [f64; 2],
    steps: usize,
    start: DVec3,
    axis: DVec3,
    profile: &[[f64; 2]],
    paint: Paint,
) {
    // Around Y, the angle runs from Z to X, as in `out`.
    let ahead = if axis.z.abs() < 0.9 {
        DVec3::Z
    } else {
        DVec3::X
    };
    let ahead = ahead.reject_from_normalized(axis).normalize();
    let side = axis.cross(ahead);
    let ways: Vec<DVec3> = (0..=steps)
        .map(|k| {
            let (sin, cos) = (from + (to - from) * k as f64 / steps as f64).sin_cos();
            ahead * cos + side * sin
        })
        .collect();
    let normals: Vec<[f64; 2]> = profile
        .windows(2)
        .map(|w| {
            let (up, out) = (w[1][0] - w[0][0], w[1][1] - w[0][1]);
            let long = up.hypot(out);
            [-out / long, up / long]
        })
        .collect();
    // Where two pieces of the profile meet nearly straight they share their normal.
    let shared = |a: usize, b: usize| {
        let ([a, b], [c, d]) = (normals[a], normals[b]);
        (a * c + b * d > 0.8).then_some([a + c, b + d])
    };
    let mut row = |[y, r]: [f64; 2], [up, out]: [f64; 2]| {
        let first = s.corners.len() as u32;
        for way in &ways {
            let normal = (axis * up + *way * out).normalize();
            point(s, start + axis * y + *way * r, normal, paint);
        }
        first
    };
    let mut rows = vec![];
    let mut last = None;
    for (i, ends) in profile.windows(2).enumerate() {
        let low = last.unwrap_or_else(|| row(ends[0], normals[i]));
        let soft = (i + 1 < normals.len()).then(|| shared(i, i + 1)).flatten();
        let high = row(ends[1], soft.unwrap_or(normals[i]));
        rows.push((low, high));
        last = soft.map(|_| high);
    }
    // Nothing is left of the triangles that end in the axis with two corners.
    const POINT: f64 = 2e-3;
    for ((low, high), ends) in rows.into_iter().zip(profile.windows(2)) {
        for k in 0..steps as u32 {
            let [a, b, c, d] = [low + k, low + k + 1, high + k + 1, high + k];
            if ends[0][1] > POINT {
                s.triangles.extend([a, b, c]);
            }
            if ends[1][1] > POINT {
                s.triangles.extend([a, c, d]);
            }
        }
    }
}
/// All around.
fn spin(
    s: &mut Shape,
    sides: usize,
    start: DVec3,
    axis: DVec3,
    profile: &[[f64; 2]],
    paint: Paint,
) {
    sweep(s, [0., TAU], sides, start, axis, profile, paint);
}
/// Outwards from the middle of a ship at this angle, 0 ahead and a quarter turn to the left.
fn out(angle: f64) -> DVec3 {
    dvec3(angle.sin(), 0., angle.cos())
}
/// A bar that runs up along a round wall at an angle: heights and radii of that wall,
/// half its width and how far it stands proud.
fn rib(s: &mut Shape, angle: f64, wall: &[[f64; 2]], half: f64, proud: f64, paint: Paint) {
    let (out, side) = (out(angle), out(angle + PI / 2.) * half);
    let at = |[y, r]: [f64; 2]| {
        let p = out * r + DVec3::Y * y;
        [p - out * 0.03, p + out * proud]
    };
    for w in wall.windows(2) {
        let ([a, b], [c, d]) = (at(w[0]), at(w[1]));
        s.plate(&[b - side, b + side, d + side, d - side], paint);
        s.plate(&[b + side, a + side, c + side, d + side], paint);
        s.plate(&[a - side, b - side, d - side, c - side], paint);
    }
    let ([a, b], [c, d]) = (at(wall[0]), at(wall[wall.len() - 1]));
    s.plate(&[a - side, a + side, b + side, b - side], paint);
    s.plate(&[d - side, d + side, c + side, c - side], paint);
}
/// Deterministic ceramic TPS tile shade and roughness so neighbours vary subtly.
fn tile_paint(x_mid: f64, z_mid: f64) -> Paint {
    let a = (x_mid * 100.).round() as i64 as u64;
    let b = (z_mid * 100.).round() as i64 as u64;
    let mut h = a.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ b.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    h ^= h >> 30;
    h = h.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    h ^= h >> 27;
    h = h.wrapping_mul(0x94d0_49bb_1331_11eb);
    h ^= h >> 31;
    let u0 = (h & 0xff) as f32 / 255.;
    let u1 = ((h >> 8) & 0xff) as f32 / 255.;
    let u2 = ((h >> 16) & 0xff) as f32 / 255.;
    let base = 0.020 + 0.026 * u0;
    let warm = (u1 - 0.5) * 0.006;
    let rough = 0.72 + 0.18 * u2;
    Paint(
        [
            (base + warm).max(0.015),
            base,
            (base + 0.003 - warm * 0.5).max(0.015),
        ],
        rough,
        0.,
    )
}
/// Staggered TPS tiles below a plate that carries them, between two corners in X and Z.
fn tiles(s: &mut Shape, y: f64, [x0, z0]: [f64; 2], [x1, z1]: [f64; 2], size: f64) {
    const GAP: f64 = 0.012;
    s.boxed(dvec3(x0, y + 0.01, z0), dvec3(x1, y + 0.1, z1), 0.02, BLACK);
    let count = |long: f64| (long / size).round().max(1.) as usize;
    let (n, m) = (count(x1 - x0), count(z1 - z0));
    let dx = (x1 - x0) / n as f64;
    let dz = (z1 - z0) / m as f64;
    for k in 0..m {
        let (c, d) = (z0 + k as f64 * dz + GAP, z0 + (k + 1) as f64 * dz - GAP);
        if d - c <= 0.01 {
            continue;
        }
        // Offset odd rows by half a tile (running bond) so joints do not line up.
        let shift = if k % 2 == 1 { 0.5 * dx } else { 0. };
        let cols = if k % 2 == 1 { n + 1 } else { n };
        for i in 0..cols {
            let left = (x0 + i as f64 * dx - shift).max(x0);
            let right = (x0 + (i + 1) as f64 * dx - shift).min(x1);
            let (a, b) = (left + GAP, right - GAP);
            if b - a <= 0.01 {
                continue;
            }
            s.plate(
                &[
                    dvec3(a, y, c),
                    dvec3(b, y, c),
                    dvec3(b, y, d),
                    dvec3(a, y, d),
                ],
                tile_paint(0.5 * (a + b), 0.5 * (c + d)),
            );
        }
    }
}
/// The lower deck: beams around the engines, foil in the bays between them, and tiles
/// below against the heat.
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
    s.boxed(
        dvec3(-3.85, 1.62, -3.85),
        dvec3(3.85, 1.72, 3.85),
        0.02,
        PANEL,
    );
    // The floor of the garage, wrapped in foil.
    s.boxed(dvec3(-1.5, 1.08, -3.7), dvec3(1.5, 1.32, 3.86), 0.05, FOIL);
    tiles(s, 1., [-1.48, -3.68], [1.48, 3.84], 0.5);
    for side in [1., -1.] {
        // From here to there on this side, whichever of the two is the lower.
        let across = |a: f64, b: f64| if side > 0. { [a, b] } else { [-b, -a] };
        // The ceiling of the bays that the engines hang in.
        let [x0, x1] = across(1.6, 3.62);
        s.boxed(dvec3(x0, 1.59, -3.7), dvec3(x1, 1.64, 3.7), 0.01, FOIL);
        for (z0, z1) in [(-3.82, -1.86), (-0.64, 0.64), (1.86, 3.82)] {
            let [x0, x1] = across(1.62, 3.82);
            s.boxed(
                dvec3(x0 + 0.03, 1.17, z0 + 0.03),
                dvec3(x1 - 0.03, 1.32, z1 - 0.03),
                0.04,
                FOIL,
            );
            tiles(s, 1.1, [x0, z0], [x1, z1], 0.5);
        }
        // Strips on both sides of the engines.
        for (a, b) in [(1.62, 2.16), (3.24, 3.82)] {
            for (z0, z1) in [(-1.86, -0.64), (0.64, 1.86)] {
                let [x0, x1] = across(a, b);
                tiles(s, 1.1, [x0, z0], [x1, z1], 0.5);
            }
        }
    }
}
/// The roof slab with cut edges.
fn roof(s: &mut Shape) {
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
    roof(s);
    for (x, z) in corners() {
        posts(s, x, z);
    }
    for side in [1., -1.] {
        outrigger(s, side);
        // Braces across the back, outside the bands of the tanks.
        let z = -3.98;
        s.tube(
            &[
                dvec3(3.84 * side, 1.84, z),
                dvec3(1.46 * side, 4.02, z),
                dvec3(3.84 * side, 6.16, z),
            ],
            0.038,
            DARK,
        );
        for (x, y) in [(3.84, 1.84), (1.44, 4.02), (3.84, 6.16)] {
            let half = dvec3(0.1, 0.13, 0.13);
            let at = dvec3(x * side, y, z + 0.11);
            s.boxed(at - half, at + half, 0.03, STEEL);
        }
    }
    // The ring to dock at, and hatches.
    spin(
        s,
        40,
        dvec3(0., 6.8, -0.9),
        DVec3::Y,
        &[
            [0., 0.95],
            [0.34, 0.95],
            [0.42, 0.88],
            [0.42, 0.66],
            [0.2, 0.62],
            [0.2, 1e-3],
        ],
        STEEL,
    );
    spin(
        s,
        40,
        dvec3(0., 7.18, -0.9),
        DVec3::Y,
        &[[0., 0.86], [0.05, 0.84], [0.05, 0.72]],
        ORANGE,
    );
    s.boxed(dvec3(1.7, 6.8, -2.9), dvec3(2.9, 6.96, -1.7), 0.04, DARK);
    // A dish that looks up and back, and two whips.
    let (foot, look) = (dvec3(-2.5, 6.8, -2.4), dvec3(-0.35, 0.8, -0.5).normalize());
    s.tube(&[foot, foot + DVec3::Y * 0.55], 0.05, STEEL);
    spin(
        s,
        28,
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
            [0.06, 1e-3],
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
/// A post from the deck to the roof, with knees that pass the round ends of the tanks.
fn posts(s: &mut Shape, x: f64, z: f64) {
    let post = |y: f64| dvec3(3.84 * x, y, 3.84 * z);
    spin(
        s,
        16,
        post(0.),
        DVec3::Y,
        &[
            [1.3, 0.075],
            [1.72, 0.075],
            [1.72, 0.12],
            [1.8, 0.12],
            [1.8, 0.075],
            [6.2, 0.075],
            [6.2, 0.12],
            [6.3, 0.12],
        ],
        STEEL,
    );
    for in_x in [true, false] {
        // Behind there are long braces instead.
        if in_x && z < 0. {
            continue;
        }
        let inward = if in_x {
            dvec3(-x, 0., 0.)
        } else {
            dvec3(0., 0., -z)
        };
        s.tube(&[post(2.45), post(1.74) + inward * 0.68], 0.04, DARK);
    }
}
/// The truss along one side of the roof that the landing engines are bolted to.
fn outrigger(s: &mut Shape, side: f64) {
    let across = |a: f64, b: f64| if side > 0. { [a, b] } else { [-b, -a] };
    let [x0, x1] = across(3.84, 3.96);
    s.boxed(dvec3(x0, 5.78, -3.84), dvec3(x1, 5.95, 3.84), 0.025, DARK);
    let zigzag: Vec<DVec3> = (0..=8)
        .map(|i| {
            let y = if i % 2 == 0 { 6.27 } else { 5.93 };
            dvec3(3.9 * side, y, -3.2 + 0.8 * f64::from(i))
        })
        .collect();
    s.tube(&zigzag, 0.028, STEEL);
}
/// Four thrusters around a block, which an arm holds clear of the corner post.
fn pod(s: &mut Shape, at: DVec3) {
    let post = dvec3(3.84 * at.x.signum(), at.y, 3.84 * at.z.signum());
    let collar = [[-0.12, 0.075], [-0.12, 0.115], [0.12, 0.115], [0.12, 0.075]];
    spin(s, 16, post, DVec3::Y, &collar, DARK);
    s.tube(&[post, at], 0.07, STEEL);
    let half = DVec3::splat(0.17);
    s.boxed(at - half, at + half, 0.05, PANEL);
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
    // The sill that the leaning part stands out by, and its roof.
    s.plate(
        &[
            dvec3(-1.4, mid, 1.4),
            dvec3(1.4, mid, 1.4),
            dvec3(1.4, mid, z1),
            dvec3(-1.4, mid, z1),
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
    // The leaning wall is a frame around panes that lie a hand deep in it.
    let normal = dvec3(0., z1 - z2, high - mid).normalize();
    let lean = DQuat::from_rotation_arc(DVec3::Z, normal);
    let long = (high - mid).hypot(z1 - z2);
    let face = |x: f64, t: f64, out: f64| {
        dvec3(x, mid + (high - mid) * t, z1 + (z2 - z1) * t) + normal * out
    };
    let mut bar = |[x0, x1]: [f64; 2], [t0, t1]: [f64; 2], proud: f64, paint: Paint| {
        const DEEP: f64 = 0.09;
        s.block(
            face(0.5 * (x0 + x1), 0.5 * (t0 + t1), proud - 0.5 * DEEP),
            dvec3(0.5 * (x1 - x0), 0.5 * (t1 - t0) * long, 0.5 * DEEP),
            0.012,
            lean,
            paint,
        );
    };
    bar([-1.4, 1.4], [0., 0.13], 0., WHITE);
    bar([-1.4, 1.4], [0.87, 1.], 0., WHITE);
    for x in [1.32, -1.32] {
        bar([x - 0.08, x + 0.08], [0.1, 0.9], 0., WHITE);
    }
    for x in [0.42, -0.42] {
        bar([x - 0.05, x + 0.05], [0.1, 0.9], 0.012, DARK);
    }
    for t in [0.135, 0.865] {
        bar([-1.25, 1.25], [t - 0.015, t + 0.015], 0.012, DARK);
    }
    let pane = |[x0, x1]: [f64; 2], [t0, t1]: [f64; 2], out: f64| {
        [
            face(x0, t0, out),
            face(x1, t0, out),
            face(x1, t1, out),
            face(x0, t1, out),
        ]
    };
    s.plate(&pane([-1.3, 1.3], [0.08, 0.92], -0.06), GLASS);
    // Screens on the desk behind the glass.
    for (x, wide, paint) in [
        (-0.95, 0.16, CYAN),
        (-0.62, 0.08, AMBER),
        (0., 0.2, CYAN),
        (0.64, 0.08, AMBER),
        (0.97, 0.16, CYAN),
    ] {
        let since = s.corners.len();
        s.plate(&pane([x - wide, x + wide], [0.19, 0.24], -0.056), paint);
        lit(s, since, 0.35);
    }
    // Windows down to the ground ahead of the feet.
    for x in [-0.62, 0.65] {
        let at = dvec3(x, 4.17, z0);
        let (half, pane) = (dvec3(0.34, 0.26, 0.035), dvec3(0.28, 0.2, 0.));
        for y in [-1., 1.] {
            let bar = dvec3(0.34, 0.03, 0.035);
            let at = at + DVec3::Y * y * (half.y - bar.y);
            s.boxed(at - bar, at + bar, 0.01, DARK);
        }
        for side in [-1., 1.] {
            let bar = dvec3(0.03, half.y - 0.03, 0.035);
            let at = at + DVec3::X * side * (half.x - bar.x);
            s.boxed(at - bar, at + bar, 0.01, DARK);
        }
        let front = at + DVec3::Z * 0.008;
        s.plate(
            &[
                front - pane,
                front + dvec3(pane.x, -pane.y, 0.),
                front + pane,
                front + dvec3(-pane.x, pane.y, 0.),
            ],
            GLASS,
        );
    }
    // The door above the ladder, with a grip.
    s.boxed(
        dvec3(-1.37, 3.72, z0 - 0.02),
        dvec3(-0.99, 4.64, z0 + 0.03),
        0.02,
        ORANGE,
    );
    s.tube(
        &[dvec3(-1.06, 4.1, z0 + 0.05), dvec3(-1.06, 4.3, z0 + 0.05)],
        0.014,
        STEEL,
    );
    // Lights that tell left from right, and one over the door.
    for (at, paint) in [
        (dvec3(1.3, 4.62, z0), RED),
        (dvec3(-1.18, 4.685, z0), GREEN),
        (dvec3(0., 4.55, z0), AMBER),
    ] {
        let since = s.corners.len();
        let half = dvec3(0.05, 0.02, 0.022);
        s.boxed(at - half, at + half, 0.008, paint);
        lit(s, since, 1.5);
    }
    // Lamps that look down at the ground, clear of the sill of the ladder.
    for x in [-0.75, 0.75] {
        let (at, way) = (dvec3(x, 3.6, 3.93), dvec3(0., -0.6, 0.8).normalize());
        let shell = [
            [-0.04, 1e-3],
            [-0.04, 0.05],
            [0., 0.08],
            [0.12, 0.12],
            [0.14, 0.12],
            [0.14, 0.095],
            [0.12, 0.095],
        ];
        spin(s, 20, at, way, &shell, STEEL);
        let since = s.corners.len();
        spin(s, 20, at, way, &[[0.12, 0.098], [0.125, 1e-3]], LAMP);
        lit(s, since, 5.);
    }
}
fn ramp(s: &mut Shape, at: DVec3) {
    let half = dvec3(1.42, 1.25, 0.05);
    s.boxed(at - half, at + half, 0.02, WHITE);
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
/// What a leg of the lander goes in and out of, with its foot when it is out.
fn hip(s: &mut Shape, foot: DVec3) {
    let out = dvec3(foot.x.signum(), 0., foot.z.signum());
    // The sleeve below the deck, with a collar where the strut slides through, and the
    // cap over the folded strut on it, clear of the tank beside.
    spin(
        s,
        20,
        dvec3(foot.x, 0., foot.z),
        DVec3::Y,
        &[
            [0.96, 0.118],
            [0.96, 0.19],
            [1.03, 0.19],
            [1.03, 0.16],
            [1.6, 0.16],
        ],
        WHITE,
    );
    spin(
        s,
        20,
        dvec3(foot.x, 0., foot.z),
        DVec3::Y,
        &[[1.7, 0.14], [1.93, 0.14], [1.965, 0.11], [1.965, 1e-3]],
        STEEL,
    );
    for brace in [dvec3(-1.2, 0., 0.), dvec3(0., 0., -1.2)] {
        s.tube(
            &[
                dvec3(foot.x, 1.5, foot.z) + brace * out,
                dvec3(foot.x, 1.02, foot.z),
            ],
            0.05,
            DARK,
        );
    }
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
                let (sin, cos) = (PI / 2. * i as f64 / 5.).sin_cos();
                [-half + dome * (1. - sin), (r * cos).max(1e-3)]
            };
            let mut profile: Vec<_> = (0..=5).rev().map(low).collect();
            profile.extend((0..=5).map(low).map(|[y, r]| [-y, r]));
            spin(s, 32, at, axis, &profile, paint);
            for y in [-0.55, 0., 0.55] {
                let y = y * half;
                spin(
                    s,
                    32,
                    at,
                    axis,
                    &[
                        [y - 0.05, r],
                        [y - 0.045, r + 0.02],
                        [y + 0.045, r + 0.02],
                        [y + 0.05, r],
                    ],
                    DARK,
                );
            }
            // A boss on its end to fill it by.
            spin(
                s,
                20,
                at + axis * half,
                axis,
                &[
                    [-0.05, 0.27],
                    [0.02, 0.27],
                    [0.04, 0.24],
                    [0.04, 0.1],
                    [0.2, 0.1],
                    [0.2, 1e-3],
                ],
                STEEL,
            );
            if axis.y > 0.5 {
                downcomer(s, at, at.y + half + 0.12);
            }
        }
        Form::Round { below: r, half, .. } if booster => barrel(s, at, r, half, store),
        Form::Ball(r) => {
            let row = |i: usize| {
                let (sin, cos) = (PI * i as f64 / 10.).sin_cos();
                [-r * cos, (r * sin).max(1e-3)]
            };
            spin(
                s,
                24,
                at,
                DVec3::Y,
                &(0..=10).map(row).collect::<Vec<_>>(),
                if store.is_multiple_of(2) { STEEL } else { FOIL },
            );
        }
        _ => {}
    }
}
/// The pipe from the top of a standing tank into the deck, through the gap beside it.
fn downcomer(s: &mut Shape, tank: DVec3, top: f64) {
    let side = tank.x.signum();
    // The pipes of two neighbours share a gap.
    let z = if tank.z == 0. {
        1.28
    } else {
        1.43 * tank.z.signum()
    };
    let x = 3.55 * side;
    let paint = STEEL;
    s.tube(
        &[
            dvec3(tank.x, top, tank.z),
            dvec3(x, top, z).lerp(dvec3(tank.x, top, tank.z), 0.06),
            dvec3(x, top - 0.08, z),
            dvec3(x, 1.7, z),
        ],
        0.045,
        paint,
    );
    let flange = |y: f64| [[y, 0.045], [y, 0.085], [y + 0.05, 0.085], [y + 0.05, 0.045]];
    for y in [1.7, 3.8, 5.4] {
        spin(s, 12, dvec3(x, 0., z), DVec3::Y, &flange(y), DARK);
    }
}
/// A tank of the booster is its outside.
fn barrel(s: &mut Shape, at: DVec3, r: f64, half: f64, store: usize) {
    let line = |a: f64, b: f64, out: f64| [[a, r], [a, r + out], [b, r + out], [b, r]];
    spin(s, WIDE, at, DVec3::Y, &[[-half, r], [half, r]], WHITE);
    // Rings where the plates are welded, and a black collar between the tanks.
    let steps = (2. * half / 1.9).round() as i32;
    for i in 1..steps {
        let y = -half + 2. * half * f64::from(i) / f64::from(steps);
        spin(
            s,
            WIDE,
            at,
            DVec3::Y,
            &line(y - 0.03, y + 0.03, 0.014),
            PANEL,
        );
    }
    let end = if store.is_multiple_of(2) {
        half - 0.75
    } else {
        -half
    };
    spin(s, WIDE, at, DVec3::Y, &line(end, end + 0.75, 0.035), BLACK);
    let rim = if store.is_multiple_of(2) {
        end
    } else {
        end + 0.75
    };
    spin(
        s,
        WIDE,
        at,
        DVec3::Y,
        &line(rim - 0.035, rim + 0.035, 0.05),
        STEEL,
    );
    // An orange stripe on two sides shows from afar how it rolls.
    let step = TAU / WIDE as f64;
    for middle in [PI / 2., -PI / 2.] {
        sweep(
            s,
            [middle - 2. * step, middle + 2. * step],
            4,
            at,
            DVec3::Y,
            &[[-half, r + 0.02], [half, r + 0.02]],
            ORANGE,
        );
    }
    // Covers over the pipes and cables that pass it, with clamps.
    let wall = [[at.y - half, r], [at.y + half, r]];
    for (angle, wide, proud, paint) in [
        (0.33, 0.13, 0.16, PANEL),
        (0.42, 0.07, 0.1, DARK),
        (0.33 + PI, 0.13, 0.16, PANEL),
    ] {
        rib(s, angle, &wall, wide, proud, paint);
    }
    for i in 0..steps {
        let y = at.y - half + 2. * half * (f64::from(i) + 0.5) / f64::from(steps);
        for angle in [0.33, 0.33 + PI] {
            let clamp = [[y - 0.05, r], [y + 0.05, r]];
            rib(s, angle, &clamp, 0.17, 0.18, STEEL);
        }
    }
}
struct BellDims {
    start: DVec3,
    way: DVec3,
    throat: f64,
    exit: f64,
    long: f64,
    rows: usize,
    sides: usize,
}
/// Geometry parameters for a nozzle bell.
fn bell_dims(form: Form, at: DVec3, m: &Motor) -> Option<BellDims> {
    let Form::Round {
        below: exit,
        above: throat,
        half,
    } = form
    else {
        return None;
    };
    let way = -m.way;
    // The main engines of a lander are short: all of them hangs below the deck.
    let (long, rows, sides) = match m.set {
        Set::Main => (0.38, 6, 24),
        Set::Jets => (2. * half, 3, 14),
        Set::Landing | Set::Booster => (2. * half, 6, 24),
    };
    let start = at + way * (half - long);
    Some(BellDims {
        start,
        way,
        throat,
        exit,
        long,
        rows,
        sides,
    })
}
/// The nozzle bell itself, shaded for temperature band `band` in [`SKIRT_BANDS`].
fn bell_shell(s: &mut Shape, form: Form, at: DVec3, m: &Motor, band: usize) {
    let Some(BellDims {
        start,
        way,
        throat,
        exit,
        long,
        rows,
        sides,
    }) = bell_dims(form, at, m)
    else {
        return;
    };
    let since = s.corners.len();
    let row = |i: usize| {
        let t = i as f64 / rows as f64;
        [t * long, throat + (exit - throat) * (1.9 * t - 0.9 * t * t)]
    };
    let outside: Vec<[f64; 2]> = (0..=rows).map(row).collect();
    spin(s, sides, start, way, &outside, BELL);
    // From the rim back into its throat.
    let thick = if m.set == Set::Jets { 0.008 } else { 0.015 };
    let inside: Vec<[f64; 2]> = outside
        .iter()
        .rev()
        .map(|[y, r]| [*y, r - thick])
        .chain([[0.02, 1e-3]])
        .collect();
    spin(s, sides, start, way, &inside, BLACK);
    let rim = [[long, exit], [long, exit - thick]];
    spin(s, sides, start, way, &rim, STEEL);
    if m.set != Set::Jets {
        spin(
            s,
            sides,
            start,
            way,
            &[
                [long - 0.035, exit - 0.005],
                [long - 0.03, exit + 0.02],
                [long, exit + 0.02],
                [long, exit],
            ],
            STEEL,
        );
    }
    let (temp_k, hdr) = SKIRT_BANDS[band];
    if hdr > 0. {
        let rgb = glow(temp_k);
        let peak = rgb[0].max(rgb[1]).max(rgb[2]).max(1e-30);
        let hot = [
            (rgb[0] / peak) as f32,
            (rgb[1] / peak) as f32,
            (rgb[2] / peak) as f32,
        ];
        for c in &mut s.corners[since..] {
            let y = (Vec3::from(c.position).as_dvec3() - start).dot(way);
            // Stay cool near the throat/chamber and ramp smoothly along the radiative skirt.
            let u = ((y / long - 0.15) / 0.85).clamp(0., 1.);
            let factor = (u * u * (3. - 2. * u)) as f32;
            if factor > 0. {
                let blend = factor.sqrt();
                for k in 0..3 {
                    c.colour[k] += (hot[k] - c.colour[k]) * blend;
                }
                c.glow = hdr * factor;
            }
        }
    }
}
/// The chamber, pumps and mounting hardware behind a nozzle bell.
fn bell_mount(s: &mut Shape, form: Form, at: DVec3, m: &Motor) {
    let Some(BellDims {
        start, way, throat, ..
    }) = bell_dims(form, at, m)
    else {
        return;
    };
    match m.set {
        Set::Jets => {}
        Set::Landing => {
            spin(
                s,
                20,
                start - way * 0.24,
                way,
                &[
                    [0., 1e-3],
                    [0., 0.09],
                    [0.03, 0.13],
                    [0.2, 0.13],
                    [0.26, throat],
                ],
                DARK,
            );
            // Bolted to the truss under the edge of the roof.
            let side = at.x.signum();
            let plate = dvec3(3.965 * side, 5.865, at.z);
            let half = dvec3(0.025, 0.14, 0.2);
            s.boxed(plate - half, plate + half, 0.015, PANEL);
            let head = start - way * 0.12;
            for z in [-0.14, 0.14] {
                s.tube(&[head, plate + DVec3::Z * z], 0.035, STEEL);
            }
        }
        Set::Main => {
            // Chamber and pumps, no higher than the ceiling of their bay.
            spin(
                s,
                20,
                start - way * 0.15,
                way,
                &[
                    [0., 1e-3],
                    [0., throat + 0.02],
                    [0.02, throat + 0.05],
                    [0.11, throat + 0.05],
                    [0.15, throat],
                ],
                DARK,
            );
            let side = DVec3::X * at.x.signum();
            for way_out in [side, -side] {
                let pump = start + way_out * 0.33;
                s.tube(&[pump - way * 0.12, pump + way * 0.08], 0.075, STEEL);
                s.tube(&[pump, start + way * 0.02 + way_out * throat], 0.03, STEEL);
            }
        }
        Set::Booster => {
            // Pumps beside the chamber.
            spin(
                s,
                20,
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
            let side = way.any_orthonormal_vector() * 0.36;
            s.tube(
                &[start - way * 0.2 + side, start + way * 0.25 + side],
                0.11,
                STEEL,
            );
            s.tube(
                &[
                    start + way * 0.25 + side,
                    start + way * 0.35 + side * ((throat + 0.06) / 0.36),
                ],
                0.04,
                STEEL,
            );
        }
    }
}

/// Where the cover over a lander begins, leaves the roof, is as wide as it gets, and ends.
const HEM: f64 = 6.2;
const COLLAR: f64 = 6.95;
const CHEST: f64 = 9.;
const TIP: f64 = 17.2;
/// Corners around it. A multiple of eight, so that some lie over those of the roof.
const AROUND: usize = 64;
/// Radius of the cover at a height and an angle. Square around the roof, it gets round on
/// the way up. Its sides and its corners each follow the curve of von Kármán that drags the
/// least, and end in one ball.
fn cover(y: f64, angle: f64) -> f64 {
    /// Radius of the ball, how far below the tip it meets the curve, and how far beyond
    /// the tip that would end.
    const BALL: f64 = 1.123;
    const MEETS: f64 = 0.322;
    const BEYOND: f64 = 0.25;
    let below = TIP - y;
    if below < MEETS {
        return (below * (2. * BALL - below)).max(0.).sqrt();
    }
    let curve = |foot: f64, wide: f64| {
        let share = (below + BEYOND) / (TIP - foot + BEYOND);
        let turn = (1. - 2. * share).clamp(-1., 1.).acos();
        wide * ((turn - 0.5 * (2. * turn).sin()) / PI).sqrt()
    };
    // Smoothly morph the cross-section from a rounded square (p = 16) at the roof
    // collar to a circle (p = 2) at the chest so the four corners taper in
    // monotonically instead of bulging out at the shoulder.
    let (narrow, wide) = (4.12, 4.6);
    if y >= CHEST {
        return curve(CHEST, wide);
    }
    let t = ((y - COLLAR) / (CHEST - COLLAR)).clamp(0., 1.);
    let blend = t * t * (3. - 2. * t);
    let side = narrow + (wide - narrow) * blend;
    let inv_p = (1. / 16.) * (1. - blend) + 0.5 * blend;
    let p = 1. / inv_p;
    let norm = (angle.sin().abs().powf(p) + angle.cos().abs().powf(p)).powf(-inv_p);
    side * norm
}
/// One of its corners at a height, so far out from its skin.
fn rind(y: f64, k: usize, proud: f64) -> DVec3 {
    let angle = TAU * (k % AROUND) as f64 / AROUND as f64;
    out(angle) * (cover(y, angle) + proud).max(1e-3) + DVec3::Y * y
}
/// The skin of the cover through these heights, so far out from it. Seen from outside when
/// they rise and from inside when they fall.
fn drape(s: &mut Shape, heights: &[f64], proud: f64, paint: Paint) {
    let n = heights.len();
    let first = s.corners.len() as u32;
    let falls = heights[n - 1] < heights[0];
    for y in heights {
        // The slopes of the curve itself, so that two pieces meet without an edge.
        let (low, high) = ((y - 0.02).max(HEM), (y + 0.02).min(TIP - 1e-6));
        for k in 0..=AROUND {
            let along = rind(*y, k + 1, proud) - rind(*y, k + AROUND - 1, proud);
            let mut normal = along.cross(rind(high, k, proud) - rind(low, k, proud));
            if *y > TIP - 0.01 {
                normal = DVec3::Y;
            }
            let normal = normal.normalize() * if falls { -1. } else { 1. };
            point(s, rind(*y, k, proud), normal, paint);
        }
    }
    const POINT: f64 = 2e-3;
    let wide = AROUND as u32 + 1;
    for i in 0..n - 1 {
        let r0 = cover(heights[i], 0.) + proud;
        let r1 = cover(heights[i + 1], 0.) + proud;
        for k in 0..AROUND as u32 {
            let [a, b] = [
                first + i as u32 * wide + k,
                first + (i as u32 + 1) * wide + k,
            ];
            if r0 > POINT {
                s.triangles.extend([a, a + 1, b + 1]);
            }
            if r1 > POINT {
                s.triangles.extend([a, b + 1, b]);
            }
        }
    }
}
/// A hoop around the cover.
fn hoop(s: &mut Shape, [low, high]: [f64; 2], proud: f64, paint: Paint) {
    drape(s, &[low, high], proud, paint);
    // Its two edges, from a little inside the skin.
    for k in 0..AROUND {
        for (y, from, to) in [(low, -0.01, proud), (high, proud, -0.01)] {
            s.plate(
                &[
                    rind(y, k, from),
                    rind(y, k + 1, from),
                    rind(y, k + 1, to),
                    rind(y, k, to),
                ],
                paint,
            );
        }
    }
}
/// The cover over the roof of a lander on its way up, in two shells that part along a seam.
fn nose(s: &mut Shape) {
    let rise = |low: f64, high: f64, n: usize| -> Vec<f64> {
        (0..=n)
            .map(|i| low + (high - low) * i as f64 / n as f64)
            .collect()
    };
    // Closer together where the curve is tighter.
    const ROWS: usize = 18;
    const CAP: usize = 14;
    let curve: Vec<f64> = (0..=ROWS)
        .map(|i| TIP - (TIP - CHEST) * 0.5 * (1. + (PI * i as f64 / ROWS as f64).cos()))
        .collect();
    // Dark collar around the roof, white shells, and a cap that takes the heat.
    drape(s, &rise(HEM, COLLAR, 2), 0., BLACK);
    drape(s, &rise(COLLAR, CHEST, 10), 0., WHITE);
    drape(s, &curve[..=CAP], 0., WHITE);
    drape(s, &curve[CAP..], 0., BLACK);
    // The inside of the collar, and a floor over what stands on the roof.
    drape(s, &[6.86, HEM], -0.06, DARK);
    for k in 0..AROUND {
        s.plate(
            &[
                rind(HEM, k, -0.06),
                rind(HEM, k + 1, -0.06),
                rind(HEM, k + 1, 0.),
                rind(HEM, k, 0.),
            ],
            DARK,
        );
        s.plate(
            &[
                DVec3::Y * 6.86,
                rind(6.86, k + 1, -0.06),
                rind(6.86, k, -0.06),
            ],
            DARK,
        );
    }
    hoop(s, [6.9, 7.], 0.045, STEEL);
    hoop(s, [HEM, HEM + 0.08], 0.03, STEEL);
    hoop(s, [CHEST - 0.05, CHEST + 0.05], 0.025, PANEL);
    hoop(s, [11.6, 11.68], 0.02, PANEL);
    hoop(s, [curve[CAP] - 0.04, curve[CAP] + 0.04], 0.025, STEEL);
    // The seam where the shells part, with its latches.
    for angle in [0., PI] {
        let line: Vec<[f64; 2]> = rise(HEM, CHEST, 10)
            .into_iter()
            .chain(curve[1..=CAP].iter().copied())
            .map(|y| [y, cover(y, angle)])
            .collect();
        rib(s, angle, &line, 0.05, 0.035, DARK);
        for y in [7.6, 8.6, 9.7, 11., 12.4, 13.8] {
            let latch = [y - 0.09, y + 0.09].map(|y| [y, cover(y, angle)]);
            rib(s, angle, &latch, 0.11, 0.06, STEEL);
        }
    }
    // Vents that let the air out on the way up.
    for i in 0..12 {
        let angle = TAU * (f64::from(i) + 0.5) / 12.;
        let vent = [9.42, 9.62].map(|y| [y, cover(y, angle)]);
        rib(s, angle, &vent, 0.14, 0.02, DARK);
    }
    // Orange marks that go on in the stripes of the booster.
    for middle in [16_usize, 48] {
        for k in middle - 2..middle + 2 {
            for y in rise(7., CHEST - 0.05, 10).windows(2) {
                s.plate(
                    &[(y[0], k), (y[0], k + 1), (y[1], k + 1), (y[1], k)]
                        .map(|(y, k)| rind(y, k, 0.014)),
                    ORANGE,
                );
            }
        }
    }
}
/// What joins the lander to its booster, as wide above as the frame that sits on it.
fn ring(s: &mut Shape) {
    let cone = [[-1.15, 3.2], [0.74, 4.2]];
    spin(
        s,
        WIDE,
        DVec3::ZERO,
        DVec3::Y,
        &[[-1.5, GIRTH], [-1.5, 3.2], cone[0], cone[1]],
        BLACK,
    );
    for i in 0..36 {
        rib(s, TAU * f64::from(i) / 36., &cone, 0.035, 0.05, DARK);
    }
    // Where it lets go of the lander, and where it is bolted to the tank.
    spin(
        s,
        WIDE,
        DVec3::ZERO,
        DVec3::Y,
        &[
            [0.72, 4.18],
            [0.76, 4.34],
            [0.98, 4.34],
            [0.98, 4.1],
            [0.5, 3.95],
        ],
        STEEL,
    );
    spin(
        s,
        WIDE,
        DVec3::ZERO,
        DVec3::Y,
        &[[-1.54, GIRTH], [-1.54, 3.24], [-1.4, 3.24], [-1.4, 3.18]],
        STEEL,
    );
    spin(
        s,
        WIDE,
        DVec3::ZERO,
        DVec3::Y,
        &[[0.5, 3.96], [0.5, 1e-3]],
        DARK,
    );
    // Springs that push the two apart.
    for i in 0..8 {
        let angle = TAU * (f64::from(i) + 0.5) / 8.;
        let latch = [[0.74, 4.33], [0.95, 4.33]];
        rib(s, angle, &latch, 0.12, 0.05, ORANGE);
    }
}

/// Height of the plate that the engines of the booster push against, and of its hem.
const THRUST: f64 = -14.8;
const SKIRT: f64 = -15.5;
/// Half the angle that the housing of a leg takes out of the skirt.
const GATE: f64 = 0.31;

/// The housing on the skirt of the booster that a leg folds into, foot and all.
fn sheath(s: &mut Shape, foot: DVec3) {
    let at = dvec3(foot.x, 0., foot.z);
    let since = s.corners.len();
    let wall = [
        [SKIRT, 1.09],
        [-14.7, 1.09],
        [-14.3, 1.02],
        [-13.7, 0.86],
        [-12.4, 0.5],
        [-11.9, 0.34],
        [-11.6, 0.16],
        [-11.52, 1e-3],
    ];
    spin(s, 32, at, DVec3::Y, &wall[..4], BLACK);
    spin(s, 32, at, DVec3::Y, &wall[3..], WHITE);
    let band = [
        [-13.76, 0.87],
        [-13.74, 0.9],
        [-13.66, 0.88],
        [-13.64, 0.84],
    ];
    spin(s, 32, at, DVec3::Y, &band, STEEL);
    // It leans on the tank above.
    let inward = (-at.normalize() * 0.17).as_vec3();
    for c in &mut s.corners[since..] {
        let up = (c.position[1] + 14.3).max(0.);
        c.position[0] += inward.x * up;
        c.position[2] += inward.z * up;
    }
    let hem = [
        [SKIRT, 1.06],
        [SKIRT, 1.12],
        [SKIRT + 0.1, 1.12],
        [SKIRT + 0.1, 1.09],
    ];
    spin(s, 32, at, DVec3::Y, &hem, DARK);
    // Its inside, and the plate that the strut goes through.
    let inside = [[THRUST + 0.03, 1.06], [SKIRT, 1.06]];
    spin(s, 32, at, DVec3::Y, &inside, DARK);
    let top = [[THRUST + 0.03, 1e-3], [THRUST + 0.03, 1.06]];
    spin(s, 32, at, DVec3::Y, &top, DARK);
}
/// The leg itself with its broad foot.
fn stamp(s: &mut Shape, foot: DVec3, radius: f64) {
    spin(
        s,
        24,
        foot,
        DVec3::Y,
        &[
            [0.2, 0.36],
            [0.62, 0.34],
            [0.68, 0.24],
            [1.25, 0.24],
            [1.25, 0.3],
            [2.4, 0.3],
            [2.4, 1e-3],
        ],
        STEEL,
    );
    spin(
        s,
        32,
        foot,
        DVec3::Y,
        &[
            [0., 1e-3],
            [0., radius * 0.94],
            [0.06, radius],
            [0.12, radius],
            [0.2, radius * 0.9],
            [0.3, 0.34],
        ],
        DARK,
    );
}
fn tail(s: &mut Shape) {
    let high = -13.7;
    // Whole above the plate, and in four pieces between the legs below it.
    spin(
        s,
        WIDE,
        DVec3::ZERO,
        DVec3::Y,
        &[
            [THRUST, 3.26],
            [high - 0.25, 3.16],
            [high - 0.05, 3.16],
            [high, GIRTH],
        ],
        BLACK,
    );
    for i in 0..4 {
        let middle = TAU * f64::from(i) / 4.;
        let arc = [middle - PI / 4. + GATE, middle + PI / 4. - GATE];
        for (profile, paint) in [
            ([[SKIRT, 3.31], [THRUST + 0.06, 3.27]], BLACK),
            ([[THRUST, 3.2], [SKIRT, 3.24]], DARK),
            ([[SKIRT, 3.24], [SKIRT, 3.31]], STEEL),
        ] {
            sweep(s, arc, 8, DVec3::ZERO, DVec3::Y, &profile, paint);
        }
    }
    // The plate that carries the engines, with webs between them and a boot around each.
    spin(
        s,
        WIDE,
        DVec3::ZERO,
        DVec3::Y,
        &[[THRUST, 1e-3], [THRUST, 3.26]],
        DARK,
    );
    for i in 0..6 {
        let way = TAU * f64::from(i) / 6.;
        s.block(
            out(way) * 1.75 + DVec3::Y * (THRUST - 0.2),
            dvec3(0.04, 0.21, 1.05),
            0.015,
            DQuat::from_rotation_y(way),
            STEEL,
        );
    }
    let boot = [[-0.3, 0.3], [-0.12, 0.46], [0., 0.5]];
    let middles = (0..6)
        .map(|k| out(TAU * (f64::from(k) + 0.5) / 6.) * 2.1)
        .chain([DVec3::ZERO]);
    for at in middles {
        spin(s, 20, at + DVec3::Y * THRUST, DVec3::Y, &boot, BLACK);
    }
    for i in 0..4 {
        // Small fins that keep it straight in the air.
        let a = TAU * f64::from(i) / 4.;
        let (out, across) = (out(a), out(a + PI / 2.) * 0.06);
        let edge = [
            out * 3.1 + DVec3::Y * high,
            out * 3.1 + DVec3::Y * SKIRT,
            out * 4.5 + DVec3::Y * (SKIRT - 0.2),
            out * 4.5 + DVec3::Y * (SKIRT + 0.7),
        ];
        let near: Vec<DVec3> = edge.iter().map(|p| *p - across).collect();
        let mut far: Vec<DVec3> = edge.iter().map(|p| *p + across).collect();
        far.reverse();
        s.plate(&near, WHITE);
        s.plate(&far, WHITE);
        for (from, to, paint) in [(1, 2, DARK), (2, 3, ORANGE), (3, 0, PANEL)] {
            s.plate(
                &[
                    edge[from] - across,
                    edge[from] + across,
                    edge[to] + across,
                    edge[to] - across,
                ],
                paint,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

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

    /// Every edge of a closed skin is shared by two triangles that run along it in
    /// opposite ways.
    #[test]
    fn the_roof_has_no_holes() {
        let mut s = Shape::default();
        roof(&mut s);
        let place = |i: u32| {
            s.corners[i as usize]
                .position
                .map(|v| (v * 1e4).round() as i64)
        };
        let mut edges = BTreeMap::new();
        for t in s.triangles.as_chunks::<3>().0 {
            for (a, b) in [(0, 1), (1, 2), (2, 0)] {
                let (a, b) = (place(t[a]), place(t[b]));
                *edges.entry((a.min(b), a.max(b))).or_insert(0) += if a < b { 1 } else { -1 };
            }
            let [a, b, c] = t.map(|i| Vec3::from(s.corners[i as usize].position));
            let normal = Vec3::from(s.corners[t[0] as usize].normal);
            assert!((b - a).cross(c - a).dot(normal) > 0., "seen from inside");
        }
        assert!(edges.values().all(|n| *n == 0));
    }

    /// In flight the feet are in their housings, above the mouths of the engines.
    #[test]
    fn the_legs_of_the_booster_fold_out_of_the_fire() {
        let d = Design::on_booster();
        let all = pieces(&d);
        let mut ship = Ship::new(d.into());
        for leg in &mut ship.legs {
            leg.out = 0.;
        }
        let feet: Vec<_> = places(&all, &ship)
            .filter(|(i, ..)| {
                matches!(all[*i].moves, Moves::Foot(_))
                    && ship.design.parts[all[*i].part].name == "foot"
            })
            .collect();
        assert_eq!(feet.len(), 4);
        for (i, at, turn) in feet {
            let middle = ship.design.parts[all[i].part].at;
            for c in &all[i].shape.corners {
                let p = at + turn * Vec3::from(c.position).as_dvec3();
                let beside = dvec3(p.x - middle.x, 0., p.z - middle.z).length();
                assert!((SKIRT..-12.22).contains(&p.y) && beside < 1.06, "{p}");
            }
        }
    }

    /// Each side of a triangle that one sees is its outside.
    #[test]
    fn all_faces_look_the_way_that_they_are_lit() {
        for d in [Design::lander(), Design::on_booster()] {
            for p in pieces(&d) {
                for t in p.shape.triangles.as_chunks::<3>().0 {
                    let [a, b, c] = t.map(|i| Vec3::from(p.shape.corners[i as usize].position));
                    let face = (b - a).cross(c - a);
                    for i in t {
                        let normal = Vec3::from(p.shape.corners[*i as usize].normal);
                        assert!(
                            normal.is_normalized() && face.dot(normal) > -1e-3 * face.length(),
                            "{} at {a}",
                            d.parts[p.part].name
                        );
                    }
                }
            }
        }
    }

    /// Raising `motor.engine.skirt` switches the placed bell to a glowing red-orange shape.
    #[test]
    fn hot_skirt_switches_bell_to_glowing_shape() {
        let d = Design::lander();
        let all = pieces(&d);
        let mut ship = Ship::new(d.into());
        for set in [Set::Main, Set::Landing, Set::Jets] {
            let motor_idx = ship
                .motors
                .iter()
                .position(|m| m.set == set)
                .expect("lander has motor");
            let part = ship.motors[motor_idx].part;
            let bell_shape = |ship: &Ship| -> usize {
                let mut found = places(&all, ship)
                    .filter(|(i, ..)| all[*i].part == part && all[*i].glow.is_some())
                    .map(|(i, ..)| i);
                let shape = found.next().expect("placed bell shape");
                assert!(found.next().is_none(), "expected one active bell band");
                shape
            };

            ship.motors[motor_idx].engine.skirt = 300.;
            let cool = bell_shape(&ship);
            assert!(
                all[cool].shape.corners.iter().all(|c| c.glow == 0.),
                "cool {set:?} bell should not glow"
            );

            ship.motors[motor_idx].engine.skirt = 1500.;
            let hot = bell_shape(&ship);
            assert_ne!(hot, cool, "{set:?} bell shape did not switch at 1500 K");
            let glowing: Vec<_> = all[hot]
                .shape
                .corners
                .iter()
                .filter(|c| c.glow > 0.)
                .collect();
            assert!(
                !glowing.is_empty(),
                "{set:?} hot bell has no glowing vertices"
            );
            assert!(
                glowing.iter().all(|c| c.colour[0] > c.colour[2]),
                "{set:?} hot bell should glow warm red-orange"
            );

            ship.motors[motor_idx].engine.skirt = 1900.;
            let hottest = bell_shape(&ship);
            assert_ne!(hottest, hot, "{set:?} bell shape did not advance at 1900 K");
            let peak_hot = glowing.iter().map(|c| c.glow).fold(0.0_f32, f32::max);
            let peak_hottest = all[hottest]
                .shape
                .corners
                .iter()
                .map(|c| c.glow)
                .fold(0.0_f32, f32::max);
            assert!(peak_hottest > peak_hot, "{peak_hottest} <= {peak_hot}");
        }
    }

    /// Every non-lid ship shape has finite vertices, non-degenerate triangles, and
    /// consistent outward winding so `oxel_coat::Surface::new` works cleanly on every part.
    #[test]
    fn every_ship_shape_is_clean_for_coat() {
        // Fairing corners taper monotonically from collar to chest and are round above chest.
        let mut prev_corner = cover(COLLAR, PI / 4.);
        for i in 1..=20 {
            let y = COLLAR + (CHEST - COLLAR) * f64::from(i) / 20.;
            let corner = cover(y, PI / 4.);
            assert!(
                corner <= prev_corner + 1e-12,
                "fairing corner bulges at y={y}: {corner} > {prev_corner}"
            );
            prev_corner = corner;
        }
        assert!(
            (cover(CHEST, 0.) - cover(CHEST, PI / 4.)).abs() < 1e-12,
            "fairing should be circular at chest"
        );

        for (d, max_drawn) in [(Design::lander(), 45_000), (Design::on_booster(), 70_000)] {
            let all = pieces(&d);
            let ship = Ship::new(d.clone().into());
            let drawn_tris: usize = places(&all, &ship)
                .map(|(i, ..)| all[i].shape.triangles.len() / 3)
                .sum();
            let static_tris: usize = all.iter().map(|p| p.shape.triangles.len() / 3).sum();
            println!(
                "{}: {drawn_tris} drawn triangles ({static_tris} static across {} shapes)",
                d.name,
                all.len()
            );
            for (idx, p) in all.iter().enumerate() {
                if p.shape.lid {
                    continue;
                }
                assert!(
                    p.shape.triangles.len().is_multiple_of(3) && !p.shape.triangles.is_empty(),
                    "{} piece {idx} ({}) bad index count",
                    d.name,
                    d.parts[p.part].name
                );
                for c in &p.shape.corners {
                    assert!(
                        c.position.iter().all(|v| v.is_finite())
                            && c.normal.iter().all(|v| v.is_finite())
                            && Vec3::from(c.normal).is_normalized(),
                        "{} piece {idx} ({}) non-finite or unnormalized corner",
                        d.name,
                        d.parts[p.part].name
                    );
                }
                for t in p.shape.triangles.as_chunks::<3>().0 {
                    let [a, b, c] = t.map(|i| Vec3::from(p.shape.corners[i as usize].position));
                    let face = (b - a).cross(c - a);
                    let area = 0.5 * face.length();
                    assert!(
                        area > 1e-9,
                        "{} piece {idx} ({}) degenerate triangle area {area:e} at {a}",
                        d.name,
                        d.parts[p.part].name
                    );
                    for i in t {
                        let normal = Vec3::from(p.shape.corners[*i as usize].normal);
                        assert!(
                            face.dot(normal) > 0.,
                            "{} piece {idx} ({}) inverted winding at {a}",
                            d.name,
                            d.parts[p.part].name
                        );
                    }
                }
            }
            assert!(
                drawn_tris < max_drawn,
                "{} draws {drawn_tris} triangles (>= {max_drawn})",
                d.name
            );
        }
    }
}
