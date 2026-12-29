//! The open boat. The hull carries the thwarts and rowlocks. The oars, engine
//! and screw move about them, all in the same axes as the simulation.
use super::{
    BOTTOM, COWL, Paint, Part, RUBBER, STEEL, Shape, WHITE, engine, lid, mirror, propeller, wheel,
};
use crate::{
    Boat,
    skiff::Skiff,
    vessel::{Drive, Well},
};
use glam::{DQuat, DVec3, dvec3};
use std::f64::consts::TAU;

const TEAL: Paint = Paint([0.018, 0.19, 0.21], 0.33, 0.);
const LINER: Paint = Paint([0.55, 0.63, 0.59], 0.57, 0.);
const ASH: Paint = Paint([0.66, 0.38, 0.13], 0.43, 0.);
const OAK: Paint = Paint([0.33, 0.125, 0.035], 0.46, 0.);
fn hull(skiff: &Skiff) -> Shape {
    let mut s = Shape::default();
    let d = &skiff.design;
    let lines = d.lines;
    // Follow the chine as the floor rises towards the stem. Split the topsides
    // at the two edges of the painted stripe so it stays crisp around the bow.
    let section = |z| {
        let p = lines.section(z);
        let point = |[x, y]: [f64; 2]| dvec3(x, y, z);
        let (k, c, g) = (point(p.side[0]), point(p.side[1]), point(p.side[2]));
        let y = d.floor.max(c.y + 0.015);
        let foot = c.lerp(g, (y - c.y) / (g.y - c.y));
        let inside = |v: DVec3| v - DVec3::X * 0.029_f64.min(v.x * 0.5);
        [
            k,
            c,
            c.lerp(g, 0.76),
            c.lerp(g, 0.85),
            g,
            inside(g),
            inside(foot),
            dvec3(0., y, z),
        ]
    };
    let wall =
        |p: &[DVec3; 8], y: f64| p[6].lerp(p[5], ((y - p[6].y) / (p[5].y - p[6].y)).clamp(0., 1.));
    let stations: Vec<_> = (0..=48)
        .map(|i| section(lines.length * f64::from(i) / 48.))
        .collect();
    for side in [-1., 1.] {
        let colours = [BOTTOM, TEAL, WHITE, TEAL, OAK, LINER, LINER];
        for (i, paint) in colours.into_iter().enumerate() {
            let rows: Vec<_> = stations
                .iter()
                .map(|p| {
                    let mut pair = [p[i], p[i + 1]].map(|q| mirror(q, side));
                    if side < 0. {
                        pair.reverse();
                    }
                    pair.to_vec()
                })
                .collect();
            s.skin(&rows, false, |_| paint);
        }
        let rail: Vec<_> = stations.iter().map(|p| mirror(p[4], side)).collect();
        s.tube(&rail, 0.021, OAK);
        // Non-slip ribs moulded into the floor.
        for t in [0.22, 0.52, 0.82] {
            let path: Vec<_> = stations
                .iter()
                .map(|p| mirror(p[6].lerp(p[7], t), side))
                .collect();
            s.tube(&path, 0.008, LINER);
        }
        let lock = mirror(d.oars.lock, side);
        let cap = mirror(section(lock.z)[4], side);
        s.tube(&[cap - DVec3::Y * 0.042, lock], 0.017, STEEL);
        for &[z, y] in &d.seats {
            let p = section(z);
            if y > p[6].y {
                s.tube(&[mirror(p[6], side), mirror(wall(&p, y), side)], 0.024, OAK);
            }
        }
    }
    for z in [0., lines.length] {
        let [k, c, _, _, g, inner, foot, _] = section(z);
        let other = |v| mirror(v, -1.);
        let mut outside = [k, other(c), other(g), g, c];
        let mut inside = [other(foot), foot, inner, other(inner)]
            .map(|p| p + DVec3::Z * if z > 0. { -0.003 } else { 0.003 });
        if z > 0. {
            outside.reverse();
            inside.reverse();
        }
        s.plate(&outside, TEAL);
        s.plate(&inside, LINER);
        s.tube(&[other(g), g], 0.021, OAK);
    }
    for &[z, y] in &d.seats {
        // Two boards, each trimmed to the width where it meets the side.
        for offset in [-0.063, 0.063] {
            let p = section(z + offset);
            let width = wall(&p, y).x;
            s.block(
                dvec3(0., y - 0.018, z + offset),
                dvec3(width, 0.018, 0.06),
                0.005,
                DQuat::IDENTITY,
                ASH,
            );
        }
    }
    s
}

