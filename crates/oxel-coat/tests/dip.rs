//! What things take along from the ground and from water, and what they leave there.
use oxel_coat::{shapes::Mesh, *};
use oxel_systems::math::{Vec3, X, turn};
use std::sync::Arc;

/// Flat ground: what lies on it up to `ends` along z, and a firm road beyond, under water
/// where there is any. It has more of everything than anybody takes, and keeps books.
struct Flat {
    lies: Stock,
    ends: f64,
    water: f64,
    flow: Vec3,
    /// kg that came less those that went, on the ground and on the road.
    books: [[f64; STUFFS]; 2],
}
impl Flat {
    /// So much water for each kg of dry soil.
    fn soil(stuff: Stuff, water: f32) -> Self {
        let mut lies = Stock {
            soil: 1.,
            set: if water > 0.1 { 1. } else { 0. },
            ..Stock::default()
        };
        lies.kg[stuff as usize] = stuff.density() * stuff.loose();
        lies.kg[Stuff::Water as usize] = water * lies.kg[stuff as usize];
        Self {
            lies,
            ends: 1e9,
            water: f64::NEG_INFINITY,
            flow: [0.; 3],
            books: [[0.; STUFFS]; 2],
        }
    }
    fn side(&self, at: Vec3) -> usize {
        usize::from(at[2] > self.ends)
    }
    fn sum(&self) -> f64 {
        self.books.iter().flatten().sum()
    }
}
impl Bed for Flat {
    fn under(&self, at: Vec3) -> Option<Under> {
        Some(Under {
            ground: -at[1],
            water: self.water - at[1],
            flow: self.flow,
            murk: [0.; 4],
        })
    }
    fn top(&self, at: Vec3, deep: f32) -> (Stock, f32) {
        let lies = if self.side(at) == 0 {
            self.lies.scaled(deep)
        } else {
            Stock::default()
        };
        (lies, 15.)
    }
    fn take(&mut self, at: Vec3, kg: [f64; STUFFS]) -> [f64; STUFFS] {
        let side = self.side(at);
        (0..STUFFS).for_each(|k| self.books[side][k] -= kg[k]);
        kg
    }
    fn give(&mut self, at: Vec3, _: Vec3, kg: [f64; STUFFS]) {
        let side = self.side(at);
        (0..STUFFS).for_each(|k| self.books[side][k] += kg[k]);
    }
}
fn surface(mesh: &Mesh, pitch: f64) -> Arc<Surface> {
    Arc::new(Surface::new(&mesh.corners, &mesh.triangles, pitch))
}
/// No air that dries anything.
const DAMP: Air = Air {
    wind: [0.; 3],
    celsius: 15.,
    humidity: 1.,
    sun: Sunshine::NONE,
    clouds: &[],
};
/// kg on the part of a coat that is `there`, and that of the soil in it.
fn on(coat: &Coat, there: impl Fn(&Spot) -> bool) -> [f64; 2] {
    let surface = coat.surface();
    let spots = surface.spots.iter().enumerate();
    let spots = spots.filter(|(_, s)| s.area > 0. && there(s));
    spots.fold([0.; 2], |[all, soil], (i, s)| {
        let stock = coat.stock(i as u32);
        let kg = |m: f32| f64::from(m * s.area);
        [
            all + kg(stock.mass()),
            soil + kg(stock.kg[..4].iter().sum()),
        ]
    })
}
/// Press a box so many m into a bed and lift it out and up for three seconds.
fn press(bed: &mut Flat, deep: f64, dt: f64) -> Coat {
    let mut coat = Coat::new(surface(&Mesh::block([0.3; 3], 0.1), 0.01), Base::STEEL);
    let mut gone = vec![];
    let steps = (1. / dt) as usize;
    for i in 0..4 * steps {
        let s = i as f64 * dt;
        let sinks = if s < 1. { -deep } else { deep };
        let motion = Motion {
            at: [0., 0.15 - deep * (1. - (s - 1.).abs()), 0.],
            velocity: [0., sinks, 0.],
            ..Motion::default()
        };
        dip(&mut coat, &motion, bed, dt);
        coat.step(&motion, &DAMP, dt, &mut gone);
    }
    // What fell off again lies on the ground too.
    for p in &gone {
        bed.give(p.at, p.velocity, p.steps.map(|s| f64::from(s) * p.unit));
    }
    coat
}

/// Mud sticks to all that was in it, the sides as well as the bottom, and no higher.
#[test]
fn all_that_was_in_the_mud_is_muddy() {
    let mut mud = Flat::soil(Stuff::Mud, 0.38);
    let coat = press(&mut mud, 0.1, 1. / 60.);
    let [bottom, _] = on(&coat, |s| s.out[1] < -0.9);
    let [sides, _] = on(&coat, |s| s.out[1].abs() < 0.1 && s.at[1] < -0.05);
    let [above, _] = on(&coat, |s| s.at[1] > -0.03);
    println!("{bottom:.3} kg below, {sides:.3} on the sides, {above:.3} above");
    // More than 2 kg/m² on both.
    assert!(bottom > 2. * 0.09 && sides > 2. * 4. * 0.3 * 0.1 && above < 1e-9);
    assert!((coat.kg() + mud.sum()).abs() < 1e-6, "{} kg", mud.sum());
}

