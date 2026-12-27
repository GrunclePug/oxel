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

/// How much of the paint of those texels one no longer sees.
fn hidden(coat: &Coat, there: impl Fn(&Spot) -> bool) -> f32 {
    let spots = coat.surface().spots.iter().enumerate();
    let spots = spots.filter(|(_, s)| s.area > 0. && there(s));
    let [seen, all] = spots.fold([0f32; 2], |[seen, all], (i, s)| {
        let depth: f32 = coat.stock(i as u32).hides().iter().sum();
        [seen + s.area * (1. - (-depth).exp()), all + s.area]
    });
    seen / all
}
/// The pickup of a world with coats on its wheels, and one on a box about as large as its
/// body from this height over its middle on.
struct Dressed {
    world: Domain,
    body: Worn,
    wheels: Vec<Worn>,
}
impl Dressed {
    fn new(ground: Column, [low, high]: [f32; 2]) -> Self {
        let mesh = Mesh::block([1.8, high - low, 4.6], 0.5);
        let lift = |[x, y, z]: &[f32; 3]| [*x, y + 0.5 * (low + high), *z];
        let corners: Vec<_> = mesh.corners.iter().map(lift).collect();
        let body = Arc::new(Surface::new(&corners, &mesh.triangles, 0.04));
        let drum = Mesh::drum(0.44, 0.28, 0.04);
        let drum = Arc::new(Surface::new(&drum.corners, &drum.triangles, 0.04));
        let mut world = Domain::new_with_pickup(move |_: [f64; 2]| ground);
        (0..4).for_each(|wheel| world.wheel_wears(wheel, oxel_ground::CoatLoad::default(), 0.));
        Self {
            world,
            body: Worn::new(Coat::new(body, Base::PAINT)),
            wheels: vec![Worn::new(Coat::new(drum, Base::RUBBER)); 4],
        }
    }
    /// Drive at so many m/s for so many ticks, with bends to both sides.
    fn drive(&mut self, fast: f64, ticks: usize) {
        for i in 0..ticks {
            let speed = math::norm(self.world.pose().velocity);
            let controls = Controls {
                throttle: (0.5 * (fast - speed)).clamp(0., 1.),
                steer: [0., 0.05, -0.05, 0., -0.05, 0.05][i / 100 % 6],
                ..Controls::default()
            };
            self.world.step(DT, controls);
            let pose = self.world.pose();
            let world = &mut self.world;
            world.wear(&mut self.body, pose.position, pose.orientation, DT);
            let body_load = self.body.coat.load();
            world.body_wears(oxel_ground::CoatLoad {
                kg: body_load.kg,
                first: body_load.first,
                second: body_load.second,
            });
            for (k, (worn, w)) in self.wheels.iter_mut().zip(&pose.wheels).enumerate() {
                world.wear(worn, w.position, w.orientation, DT);
                let load = worn.coat.load();
                world.wheel_wears(
                    k,
                    oxel_ground::CoatLoad {
                        kg: load.kg,
                        first: load.first,
                        second: load.second,
                    },
                    0.,
                );
            }
        }
    }
    /// All of a mineral, on the ground, in the air and on the coats, kg.
    fn all(&self, stuff: usize, density: f64) -> f64 {
        let worn = self.wheels.iter().chain([&self.body]);
        self.world.inventory().minerals_m3[stuff] * density
            + worn.map(|w| w.coat.by_stuff()[stuff]).sum::<f64>()
    }
    /// How much is hidden of what looks to the left, the right, back and front.
    fn sides(&self) -> [f32; 4] {
        [(0, 1f32), (0, -1.), (2, -1.), (2, 1.)]
            .map(|(k, way)| hidden(&self.body.coat, |s| s.out[k] * way > 0.9))
    }
}

/// Who drives through mud for a quarter of a minute has it on both sides, plain to see, and
/// on the wheels. The field, the air and the coats together keep every gram.
#[test]
fn mud_covers_both_sides_of_a_car() {
    let mud = Column {
        soil: [0., 0.05, 0.2, 0.5],
        moisture: 0.85,
        ..Column::default()
    };
    let mut car = Dressed::new(mud, [-0.35, 0.45]);
    car.drive(12., 1);
    let before = car.all(3, 1280.);
    car.drive(12., 900);
    let lost = before - car.all(3, 1280.);
    let ([left, right, back, front], on) = (car.sides(), car.body.coat.kg());
    let wheels: Vec<f64> = car.wheels.iter().map(|w| w.coat.kg()).collect();
    println!(
        "left {left:.2}, right {right:.2}, back {back:.2}, front {front:.2}; {on:.1} kg, \
         wheels {wheels:.2?} kg, {lost:.6} kg lost"
    );
    assert!(left.min(right) > 0.2 && left.max(right) < 2. * left.min(right));
    assert!(wheels.iter().all(|kg| *kg > 0.2), "{wheels:?}");
    assert!(lost.abs() < 1e-3 * on, "{lost} kg lost");
}