/// Width fractions for heeled wedges so the water stays tucked in the low
/// chine instead of carpeting the dry floor when the hull leans.
const WEDGES: [f64; 8] = [0.72, 0.50, 0.34, 0.22, 0.12, 0.10, 0.06, 0.03];

/// Inner half-width of the well at local longitudinal coordinate `z` (from the well's middle).
fn well_inner(skiff: &Skiff, well: &Well, z: f64) -> f64 {
    let long = (well.front - well.back) * 0.5;
    let section = skiff.design.lines.section(well.back + long + z);
    let [chine, y] = section.side[1];
    let keel = section.side[0][1];
    // Even at the lowest water level the patch must stay inside the hull.
    let fraction = ((well.floor - keel) / (y - keel).max(1e-6)).clamp(0., 1.);
    well.half.min(chine * 0.94 * fraction)
}

/// Safe half-width over the wide mid/aft cockpit where heeled wedges sit.
fn wedge_limit(skiff: &Skiff, well: &Well) -> f64 {
    let long = (well.front - well.back) * 0.5;
    let max_inner = (0..=32)
        .map(|i| well_inner(skiff, well, long * (f64::from(i) / 16. - 1.)))
        .fold(0., f64::max);
    0.85 * max_inner
}

/// The wet footprint of the well, narrowed where the bow closes in.
fn water(skiff: &Skiff, well: &Well) -> Shape {
    let mut s = Shape::default();
    let long = (well.front - well.back) * 0.5;
    let rows: Vec<_> = (0..=32)
        .map(|i| {
            let z = long * (f64::from(i) / 16. - 1.);
            let half = well_inner(skiff, well, z);
            vec![dvec3(half, 0., z), dvec3(-half, 0., z)]
        })
        .take_while(|row| row[0].x > 0.)
        .collect();
    s.skin(&rows, false, |_| Paint([0.05, 0.18, 0.22], 0.08, 0.12));
    s
}

/// A narrower strip of water along the wide aft/mid part of the well, placed in
/// the low chine corner at true level when heel dries the high side of the floor.
fn wedge(skiff: &Skiff, well: &Well, share: f64) -> Shape {
    let mut s = Shape::default();
    let limit = wedge_limit(skiff, well);
    let half = share * limit;
    let long = (well.front - well.back) * 0.5;
    let rows: Vec<_> = (0..=32)
        .filter_map(|i| {
            let z = long * (f64::from(i) / 16. - 1.);
            (well_inner(skiff, well, z) >= limit)
                .then(|| vec![dvec3(half, 0., z), dvec3(-half, 0., z)])
        })
        .collect();
    s.skin(&rows, false, |_| Paint([0.05, 0.18, 0.22], 0.08, 0.12));
    s
}

fn outboard(drive: &Drive) -> Shape {
    let mut s = engine(drive);
    // The tiller turns and tilts with the cowling. A rubber twist grip on its end.
    let base = dvec3(0., 0.64 - drive.pivot.y, -0.04 - 0.21 * drive.size);
    let grip = base + dvec3(0.17, 0.06, 0.65);
    s.tube(&[base, base + dvec3(0.17, 0.06, 0.18), grip], 0.022, COWL);
    let handle = [[-0.14, 0.028], [-0.01, 0.028], [0., 0.]];
    s.turned(grip, DVec3::Z, &handle, RUBBER);
    s
}

