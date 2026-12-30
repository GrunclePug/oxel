//! The texture covers all of a shape, once, and hangs together everywhere.
use oxel_coat::{Spot, Surface, TEXELS, TILE, shapes::Mesh, way};
use oxel_systems::math::{cross, dot, norm, sub};

fn lay(mesh: &Mesh, pitch: f64) -> Surface {
    Surface::new(&mesh.corners, &mesh.triangles, pitch)
}
fn area(mesh: &Mesh) -> f64 {
    let p = |i: u32| mesh.corners[i as usize].map(f64::from);
    let one = |t: &[u32; 3]| 0.5 * norm(cross(sub(p(t[1]), p(t[0])), sub(p(t[2]), p(t[0]))));
    mesh.triangles.iter().map(one).sum()
}
fn shapes() -> [(&'static str, Mesh); 4] {
    // A spiral ramp comes to lie over itself, seen from above.
    let mut ramp = Mesh::default();
    for i in 0..=72 {
        let (s, c) = (i as f32 * 10f32.to_radians()).sin_cos();
        let y = 0.004 * i as f32;
        ramp.corners
            .extend([[0.1 * c, y, 0.1 * s], [0.2 * c, y, 0.2 * s]]);
        if i > 0 {
            let a = 2 * (i - 1);
            ramp.triangles
                .extend([[a, a + 2, a + 3], [a, a + 3, a + 1]]);
        }
    }
    [
        ("block", Mesh::block([0.5, 0.013, 0.3], 0.1)),
        ("drum", Mesh::drum(0.33, 0.24, 0.02)),
        ("coarse drum", Mesh::drum(0.33, 0.24, 0.2)),
        ("ramp", ramp),
    ]
}

#[test]
fn triangles_face_out() {
    for (name, mesh) in &shapes()[..3] {
        for t in &mesh.triangles {
            let [a, b, c] = t.map(|i| mesh.corners[i as usize].map(f64::from));
            let normal = mesh.normals[t[0] as usize].map(f64::from);
            assert!(dot(cross(sub(b, a), sub(c, a)), normal) > 0., "{name}");
        }
    }
}

#[test]
fn every_bit_of_a_surface_has_one_place() {
    for (name, mesh) in shapes() {
        for pitch in [0.01, 0.02] {
            let s = lay(&mesh, pitch);
            let (all, laid) = (area(&mesh), s.area());
            assert!((laid / all - 1.).abs() < 1e-5, "{name}: {laid} of {all} m²");
            // Not one texel is a sliver that a drop would fill to the brim.
            let least = s.spots.iter().map(|t| t.area).filter(|a| *a > 0.);
            let least = f64::from(least.fold(f32::MAX, f32::min)) / (pitch * pitch);
            assert!(least > 0.3, "{name}: a texel with {least} of a square");
            // Nor is the picture mostly empty.
            let texels = s.tiles() * TEXELS;
            let used = laid / (pitch * pitch) / texels as f64;
            assert!(used > 0.3, "{name}: {used} of {texels} texels");
        }
    }
}

#[test]
fn all_texels_hang_together() {
    for (name, mesh) in shapes() {
        let s = lay(&mesh, 0.01);
        let there: Vec<usize> = (0..s.spots.len())
            .filter(|i| s.spots[*i].area > 0.)
            .collect();
        let mut seen = vec![false; s.spots.len()];
        let mut next = vec![there[0]];
        seen[there[0]] = true;
        while let Some(a) = next.pop() {
            for link in s.links(a) {
                let back = s
                    .links(link.to as usize)
                    .iter()
                    .find(|l| l.to as usize == a);
                let back = back.expect("a border has two sides");
                assert_eq!((back.wide, back.apart), (link.wide, link.apart), "{name}");
                assert!(link.apart < 0.035, "{name}: {} m apart", link.apart);
                if !seen[link.to as usize] {
                    seen[link.to as usize] = true;
                    next.push(link.to as usize);
                }
            }
        }
        let lost = there.iter().filter(|i| !seen[**i]).count();
        assert_eq!(
            lost,
            0,
            "{name}: {lost} of {} texels are cut off",
            there.len()
        );
    }
}

/// Around each texel the borders close, so an even flow over a flat or round surface
/// neither piles up nor thins out anywhere, seams included.
#[test]
fn borders_close_around_texels() {
    for (name, mesh) in &shapes()[..2] {
        let s = lay(mesh, 0.01);
        let mut worst = 0f32;
        let mut sum = 0f32;
        let mut n = 0;
        for (i, spot) in s.spots.iter().enumerate().filter(|(_, t)| t.area > 0.) {
            let mut leak = [0f32; 3];
            let mut around = 0.;
            for l in s.links(i) {
                around += l.wide;
                for (sum, way) in leak.iter_mut().zip(l.way) {
                    *sum += l.wide * way;
                }
            }
            // A bend leans all ways a little inwards. Only what lies along the surface counts.
            let up: f32 = (0..3).map(|k| leak[k] * spot.out[k]).sum();
            let flat: f32 = (0..3).map(|k| (leak[k] - up * spot.out[k]).powi(2)).sum();
            let off = flat.sqrt() / around;
            worst = worst.max(off);
            sum += off;
            n += 1;
        }
        let mean = sum / n as f32;
        println!("{name}: open by {mean} on average, {worst} at worst");
        assert!(mean < 0.06, "{name}: open by {mean} on average");
    }
}

#[test]
fn the_picture_has_no_holes_beside_a_chart() {
    let s = lay(&Mesh::drum(0.33, 0.24, 0.02), 0.01);
    let [w, h] = s.texels();
    let place = |x: usize, y: usize| {
        (y / TILE * s.size[0] + x / TILE) * TEXELS + y % TILE * TILE + x % TILE
    };
    let shown = |i: usize| {
        s.spots[i].area > 0. || s.aliases.binary_search_by_key(&(i as u32), |a| a.0).is_ok()
    };
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            if s.spots[place(x, y)].area > 0. {
                for (dx, dy) in [
                    (0, 1),
                    (2, 1),
                    (1, 0),
                    (1, 2),
                    (0, 0),
                    (2, 2),
                    (0, 2),
                    (2, 0),
                ] {
                    let beside = place(x + dx - 1, y + dy - 1);
                    assert!(shown(beside), "nothing at {x} {y} by {dx} {dy}");
                }
            }
        }
    }
    // The places of a triangle's corners lead to where it is.
    let mesh = Mesh::drum(0.33, 0.24, 0.02);
    for (t, places) in mesh.triangles.iter().zip(&s.places) {
        let middle = [0, 1].map(|k| (places[0][k] + places[1][k] + places[2][k]) / 3.);
        let i = place(middle[0] as usize, middle[1] as usize);
        let i = match s.spots[i].area > 0. {
            true => i,
            false => {
                s.aliases[s
                    .aliases
                    .binary_search_by_key(&(i as u32), |a| a.0)
                    .expect("shown")]
                .1 as usize
            }
        };
        let corner = mesh.corners[t[0] as usize];
        let off: f32 = (0..3)
            .map(|k| (corner[k] - s.spots[i].at[k]).powi(2))
            .sum::<f32>()
            .sqrt();
        assert!(off < 0.04, "{off} m away");
    }
}