/// Dry sand does not stick, damp clay does less than mud, and dust stays as a thin film.
#[test]
fn it_depends_on_what_it_was() {
    let soil = |stuff, water| {
        let mut bed = Flat::soil(stuff, water);
        let coat = press(&mut bed, 0.1, 1. / 60.);
        assert!((coat.kg() + bed.sum()).abs() < 1e-6);
        let area = 0.09 + 4. * 0.3 * 0.1;
        on(&coat, |_| true)[1] / area
    };
    let sand = soil(Stuff::Sand, 0.);
    let dust = soil(Stuff::Dirt, 0.);
    let stiff = soil(Stuff::Mud, 0.2);
    let mud = soil(Stuff::Mud, 0.38);
    println!("kg/m²: sand {sand:.4}, dust {dust:.4}, stiff clay {stiff:.2}, mud {mud:.2}");
    assert!(sand < 0.01 && (0.005..0.2).contains(&dust));
    assert!(stiff < 0.3 * mud && mud > 2.);
}

/// The size of a step does not change what sticks.
#[test]
fn any_step_takes_the_same() {
    let kg = |rate: f64| press(&mut Flat::soil(Stuff::Mud, 0.38), 0.1, 1. / rate).kg();
    let all = [15., 60., 240.].map(kg);
    println!("{all:.3?} kg at 15, 60 and 240 Hz");
    assert!(all.iter().all(|kg| (kg / all[1] - 1.).abs() < 0.1));
}

/// A drum rolls out of the mud onto a road and leaves prints there that fade. Nothing gets
/// lost on the way.
#[test]
fn a_drum_carries_mud_onto_the_road() {
    let (radius, speed, dt) = (0.33f64, 4., 1. / 60.);
    let mut bed = Flat {
        ends: 2.,
        ..Flat::soil(Stuff::Mud, 0.38)
    };
    let mut coat = Coat::new(
        surface(&Mesh::drum(radius as f32, 0.2, 0.02), 0.01),
        Base::RUBBER,
    );
    let (mut gone, mut prints, mut way, mut full) = (vec![], [0.; 4], -1., 0.);
    while way < 2. + 4. * 2.07 {
        // 4 cm deep in the mud, and as flat as a tyre on the road.
        let sinks = if way < 2. { 0.04 } else { 0.008 };
        let motion = Motion {
            at: [0., radius - sinks, way],
            velocity: [0., 0., speed],
            spin: [speed / radius, 0., 0.],
            turn: turn(X, way / radius),
            ..Motion::default()
        };
        let before: f64 = bed.books[1].iter().sum();
        dip(&mut coat, &motion, &mut bed, dt);
        let left = bed.books[1].iter().sum::<f64>() - before;
        if way > 2. {
            prints[((way - 2.) / 2.07) as usize % 4] += left;
        } else {
            full = coat.kg();
        }
        coat.step(&motion, &DAMP, dt, &mut gone);
        way += speed * dt;
    }
    let sides = on(&coat, |s| s.out[0].abs() > 0.9)[1];
    let thrown: f64 = gone.iter().map(Piece::kg).sum();
    println!(
        "{full:.3} kg out of the mud, prints {prints:.3?}, thrown {thrown:.3}, on the sides {sides:.3}"
    );
    assert!((coat.kg() + bed.sum() + thrown).abs() < 1e-6);
    assert!(full > 0.4 && sides > 0.05);
    assert!(prints[0] > 1.5 * prints[1] && prints[1] > prints[2] && prints[2] > prints[3]);
    assert!(prints[0] > 0.1 * full);
}

/// Water washes mud off what moves in it, and what comes out is wet and drips.
#[test]
fn water_washes_and_wets() {
    let mut pond = Flat {
        water: 1.,
        ..Flat::soil(Stuff::Sand, 0.)
    };
    let mut coat = Coat::new(surface(&Mesh::block([0.3; 3], 0.1), 0.01), Base::PAINT);
    coat.spread(Stuff::Mud, 0.3, 0.5, |_| true);
    coat.spread(Stuff::Water, 0.1, 1., |_| true);
    let laid = on(&coat, |_| true)[1];
    let brought = coat.kg();
    let mut gone = vec![];
    let mut at = |coat: &mut Coat, height: f64, speed: [f64; 2], seconds: f64| {
        let steps = (seconds * 60.) as usize;
        for i in 0..steps {
            let s = i as f64 / 60.;
            let motion = Motion {
                at: [speed[0] * s, height + speed[1] * s, 0.],
                velocity: [speed[0], speed[1], 0.],
                ..Motion::default()
            };
            dip(coat, &motion, &mut pond, 1. / 60.);
            coat.step(&motion, &DAMP, 1. / 60., &mut gone);
        }
    };
    at(&mut coat, 0.5, [0., 0.], 10.);
    let still = on(&coat, |_| true)[1];
    at(&mut coat, 0.5, [4., 0.], 10.);
    let washed = on(&coat, |_| true)[1];
    at(&mut coat, 0.5, [0., 1.], 1.);
    let wet = coat.by_stuff()[Stuff::Water as usize];
    at(&mut coat, 1.5, [0., 0.], 20.);
    let later = coat.by_stuff()[Stuff::Water as usize];
    let dripped: f64 = gone.iter().map(|p| p.of(Stuff::Water)).sum();
    println!(
        "{laid:.3} kg of mud, {still:.3} at rest, {washed:.4} after 40 m; {wet:.3} kg of water, then {later:.3}, dripped {dripped:.3}"
    );
    assert!(still > 0.95 * laid && washed < 0.2 * laid);
    // Some 0.1 mm at 1 m/s on 0.54 m².
    assert!((0.03..0.2).contains(&wet) && later < wet && dripped > 0.);
    let thrown: f64 = gone.iter().map(Piece::kg).sum();
    assert!((coat.kg() - brought + pond.sum() + thrown).abs() < 1e-6);
}

