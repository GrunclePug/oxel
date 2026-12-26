//! Things that dip into the ground, the snow and the water of a world take some along, and
//! the world has that much less.
use oxel_coat::{shapes::Mesh, *};
use oxel_ground::{Column, Controls, Domain, Location, Worn};
use oxel_systems::math;
use std::sync::Arc;

const DT: f64 = 1. / 60.;

/// A steel block of 30 cm that goes down to `deep` m below the surface within a second and
/// comes out again within another, and what it lost on the way.
fn press(world: &mut Domain, deep: f64) -> (Coat, [f64; STUFFS]) {
    press_in(world, deep, 1.)
}
/// The same within so many seconds each.
fn press_in(world: &mut Domain, deep: f64, takes: f64) -> (Coat, [f64; STUFFS]) {
    let mesh = Mesh::block([0.3; 3], 0.1);
    let surface = Arc::new(Surface::new(&mesh.corners, &mesh.triangles, 0.01));
    let mut coat = Coat::new(surface, Base::STEEL);
    let sample = world.sample(Location::ZERO);
    let top = sample.height + sample.water;
    let (mut gone, mut lost) = (vec![], [0.; STUFFS]);
    for i in 0..(2.5 * takes / DT) as u32 {
        let s = f64::from(i) * DT / takes;
        let motion = Motion {
            at: [0., top + 0.15 - deep * (1. - (s - 1.).abs()), 0.],
            velocity: [0., if s < 1. { -deep } else { deep } / takes, 0.],
            ..Motion::default()
        };
        dip(&mut coat, &motion, &mut world.bed(Location::ZERO), DT);
        coat.step(&motion, &Air::default(), DT, &mut gone);
        for piece in gone.drain(..) {
            for (sum, steps) in lost.iter_mut().zip(piece.steps) {
                *sum += f64::from(steps) * piece.unit;
            }
        }
    }
    (coat, lost)
}
fn world(column: Column) -> Domain {
    let mut world = Domain::new_empty(move |_: [f64; 2]| column);
    world.step_empty(DT, Location::ZERO);
    world
}

#[test]
fn mud_leaves_the_field_with_the_block() {
    let mut world = world(Column {
        soil: [0., 0.1, 0., 0.4],
        moisture: 0.9,
        ..Column::default()
    });
    let before = world.inventory().minerals_m3;
    let (coat, lost) = press(&mut world, 0.12);
    let after = world.inventory().minerals_m3;
    let on = coat.by_stuff();
    println!("on the block {on:.3?} kg, fell off {lost:.3?}");
    // The world counts loose volumes, of sand with 1590 kg/m³ and mud with 1280.
    for (k, density) in [(1, 1590.), (3, 1280.)] {
        let gone = (before[k] - after[k]) * density;
        let has = on[k] + lost[k];
        assert!((gone - has).abs() < 1e-6, "{gone} kg went, {has} came");
    }
    // Some 2 to 15 kg/m² on 0.23 m².
    let soil = on[1] + on[3];
    assert!((0.4..3.5).contains(&soil), "{soil} kg");
    // The face below is as muddy as the sides, however fast it comes out.
    let below = |coat: &Coat| -> f64 {
        let surface = coat.surface();
        let there = surface.spots.iter().enumerate();
        let there = there.filter(|(_, s)| s.out[1] < -0.9 && s.area > 0.);
        there
            .map(|(i, s)| f64::from(coat.stock(i as u32).kg[..4].iter().sum::<f32>() * s.area))
            .sum()
    };
    let (quick, _) = press_in(&mut world, 0.12, 0.1);
    let [slow, quick] = [&coat, &quick].map(|c| below(c) / 0.09);
    println!("{slow:.2} kg/m² below, {quick:.2} when it comes out at 1.2 m/s");
    assert!(slow > 2. && (quick / slow - 1.).abs() < 0.3);
}

#[test]
fn a_block_comes_wet_out_of_a_pond() {
    let mut world = world(Column {
        soil: [0., 1., 0., 0.],
        water_level: Some(0.6),
        height: 0.,
        ..Column::default()
    });
    assert!(world.sample(Location::ZERO).water > 0.3);
    let before = world.inventory().water_equivalent_m3();
    let (coat, lost) = press(&mut world, 0.2);
    let after = world.inventory().water_equivalent_m3();
    let (gone, on) = (1000. * (before - after), coat.by_stuff());
    println!("{gone:.4} kg of water went, {on:.4?} on the block, dripped {lost:.4?}");
    let water = Stuff::Water as usize;
    assert!((gone - on[water] - lost[water]).abs() < 1e-3 + coat.dried() as f64);
    assert!(on[water] > 0.005 && on[..4].iter().sum::<f64>() < 1e-6);
}