/// A box with an open top: rain comes to its floor but not under it, what flies along the
/// ground meets its walls only from outside, and nothing gets into a closed one.
#[test]
fn walls_and_roofs_are_in_the_way() {
    let mut mesh = Mesh::default();
    let mut slab = |at: [f32; 3], size: [f32; 3]| {
        let one = Mesh::block(size, 0.5);
        let first = mesh.corners.len() as u32;
        let moved = |p: &[f32; 3]| std::array::from_fn(|k| p[k] + at[k]);
        mesh.corners.extend(one.corners.iter().map(moved));
        mesh.normals.extend(one.normals);
        mesh.triangles
            .extend(one.triangles.iter().map(|t| t.map(|c| c + first)));
    };
    for side in [-0.4, 0.4] {
        slab([side, 0., 0.], [0.02, 0.4, 0.78]);
        slab([0., 0., side], [0.82, 0.4, 0.02]);
    }
    slab([0., -0.19, 0.], [0.78, 0.02, 0.78]);
    let open = Surface::new(&mesh.corners, &mesh.triangles, 0.02);
    slab_lid(&mut mesh);
    let shut = Surface::new(&mesh.corners, &mesh.triangles, 0.02);
    let area = |s: &Surface, here: &dyn Fn(&Spot, u32) -> bool| -> f32 {
        let all = s.spots.iter().zip(&s.open);
        all.filter(|(spot, open)| here(spot, **open))
            .map(|(spot, _)| spot.area)
            .sum()
    };
    let inside = |p: [f32; 3]| p[0].abs() < 0.385 && p[2].abs() < 0.385 && p[1].abs() < 0.185;
    let up = way([0.05, 1., -0.1]);
    let floor = |s: &Spot, open: u32| s.at[1] < -0.15 && open & up != 0 && s.out[1] > 0.9;
    let wet = area(&open, &floor);
    println!(
        "{wet:.3} m² of floor in the rain, {:.3} under a lid",
        area(&shut, &floor)
    );
    assert!((0.5..0.62).contains(&wet) && area(&shut, &floor) == 0.);
    let level = way([1., 0., 0.]);
    let hit = area(&open, &|s, open| inside(s.at) && open & level != 0);
    assert!(hit < 0.01, "{hit} m² of the inside is open to the side");
    let within = area(&shut, &|s, _| inside(s.at));
    assert!(within < 0.01, "{within} m² inside of a closed box");
    // The outside is all there: 0.82 m by 0.82 m by 0.4 m and more.
    let out = area(&shut, &|s, _| !inside(s.at));
    assert!((2.6..2.8).contains(&out), "{out} m² outside");
}
fn slab_lid(mesh: &mut Mesh) {
    let lid = Mesh::block([0.82, 0.02, 0.82], 0.5);
    let first = mesh.corners.len() as u32;
    mesh.corners
        .extend(lid.corners.iter().map(|p| [p[0], p[1] + 0.21, p[2]]));
    mesh.normals.extend(lid.normals);
    mesh.triangles
        .extend(lid.triangles.iter().map(|t| t.map(|c| c + first)));
}