/// Walking through a shallow puddle washes mud off a rubber boot while conserving mass.
#[test]
fn walking_through_a_puddle_washes_boots() {
    let mut puddle = Flat {
        water: 0.12,
        ..Flat::soil(Stuff::Sand, 0.)
    };
    let mut boot = Coat::new(
        surface(&Mesh::block([0.11, 0.14, 0.30], 0.04), 0.02),
        Base::RUBBER,
    );
    boot.spread(Stuff::Mud, 1.2, 0.5, |p| p[1] < 0.02);
    boot.spread(Stuff::Water, 0.4, 1., |p| p[1] < 0.02);
    let mud_before = boot.by_stuff()[Stuff::Mud as usize];
    let brought = boot.kg();
    let mut gone = vec![];
    let dt = 1. / 60.;
    // 4 seconds of walking steps through a 12 cm puddle at ~1.5 m/s.
    for i in 0..240 {
        let t = f64::from(i) * dt;
        let step_y = 0.08 + 0.06 * (t * std::f64::consts::TAU * 1.5).sin().max(0.);
        let step_vy = if (t * std::f64::consts::TAU * 1.5).sin() > 0. {
            0.06 * std::f64::consts::TAU * 1.5 * (t * std::f64::consts::TAU * 1.5).cos()
        } else {
            0.
        };
        let motion = Motion {
            at: [0., step_y, 1.5 * t],
            velocity: [0., step_vy, 1.5],
            ..Motion::default()
        };
        dip(&mut boot, &motion, &mut puddle, dt);
        boot.step(&motion, &DAMP, dt, &mut gone);
    }
    let mud_after = boot.by_stuff()[Stuff::Mud as usize];
    let thrown: f64 = gone.iter().map(Piece::kg).sum();
    assert!(
        mud_after < 0.4 * mud_before,
        "puddle should wash muddy boots: before={mud_before:.4} kg, after={mud_after:.4} kg"
    );
    assert!(
        (boot.kg() - brought + puddle.sum() + thrown).abs() < 1e-6,
        "mass conservation failed during puddle wash"
    );
}

/// A wheel that rolls on this ground for some seconds: what it throws in kg/s, and what it
/// carries in kg.
fn rolls(ground: Flat, speed: f64) -> [f64; 2] {
    const RADIUS: f64 = 0.44;
    const DT: f64 = 1. / 60.;
    let mut coat = Coat::new(surface(&Mesh::drum(0.44, 0.28, 0.04), 0.02), Base::RUBBER);
    let mut ground = ground;
    let (mut gone, mut kg) = (vec![], 0.);
    for i in 0..240 {
        let motion = Motion {
            at: [0., RADIUS - 0.03, speed * f64::from(i) * DT],
            turn: turn(X, speed / RADIUS * f64::from(i) * DT),
            velocity: [0., 0., speed],
            spin: [speed / RADIUS, 0., 0.],
            ..Motion::default()
        };
        dip(&mut coat, &motion, &mut ground, DT);
        coat.step(&motion, &DAMP, DT, &mut gone);
        let left: f64 = gone.drain(..).map(|p| p.kg()).sum();
        kg += if i < 120 { 0. } else { left };
    }
    [kg / (120. * DT), coat.kg()]
}
/// A wheel takes along what holds against its own spin, and no more. On dry dirt that is
/// next to nothing, since its dust is another matter. Mud coats it, thinner the faster it
/// goes, and lumps come loose from it all the time.
#[test]
fn a_wheel_is_no_conveyor_belt() {
    for speed in [6., 12., 22.] {
        let [throws, carries] = rolls(Flat::soil(Stuff::Dirt, 0.01), speed);
        println!("dry dirt at {speed} m/s: throws {throws:.3} kg/s, carries {carries:.3} kg");
        assert!(
            throws < 0.1 && carries < 0.05,
            "{throws} kg/s, {carries} kg"
        );
    }
    let [slow, usual, fast] = [3., 12., 22.].map(|v| rolls(Flat::soil(Stuff::Mud, 0.35), v));
    println!("mud at 3, 12 and 22 m/s: {slow:.2?} {usual:.2?} {fast:.2?}, kg/s and kg");
    assert!(slow[1] > 2. * usual[1] && usual[1] > fast[1] && usual[1] > 0.3);
    assert!((0.1..6.).contains(&usual[0]) && fast[0] > usual[0] && fast[0] < 20.);
}

