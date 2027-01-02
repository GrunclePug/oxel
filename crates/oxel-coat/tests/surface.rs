//! The texture covers all of a shape, once, and hangs together everywhere.
use oxel_coat::{Surface, shapes::Mesh};
use oxel_systems::math::{dot, sub};

fn lay(mesh: &Mesh, pitch: f64) -> Surface {
    Surface::new(&mesh.corners, &mesh.triangles, pitch)
}

/// A finite splash can run out of material partway through the search.
/// A faster index has to present the same spots in the same order,
/// even across empty cells, word boundaries and equidistant neighbours.
#[test]
fn splash_queries_visit_the_same_spots_in_order() {
    let surface = lay(&Mesh::drum(0.44, 0.28, 0.04), 0.04);
    let mut all: Vec<_> = surface
        .spots
        .iter()
        .enumerate()
        .filter(|(_, s)| s.area > 0.)
        .collect();
    all.sort_unstable_by_key(|&(i, s)| {
        (
            s.at.map(|v| (f64::from(v) / (4. * surface.pitch)).floor() as i32),
            i,
        )
    });
    let centre = all[all.len() / 2].1.at.map(f64::from);
    for n in 0..240 {
        let at = if n == 0 {
            centre
        } else {
            let t = n as f64 * 0.31;
            [0.03 * f64::from(n % 13 - 6), 0.5 * t.cos(), 0.5 * t.sin()]
        };
        let r = [0., 0.05, 0.08, 0.16, 0.17, 0.33, 0.8][n as usize % 7];
        let mut expected = Vec::new();
        let mut best = None;
        for &(i, spot) in &all {
            let d = sub(spot.at.map(f64::from), at);
            let d2 = dot(d, d);
            if d2 <= r * r {
                expected.push(i as u32);
                if best.is_none_or(|pair| (d2, i as u32) < pair) {
                    best = Some((d2, i as u32));
                }
            }
        }
        assert_eq!(
            surface.within(at, r).collect::<Vec<_>>(),
            expected,
            "{at:?}, {r}"
        );
        assert_eq!(surface.near(at, r), best.map(|(_, i)| i), "{at:?}, {r}");
    }
}
