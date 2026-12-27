//! The open boat. The hull carries the thwarts and rowlocks. The oars, engine
//! and person move about them, all in the same axes as the simulation.
use super::{
    BOTTOM, COWL, Paint, Part, RUBBER, STEEL, Shape, WHITE, engine, lid, mirror, propeller, wheel,
};
use crate::{
    Boat,
    skiff::Skiff,
    vessel::{Drive, Well},
};
use glam::{DQuat, DVec3, dvec2, dvec3};
use std::f64::consts::TAU;

const TEAL: Paint = Paint([0.018, 0.19, 0.21], 0.33, 0.);
const LINER: Paint = Paint([0.55, 0.63, 0.59], 0.57, 0.);
const ASH: Paint = Paint([0.66, 0.38, 0.13], 0.43, 0.);
const OAK: Paint = Paint([0.33, 0.125, 0.035], 0.46, 0.);
const ORANGE: Paint = Paint([0.96, 0.19, 0.015], 0.62, 0.);
const NAVY: Paint = Paint([0.024, 0.049, 0.093], 0.83, 0.);
const SKIN: Paint = Paint([0.48, 0.22, 0.105], 0.75, 0.);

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

/// The wet footprint of the well, narrowed where the bow closes in.
fn water(skiff: &Skiff, well: &Well) -> Shape {
    let mut s = Shape::default();
    let long = (well.front - well.back) * 0.5;
    let rows: Vec<_> = (0..=32)
        .map(|i| {
            let z = long * (f64::from(i) / 16. - 1.);
            let section = skiff.design.lines.section(well.back + long + z);
            let [chine, y] = section.side[1];
            let keel = section.side[0][1];
            // Even at the lowest water level the patch must stay inside the hull.
            let fraction = ((well.floor - keel) / (y - keel).max(1e-6)).clamp(0., 1.);
            let half = well.half.min(chine * 0.96 * fraction);
            vec![dvec3(half, 0., z), dvec3(-half, 0., z)]
        })
        .take_while(|row| row[0].x > 0.)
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

fn rower() -> Shape {
    let mut s = Shape::default();
    let section = |[y, x, z]: [f64; 3]| (DVec3::Y * y, dvec2(x, z), 2.6);
    let hips = [[-0.075, 0.13, 0.09], [0., 0.17, 0.12], [0.18, 0.15, 0.11]];
    s.stack(&hips.map(section), |_| NAVY);
    // Flotation vest with a waist belt, reflective shoulder patches and zip.
    let vest = [
        [0.12, 0.17, 0.135],
        [0.15, 0.18, 0.14],
        [0.19, 0.18, 0.14],
        [0.20, 0.18, 0.14],
        [0.39, 0.206, 0.145],
        [0.485, 0.205, 0.125],
        [0.535, 0.115, 0.078],
    ];
    s.stack(&vest.map(section), |p| {
        if (0.145..0.2).contains(&p.y) {
            NAVY
        } else {
            ORANGE
        }
    });
    for x in [-0.1, 0.1] {
        s.block(
            dvec3(x, 0.46, 0.),
            dvec3(0.03, 0.023, 0.131),
            0.009,
            DQuat::IDENTITY,
            WHITE,
        );
    }
    let zip = [(0.12, -0.14), (0.4, -0.145), (0.52, -0.092)];
    s.tube(&zip.map(|(y, z)| dvec3(0., y, z)), 0.008, NAVY);
    // Neck and head, with a peaked cap facing the transom.
    s.tube(&[DVec3::Y * 0.5, DVec3::Y * 0.62], 0.064, SKIN);
    let head = [
        [0.555, 0.052, 0.072],
        [0.59, 0.079, 0.094],
        [0.69, 0.093, 0.106],
        [0.76, 0.08, 0.09],
    ];
    s.stack(&head.map(section), |p| if p.z > 0.045 { OAK } else { SKIN });
    s.block(
        dvec3(0., 0.689, -0.081),
        dvec3(0.089, 0.022, 0.029),
        0.015,
        DQuat::IDENTITY,
        super::GLASS,
    );
    let cap = [
        [0.729, 0.1, 0.114],
        [0.78, 0.095, 0.102],
        [0.818, 0.044, 0.05],
    ];
    s.stack(&cap.map(section), |_| NAVY);
    s.block(
        dvec3(0., 0.734, -0.119),
        dvec3(0.088, 0.007, 0.063),
        0.006,
        DQuat::IDENTITY,
        NAVY,
    );
    s
}

const ARM: f64 = 0.36;
const LEG: f64 = 0.445;

fn limb(length: f64, radius: f64, colour: Paint) -> Shape {
    let mut s = Shape::default();
    let bone = [
        [-radius, 0.],
        [-0.7 * radius, 0.72 * radius],
        [0., radius],
        [0.8 * length, 0.86 * radius],
        [length, 0.75 * radius],
        [length + radius * 0.6, 0.],
    ];
    s.turned(DVec3::ZERO, DVec3::Y, &bone, colour);
    s
}

/// Meshes shared between frames and between the two sides of the boat.
pub fn shapes(boat: &Boat) -> Vec<Shape> {
    let skiff = boat.skiff().expect("a skiff has a design");
    let drive = &boat.vessel.drives[0];
    let mut boot = Shape::default();
    boot.block(
        dvec3(0., -0.024, -0.054),
        dvec3(0.057, 0.051, 0.127),
        0.028,
        DQuat::IDENTITY,
        RUBBER,
    );
    let mut forearm = limb(ARM, 0.047, SKIN);
    forearm.block(
        DVec3::Y * ARM,
        dvec3(0.04, 0.055, 0.038),
        0.027,
        DQuat::IDENTITY,
        SKIN,
    );
    vec![
        hull(skiff),
        outboard(drive),
        propeller(&drive.prop),
        lid(&skiff.design.lines),
        oar(skiff),
        rower(),
        limb(ARM, 0.066, NAVY),
        forearm,
        limb(LEG, 0.085, NAVY),
        limb(LEG, 0.066, NAVY),
        boot,
        water(skiff, &boat.vessel.wells[0]),
    ]
}

/// Elbow or knee on the circle midway between two equally long bones.
fn joint(start: DVec3, end: DVec3, length: f64, bend: DVec3) -> DVec3 {
    let half = 0.5 * (end - start);
    let axis = half.normalize_or(DVec3::Y);
    let out = (bend - axis * bend.dot(axis)).normalize_or(axis.any_orthonormal_vector());
    start + half + out * (length * length - half.length_squared()).max(0.).sqrt()
}

/// Articulation for the meshes in [`shapes`]. All positions include the current
/// centre of mass, which moves as the person changes seats or water comes aboard.
pub fn parts(boat: &Boat) -> Vec<Part> {
    let ids: [usize; 12] = std::array::from_fn(|i| i);
    let [
        shell,
        motor,
        screw,
        cover,
        oar,
        torso,
        sleeve,
        forearm,
        thigh,
        shin,
        boot,
        surface,
    ] = ids;
    let pose = boat.pose();
    let skiff = boat.skiff().expect("a skiff has a design");
    let mut parts = Vec::with_capacity(18);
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
    let well = &boat.vessel.wells[0];
    let up = pose.turn.inverse() * DVec3::Y;
    if up.y > 0. {
        put(cover, DVec3::ZERO, DQuat::IDENTITY);
        if well.volume > 0. {
            let long = (well.front - well.back) * 0.5;
            let deep = well.volume / (4. * long * well.half);
            let y = (well.floor + deep).min(well.rim);
            // Keep the rigid patch level until a corner would pass the floor or rim.
            let slope = (up.x.abs() * well.half + up.z.abs() * long) / up.y;
            let room = (y - well.floor).min(well.rim - y);
            let normal = DVec3::Y.lerp(up / up.y, (room / slope.max(1e-9)).min(1.));
            put(
                surface,
                dvec3(0., y, well.back + long),
                DQuat::from_rotation_arc(DVec3::Y, normal.normalize()),
            );
        }
    }

    let hip = skiff.hip();
    let reach = |side| {
        let (lock, turn) = skiff.oar(side);
        lock - turn * DVec3::X * skiff.design.oars.inboard
    };
    // Rock from the hips as the grips come aft. Let go when standing up or
    // moving across the seat beyond the reach of the arms.
    let pull = (reach(1.).z + reach(-1.).z) * 0.5 - hip.z;
    let pitch = (pull + 0.28).clamp(-0.55, 0.26) * (1. - skiff.rise);
    let body = DQuat::from_rotation_x(pitch);
    put(torso, hip, body);
    for side in [-1., 1.] {
        let (lock, turn) = skiff.oar(side);
        put(oar, lock, turn);
        let shoulder = hip + body * dvec3(side * 0.196, 0.45, 0.);
        let grip = reach(side);
        let release = ((grip.distance(shoulder) - 2. * ARM) / 0.14).clamp(0., 1.);
        let rest = hip + dvec3(side * 0.23, -0.05, -0.25);
        let hand = shoulder + (grip.lerp(rest, release) - shoulder).clamp_length_max(2. * ARM);
        let elbow = joint(shoulder, hand, ARM, dvec3(side * 0.55, -1., 0.45));
        let pelvis = hip + DVec3::X * side * 0.103;
        let foot = dvec3(
            0.7 * hip.x + side * 0.15,
            skiff.design.floor + 0.075,
            hip.z - 0.56 + 0.36 * skiff.rise,
        );
        let knee = joint(pelvis, foot, LEG, DVec3::NEG_Z);
        for (shape, start, end) in [
            (sleeve, shoulder, elbow),
            (forearm, elbow, hand),
            (thigh, pelvis, knee),
            (shin, knee, foot),
        ] {
            put(
                shape,
                start,
                DQuat::from_rotation_arc(DVec3::Y, (end - start).normalize()),
            );
        }
        put(boot, foot, DQuat::IDENTITY);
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
        assert!((0..meshes.len()).all(|i| placed.iter().any(|p| p.shape == i)));
        let skiff = boat.skiff().expect("example");
        let pose = boat.pose();
        for side in [-1., 1.] {
            let (lock, turn) = skiff.oar(side);
            assert!(
                placed
                    .iter()
                    .any(|p| p.at == pose.place(lock) && p.turn == pose.turn * turn)
            );
            let grip = pose.place(lock - turn * DVec3::X * skiff.design.oars.inboard);
            assert!(placed.iter().any(|p| {
                let hand = p.at.translated((p.turn * DVec3::Y * ARM).to_array());
                DVec3::from(hand.relative_to(grip)).length() < 1e-7
            }));
        }
        boat.vessel.body.turn = DQuat::from_rotation_z(TAU * 0.5);
        let capsized = parts(&boat);
        assert!(capsized.iter().all(|p| !meshes[p.shape].lid));
        assert_eq!(capsized.len() + 2, placed.len());
    }
}