#[test]
fn a_shoreline_stops_at_the_last_wet_spot() {
    struct Shore(Flat);
    impl Bed for Shore {
        fn under(&self, at: Vec3) -> Option<Under> {
            let mut u = self.0.under(at)?;
            if self.0.side(at) == 1 {
                u.water = f64::NEG_INFINITY;
            }
            Some(u)
        }
        fn top(&self, at: Vec3, deep: f32) -> (Stock, f32) {
            self.0.top(at, deep)
        }
        fn take(&mut self, at: Vec3, kg: [f64; STUFFS]) -> [f64; STUFFS] {
            self.0.take(at, kg)
        }
        fn give(&mut self, at: Vec3, v: Vec3, kg: [f64; STUFFS]) {
            self.0.give(at, v, kg);
        }
    }
    let mut pond = Shore(Flat {
        water: 1.,
        ends: -0.013,
        ..Flat::soil(Stuff::Sand, 0.)
    });
    let mesh = Mesh::block([0.35; 3], 0.1);
    let mut coat = Coat::new(surface(&mesh, 0.02), Base::PAINT);
    for y in [0.55, 1.4] {
        dip(
            &mut coat,
            &Motion {
                at: [0., y, 0.],
                velocity: [0., 1., 0.],
                ..Motion::default()
            },
            &mut pond,
            1. / 60.,
        );
    }
    assert!(coat.kg() > 0.002);
    assert_eq!(on(&coat, |s| f64::from(s.at[2]) > pond.0.ends)[0], 0.);
    assert_eq!(pond.0.books[1][Stuff::Water as usize], 0.);
    assert!((coat.kg() + pond.0.sum()).abs() < 1e-9);
}

#[test]
fn crossing_the_waterline_again_only_tops_up_the_film() {
    let mut pond = Flat {
        water: 1.,
        ..Flat::soil(Stuff::Sand, 0.)
    };
    let mut coat = Coat::new(surface(&Mesh::block([0.24; 3], 0.1), 0.02), Base::PAINT);
    let mut first = 0.;
    for pass in 0..8 {
        for y in [0.5, 1.5] {
            let motion = Motion {
                at: [0., y, 0.],
                velocity: [6., 0.9, 0.],
                ..Motion::default()
            };
            dip(&mut coat, &motion, &mut pond, 1. / 30.);
        }
        if pass == 0 {
            first = coat.kg();
        }
    }
    let film = first / coat.surface().area();
    assert!((0.04..0.23).contains(&film), "{film} kg per square metre");
    assert!(coat.kg() <= first * 1.02, "{first} to {} kg", coat.kg());
    assert!((coat.kg() + pond.sum()).abs() < 1e-9);
}

#[test]
fn moving_out_of_a_pond_releases_the_drying_mask() {
    let mut pond = Flat {
        water: 1.,
        ..Flat::soil(Stuff::Sand, 0.)
    };
    let mut coat = Coat::new(surface(&Mesh::block([0.24; 3], 0.1), 0.02), Base::PAINT);
    coat.spread(Stuff::Water, 0.03, 1., |_| true);
    let motion = Motion {
        at: [0., 0.5, 0.],
        ..Motion::default()
    };
    dip(&mut coat, &motion, &mut pond, 1. / 60.);
    let dry = Air {
        humidity: 0.2,
        wind: [10., 0., 0.],
        sun: Sunshine {
            beam: 400.,
            ..Sunshine::NONE
        },
        ..DAMP
    };
    let mut gone = vec![];
    for _ in 0..60 {
        coat.step(&motion, &dry, 1. / 60., &mut gone);
    }
    assert_eq!(coat.dried(), 0);
    assert!(gone.is_empty());
    coat.moved();
    let motion = Motion {
        at: [0., 3., 0.],
        ..Motion::default()
    };
    dip(&mut coat, &motion, &mut pond, 1. / 60.);
    for _ in 0..300 {
        coat.step(&motion, &dry, 1. / 60., &mut gone);
    }
    assert!(coat.dried() > 0, "a moved coat dried nothing");
}

/// Wet a clean plate slowly enough for the retained drops to dominate.
#[test]
fn clean_glass_holds_less_than_paint_or_trim() {
    let panel = surface(&Mesh::block([0.4, 0.5, 0.015], 0.1), 0.01);
    let retained = |base| {
        let mut pond = Flat {
            water: 1.,
            ..Flat::soil(Stuff::Sand, 0.)
        };
        let mut c = Coat::new(panel.clone(), base);
        for y in [0.5, 1.5] {
            dip(
                &mut c,
                &Motion {
                    at: [0., y, 0.],
                    ..Motion::default()
                },
                &mut pond,
                1. / 60.,
            );
        }
        let side = |s: &Spot| s.out[2].abs() > 0.99;
        let area = panel
            .spots
            .iter()
            .filter(|s| side(s))
            .map(|s| f64::from(s.area))
            .sum::<f64>();
        assert!((c.kg() + pond.sum()).abs() < 1e-9);
        1000. * on(&c, side)[0] / area
    };
    let [glass, paint, rubber, steel] =
        [Base::GLASS, Base::PAINT, Base::RUBBER, Base::STEEL].map(retained);
    println!(
        "vertical panel g/m² glass {glass:.2}, paint {paint:.2}, tyre {rubber:.2}, steel {steel:.2}"
    );
    assert!((25.0..36.0).contains(&glass));
    assert!((40.0..78.0).contains(&paint));
    assert!((55.0..100.0).contains(&rubber));
    assert!((36.0..80.0).contains(&steel));
}