fn oar(skiff: &Skiff) -> Shape {
    let mut s = Shape::default();
    let o = &skiff.design.oars;
    let [length, width] = o.blade;
    let neck = o.outboard - length;
    let hand = -o.inboard;
    let shaft = [
        [hand - 0.075, 0.],
        [hand - 0.07, 0.016],
        [hand + 0.07, 0.016],
        [hand + 0.1, 0.023],
        [0., 0.024],
        [neck, 0.017],
    ];
    s.turned(DVec3::ZERO, DVec3::X, &shaft, ASH);
    let collar = [
        [-0.06, 0.025],
        [-0.05, 0.041],
        [-0.04, 0.027],
        [0.06, 0.027],
    ];
    s.turned(DVec3::ZERO, DVec3::X, &collar, RUBBER);
    wheel(&mut s, DVec3::ZERO, DVec3::X, 0.034, 0.007, STEEL);
    // The narrow spine runs into a flattened spoon with a painted tip.
    let profile = [
        (0., 0.017, 0.017),
        (0.26, 0.36 * width, 0.013),
        (0.74, 0.5 * width, 0.009),
        (0.8, 0.5 * width, 0.008),
        (0.97, 0.48 * width, 0.006),
        (1., 0.38 * width, 0.005),
    ];
    let rows = profile.map(|(t, wide, thick)| {
        (0..16)
            .map(|i| {
                let (a, b) = (TAU * f64::from(i) / 16.).sin_cos();
                dvec3(neck + t * length, wide * b, thick * a)
            })
            .collect::<Vec<_>>()
    });
    s.skin(&rows, true, |p| {
        if p.x > neck + 0.77 * length {
            TEAL
        } else {
            ASH
        }
    });
    s.plate(&rows[rows.len() - 1], TEAL);
    s
}

pub fn shapes(boat: &Boat) -> Vec<Shape> {
    let skiff = boat.skiff().expect("a skiff has a design");
    let drive = &boat.vessel.drives[0];
    let well = &skiff.pool(boat.vessel.wells[0]);
    let mut all = vec![
        hull(skiff),
        outboard(drive),
        propeller(&drive.prop),
        lid(&skiff.design.lines),
        oar(skiff),
        water(skiff, well),
    ];
    all.extend(WEDGES.into_iter().map(|share| wedge(skiff, well, share)));
    all
}