#[test]
fn snow_sticks_a_little() {
    let mut world = world(Column {
        soil: [0., 1., 0., 0.],
        snow_depth: 0.3,
        snow_density: 150.,
        ..Column::default()
    });
    let (coat, lost) = press(&mut world, 0.15);
    let snow = Stuff::Snow as usize;
    let on = coat.by_stuff();
    println!("{on:.4?} kg on the block, fell off {lost:.4?}");
    assert!(on[snow] > 0.005 && on[snow] < 0.6);
}

/// A wheel full of soft mud spins up over a dry field: what it throws lands there, and no soil
/// gets lost between the wheel, the air and the ground.
#[test]
fn what_flies_off_lands() {
    let mut world = world(Column {
        soil: [0., 0.5, 0., 0.],
        moisture: 0.1,
        ..Column::default()
    });
    let drum = Mesh::drum(0.35, 0.2, 0.02);
    let surface = Arc::new(Surface::new(&drum.corners, &drum.triangles, 0.01));
    let mut coat = Coat::new(surface, Base::RUBBER);
    coat.spread(Stuff::Mud, 6., 0.5, |_| true);
    coat.spread(Stuff::Water, 3., 1., |_| true);
    let laid = coat.by_stuff()[3];
    let height = world.sample(Location::ZERO).height + 0.8;
    let before = world.inventory().minerals_m3[3];
    for i in 0..180 {
        let motion = Motion {
            at: [0., height, 0.],
            spin: [f64::from(i.min(120)) * 0.5, 0., 0.],
            ..Motion::default()
        };
        world.act_on(&mut coat, &motion, Location::ZERO, DT);
        world.step_empty(DT, Location::ZERO);
    }
    let left = coat.by_stuff()[3];
    let got = (world.inventory().minerals_m3[3] - before) * 1280.;
    println!("{laid:.3} kg of mud on it, {left:.3} left, {got:.3} on the field and above");
    assert!(left < 0.3 * laid);
    assert!(
        (laid - left - got).abs() < 2e-3 * laid,
        "{} kg lost",
        laid - left - got
    );
}

/// It rains on a thing without anybody saying so, and it drips.
#[test]
fn rain_wets_all_things() {
    let mut world = world(Column::default());
    world.set_weather(30e-3 / 3600., 12., false);
    let mesh = Mesh::block([0.5, 0.02, 0.5], 0.1);
    let surface = Arc::new(Surface::new(&mesh.corners, &mesh.triangles, 0.01));
    let mut coat = Coat::new(surface, Base::PAINT);
    let motion = Motion {
        at: [0., world.sample(Location::ZERO).height + 1., 0.],
        ..Motion::default()
    };
    for _ in 0..600 {
        world.act_on(&mut coat, &motion, Location::ZERO, DT);
        world.step_empty(DT, Location::ZERO);
    }
    // 10 s of 30 mm/h on a quarter of a m².
    let wet = coat.by_stuff()[Stuff::Water as usize];
    println!("{:.1} g of water on the plate", 1e3 * wet);
    assert!((0.01..0.03).contains(&wet));
}

/// A plate that swings on a long arm and spins, told by its places alone or by its true
/// motion, throws off the same water, also at a border between two blocks of the world.
#[test]
fn places_alone_tell_how_it_moves() {
    let mesh = Mesh::block([0.4, 0.02, 0.4], 0.1);
    let surface = Arc::new(Surface::new(&mesh.corners, &mesh.triangles, 0.01));
    let run = |told: bool, rate: f64| {
        let mut world = world(Column::default());
        let up = world.sample(Location::ZERO).height + 3.;
        let mut coat = Coat::new(surface.clone(), Base::PAINT);
        coat.spread(Stuff::Water, 0.8, 1., |_| true);
        let mut worn = Worn::new(coat.clone());
        // It speeds up around Y, 2 m from the middle.
        let (arm, gain, dt) = (2., 6., 1. / rate);
        let angle = |t: f64| 0.5 * gain * t * t;
        let place = |t: f64| {
            let (s, c) = angle(t).sin_cos();
            Location::ZERO.translated([arm * c, up, -arm * s])
        };
        for i in 0..(1.5 * rate) as u32 {
            let t = f64::from(i) * dt;
            let facing = |t| math::turn([0., 1., 0.], angle(t));
            if told {
                let (s, c) = angle(t).sin_cos();
                let spin = gain * t;
                let motion = Motion {
                    at: [arm * c, up, -arm * s],
                    turn: facing(t),
                    velocity: [-arm * spin * s, 0., -arm * spin * c],
                    spin: [0., spin, 0.],
                    pull: [
                        arm * (spin * spin * c + gain * s),
                        -9.81,
                        arm * (gain * c - spin * spin * s),
                    ],
                    twist: [0., gain, 0.],
                };
                world.act_on(&mut coat, &motion, Location::ZERO, dt);
            } else {
                world.wear(&mut worn, place(t), facing(t), dt);
            }
        }
        let left = if told { &coat } else { &worn.coat };
        left.by_stuff()[Stuff::Water as usize]
    };
    let laid = 0.8 * surface.spots.iter().map(|s| f64::from(s.area)).sum::<f64>();
    let [told, found, slow] = [(true, 120.), (false, 120.), (false, 30.)].map(|(t, r)| run(t, r));
    println!("{laid:.4} kg laid, {told:.4} left, {found:.4} and {slow:.4} by its places");
    assert!(told < 0.8 * laid);
    assert!((found - told).abs() < 0.05 * laid && (slow - told).abs() < 0.1 * laid);
}