/// A tyre resting in a steady current still sees its entire duration.
/// Wear at the same relative speed must match a tyre drawn through still water.
#[test]
fn the_current_takes_its_share_even_when_the_tyre_rests() {
    let panel = surface(&Mesh::block([0.22, 0.18, 0.09], 0.07), 0.02);
    for rate in [30, 60, 144] {
        let mut losses = vec![];
        for speed in [0., 1.] {
            let mut pond = Flat {
                water: 1.,
                flow: [speed - 1., 0., 0.],
                ..Flat::soil(Stuff::Sand, 0.)
            };
            let mut coat = Coat::new(panel.clone(), Base::RUBBER);
            coat.spread(Stuff::Mud, 1., 0.5, |_| true);
            let before = coat.kg();
            let motion = Motion {
                at: [0., 0.5, 0.],
                velocity: [speed, 0., 0.],
                ..Motion::default()
            };
            let dt = 1. / f64::from(rate);
            for _ in 0..4 * rate {
                dip(&mut coat, &motion, &mut pond, dt);
            }
            let left = coat.by_stuff()[Stuff::Mud as usize];
            assert!((coat.kg() - before + pond.sum()).abs() < 1e-6);
            losses.push(1. - left / before);
        }
        println!(
            "{rate} Hz current wore {:.1}%, moving tyre {:.1}%",
            100. * losses[0],
            100. * losses[1]
        );
        assert!(losses[0] > 0.4 && (losses[0] - losses[1]).abs() < 0.04);
    }
}

#[test]
fn a_gentle_current_picks_up_sand_before_clay_or_gravel() {
    let panel = surface(&Mesh::block([0.22, 0.18, 0.09], 0.07), 0.02);
    for rate in [30, 60, 144] {
        let losses = [Stuff::Sand, Stuff::Mud, Stuff::Gravel].map(|stuff| {
            let mut pond = Flat {
                water: 1.,
                ..Flat::soil(Stuff::Sand, 0.)
            };
            let mut coat = Coat::new(panel.clone(), Base::RUBBER);
            coat.spread(stuff, 1., 0.5, |_| true);
            let before = coat.kg();
            let motion = Motion {
                at: [0., 0.5, 0.],
                velocity: [0.12, 0., 0.],
                ..Motion::default()
            };
            for _ in 0..rate {
                dip(&mut coat, &motion, &mut pond, 1. / f64::from(rate));
            }
            assert!((coat.kg() - before + pond.sum()).abs() < 1e-6);
            1. - coat.by_stuff()[stuff as usize] / before
        });
        // 1.83 Pa over a thin exposed layer. The single-grain pick-up
        // law for 0.85 mm sand gives 0.55 kg/m²/s. Gravel stays put.
        println!("{rate} Hz grain losses {losses:.5?}");
        assert!((0.52..0.58).contains(&losses[0]));
        assert!(losses[1] < 0.002 && losses[2] < 0.0001);
    }
}

/// At a diagonal a pickup's horizontal box can cover more than four
/// thousand cells even though only one narrow channel holds water.
#[test]
fn one_wet_row_survives_a_wide_sweep() {
    struct Channel {
        bed: Flat,
        grid: Option<f64>,
    }
    impl Bed for Channel {
        fn grid(&self) -> Option<(f64, [f64; 2])> {
            self.grid.map(|side| (side, [0.; 2]))
        }
        fn under(&self, at: Vec3) -> Option<Under> {
            let mut u = self.bed.under(at)?;
            if !(0.07..0.14).contains(&at[2]) {
                u.water = f64::NEG_INFINITY;
            }
            Some(u)
        }
        fn top(&self, at: Vec3, deep: f32) -> (Stock, f32) {
            self.bed.top(at, deep)
        }
        fn take(&mut self, at: Vec3, kg: [f64; STUFFS]) -> [f64; STUFFS] {
            assert!((0.07..0.14).contains(&at[2]), "{at:?}");
            self.bed.take(at, kg)
        }
        fn give(&mut self, at: Vec3, v: Vec3, kg: [f64; STUFFS]) {
            self.bed.give(at, v, kg);
        }
    }
    let skin = surface(&Mesh::block([5., 0.08, 5.], 0.5), 0.039);
    // Exercise both the shared read-only scan and direct spot queries.
    assert!(skin.tiles() >= 384);
    let picked_up = |grid| {
        let mut coat = Coat::new(skin.clone(), Base::PAINT);
        let mut pond = Channel {
            bed: Flat {
                water: 0.6,
                ..Flat::soil(Stuff::Sand, 0.)
            },
            grid,
        };
        for y in [0.45, 0.85] {
            let motion = Motion {
                at: [0., y, 0.],
                velocity: [0., 1., 0.],
                ..Motion::default()
            };
            dip(&mut coat, &motion, &mut pond, 1. / 60.);
        }
        assert!(coat.kg() > 0.002, "missed the channel at {grid:?} m");
        assert_eq!(
            on(&coat, |s| !(0.07..0.14).contains(&f64::from(s.at[2])))[0],
            0.
        );
        assert!((coat.kg() + pond.bed.sum()).abs() < 1e-9);
        state::encode(&coat).expect("coat state")
    };
    let exact = picked_up(None);
    assert!(picked_up(Some(0.07)) == exact);
    // Even when the fine grid exceeds the scratch budget.
    assert!(picked_up(Some(0.01)) == exact);
}

