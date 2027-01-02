//! Compare the painted side panels with the contents of the cab and bed.
//! Sample the drawn triangles, including the lips on open pickup edges.
use crate::vehicle::{model::Model, truck::pickup::Pickup};
use glam::Vec3;

type Face = [Vec3; 3];

/// Cast from both sides at 2 mm intervals. Keep the outermost painted side
/// at each sample. Horizontal faces, like the top of a bed rail, are not walls.
fn sides(paint: &[Face], inside: &[Face], pickup: bool) {
    const PER_M: f32 = 500.;
    const WIDTH: usize = 2500;
    const HEIGHT: usize = 1000;
    for sign in [-1., 1.] {
        let project = |p: Vec3| Vec3::new(sign * p.x, (p.y + 0.4) * PER_M, (p.z + 2.5) * PER_M);
        let mut depth = vec![0f32; WIDTH * HEIGHT];
        let mut checked = 0;
        for (faces, outer) in [(paint, true), (inside, false)] {
            for face in faces {
                let [a, b, c] = face.map(project);
                let low = a.min(b).min(c).ceil();
                let high = a.max(b).max(c).floor();
                if a.x.max(b.x).max(c.x) <= 0. || high.y < 0. || high.z < 0. {
                    continue;
                }
                let (v, w) = (b - a, c - a);
                let area = v.cross(w).x;
                if area == 0. {
                    continue;
                }
                if outer {
                    let [p, q, r] = *face;
                    let normal = (q - p).cross(r - p).normalize_or_zero();
                    if normal.x.abs() < 0.5 {
                        continue;
                    }
                }
                for y in low.y as usize..=(high.y as usize).min(HEIGHT - 1) {
                    for z in low.z as usize..=(high.z as usize).min(WIDTH - 1) {
                        let (dy, dz) = (y as f32 - a.y, z as f32 - a.z);
                        let u = (dy * w.z - dz * w.y) / area;
                        let t = (dz * v.y - dy * v.z) / area;
                        if u < 0. || t < 0. || u + t > 1. {
                            continue;
                        }
                        let x = a.x + u * v.x + t * w.x;
                        let shell = &mut depth[y * WIDTH + z];
                        if outer {
                            *shell = shell.max(x);
                        } else if *shell > 0. && x > 0. {
                            checked += 1;
                            assert!(
                                x <= *shell,
                                "side {sign}, y {} z {}: inside {x} m, paint {shell} m",
                                y as f32 / PER_M - 0.4,
                                z as f32 / PER_M - 2.5
                            );
                        }
                    }
                }
            }
        }
        assert!(checked > 1000, "only {checked} samples on side {sign}");
        if pickup {
            // Between the rear door and wheel arch the sheet must be continuous.
            for y in 345..440 {
                for z in 885..925 {
                    assert!(
                        depth[y * WIDTH + z] > 0.95,
                        "hole on side {sign} at {y},{z}"
                    );
                }
            }
        }
    }
}

#[test]
fn pickup_cab_and_liner_stay_behind_the_paint() {
    let model = Pickup::load().unwrap();
    let mut paint = vec![];
    let mut inside = vec![];
    for piece in model.pieces.iter().filter(|p| !p.wheel) {
        let indices = &model.indices[piece.original.start as usize..piece.original.end as usize];
        for tri in indices.as_chunks::<3>().0 {
            let points = tri.map(|i| model.points[i as usize]);
            let face = points.map(|p| Vec3::from(p.position));
            match points[0].finish[3] as usize {
                59 => paint.push(face),
                // Cabin linings, seats, belts and bed liner.
                33..=35 | 37 | 55..=58 => inside.push(face),
                // The rear quarter panel has no door seam.
                0 if face
                    .iter()
                    .all(|p| (-0.73..-0.65).contains(&p.z) && (0.29..0.48).contains(&p.y)) =>
                {
                    inside.push(face)
                }
                _ => {}
            }
        }
    }
    sides(&paint, &inside, true);
}

#[test]
fn sedan_upholstery_stays_behind_the_paint() {
    let model = Model::read(include_bytes!("../../assets/vehicle/fleet/sedan.glb")).unwrap();
    let body = &model.nodes.iter().find(|n| n.name == "body").unwrap().shape;
    let mut paint = vec![];
    let mut inside = vec![];
    for tri in body.indices.as_chunks::<3>().0 {
        let points = tri.map(|i| body.corners[i as usize]);
        let face = points.map(|p| Vec3::from(p.position));
        let finish = points[0];
        // Deep tide, bolster and weave in tools/vehicles/sedan/shop.py.
        if finish.metal == 0.62 {
            paint.push(face);
        } else if finish.metal == 0. && matches!(finish.rough, 0.5 | 0.84) {
            inside.push(face);
        }
    }
    sides(&paint, &inside, false);
}