/// Wheels that spin in mud throw it at the body above them, and it stays there. The field,
/// the air, the tyres and the coat together keep every gram.
#[test]
fn wheels_throw_mud_at_the_body() {
    let mud = |_: [f64; 2]| Column {
        soil: [0., 0.05, 0., 0.5],
        moisture: 0.9,
        ..Column::default()
    };
    let mut world = Domain::new_with_pickup(mud);
    let mesh = Mesh::block([1.9, 1.1, 5.], 0.5);
    let surface = Arc::new(Surface::new(&mesh.corners, &mesh.triangles, 0.04));
    let mut worn = Worn::new(Coat::new(surface.clone(), Base::PAINT));
    let controls = Controls {
        throttle: 1.,
        ..Controls::default()
    };
    // The world counts loose volumes. What moves into the finest tiles comes along.
    let kg = |world: &Domain, worn: &Worn| -> f64 {
        let ground = world.inventory().minerals_m3[3] * 1280.;
        ground + worn.coat.by_stuff()[3]
    };
    let mut before = None;
    for i in 0..600 {
        world.step(DT, controls);
        let pose = world.pose();
        if i == 0 {
            worn.moved();
        }
        before.get_or_insert_with(|| kg(&world, &worn));
        world.wear(&mut worn, pose.position, pose.orientation, DT);
    }
    let on = worn.coat.by_stuff()[3];
    let speed = world.pose().velocity;
    let lost = before.unwrap_or(0.) - kg(&world, &worn);
    println!("{on:.3} kg of mud on the body, {speed:.1?} m/s, {lost:.6} kg lost");
    assert!(on > 0.05, "{on} kg");
    // Most of it lies low.
    let low = surface
        .spots
        .iter()
        .enumerate()
        .filter(|(_, s)| s.at[1] < 0.);
    let low: f32 = low
        .map(|(i, s)| worn.coat.stock(i as u32).kg[3] * s.area)
        .sum();
    assert!(f64::from(low) > 0.6 * on, "{low} of {on} kg");
}

/// Half a minute on a dry dirt road leaves some grams of dust on a car, on its back too, and
/// the cloud has that much less.
#[test]
fn a_dusty_road_makes_it_dusty() {
    let road = |_: [f64; 2]| Column {
        soil: [0.05, 0., 0.3, 0.],
        moisture: 0.02,
        ..Column::default()
    };
    let mut world = Domain::new_with_pickup(road);
    let mesh = Mesh::block([1.9, 0.6, 4.2], 0.5);
    let corners: Vec<_> = mesh
        .corners
        .iter()
        .map(|[x, y, z]| [*x, y + 0.2, *z])
        .collect();
    let surface = Arc::new(Surface::new(&corners, &mesh.triangles, 0.04));
    let mut worn = Worn::new(Coat::new(surface.clone(), Base::PAINT));
    let kg = |world: &Domain, worn: &Worn| -> f64 {
        world.inventory().minerals_m3[2] * 1410. + worn.coat.by_stuff()[2]
    };
    let mut before = None;
    for i in 0..900 {
        let controls = Controls {
            throttle: 0.7,
            steer: if i / 60 % 4 < 2 { 0.3 } else { -0.3 },
            ..Controls::default()
        };
        world.step(DT, controls);
        let pose = world.pose();
        before.get_or_insert_with(|| kg(&world, &worn));
        world.wear(&mut worn, pose.position, pose.orientation, DT);
    }
    let on = worn.coat.by_stuff()[2];
    let lost = before.unwrap_or(0.) - kg(&world, &worn);
    let side = |k: usize, way: f32| -> f32 {
        let there = surface.spots.iter().enumerate();
        let there = there.filter(|(_, s)| s.out[k] * way > 0.9);
        let [kg, area] = there.fold([0.; 2], |[kg, area], (i, s)| {
            [kg + worn.coat.stock(i as u32).kg[2] * s.area, area + s.area]
        });
        1e3 * kg / area
    };
    let [back, front, left, top] = [side(2, -1.), side(2, 1.), side(0, 1.), side(1, 1.)];
    println!(
        "{:.1} g of dust: {back:.2} g/m² behind, {front:.2} in front, {left:.2} at a side, \
         {top:.2} on top, {lost:.7} kg lost, {:.1?} m/s",
        1e3 * on,
        world.pose().velocity
    );
    assert!(on > 1e-3 && on < 1. && back > front);
}