/// A muddy tyre rolling clear of the bottom in a deep stream. A fully
/// submerged clean film does not evaporate, exchange, or need a texel pass.
/// A falling water level must wake the same wheel on its very next turn.
#[test]
fn a_submerged_wheel_washes_clean_and_sleeps_until_it_surfaces() {
    struct Pool {
        bed: Flat,
        bank: bool,
        reads: std::cell::Cell<usize>,
    }
    impl Bed for Pool {
        fn grid(&self) -> Option<(f64, [f64; 2])> {
            Some((0.14, [0.; 2]))
        }
        fn under(&self, at: Vec3) -> Option<Under> {
            self.reads.set(self.reads.get() + 1);
            let mut under = self.bed.under(at)?;
            if self.bank && at[0] > 0.05 {
                under.water = f64::NEG_INFINITY;
            }
            Some(under)
        }
        fn top(&self, at: Vec3, deep: f32) -> (Stock, f32) {
            self.bed.top(at, deep)
        }
        fn take(&mut self, at: Vec3, kg: [f64; STUFFS]) -> [f64; STUFFS] {
            self.bed.take(at, kg)
        }
        fn give(&mut self, at: Vec3, velocity: Vec3, kg: [f64; STUFFS]) {
            self.bed.give(at, velocity, kg);
        }
    }
    let surface = surface(&Mesh::drum(0.44, 0.28, 0.04), 0.04);
    for hz in [30, 60, 144] {
        let mut coat = Coat::new(surface.clone(), Base::RUBBER);
        coat.spread(Stuff::Mud, 2., 0.5, |_| true);
        coat.spread(Stuff::Water, 0.7, 1., |_| true);
        let mut pool = Pool {
            bed: Flat {
                water: 2.,
                ..Flat::soil(Stuff::Mud, 0.)
            },
            bank: false,
            reads: 0.into(),
        };
        let start = coat.kg();
        let dt = 1. / f64::from(hz);
        let spin = 4. * std::f64::consts::PI;
        let speed = spin * 0.44;
        let mut gone = Vec::new();
        let mut motion = Motion {
            at: [0., 1., 0.],
            velocity: [0., 0., speed],
            spin: [spin, 0., 0.],
            ..Motion::default()
        };
        for _ in 0..2 * hz {
            dip(&mut coat, &motion, &mut pool, dt);
            coat.step(&motion, &DAMP, dt, &mut gone);
            motion = motion.after(dt);
        }
        let left = coat.by_stuff()[Stuff::Mud as usize];
        println!("{hz} Hz, {left:.6} kg of mud after four revolutions");
        assert!(left < 1e-6, "{left} kg of mud after four revolutions");
        let wet = coat.steps();
        let revision = coat.revision();
        for _ in 0..hz {
            pool.reads.set(0);
            let exchange = dip(&mut coat, &motion, &mut pool, dt);
            coat.step(&motion, &DAMP, dt, &mut gone);
            assert_eq!(exchange, Dipped::default());
            assert_eq!(coat.stats().dipped_tiles, 0);
            assert!((1..=120).contains(&pool.reads.get()));
            assert_eq!(coat.stats().dipped_texels, 0);
            assert_eq!(coat.stats().rounds, 0);
            assert_eq!(coat.revision(), revision);
            motion = motion.after(dt);
        }
        assert!(gone.is_empty());
        assert_eq!(coat.steps(), wet);
        assert!((coat.kg() + pool.bed.sum() - start).abs() < 1e-6);
        // A stray crumb gets washed off too, even in the same pool.
        let spot = surface.open.iter().position(|&v| v != 0).unwrap();
        assert_eq!(coat.put(spot as u32, Stuff::Mud, 20, 0.5), 0);
        for _ in 0..hz {
            dip(&mut coat, &motion, &mut pool, dt);
            coat.step(&motion, &DAMP, dt, &mut gone);
            motion = motion.after(dt);
        }
        assert_eq!(coat.steps()[Stuff::Mud as usize], 0);
        assert_eq!(coat.stats().dipped_tiles, 0);
        assert!((coat.kg() + pool.bed.sum() - start - 20. * surface.unit()).abs() < 1e-6);
        // One side of the tyre emerges. The centre is still under water.
        pool.bank = true;
        dip(&mut coat, &motion, &mut pool, dt);
        assert!(coat.stats().dipped_texels > 0);
        coat.step(&motion, &DAMP, dt, &mut gone);
        assert!(coat.stats().awake > 0);
    }
}

