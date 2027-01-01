use oxel_ground::divide::{Divide, Scenario, open};
use oxel_ground::{Brush, CELL, Controls, Location, Material, Mesh, Tool};
#[test]
fn host_can_reuse_mesh_on_a_scenario_change() {
    let mut world = open(Scenario::ProvingGround, 42);
    let mut mesh = Mesh::default();
    let p = Location::new(1., 0., 7.);
    world.mesh(p, 80., 1, &mut mesh);
    let revision = mesh.revision;
    world.reset(Divide::new(Scenario::QuarryDig, 42));
    world.mesh(p, 80., 1, &mut mesh);
    let mut fresh = Mesh::default();
    world.mesh(p, 80., 1, &mut fresh);
    assert!(
        mesh.revision > revision,
        "stale level cache from a different scene"
    );
    assert!(mesh.vertices == fresh.vertices && mesh.pieces == fresh.pieces);
}

#[test]
fn symmetric_crest_has_no_rendered_cross_slope_at_a_patch_edge() {
    let mut world = open(Scenario::ProvingGround, 42);
    let p = Location::at_cell(-1, 0).translated([0.5 * CELL, 0., 0.5 * CELL]);
    // The first grains split the cells there and leave the ground as it is.
    world.release_column(p, 0.48 * CELL, 1e-9, Material::Sand);
    let normal = world.sample(p).normal;
    let slope = |n: [f64; 3]| [n[0] / n[1], n[2] / n[1]];
    world.release_column(p, 0.48 * CELL, 0.25, Material::Sand);
    let after = world.sample(p).normal;
    for (a, b) in slope(normal).into_iter().zip(slope(after)) {
        assert!(
            (a - b).abs() < 1e-12,
            "one-sided derivative changed a symmetric crest from {normal:?} to {after:?}"
        );
    }
}

#[test]
fn infiltration_changes_live_terrain_wetness_without_creating_water() {
    let mut world = open(Scenario::ProvingGround, 42);
    // Dry ground beside the track. The bed of the ford is soaked and takes nothing in.
    let p = Location::new(3.5, 0., -3.);
    assert_eq!(world.sample(p).water, 0.);
    world.brush(
        p,
        Brush {
            tool: Tool::PourWater,
            radius: 0.7,
            strength: 3.,
            ..Default::default()
        },
        1. / 60.,
    );
    let start = world.inventory();
    let a = world.sample(p);
    assert!(a.water > 0. && a.moisture < 1.);
    for _ in 0..12 {
        world.step(1. / 60., Default::default());
    }
    let inv = world.inventory();
    let b = world.sample(p);
    let soaked = inv.pore_m3 - start.pore_m3;
    assert!(soaked > 0.);
    assert!((inv.water_equivalent_m3() - start.water_equivalent_m3()).abs() < 1e-9);
    assert!(
        b.moisture > a.moisture,
        "pore gain {soaked} m³ had no effect on sampled wetness {}",
        b.moisture
    );
}

fn unpack_label(bits: u32) -> [f64; 3] {
    let p = bits as i32;
    [
        ((p << 21) >> 21) as f64 / 1023.,
        ((p << 11) >> 22) as f64 / 511.,
        (p >> 21) as f64 / 1023.,
    ]
}
fn support(n: [f64; 3]) -> f64 {
    let s = (16. * n.iter().map(|v| v * v).sum::<f64>()).clamp(0., 1.);
    s * s * (3. - 2. * s)
}
#[test]
fn settled_ejecta_keep_their_material_orientation_through_a_millimetre_camera_snap() {
    let mut w = open(Scenario::QuarryDig, 42);
    let q = Location::new(2., 0., 6.);
    w.set_observer(q);
    for t in 0..158 {
        if t < 8 {
            w.brush(
                q,
                Brush {
                    tool: Tool::Blast,
                    material: Material::Sand,
                    radius: 1.5,
                    strength: 4.,
                    moisture: 0.,
                },
                1. / 60.,
            );
        }
        w.step(
            1. / 60.,
            Controls {
                brake: true,
                ..Default::default()
            },
        );
    }
    let mut mesh = Mesh::default();
    let observer = |x| Location::new(x, 0., -31.5 * CELL);
    let label = |m: &Mesh, x: i128| {
        let p = Location::at_cell(x, -32)
            .translated([CELL / 2., 0., CELL / 2.])
            .relative_to(m.anchor);
        m.shown()
            .iter()
            .find(|v| v.position[0] as f64 == p[0] && v.position[2] as f64 == p[2])
            .map(|v| unpack_label(v.label_normal))
    };
    // Walk away until the grid of single cells lets go of the place, wherever it ends.
    w.mesh(observer(60. * CELL), 60., 3, &mut mesh);
    let fine = (-60..60)
        .rev()
        .find_map(|cell| {
            let at = f64::from(cell) * CELL;
            w.mesh(observer(at + 0.0005), 60., 3, &mut mesh);
            let fine = label(&mesh, 95)?;
            w.mesh(observer(at - 0.0005), 60., 3, &mut mesh);
            label(&mesh, 95).is_none().then_some(fine)
        })
        .expect("a millimetre at which the finer grid ends");
    let left = label(&mesh, 94).unwrap();
    let right = label(&mesh, 96).unwrap();
    let edge = std::array::from_fn(|k| (left[k] + right[k]) * 0.5);
    eprintln!(
        "mean material normal {edge:?}, support {} → {}",
        support(fine),
        support(edge)
    );
    assert!((support(fine) - support(edge)).abs() < 0.02);
    for (v, u) in fine.into_iter().zip(edge) {
        assert!((v - u).abs() < 0.002);
    }
}
