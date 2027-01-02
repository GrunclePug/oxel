use oxel_hydro::{MovingBox, Spray};

fn slab() -> MovingBox {
    MovingBox {
        center: [0.; 3],
        half: [0.5, 0.65, 0.025],
        orientation: [0., 0., 0., 1.],
        velocity: [0.; 3],
        angular_velocity: [0.; 3],
    }
}

fn droplet(p: [f64; 3]) -> Spray {
    Spray {
        position: p,
        volume: 1e-5,
        diameter: 0.002,
        ..Default::default()
    }
}

#[test]
fn a_drop_cannot_tunnel_through_a_thin_panel_or_hit_its_empty_corner() {
    let b = slab();
    let hit = droplet([0., 0., 0.4])
        .hit_box([0., 0., -0.4], &b, 1. / 60.)
        .unwrap();
    assert!((hit.fraction - (0.4 - 0.026) / 0.8).abs() < 1e-9);
    assert_eq!(hit.normal, [0., 0., -1.]);
    assert!((hit.point[2] + 0.025).abs() < 1e-10);
    assert!(
        droplet([0.5008, 0.6508, 0.4])
            .hit_box([0.5008, 0.6508, -0.4], &b, 1. / 60.)
            .is_none()
    );
    let edge = droplet([0.5006, 0.6506, 0.4])
        .hit_box([0.5006, 0.6506, -0.4], &b, 1. / 60.)
        .unwrap();
    assert!((edge.normal[0] - 0.6).abs() < 1e-6);
}

#[test]
fn moving_truck_can_strike_a_stationary_drop_on_a_signed_local_chart() {
    let r = 0.5_f64.sqrt();
    let b = MovingBox {
        center: [-1.8, 2., -87.],
        orientation: [0., r, 0., r],
        velocity: [24., 0., 0.],
        ..slab()
    };
    let p = [-2., 2., -87.];
    let hit = droplet(p).hit_box(p, &b, 1. / 60.).unwrap();
    assert!((hit.fraction - (0.2 - 0.026) / 0.4).abs() < 1e-9);
    assert!((hit.point[0] + 2.001).abs() < 1e-9);
    assert!((hit.normal[0] - 1.).abs() < 1e-10);
    assert_eq!(hit.velocity, b.velocity);
}

#[test]
fn rotating_panel_sweeps_even_if_both_endpoint_tests_are_dry() {
    let b = MovingBox {
        angular_velocity: [0., 6., 0.],
        ..slab()
    };
    let p = [0.44, 0., 0.045];
    let dt = 1. / 30.;
    let hit = droplet(p).hit_box(p, &b, dt).unwrap();
    let angle = (p[2] / p[0]).atan() + (0.026 / p[0].hypot(p[2])).asin();
    assert!(
        (hit.fraction - (1. - angle / (6. * dt))).abs() < 1e-8,
        "{hit:?}"
    );
    assert!((hit.velocity[2] + 6. * hit.point[0]).abs() < 1e-9);
    assert!((hit.velocity[0] - 6. * hit.point[2]).abs() < 1e-9);
}

#[test]
fn rotating_inner_panel_cannot_tunnel_near_the_axis() {
    let dt = 1. / 30.;
    let plate = MovingBox {
        angular_velocity: [0., 6., 0.],
        ..slab()
    };
    for (a, b) in [
        ([-0.15, 0., 0.015], [-0.15, 0., 0.015]),
        ([0., 0., 0.035], [0., 0., -0.015]),
    ] {
        let hit = droplet(b).hit_box(a, &plate, dt).unwrap();
        assert!(hit.fraction > 0. && hit.fraction < 1.);
        let angle = (1. - hit.fraction) * 6. * dt;
        let z = (a[2] + hit.fraction * (b[2] - a[2])) * angle.cos() - a[0] * angle.sin();
        assert!((z - 0.026).abs() < 1e-9);
    }
    let panel = MovingBox {
        half: [0.645, 0.165, 2.095],
        angular_velocity: [0., 20., 0.],
        ..slab()
    };
    let h = droplet([0., 0.075, 0.])
        .hit_box([0., 0.175, 0.], &panel, dt)
        .unwrap();
    assert!((h.fraction - 0.09).abs() < 1e-9);
}
