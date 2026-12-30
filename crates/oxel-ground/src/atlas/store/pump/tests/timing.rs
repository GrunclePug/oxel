use super::*;

fn road(_: [f64; 2]) -> Column {
    Column {
        asphalt: 1.,
        hardness: 1.,
        steepest: 0.,
        ..Default::default()
    }
}

#[derive(Debug, PartialEq)]
struct Frame {
    centre: [f64; 3],
    rotation: [f64; 4],
    velocity: [f64; 3],
    angular: [f64; 3],
    loads: [f64; 4],
}

const ROAD: [Key; 2] = [[-1, 10], [0, 10]];

fn drive(delay_s: [f64; 2]) -> io::Result<Vec<Frame>> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("road");
    {
        let mut seed = Domain::new_empty(road);
        seed.open_store(&path, 1, 42, 1)?;
        for key in ROAD {
            let map = &mut seed.bed.map;
            let i = map.ensure(key, 0);
            let t = &mut map.patches[i];
            // Two 28 cm wide, 12 cm high ridges average to a 3 cm rise on the preview.
            for row in [3, 4, 11, 12] {
                for x in 0..SIDE {
                    let c = &mut t.data[row * SIDE + x];
                    c.layer.bed += 0.12;
                    c.sync();
                }
            }
            t.touch(map.serial);
        }
        seed.close_store()?;
    }
    let mut w = Domain::new_with_pickup(road);
    w.open_store(&path, 1, 42, 1)?;
    for k in ROAD {
        assert!(!w.bed.map.ids.contains_key(&k));
    }
    w.correct_pickup(|_, t| {
        t.velocity = [0., 0., 20.];
        for wheel in &mut t.wheels {
            wheel.omega = 20. / (wheel.mount.tyre.radius - wheel.deflection);
        }
        t.sync_wheels();
    });
    let rx = intercept(&w.bed.map);
    let waits = w.loading().waits;
    let before = w.inventory();
    let mut start = None;
    let mut replies = [None, None];
    let mut frames = Vec::new();
    let mut installed = [false; 2];
    while w.bed.map.now < 1.85 {
        w.step(
            1. / 60.,
            crate::Controls {
                throttle: 0.35,
                ..Default::default()
            },
        );
        assert_eq!(w.loading().waits, waits);
        let s = store(&w.bed.map);
        if start.is_none() && ROAD.iter().all(|k| s.reads.active.contains_key(k)) {
            start = Some(w.bed.map.now);
            // Wait outside the step until both actual reads have reached the hook.
            while replies.iter().any(Option::is_none) {
                let answer = rx.recv_timeout(TIMEOUT).unwrap();
                if let Some(j) = ROAD.iter().position(|&k| k == answer.0) {
                    if Arc::ptr_eq(&s.reads.active[&answer.0].reply, &answer.2) {
                        replies[j] = Some(answer);
                    }
                } else {
                    accept(answer);
                }
            }
        }
        if let Some(first) = start {
            for j in 0..2 {
                if w.bed.map.now - first >= delay_s[j]
                    && let Some(item) = replies[j].take()
                {
                    accept(item);
                }
                installed[j] |= s.complete(ROAD[j]);
            }
        }
        let p = w.pose();
        frames.push(Frame {
            centre: p.position.relative_to(Location::ZERO),
            rotation: p.orientation,
            velocity: p.velocity,
            angular: p.angular_velocity,
            loads: p.wheels.map(|wheel| wheel.load),
        });
    }
    assert!(installed.into_iter().all(|done| done));
    assert!(frames.last().unwrap().centre[2] > 11. * TILE);
    assert_eq!(
        w.loading().late_reads,
        delay_s.iter().filter(|&&s| s > REVEAL_S).count() as u64
    );
    assert_eq!(balance::count(&before)?, balance::count(&w.inventory())?);
    *store(&w.bed.map).writer.deliver.lock().unwrap() = None;
    w.flush_store()?;
    Ok(frames)
}

#[test]
fn on_time_replies_give_identical_wheel_loads_over_saved_ridges() -> io::Result<()> {
    let immediate = drive([0., 0.])?;
    assert!(immediate == drive([0.05, 0.12])?);
    assert!(immediate == drive([0.12, 0.05])?);
    drive([1.23, 1.32])?;
    Ok(())
}

// Pour water onto the same saved puddle. Compare the flow after refinement.
fn moving_water(release_s: f64) -> io::Result<Vec<f64>> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("flow");
    {
        let mut seed = Domain::new_empty(road);
        seed.open_store(&path, 1, 42, 1)?;
        let map = &mut seed.bed.map;
        let i = map.ensure(A, 0);
        let p = &mut map.patches[i];
        p.data[51].env.water.depth = 0.25;
        p.touch_water(1, CellMask::ALL);
        seed.flush_store()?;
    }
    let mut w = Domain::new_empty(road);
    w.open_store(&path, 1, 42, 1)?;
    let before = w.inventory().water_equivalent_m3();
    let rx = intercept(&w.bed.map);
    let centre = Location::at_cell(A[0] * SIDE as i128 + 5, 5);
    w.set_centres(&[centre]);
    let mut reply = Some(rx.recv_timeout(TIMEOUT).unwrap());
    assert_eq!(reply.as_ref().unwrap().0, A);
    assert!(!store(&w.bed.map).complete(A));
    w.brush(
        centre,
        crate::Brush {
            tool: crate::Tool::PourWater,
            radius: 0.35,
            strength: 1.,
            ..Default::default()
        },
        0.05,
    );
    let added = w.diagnostics().edit_water_m3;
    assert!(added > 0.);
    let waits = w.loading().waits;
    let start = w.bed.map.now;
    while w.bed.map.now - start < 0.5 - DUE_EPS_S {
        if w.bed.map.now - start + DUE_EPS_S >= release_s
            && let Some(r) = reply.take()
        {
            accept(r);
        }
        w.step_empty(1. / 60., centre);
    }
    assert_eq!(w.loading().waits, waits);
    assert!(store(&w.bed.map).complete(A));
    assert!(w.diagnostics().transferred_m3 > 0.);
    assert_eq!(w.loading().late_reads, u64::from(release_s > REVEAL_S));
    assert!((w.inventory().water_equivalent_m3() - before - added).abs() < 1e-6);
    let depths = (0..SIDE * SIDE)
        .map(|i| {
            w.physics_cell(add(at(A).cell, (i % SIDE) as i128, (i / SIDE) as i128))
                .env
                .water
                .depth
        })
        .collect();
    *store(&w.bed.map).writer.deliver.lock().unwrap() = None;
    w.flush_store()?;
    Ok(depths)
}

#[test]
fn water_flow_repeats_on_time_and_balances_after_a_late_read() -> io::Result<()> {
    assert_eq!(moving_water(0.)?, moving_water(0.2)?);
    moving_water(0.3)?;
    Ok(())
}