#[test]
fn spinning_no_slip_grid_contact_matches_spot_velocity_across_rates() {
    struct PinBed {
        grid: bool,
        anchor_xz: [f64; 2],
        flat: Flat,
    }
    impl Bed for PinBed {
        fn grid(&self) -> Option<(f64, [f64; 2])> {
            self.grid.then_some((
                0.016,
                [0.008 - self.anchor_xz[0], 0.008 - self.anchor_xz[1]],
            ))
        }
        fn under(&self, at: Vec3) -> Option<Under> {
            let ground = if (at[0] - self.anchor_xz[0]).abs() < 0.008
                && (at[2] - self.anchor_xz[1]).abs() < 0.008
            {
                -at[1]
            } else {
                -1. - at[1]
            };
            Some(Under {
                ground,
                water: f64::NEG_INFINITY,
                flow: [0.; 3],
                murk: [0.; 4],
            })
        }
        fn top(&self, at: Vec3, deep: f32) -> (Stock, f32) {
            self.flat.top(at, deep)
        }
        fn take(&mut self, at: Vec3, kg: [f64; STUFFS]) -> [f64; STUFFS] {
            self.flat.take(at, kg)
        }
        fn give(&mut self, at: Vec3, velocity: Vec3, kg: [f64; STUFFS]) {
            self.flat.give(at, velocity, kg);
        }
    }

    let mesh = Mesh::block([0.16, 0.02, 0.04], 0.04);
    let surf = Arc::new(Surface::new(&mesh.corners, &mesh.triangles, 0.02));
    let anchor = surf
        .spots
        .iter()
        .filter(|s| s.area > 0. && s.out[1] < -0.99)
        .min_by(|a, b| {
            a.at[0]
                .total_cmp(&b.at[0])
                .then(a.at[2].abs().total_cmp(&b.at[2].abs()))
        })
        .expect("bottom corner spot")
        .at;
    let anchor_xz = [f64::from(anchor[0]), f64::from(anchor[2])];
    assert!(
        anchor_xz[0].abs() > 0.05,
        "anchor spot must sit off tile centre so spin differentiates spot vs tile velocity"
    );
    let omega = 15.;
    let velocity = [-omega * anchor_xz[1], 0., omega * anchor_xz[0]];
    for hz in [30u32, 60, 144] {
        let dt = 1. / f64::from(hz);
        let half = 0.5 * dt;
        let mut grid_coat = Coat::new(surf.clone(), Base::RUBBER);
        let mut plain_coat = Coat::new(surf.clone(), Base::RUBBER);
        let mut grid_bed = PinBed {
            grid: true,
            anchor_xz,
            flat: Flat::soil(Stuff::Mud, 0.35),
        };
        let mut plain_bed = PinBed {
            grid: false,
            anchor_xz,
            flat: Flat::soil(Stuff::Mud, 0.35),
        };
        // Start half a step behind identity so mid-step (s = 0.5 * dt, looks == 1)
        // has turn == identity and exact zero instantaneous velocity at `anchor`.
        let motion = Motion {
            at: [-velocity[0] * half, 0.005, -velocity[2] * half],
            turn: turn([0., 1., 0.], -omega * half),
            velocity,
            spin: [0., omega, 0.],
            ..Motion::default()
        };
        let mut grid_took = 0.;
        let mut plain_took = 0.;
        for _ in 0..32 {
            grid_took += dip(&mut grid_coat, &motion, &mut grid_bed, dt).took[Stuff::Mud as usize];
            plain_took +=
                dip(&mut plain_coat, &motion, &mut plain_bed, dt).took[Stuff::Mud as usize];
        }
        assert!(
            grid_coat.stats().dipped_texels > 0 && plain_coat.stats().dipped_texels > 0,
            "anchor spot must stay in ground contact at {hz} Hz"
        );
        assert_eq!(
            plain_took, 0.,
            "no-slip non-grid contact must not transfer soil at {hz} Hz"
        );
        assert_eq!(
            grid_took, 0.,
            "no-slip grid contact must match spot velocity (0 m/s) at {hz} Hz, took {grid_took:.6} kg"
        );
        let lift = Motion {
            at: [0., 0.05, 0.],
            ..Motion::default()
        };
        assert!(
            dip(&mut grid_coat, &lift, &mut grid_bed, dt).took[Stuff::Mud as usize] > 0.,
            "lifting anchor spot out of mud must confirm prior ground contact at {hz} Hz"
        );
    }
}

#[test]
fn submerged_coat_wakes_at_bank_on_slow_translation_across_rates() {
    struct BankPool {
        bed: Flat,
        bank: bool,
        reads: std::cell::Cell<usize>,
    }
    impl Bed for BankPool {
        fn grid(&self) -> Option<(f64, [f64; 2])> {
            Some((0.14, [0.; 2]))
        }
        fn under(&self, at: Vec3) -> Option<Under> {
            self.reads.set(self.reads.get() + 1);
            let mut under = self.bed.under(at)?;
            if self.bank && at[0] > 0.05 {
                under.water = f64::NEG_INFINITY;
            }
            Some(under)
        }
        fn top(&self, at: Vec3, deep: f32) -> (Stock, f32) {
            self.bed.top(at, deep)
        }
        fn take(&mut self, at: Vec3, kg: [f64; STUFFS]) -> [f64; STUFFS] {
            self.bed.take(at, kg)
        }
        fn give(&mut self, at: Vec3, velocity: Vec3, kg: [f64; STUFFS]) {
            self.bed.give(at, velocity, kg);
        }
    }

    let surf = surface(&Mesh::drum(0.44, 0.28, 0.04), 0.04);
    for hz in [30u32, 60, 144] {
        let dt = 1. / f64::from(hz);
        let mut coat = Coat::new(surf.clone(), Base::RUBBER);
        let mut pool = BankPool {
            bed: Flat {
                water: 2.,
                ..Flat::soil(Stuff::Mud, 0.)
            },
            bank: false,
            reads: 0.into(),
        };
        let mut motion = Motion {
            at: [0., 1., 0.],
            velocity: [0., 0., 0.5],
            ..Motion::default()
        };
        let mut gone = Vec::new();
        let mut refreshed = false;
        for _ in 0..2 * hz {
            pool.reads.set(0);
            dip(&mut coat, &motion, &mut pool, dt);
            coat.step(&motion, &DAMP, dt, &mut gone);
            motion = motion.after(dt);
            if coat.is_calm(&motion, &DAMP, dt)
                && coat.stats().dipped_tiles == 0
                && pool.reads.get() > 1
            {
                refreshed = true;
                break;
            }
        }
        assert!(
            refreshed,
            "submerged wheel should sleep and refresh at {hz} Hz before bank"
        );
        pool.bank = true;
        dip(&mut coat, &motion, &mut pool, dt);
        assert!(
            coat.stats().dipped_texels > 0,
            "slow 0.5 m/s submerged coat missed bank on first step at {hz} Hz"
        );
        coat.step(&motion, &DAMP, dt, &mut gone);
        assert!(
            coat.stats().awake > 0,
            "coat must wake once bank exposes edge at {hz} Hz"
        );
    }
}