/// A minute on a dry dirt road leaves a film of dust on a car that one sees, most of it on its
/// back and none of it in lumps, and the cloud has that much less.
#[test]
fn a_dusty_road_makes_it_dusty() {
    let road = Column {
        soil: [0.05, 0.08, 0.65, 0.],
        moisture: 0.03,
        ..Column::default()
    };
    let mut car = Dressed::new(road, [-0.35, 1.1]);
    car.drive(13., 1);
    let before = car.all(2, 1410.);
    car.drive(13., 3600);
    let lost = before - car.all(2, 1410.);
    let [left, right, back, front] = car.sides();
    let coat = &car.body.coat;
    let high = hidden(coat, |s| s.out[2] < -0.9 && s.at[1] > 0.5);
    let thickest = (0..coat.surface().spots.len() as u32).map(|i| coat.deep(i));
    let thickest = thickest.fold(0., f32::max);
    println!(
        "left {left:.3}, right {right:.3}, back {back:.3}, {high:.3} high up, front {front:.3}; \
         {:.1} g, {:.2} mm at most, {lost:.7} kg lost",
        1e3 * coat.kg(),
        1e3 * thickest
    );
    assert!(back > 0.1 && high > 0.5 * back && back > front);
    assert!(lost.abs() < 1e-3 * coat.kg(), "{lost} kg lost");
}

/// On a clean dry asphalt road a moving wheel touches zero texels in `dip` and wakes zero tiles,
/// and in mud `dip` touches only the contact strip rather than walking the whole tyre surface.
#[test]
fn wheel_coat_touches_zero_texels_on_dry_road_and_only_contact_strip_in_mud() {
    let road = Column {
        asphalt: 1.,
        ..Column::default()
    };
    let mut clean = Dressed::new(road, [-0.35, 0.45]);
    clean.drive(10., 60);
    let mut road_dipped = 0usize;
    let mut road_awake = 0usize;
    for _ in 0..60 {
        clean.drive(10., 1);
        for w in &clean.wheels {
            let s = w.coat.stats();
            road_dipped += s.dipped_texels;
            road_awake += s.awake;
        }
    }
    assert_eq!(
        road_dipped, 0,
        "clean wheel on dry road dipped {road_dipped} texels"
    );
    assert_eq!(
        road_awake, 0,
        "clean wheel on dry road woke {road_awake} tiles"
    );

    let mud = Column {
        soil: [0., 0.05, 0.2, 0.5],
        moisture: 0.85,
        ..Column::default()
    };
    let mut muddy = Dressed::new(mud, [-0.35, 0.45]);
    muddy.drive(8., 120);
    let total_spots = muddy.wheels[0]
        .coat
        .surface()
        .spots
        .iter()
        .filter(|s| s.area > 0.)
        .count();
    let mut max_dipped = 0usize;
    let mut sum_dipped = 0usize;
    let mut sum_awake = 0usize;
    let ticks = 60usize;
    for _ in 0..ticks {
        muddy.drive(8., 1);
        for w in &muddy.wheels {
            let s = w.coat.stats();
            max_dipped = max_dipped.max(s.dipped_texels);
            sum_dipped += s.dipped_texels;
            sum_awake += s.awake;
        }
    }
    let avg_dipped = sum_dipped as f64 / (ticks * muddy.wheels.len()) as f64;
    let avg_awake = sum_awake as f64 / (ticks * muddy.wheels.len()) as f64;
    let total_tiles = muddy.wheels[0].coat.surface().tiles();
    // Across all sub-looks in a tick, dip touches only the contact strip — fewer texels than one
    // full walk of the tyre surface — and staggered scheduling keeps most tiles asleep.
    assert!(
        avg_dipped < total_spots as f64,
        "rolling wheel dipped {avg_dipped:.1} texels/tick (spots={total_spots}, max={max_dipped})"
    );
    assert!(
        avg_awake < 0.6 * total_tiles as f64,
        "too many tiles awake on average: {avg_awake:.1} / {total_tiles}"
    );
    let before = muddy.all(3, 1280.);
    for _ in 0..30 {
        muddy.world.step(
            DT,
            Controls {
                throttle: 0.4,
                ..Controls::default()
            },
        );
        let pose = muddy.world.pose();
        let mut items: Vec<_> = muddy
            .wheels
            .iter_mut()
            .zip(&pose.wheels)
            .map(|(worn, w)| (worn, w.position, w.orientation))
            .collect();
        muddy.world.wear_many(&mut items, DT);
    }
    let lost = before - muddy.all(3, 1280.);
    assert!(lost.abs() < 1e-6, "wear_many lost {lost} kg");
}
