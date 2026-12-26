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
fn translated_co_moving_drops_do_not_collide_with_their_supporting_panel() {
    let dt = 1. / 30.;
    for i in -30..=30 {
        let b = MovingBox {
            center: [-1.8, 2., -87.],
            velocity: [1., 0., i as f64],
            ..slab()
        };
        let prev = [-1.8, 2., b.center[2] - b.velocity[2] * dt + 0.026];
        let end = std::array::from_fn(|k| prev[k] + dt * b.velocity[k]);
        assert!(droplet(end).hit_box(prev, &b, dt).is_none(), "{i}");
    }
}

#[test]
fn a_small_inward_velocity_on_a_flat_face_is_not_edge_normal_noise() {
    for spin in [0., 20.] {
        let b = MovingBox {
            half: [2.095, 2.095, 0.645],
            angular_velocity: [0., 0., spin],
            ..slab()
        };
        let z = b.half[2] + 0.000005;
        let s = Spray {
            diameter: 0.00001,
            ..droplet([0.65, 0., z - 2.5e-10])
        };
        assert!(s.hit_box([-0.65, 0., z], &b, 1. / 30.).is_some());
    }
}

#[test]
fn a_departure_at_a_rounded_panel_seam_survives_coordinate_cancellation() {
    let b = MovingBox {
        center: [-300., 0., -400.],
        half: [0.645, 0.165, 2.095],
        ..slab()
    };
    let radius: f64 = 1e-4;
    let dx: f64 = 2e-15;
    let dz = (radius * radius - dx * dx).sqrt();
    let start = [
        b.center[0] + (b.half[0] + dx),
        0.,
        b.center[2] + (b.half[2] + dz),
    ];
    let end = [
        start[0] + 20. * dz / radius / 30.,
        0.,
        start[2] - 20. * dx / radius / 30.,
    ];
    let drop = Spray {
        diameter: radius * 2.,
        ..droplet(end)
    };
    assert!(drop.hit_box(start, &b, 1. / 30.).is_none());
}

#[test]
fn rotating_a_point_at_the_centre_does_not_strike_a_stationary_tangent() {
    let b = MovingBox {
        half: [0.; 3],
        orientation: [0.3, -0.5, 0.4, 0.5_f64.sqrt()],
        angular_velocity: [20. / 3f64.sqrt(); 3],
        ..slab()
    };
    let start = [0.01, 0., 0.];
    let drop = Spray {
        diameter: 0.02,
        volume: 1.,
        ..droplet(start)
    };
    assert!(drop.hit_box(start, &b, 1. / 30.).is_none());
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
fn outgoing_tangent_does_not_rehit_and_embedded_sources_get_a_surface() {
    assert!(
        droplet([0., 0., 0.1])
            .hit_box([0., 0., 0.026], &slab(), 1. / 60.)
            .is_none()
    );
    let hit = droplet([0., 0., 0.1])
        .hit_box([0., 0., 0.015], &slab(), 1. / 60.)
        .unwrap();
    assert_eq!(hit.fraction, 0.);
    assert_eq!(hit.normal, [0., 0., 1.]);
    assert_eq!(hit.point, [0., 0., 0.025]);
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

#[test]
fn a_rotating_slab_can_catch_a_drop_after_initial_separation() {
    let dt = 1. / 30.;
    let half = 10f64 * dt;
    let b = MovingBox {
        orientation: [0., half.sin(), 0., half.cos()],
        angular_velocity: [0., 20., 0.],
        ..slab()
    };
    let p = [0.01, 0., 0.026];
    let q = [p[0] - 20. * dt, 0., 0.026];
    let hit = droplet(q).hit_box(p, &b, dt).unwrap();
    assert!(0.01 < hit.fraction && hit.fraction < 0.02, "{hit:?}");
}
#[test]
fn outgoing_near_tangent_does_not_hit_a_turning_panel() {
    let dt = 1. / 30.;
    let half = 10f64 * dt;
    let b = MovingBox {
        orientation: [0., half.sin(), 0., half.cos()],
        angular_velocity: [0., 20., 0.],
        ..slab()
    };
    for x in [0., 1e-12, 1e-6, 1e-3] {
        let p = [x, 0., 0.026];
        let q = [x + 20. * dt, 0., 0.026];
        assert!(droplet(q).hit_box(p, &b, dt).is_none(), "x={x}");
    }
}

#[test]
fn a_tangent_leaving_a_rounded_edge_is_not_a_new_impact() {
    let dt = 1. / 30.;
    let r = 0.001;
    let k = std::f64::consts::FRAC_1_SQRT_2;
    for (omega, dir) in [(0., -1.), (15., 1.)] {
        let a: f64 = omega * dt * 0.5;
        let obb = MovingBox {
            half: [0.645, 0.165, 2.095],
            velocity: [10., 0., 5.],
            orientation: [0., a.sin(), 0., a.cos()],
            angular_velocity: [0., omega, 0.],
            ..slab()
        };
        let arm = [obb.half[0] + r * k, 0., obb.half[2] + r * k];
        let p = std::array::from_fn(|i| arm[i] - obb.velocity[i] * dt);
        let change = [
            omega * arm[2] + dir * 15. * k,
            0.,
            -omega * arm[0] - dir * 15. * k,
        ];
        let q = std::array::from_fn(|i| p[i] + (obb.velocity[i] + change[i]) * dt);
        assert!(droplet(q).hit_box(p, &obb, dt).is_none(), "{omega}");
    }
}