#[test]
fn water_column_boundary_erodes_moving_side_and_bills_each_column() {
    struct SplitStream {
        grid: bool,
        debits: [f64; 2],
        credits: [f64; 2],
        flow_right: Vec3,
        murk_right: [f64; 4],
    }
    impl Bed for SplitStream {
        fn grid(&self) -> Option<(f64, [f64; 2])> {
            self.grid.then_some((0.1, [0.; 2]))
        }
        fn under(&self, at: Vec3) -> Option<Under> {
            let right = at[0] >= 0.;
            Some(Under {
                ground: -1. - at[1],
                water: 1. - at[1],
                flow: if right { self.flow_right } else { [0.; 3] },
                murk: if right { self.murk_right } else { [0.; 4] },
            })
        }
        fn top(&self, _: Vec3, _: f32) -> (Stock, f32) {
            (Stock::default(), 15.)
        }
        fn take(&mut self, at: Vec3, kg: [f64; STUFFS]) -> [f64; STUFFS] {
            let side = usize::from(at[0] >= 0.);
            self.debits[side] += kg[Stuff::Water as usize];
            kg
        }
        fn give(&mut self, at: Vec3, _: Vec3, kg: [f64; STUFFS]) {
            let side = usize::from(at[0] >= 0.);
            self.credits[side] += kg[Stuff::Mud as usize];
        }
    }

    let surf = surface(&Mesh::block([0.08, 0.02, 0.08], 0.04), 0.02);
    let motion = Motion::default();
    for grid in [true, false] {
        let mut coat = Coat::new(surf.clone(), Base::PAINT);
        coat.spread(Stuff::Mud, 2., 0.5, |p| p[1] > 0.);
        let mut bed = SplitStream {
            grid,
            debits: [0.; 2],
            credits: [0.; 2],
            flow_right: [2., 0., 0.],
            murk_right: [0.; 4],
        };
        let left_before: f32 = surf
            .spots
            .iter()
            .enumerate()
            .filter(|(_, s)| s.out[1] > 0.9 && s.at[0] < 0.)
            .map(|(i, _)| coat.soil_kg(i as u32))
            .sum();
        let right_before: f32 = surf
            .spots
            .iter()
            .enumerate()
            .filter(|(_, s)| s.out[1] > 0.9 && s.at[0] >= 0.)
            .map(|(i, _)| coat.soil_kg(i as u32))
            .sum();
        for _ in 0..30 {
            dip(&mut coat, &motion, &mut bed, 1. / 30.);
        }
        let left_after: f32 = surf
            .spots
            .iter()
            .enumerate()
            .filter(|(_, s)| s.out[1] > 0.9 && s.at[0] < 0.)
            .map(|(i, _)| coat.soil_kg(i as u32))
            .sum();
        let right_after: f32 = surf
            .spots
            .iter()
            .enumerate()
            .filter(|(_, s)| s.out[1] > 0.9 && s.at[0] >= 0.)
            .map(|(i, _)| coat.soil_kg(i as u32))
            .sum();
        assert!(
            (left_before - left_after).abs() < 1e-4,
            "still side (grid={grid}) must not erode (before={left_before}, after={left_after})"
        );
        assert!(
            right_after < 0.85 * right_before && bed.credits[1] > 0.,
            "2 m/s side (grid={grid}) must erode and credit right column (before={right_before}, after={right_after}, credits={:?})",
            bed.credits,
        );

        let mut clean = Coat::new(surf.clone(), Base::PAINT);
        let mut murky_bed = SplitStream {
            grid,
            debits: [0.; 2],
            credits: [0.; 2],
            flow_right: [0.; 3],
            murk_right: [0., 0., 0., 0.1],
        };
        dip(&mut clean, &motion, &mut murky_bed, 1. / 60.);
        assert!(
            murky_bed.debits[0] > 0. && murky_bed.debits[1] > 0.,
            "wet_quarter (grid={grid}) must debit both columns ({:?})",
            murky_bed.debits,
        );
        let left_mud: f32 = surf
            .spots
            .iter()
            .enumerate()
            .filter(|(_, s)| s.out[1] > 0.9 && s.at[0] < 0.)
            .map(|(i, _)| clean.soil_kg(i as u32))
            .sum();
        let right_mud: f32 = surf
            .spots
            .iter()
            .enumerate()
            .filter(|(_, s)| s.out[1] > 0.9 && s.at[0] >= 0.)
            .map(|(i, _)| clean.soil_kg(i as u32))
            .sum();
        assert_eq!(
            left_mud, 0.,
            "clear side (grid={grid}) must not receive murk from right column"
        );
        assert!(
            right_mud > 0.,
            "wet_quarter (grid={grid}) must pick up murk on the x >= 0 side"
        );
    }
}
