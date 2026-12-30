//! A dam of sand in a flume that the water behind it runs over, and a raft that
//! goes with the water. The dams of Schmocker 2011 were 20 cm high and lost half
//! of that within 20 s.
use crate::{Bench, tick, ticks};
use oxel_ground::{CELL, Domain, Location};
use oxel_validation_scenes::dam::*;

/// Of a pool behind it, m from the dam.
const POOL: f64 = -5.;
pub fn breached_dam(bench: &mut Bench) {
    let (mut world, flume) = Flume::new(ground);
    let start = world.inventory();
    let all = |world: &Domain| {
        let is = world.inventory();
        [
            is.minerals_m3.iter().sum::<f64>() - start.minerals_m3.iter().sum::<f64>(),
            is.water_equivalent_m3() - start.water_equivalent_m3(),
        ]
    };
    // The face of the dam slips as it soaks, and the wave of that swings for minutes,
    // once along the pool and back in 6 s. Means over one of these swings.
    // The water of the pool per area of it, in a row beside the raft, which pushes
    // half of its volume there.
    let beside = |world: &Domain| {
        (-60..0)
            .map(|i| {
                world
                    .sample(Location::new(4.5 * CELL, 0., (f64::from(i) + 0.5) * CELL))
                    .liquid
            })
            .sum::<f64>()
            / 60.
    };
    let pushed = 4. * RAFT.iter().product::<f64>() / (60. * CELL * ACROSS);
    let (first, mut holds, mut pool, mut floats) = (beside(&world), 0., 0., 0.);
    for k in 0..ticks(8.) {
        world.step_empty(tick(), Location::ZERO);
        if k >= ticks(2.) {
            let part = 1. / f64::from(ticks(6.));
            holds += part * beside(&world);
            pool += part
                * (-58..-38)
                    .map(|i| level(&world, (f64::from(i) + 0.5) * CELL)[1])
                    .sum::<f64>()
                / 20.;
            floats += part * flume.raft(&world)[1];
        }
    }
    // The raft took the water that it displaces away when it was put there, so the pool
    // has that much less. It used to rise by it.
    let made_room = world.diagnostics().edit_water_m3;
    let lost = first + pushed + made_room / (60. * CELL * ACROSS) - holds;
    bench
        .near("still pool: loses in 8 s", "mm", 1e3 * lost, 0., 2.)
        .must();
    bench
        .near(
            "still pool: crest over the dam that was built",
            "1",
            crest(&world) / HIGH,
            1.,
            1e-3,
        )
        .must();
    bench
        .near(
            "still pool: middle of the raft over the water",
            "mm",
            1e3 * (floats - pool),
            0.,
            5.,
        )
        .must();

    // The tap runs, and time counts from the first water on the other side.
    let (mut over, mut time) = (None, 0.);
    let (mut most, mut head, mut poured) = (0f64, 0f64, 0.);
    let mut discharge = 0.;
    let (mut curve, mut pools) = (vec![], vec![]);
    // The raft: the way that it and the water under it make while it crosses the crest, the
    // energy that it has for its fall, J/kg, and how much of motion it has over that at the
    // foot.
    let (mut goes, mut has, mut gained) = ([0.; 2], None, None);
    let (mut at_ten, mut at_twenty) = (f64::NAN, f64::NAN);
    while time < 32. {
        tap(&mut world, flow(), tick());
        world.step_empty(tick(), Location::ZERO);
        poured += flow() * tick();
        time += tick();
        let [_, pool] = level(&world, POOL);
        let s = world.sample(Location::new(0.5 * CELL, 0., CREST + 0.3));
        if over.is_none() && s.liquid > 0.01 {
            over = Some(time);
        }
        let Some(from) = over else { continue };
        let since = time - from;
        let (section, top) = crest_section(&world);
        most = most.max(pool);
        if pool - top > head {
            head = pool - top;
            // The pool empties as the sill falls. At maximum head it
            // releases more than the tap supplies. Read the discharge per
            // metre at the moving crest, on the same line as its height.
            let s = world.sample(Location::new(0.5 * CELL, 0., section));
            discharge = s.liquid * s.flow[1].max(0.);
        }
        if since < 10. {
            at_ten = top;
        }
        if since < 20. {
            at_twenty = top;
        }
        let [_, y, z] = flume.raft(&world);
        let [u, v, w, ..] = flume
            .bodies
            .state(&world, flume.raft)
            .expect("a raft")
            .twist;
        let moves = 0.5 * (u * u + v * v + w * w);
        // Their speeds change while it crosses, and the share of one tick lies anywhere within
        // 0.2 of another. So take all of its way over the level crest.
        if z.abs() < CREST {
            let water = world.sample(Location::new(0.5 * CELL, 0., z)).flow[1];
            goes[0] += w * tick();
            goes[1] += water * tick();
        }
        if z > -1. {
            let all = *has.get_or_insert(moves + G * y);
            if z > 0.9 * (CREST + FACE * HIGH) {
                gained.get_or_insert(moves / (all - G * y));
            }
        }
        curve.push([since, top]);
        pools.push([since, pool]);
    }
    let [sand, water] = all(&world);
    bench
        .near(
            "tap: water in the box over what it gave",
            "1",
            (water - made_room) / poured,
            1.,
            1e-3,
        )
        .must();
    bench
        .near(
            "pool over the crest, over that of a broad weir",
            "1",
            head / (1.5 * (discharge * discharge / G).cbrt()),
            1.,
            0.1,
        )
        .must();
    bench
        .near(
            "raft on the crest: speed over that of the water",
            "1",
            goes[0] / goes[1],
            1.,
            0.25,
        )
        .must();
    // Off the crest it flies and hits the face at 0.7 m. A blow without rebound and a
    // friction of a half leave 0.37 of all of its fall if the water gives it nothing.
    // The 0.5 that stood here was a guess, made while the water still pushed it in the air.
    bench
        .within(
            "raft at the foot of the dam: energy of motion over that of its fall",
            "1",
            gained.unwrap_or(f64::NAN),
            0.37..=1.05,
        )
        .must();
    bench.near("sand lost", "m³", sand, 0., 1e-9).must();
    // Equation 5.19 for the highest pool, whose fit left out a tenth.
    let highest = 1.05 * CRITICAL + 0.97 * HIGH;
    bench.near(
        "breach: highest pool over the dam",
        "1",
        most / HIGH,
        highest / HIGH,
        0.1,
    );
    // Open gap: early discharge in the plane dike (sand_dike). Removing
    // Smart's 18% slope cap here lowered the crest left at 10 s from
    // 85.15% to 80.09%. That extrapolates beyond his 20% tests on our
    // 50% face. Schmocker (VAW 218, §5.3.7, fig. 5.31) found Nielsen
    // closer after 10 s, but all laws missed the early bed load.
    for (what, got, t) in [("10 s", at_ten, 10.), ("20 s", at_twenty, 20.)] {
        // Sand of a fifth of a millimetre goes sooner than his of 2 mm. How much
        // sooner is our guess.
        let real = his(t) / HIGH;
        bench.within(
            &format!("breach: crest over the dam after {what}"),
            "1",
            got / HIGH,
            0.4 * real..=real + 0.05,
        );
    }
    bench.curve("crest", ["s", "m"], curve);
    bench.curve("pool", ["s", "m"], pools);
}