/// Bolts all over a plate share tiles, but only those that sit close together, so that a
/// tile and a group of them can be passed by at once. And the picture is the same each time.
#[test]
fn a_tile_covers_one_place() {
    let mut mesh = Mesh::block([2., 0.02, 4.], 0.5);
    for x in -4..=4 {
        for z in -9..=9 {
            let bolt = Mesh::block([0.03, 0.02, 0.03], 0.1);
            let first = mesh.corners.len() as u32;
            let at = [0.22 * x as f32, 0.03, 0.21 * z as f32];
            let moved = bolt.corners.iter();
            mesh.corners
                .extend(moved.map(|p| std::array::from_fn::<f32, 3, _>(|k| p[k] + at[k])));
            let moved = bolt.triangles.iter();
            mesh.triangles.extend(moved.map(|t| t.map(|i| first + i)));
        }
    }
    let s = lay(&mesh, 0.02);
    let most = s.order.iter().map(|t| s.balls[*t as usize].1);
    let most = most.fold(0., f32::max);
    println!("{} of {} tiles, {most} m at most", s.order.len(), s.tiles());
    // A box around the bolts of a tile has sides of two tiles.
    assert!(most < 0.32, "a tile reaches {most} m far");
    for group in &s.groups {
        let (middle, reach) = group.ball;
        assert!(reach < 1.2, "a group reaches {reach} m far");
        for tile in &s.order[group.tiles.clone()] {
            let (at, own) = s.balls[*tile as usize];
            let off = norm(sub(at.map(f64::from), middle.map(f64::from))) as f32;
            assert!(off + own < reach + 1e-5);
        }
    }
    let count: usize = s.groups.iter().map(|g| g.tiles.len()).sum();
    let full = s.fronts.iter().filter(|f| f.area > 0.).count();
    assert_eq!([count, s.order.len()], [full; 2]);
    let again = lay(&mesh, 0.02);
    assert!(again.spots == s.spots && again.places == s.places && again.aliases == s.aliases);
}

/// The cheap look never misses a texel, and spares most of the room around a thing.
#[test]
fn nobody_looks_where_nothing_can_be() {
    let mesh = Mesh::block([1.8, 1.2, 4.], 0.4);
    let surface = Surface::new(&mesh.corners, &mesh.triangles, 0.04);
    let mut spared = 0;
    for i in 0..20_000u32 {
        let part = |k: u32| f64::from(i.wrapping_mul(k) % 9973) / 9973. - 0.5;
        let at = [2.4 * part(7919), 1.8 * part(104_729), 4.6 * part(1_299_709)];
        let near = surface.near(at, 4. * surface.pitch).is_some();
        assert!(surface.crowds(at) || !near, "{at:?}");
        spared += u32::from(!surface.crowds(at));
    }
    println!("{:.0} % spared", f64::from(spared) / 200.);
    assert!(spared > 5000);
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