/// Articulation for the meshes in [`shapes`]. All positions include the current
/// centre of mass, which moves as the person changes seats or water comes aboard.
pub fn parts(boat: &Boat) -> Vec<Part> {
    let [shell, motor, screw, cover, oar, surface] = std::array::from_fn(|i| i);
    let pose = boat.pose();
    let skiff = boat.skiff().expect("a skiff has a design");
    let mut parts = Vec::with_capacity(7);
    let mut put = |shape, at, turn| {
        parts.push(Part {
            shape,
            at: pose.place(at),
            turn: pose.turn * turn,
        })
    };
    put(shell, DVec3::ZERO, DQuat::IDENTITY);
    let leg = pose.legs[0].expect("the skiff has one outboard");
    let lean = boat.vessel.drives[0].lean(leg.steer);
    put(motor, leg.pivot, lean);
    put(
        screw,
        leg.pivot + lean * (leg.hub - leg.pivot),
        lean * DQuat::from_rotation_z(leg.shaft % TAU),
    );
    let well = &skiff.pool(boat.vessel.wells[0]);
    let up = pose.turn.inverse() * DVec3::Y;
    if up.y > 0. {
        put(cover, DVec3::ZERO, DQuat::IDENTITY);
        if well.volume > 0. {
            let long = (well.front - well.back) * 0.5;
            let beam = 2. * well.half;
            let height = well.rim - well.floor;
            let area = well.volume / (2. * long);
            let deep = area / beam;
            let tan = up.x.abs() / up.y.max(1e-6);
            if tan * well.half <= deep && deep + tan * well.half <= height {
                // Full floor wet: level patch stays inside floor and rim.
                let y = (well.floor + deep).min(well.rim);
                let slope_z = up.z.abs() * long / up.y;
                let room = (y - well.floor).min(well.rim - y) - tan * well.half;
                let pitch = (room.max(0.) / slope_z.max(1e-9)).min(1.);
                let normal = DVec3::new(up.x, up.y, up.z * pitch).normalize();
                put(
                    surface,
                    dvec3(0., y, well.back + long),
                    DQuat::from_rotation_arc(DVec3::Y, normal),
                );
            } else {
                // High side of the floor is dry: keep the pool as a true level
                // wedge in the low chine so dry floor boards never turn teal.
                let side = if up.x >= 0. { -1. } else { 1. };
                let (x0, y0, x1, y1) = if 2. * area * tan <= height * height {
                    let w = (2. * area / tan).sqrt().min(beam);
                    let d = (w * tan).min(height);
                    (
                        side * (well.half - w),
                        well.floor,
                        side * well.half,
                        well.floor + d,
                    )
                } else {
                    let top = (area / height - 0.5 * height / tan).clamp(0., beam);
                    let bot = (top + height / tan).min(beam);
                    (
                        side * (well.half - bot),
                        well.floor,
                        side * (well.half - top),
                        well.rim,
                    )
                };
                let span = (x1 - x0).hypot(y1 - y0);
                let inner = wedge_limit(skiff, well);
                let wedge_beam = 2. * inner;
                if let Some(i) = WEDGES
                    .iter()
                    .position(|&share| share * wedge_beam <= span * 0.96)
                {
                    let normal = DVec3::new(up.x, up.y, 0.).normalize();
                    let half_w = WEDGES[i] * inner;
                    let half_x = half_w * normal.y;
                    let half_y = half_w * normal.x.abs();
                    let x_mid = (0.5 * (x0 + x1)).clamp(-inner + half_x, inner - half_x);
                    let y_mid = (0.5 * (y0 + y1)).max(well.floor + half_y + 0.002);
                    if y_mid + half_y <= well.rim {
                        put(
                            surface + 1 + i,
                            dvec3(x_mid, y_mid, well.back + long),
                            DQuat::from_rotation_arc(DVec3::Y, normal),
                        );
                    }
                }
            }
        }
    }

    for side in [-1., 1.] {
        let (lock, turn) = skiff.oar(side);
        put(oar, lock, turn);
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxel_ground::Location;

    #[test]
    fn seated_skiff_has_sound_meshes_and_both_oars_on_their_pins() {
        let mut boat = crate::skiff::Design::example().launch(Location::ZERO, 0.);
        let meshes = shapes(&boat);
        let dry = parts(&boat);
        boat.vessel.wells[0].volume = 0.08;
        let placed = parts(&boat);
        assert_eq!(placed.len(), dry.len() + 1);
        assert!(
            placed
                .iter()
                .all(|p| p.turn.is_normalized() && p.shape < meshes.len())
        );
        assert!((0..6).all(|i| placed.iter().any(|p| p.shape == i)));
        let skiff = boat.skiff().expect("example");
        let pose = boat.pose();
        for side in [-1., 1.] {
            let (lock, turn) = skiff.oar(side);
            assert!(
                placed
                    .iter()
                    .any(|p| p.at == pose.place(lock) && p.turn == pose.turn * turn)
            );
        }
        boat.vessel.body.turn = DQuat::from_rotation_z(TAU * 0.5);
        let capsized = parts(&boat);
        assert!(capsized.iter().all(|p| !meshes[p.shape].lid));
        assert_eq!(capsized.len() + 2, placed.len());
    }

    /// Ray-triangle intersection returning (t, colour) in hull-local coordinates.
    fn hit_colour(
        origin: DVec3,
        dir: DVec3,
        meshes: &[Shape],
        placed: &[Part],
        boat: &Boat,
    ) -> Option<[f32; 3]> {
        let pose = boat.pose();
        let inv = pose.turn.inverse();
        let hull_origin = pose.place(DVec3::ZERO);
        let mut best: Option<(f64, [f32; 3])> = None;
        for part in placed {
            let mesh = &meshes[part.shape];
            if mesh.lid {
                continue;
            }
            let at = inv * DVec3::from(part.at.relative_to(hull_origin));
            let turn = inv * part.turn;
            for tri in mesh.triangles.as_chunks::<3>().0 {
                let v = [0, 1, 2].map(|k| {
                    let c = mesh.corners[tri[k] as usize].position;
                    at + turn * DVec3::new(f64::from(c[0]), f64::from(c[1]), f64::from(c[2]))
                });
                let e1 = v[1] - v[0];
                let e2 = v[2] - v[0];
                let p = dir.cross(e2);
                let det = e1.dot(p);
                if det <= 1e-12 {
                    continue;
                }
                let tvec = origin - v[0];
                let u = tvec.dot(p) / det;
                if !(0. ..=1.).contains(&u) {
                    continue;
                }
                let q = tvec.cross(e1);
                let w = dir.dot(q) / det;
                if w < 0. || u + w > 1. {
                    continue;
                }
                let t = e2.dot(q) / det;
                if t > 1e-6 && best.is_none_or(|(b, _)| t < b) {
                    best = Some((t, mesh.corners[tri[0] as usize].colour));
                }
            }
        }
        best.map(|(_, c)| c)
    }

    /// Sweeping heel from 0 to 180 degrees in steps of 5 degrees must keep the
    /// dry interior floor boards in liner colour: never outer hull paint and
    /// never a flattened turquoise water sheet over dry boards.
    #[test]
    fn interior_floor_keeps_liner_colour_from_zero_to_180_degrees() {
        let mut boat = crate::skiff::Design::example().launch(Location::ZERO, 0.);
        let meshes = shapes(&boat);
        let skiff = boat.skiff().expect("example").clone();
        let well = boat.vessel.wells[0];
        let floor_y = skiff.design.floor;
        let z = 0.5 * (well.back + well.front) - 0.15;
        let section = skiff.design.lines.section(z);
        let [chine_x, chine_y] = section.side[1];
        let [gun_x, gun_y] = section.side[2];
        let inner_x_at = |y: f64| {
            let t = ((y - chine_y) / (gun_y - chine_y)).clamp(0., 1.);
            chine_x + (gun_x - chine_x) * t - 0.025
        };

        for &volume in &[0., 0.015, 0.103] {
            boat.vessel.wells[0].volume = volume;
            for deg in (0..=180).step_by(5) {
                for sign in [1., -1.] {
                    let heel = sign * f64::from(deg).to_radians();
                    boat.vessel.body.turn = DQuat::from_rotation_z(heel);
                    let placed = parts(&boat);
                    if volume > 0. && deg < 90 {
                        assert!(
                            placed.iter().any(|p| p.shape >= 5),
                            "pool vanished at {deg}° with {volume} m³"
                        );
                    }
                    let pose = boat.pose();
                    let inv = pose.turn.inverse();
                    let hull_origin = pose.place(DVec3::ZERO);

                    // Every placed water vertex must remain inside the inner hull wall.
                    for part in placed.iter().filter(|p| p.shape >= 5) {
                        let mesh = &meshes[part.shape];
                        let at = inv * DVec3::from(part.at.relative_to(hull_origin));
                        let turn = inv * part.turn;
                        for c in &mesh.corners {
                            let v = at
                                + turn
                                    * DVec3::new(
                                        f64::from(c.position[0]),
                                        f64::from(c.position[1]),
                                        f64::from(c.position[2]),
                                    );
                            let sec = skiff.design.lines.section(v.z);
                            let wall_x = {
                                let t = ((v.y - sec.side[1][1])
                                    / (sec.side[2][1] - sec.side[1][1]))
                                    .clamp(0., 1.);
                                sec.side[1][0] + (sec.side[2][0] - sec.side[1][0]) * t
                            };
                            assert!(
                                v.x.abs() <= wall_x + 1e-4,
                                "water pokes outside hull at {deg}° ({volume} m³): {v:?} vs {wall_x}"
                            );
                            assert!(
                                v.y >= well.floor - 1e-3 && v.y <= well.rim + 1e-3,
                                "water outside well vertical bounds at {deg}°: {v:?}"
                            );
                        }
                    }

                    // Cast rays from inside the cockpit onto dry floor points.
                    let up = pose.turn.inverse() * DVec3::Y;
                    let high_side = if up.x >= 0. { 1. } else { -1. };
                    let probe_xs: &[f64] = if volume == 0. || deg >= 90 {
                        &[-0.25, 0., 0.25]
                    } else if volume <= 0.02 && deg >= 20 {
                        // Small pool tucked in low chine: centre and high side are dry.
                        &[0., high_side * 0.25]
                    } else if deg >= 40 {
                        &[high_side * 0.28]
                    } else {
                        &[]
                    };
                    for &x in probe_xs {
                        assert!(x.abs() < inner_x_at(floor_y));
                        let hit = hit_colour(
                            dvec3(x, floor_y + 0.35, z),
                            DVec3::NEG_Y,
                            &meshes,
                            &placed,
                            &boat,
                        )
                        .expect("ray hits interior floor");
                        assert_eq!(
                            hit, LINER.0,
                            "floor colour changed at heel={sign}*{deg}° vol={volume} x={x}: got {hit:?}"
                        );
                    }
                }
            }
        }
    }
}
