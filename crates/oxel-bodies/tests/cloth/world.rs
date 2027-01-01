//! Cloths in a world: on ground and bodies, in its wind, on hooks and pegs.
use glam::{DQuat, DVec3, Vec3A};
use oxel_bodies::cloth::{
    Cloth, Clothes, Fabric, Form, Net, Sheet, To, Weave, cord, near::crossed,
};
use oxel_bodies::{Bodies, Pose, Shape, Solid};
use oxel_ground::{Column, Domain, Location, Wind, systems::Slot};

const TICK: f64 = 1. / 60.;

struct Yard {
    world: Domain,
    bodies: Bodies,
    clothes: Clothes,
}
/// Bare ground that rises by a tenth.
fn yard() -> Yard {
    let slope = |[x, _]: [f64; 2]| Column {
        height: 0.1 * x,
        ..Column::default()
    };
    let mut world = Domain::new_box(slope, [[-2.25; 2], [2.25; 2]]);
    let bodies = Bodies::join(&mut world);
    let clothes = Clothes::join(&mut world);
    Yard {
        world,
        bodies,
        clothes,
    }
}
impl Yard {
    fn run(&mut self, seconds: f64) {
        for _ in 0..(seconds / TICK).round() as usize {
            self.world.step_empty(TICK, Location::ZERO);
        }
    }
    fn chest(&mut self, half: f64, at: [f64; 3]) -> Slot {
        let wood = Solid::new(Shape::cuboid([half; 3]), 400.);
        let chest = self.bodies.add(
            &mut self.world,
            wood,
            Pose::at(Location::new(at[0], at[1], at[2])),
        );
        self.clothes.lie_on(&mut self.world, &self.bodies, chest);
        chest
    }
    /// 1.6 m of canvas.
    fn canvas(&mut self, middle: DVec3) -> Slot {
        let f = Fabric::canvas();
        let cut = Weave::new(Sheet::rectangle([17, 17], 0.1, &f), f);
        let cloth = Cloth::new(cut, |p| middle + DVec3::new(p.x, 0., p.y));
        self.clothes.add(&mut self.world, cloth, Location::ZERO)
    }
    fn place(&self, body: Slot) -> DVec3 {
        DVec3::from_array(
            self.bodies
                .pose(&self.world, body)
                .expect("a body that is there")
                .at
                .relative_to(Location::ZERO),
        )
    }
    /// Pin its corners where they are.
    fn pin(&mut self, sheet: Slot) {
        for k in self.see(sheet, corners) {
            let x = self.see(sheet, |c| c.x[k]);
            let to = To::Place(Location::new(x.x, x.y, x.z));
            self.clothes
                .tie(&mut self.world, sheet, k, to, 0., f32::INFINITY);
        }
    }
    /// How far a body shows through a cloth as that is drawn, m.
    fn shows(&self, sheet: Slot, net: &Net, body: Slot, form: &Form) -> f32 {
        let (mut places, mut normals) = (vec![], vec![]);
        let from = self
            .clothes
            .lay(&self.world, sheet, net, &mut places, &mut normals);
        let pose = self
            .bodies
            .pose(&self.world, body)
            .expect("a body that is there");
        let back = DQuat::from_array(pose.turn).inverse();
        let off =
            back * DVec3::from_array(from.expect("a cloth that is there").relative_to(pose.at));
        let own = |p: &Vec3A| (off + back * p.as_dvec3()).as_vec3a();
        let own: Vec<Vec3A> = places.iter().map(own).collect();
        let sides = net.sides.iter();
        let deep = sides.map(|t| form.shows(t.map(|k| own[k as usize])));
        deep.fold(0., f32::max)
    }
    fn see<R>(&self, cloth: Slot, with: impl FnOnce(&Cloth) -> R) -> R {
        self.clothes
            .see(&self.world, cloth, |c, _| with(c))
            .expect("a cloth that is there")
    }
}
fn corners(c: &Cloth) -> [usize; 4] {
    [(0, 0), (16, 0), (0, 16), (16, 16)].map(|(i, j)| c.weave.at(i, j))
}
fn crossings(c: &Cloth) -> usize {
    crossed(&c.weave.sheet, &c.x, |k| c.weave.at(k % 17, k / 17))
}

#[test]
fn it_lies_on_a_chest_and_on_the_ground_until_the_wind_comes() {
    let mut y = yard();
    let chest = y.chest(0.2, [0.1, 0.23, 0.]);
    y.run(1.);
    let sheet = y.canvas(DVec3::new(0.1, 0.6, 0.));
    y.run(10.);
    assert!(y.see(sheet, Cloth::rests), "it never rests");
    let stood = y.place(chest);
    let was = y.see(sheet, |c| {
        assert_eq!(crossings(c), 0);
        // Peirce bending length c = (B / (w * g))^(1/3) (Peirce 1930; ASTM D1388): a stiff
        // canvas corner pleat off the crate can arch up to its cantilever overhang (~2c = 77 mm
        // for 480 g/m² truck canvas; the older 60 mm cutoff was drawn tighter than 2c around an
        // earlier chest-on-slope run). Below the slope, a corner must stay on the surface.
        let f = c.weave.fabric;
        let bend_len =
            (f.bend[0].max(f.bend[1]) / (f.weight * oxel_systems::STANDARD_GRAVITY)).cbrt();
        let max_curl = 2. * bend_len;
        for x in corners(c).map(|k| c.x[k]) {
            let above = x.y - 0.1 * x.x;
            assert!(
                above > -4. * f.thick && above < max_curl,
                "a corner hangs or sinks at {x} (above={above:.4} m, curl limit={max_curl:.4} m)"
            );
        }
        assert!(c.x[c.weave.at(8, 8)].y > 0.4, "it is not on the chest");
        c.x.clone()
    });
    y.run(2.);
    assert_eq!(was, y.see(sheet, |c| c.x.clone()), "it moves in its sleep");
    y.world.set_wind(Wind {
        speed: 20.,
        towards: 0.,
        ..Wind::default()
    });
    y.run(3.);
    let away = y.see(sheet, Cloth::middle).z;
    assert!(away > 0.15, "a gale moved it by {away} m");
    assert!(
        y.place(chest).distance(stood) < 0.1,
        "and the chest with it"
    );
}

#[test]
fn canvas_on_four_pegs_catches_a_chest() {
    let mut y = yard();
    let sheet = y.canvas(DVec3::new(0., 1.2, 0.));
    for k in y.see(sheet, corners) {
        let x = y.see(sheet, |c| c.x[k]);
        y.clothes.tie(
            &mut y.world,
            sheet,
            k,
            To::Place(Location::new(x.x, x.y, x.z)),
            0.,
            f32::INFINITY,
        );
    }
    let chest = y.chest(0.15, [0., 1.36, 0.]);
    y.run(8.);
    let (mut low, mut pull) = (f64::INFINITY, 0.);
    for _ in 0..120 {
        y.run(TICK);
        low = low.min(y.place(chest).y);
        pull += y.see(sheet, |c| c.pins.iter().map(|p| p.load.y).sum::<f32>()) / 120.;
    }
    assert!(low > 0.5, "it hangs at {low} m");
    let weight = (400. * 0.3f64.powi(3) + 0.48 * 1.6 * 1.6) * 9.81;
    assert!(
        (f64::from(pull) / weight - 1.).abs() < 0.03,
        "{pull} N of {weight}"
    );
    let most = y.see(sheet, |c| c.weave.strain(&c.x).fold(0., f64::max));
    assert!(most < 0.1, "its threads are {most} longer");
}

/// It bounces less and less. Threads that answer its weight too late would feed that.
#[test]
fn a_chest_in_a_sheet_comes_to_rest() {
    for rate in [15, 60, 240] {
        let mut y = yard();
        let sheet = y.canvas(DVec3::new(0., 1.2, 0.));
        y.pin(sheet);
        let chest = y.chest(0.15, [0., 1.36, 0.]);
        let (mut low, mut high) = (f64::INFINITY, f64::NEG_INFINITY);
        for tick in 0..14 * rate {
            y.world.step_empty(1. / f64::from(rate), Location::ZERO);
            if tick >= 11 * rate {
                let at = y.place(chest).y;
                (low, high) = (low.min(at), high.max(at));
            }
        }
        let swing = high - low;
        assert!(swing < 0.03, "it bounces by {swing} m at {rate}/s");
    }
}

/// What gravity gave a chest in a long tick is not what it gives in the short one after it.
/// Then the chest stood 2 cm in the sheet for ever.
#[test]
fn a_chest_in_a_sheet_does_not_mind_uneven_ticks() {
    for ticks in [[15., 240., 15.], [20., 60., 60.]] {
        let mut y = yard();
        let sheet = y.canvas(DVec3::new(0., 1.2, 0.));
        y.pin(sheet);
        let chest = y.chest(0.15, [0., 1.36, 0.]);
        let net = y.see(sheet, |c| Net::new(c, 1));
        let form = Form::Box(Vec3A::splat(0.15));
        let mut worst = 0f32;
        for k in 0..200 {
            for rate in ticks {
                y.world.step_empty(1. / rate, Location::ZERO);
                if k >= 150 {
                    worst = worst.max(y.shows(sheet, &net, chest, &form));
                }
            }
        }
        assert!(
            worst < 1e-3,
            "it shows by {worst} m with {ticks:?} a second"
        );
    }
}

#[test]
fn an_eyelet_tears_and_the_others_follow_or_hold() {
    let mut y = yard();
    let chest = y.chest(0.4, [0., 0.44, 0.]);
    y.run(1.);
    let up = y.place(chest);
    let sheet = y.canvas(up + DVec3::Y * 0.42);
    for k in y.see(sheet, corners) {
        // Under the eyelet when the sheet hangs down on both sides.
        let own = y.see(sheet, |c| c.x[k]) - up;
        let own = DVec3::new(own.x.signum() * 0.4, -0.1, own.z.signum() * 0.4);
        y.clothes.tie(
            &mut y.world,
            sheet,
            k,
            To::Body(chest, own.to_array()),
            0.25,
            300.,
        );
    }
    y.run(2.);
    assert!(
        y.see(sheet, |c| c.pins.iter().all(|p| !p.torn)),
        "one is torn already"
    );
    y.world.set_wind(Wind {
        speed: 50.,
        towards: 0.4,
        roughness: 0.001,
    });
    y.run(3.);
    assert!(
        y.see(sheet, |c| c.pins.iter().any(|p| p.torn)),
        "a storm tears nothing"
    );
    assert_eq!(y.see(sheet, crossings), 0);
}

/// A corner tears out of its cord. That stays on what it was tied to, as long as it was
/// and in one piece: from a post it swings down, and at a peg it falls and lies. It goes
/// on as the corner went when it tore, however long a tick is, and nothing gets heavier.
#[test]
fn a_torn_cord_stays_where_it_is_tied() {
    // Beside the corner, which falls into it with a blow. And below it, too short.
    let cases = [
        ([-1.4, 0.87, -1.4], 0.06, 5., -5.),
        ([-1., 0., -1.], -0.02, 1., 0.),
    ];
    for (foot, slack, strength, blow) in cases {
        let falls = |rate: f64| {
            let rock = |_: [f64; 2]| Column {
                hardness: 1.,
                joints: 0.,
                ..Column::default()
            };
            let mut world = Domain::new_box(rock, [[-2.25; 2], [2.25; 2]]);
            let bodies = Bodies::join(&mut world);
            let clothes = Clothes::join(&mut world);
            let mut y = Yard {
                world,
                bodies,
                clothes,
            };
            let sheet = y.canvas(DVec3::new(0., 0.9, 0.));
            let place = |x: DVec3| Location::new(x.x, x.y, x.z);
            let [k, hooked @ ..] = y.see(sheet, corners);
            for k in hooked {
                let to = To::Place(place(y.see(sheet, |c| c.x[k])));
                y.clothes.tie(&mut y.world, sheet, k, to, 0., f32::INFINITY);
            }
            let foot = Location::new(foot[0], foot[1], foot[2]);
            let from = foot.translated([0., cord::TIED, 0.]);
            let end = place(y.see(sheet, |c| c.x[k]));
            let long = DVec3::from_array(end.relative_to(from)).length() + slack;
            let mut peg = cord::peg(&mut y.world, &y.bodies, foot, long);
            let to = To::Place(from);
            let pin = y
                .clothes
                .tie(&mut y.world, sheet, k, to, long as f32, strength);
            let weight = |y: &Yard| {
                let solid = |slot| y.bodies.solid(&y.world, slot).unwrap().mass();
                let all: f64 = y.bodies.slots(&y.world).into_iter().map(solid).sum();
                all + y.see(sheet, |c| c.weave.sheet.mass.iter().sum::<f64>())
            };
            let down = |c: &mut Cloth| c.weave.speed.y.fill(blow);
            y.clothes.edit(&mut y.world, sheet, down);
            let weighed = weight(&y);
            let step = |y: &mut Yard| y.world.step_empty(1. / rate, Location::ZERO);
            let torn = |y: &Yard| y.see(sheet, |c| c.pins[pin].torn);
            for _ in 0..rate as usize {
                if !torn(&y) {
                    step(&mut y);
                }
            }
            assert!(torn(&y), "{strength} N hold a sheet");
            let was = y.see(sheet, |c| c.pins[pin].scrap.unwrap().speed.as_dvec3());
            let links = y
                .clothes
                .hang(&mut y.world, &y.bodies, sheet, pin, &mut peg);
            assert!((weight(&y) - weighed).abs() < 1e-6 * weighed);
            let half = 0.5 * long / links.len() as f64;
            let tip = |y: &Yard| {
                let end = *links.last().unwrap();
                let at = cord::place(&y.world, &y.bodies, (end, [0., half, 0.]));
                let s = y.bodies.state(&y.world, end).unwrap();
                let [goes, spin] = [0, 3].map(|k| DVec3::from_slice(&s.twist[k..k + 3]));
                let arm = DVec3::from_array(at.relative_to(s.at));
                (at, goes + spin.cross(arm))
            };
            // Its end goes on as the corner did, but for what the cord does not allow.
            let (at, speed) = tip(&y);
            let way = DVec3::from_array(at.relative_to(from)).normalize();
            assert!(speed.distance(was - way * way.dot(was)) < 1e-3, "{speed}");
            let mut low = f64::INFINITY;
            for _ in 0..(6. * rate) as usize {
                step(&mut y);
                low = low.min(tip(&y).0.relative_to(from)[1]);
            }
            let mut last = from;
            for link in &links {
                let ends =
                    [-half, half].map(|h| cord::place(&y.world, &y.bodies, (*link, [0., h, 0.])));
                let gap = DVec3::from_array(ends[0].relative_to(last)).length();
                assert!(gap < 0.01, "it has come apart by {gap} m");
                last = ends[1];
            }
            let ends = last.relative_to(from)[1];
            (way * long, speed, low / long, ends)
        };
        let all = [240., 60., 15.].map(falls);
        for (way, speed, low, ends) in all {
            let (off, more) = (way.distance(all[0].0), speed.distance(all[0].1));
            assert!(off < 0.04 && more < 0.7, "{off} m and {more} m/s beside");
            if slack > 0. {
                assert!(speed.length() > 0.3, "it hardly moved: {speed}");
                assert!(low < -0.85, "it swings no lower than {low} of its length");
            } else {
                assert!(ends < 0., "its end is {ends} m above where it is tied");
            }
        }
    }
}
/// A gale drags a sheet and the chest under it over rock. How deep the chest is in the
/// sheet, m, 15 times a second.
fn drags(rate: u32, case: u32) -> Vec<f32> {
    let rock = |[x, _]: [f64; 2]| Column {
        height: 0.1 * x,
        hardness: 1.,
        joints: 0.,
        ..Column::default()
    };
    let mut world = Domain::new_box(rock, [[-4.25; 2], [4.25; 2]]);
    let bodies = Bodies::join(&mut world);
    let clothes = Clothes::join(&mut world);
    let mut y = Yard {
        world,
        bodies,
        clothes,
    };
    let half = [0.3, 0.15, 0.25];
    let turn = DQuat::from_rotation_y(0.31 * f64::from(case)).to_array();
    let at = Location::new(0., 0.17, 0.);
    let wood = Solid::new(Shape::cuboid(half), 300.);
    let chest = y.bodies.add(&mut y.world, wood, Pose { at, turn });
    y.clothes.lie_on(&mut y.world, &y.bodies, chest);
    let sheet = y.canvas(DVec3::Y * 0.5);
    y.run(1.5);
    let net = y.see(sheet, |c| Net::new(c, 1));
    y.world.set_wind(Wind {
        speed: 12. + 4. * f64::from(case % 6),
        towards: 0.77 * f64::from(case),
        roughness: 0.001,
    });
    let wood = Form::Box(DVec3::from_array(half).as_vec3a());
    let mut look = || {
        for _ in 0..rate / 15 {
            y.world.step_empty(1. / f64::from(rate), Location::ZERO);
        }
        y.shows(sheet, &net, chest, &wood)
    };
    (0..30).map(|_| look()).collect()
}
/// A sheet has its turn before the bodies and has to know how a chest will go. When it took
/// one that rubs on rock for free, at 15 ticks a second half of all looks showed wood
/// through cloth, once by 24 cm.
#[test]
fn a_chest_that_slides_does_not_show_through_its_sheet() {
    for rate in [15, 60, 240] {
        let looks: Vec<f32> = std::thread::scope(|s| {
            let runs: Vec<_> = (0..24).map(|k| s.spawn(move || drags(rate, k))).collect();
            runs.into_iter().flat_map(|r| r.join().unwrap()).collect()
        });
        let seen = looks.iter().filter(|d| **d > 1e-3).count();
        let worst = looks.iter().copied().fold(0., f32::max);
        assert!(
            seen * 12 < looks.len(),
            "{seen} of {} at {rate}/s",
            looks.len()
        );
        assert!(worst < 0.03, "{worst} m at {rate}/s");
    }
}

#[test]
fn moon_sag_and_hanging_load_scale_with_gravity() {
    use oxel_systems::Field;
    let measure = |g_down: f64| {
        let mut y = yard();
        let port = y.world.ports().gravity;
        *y.world.graph_mut().edit(&port) = Field::new(move |_, _, _| [0., -g_down, 0.]);
        let sheet = y.canvas(DVec3::new(0., 1.2, 0.));
        y.pin(sheet);
        y.run(8.);
        let (mut pull, mut mid_y) = (0.0f64, 0.0f64);
        for _ in 0..120 {
            y.run(TICK);
            pull +=
                f64::from(y.see(sheet, |c| c.pins.iter().map(|p| p.load.y).sum::<f32>())) / 120.;
            mid_y += y.see(sheet, |c| c.x[c.weave.at(8, 8)].y) / 120.;
        }
        let mass = y.see(sheet, |c| c.weave.sheet.mass.iter().sum::<f64>());
        (pull, 1.2 - mid_y, mass)
    };
    let (pull_earth, sag_earth, mass) = measure(9.81);
    let (pull_moon, sag_moon, _) = measure(1.62);
    assert!(
        (pull_earth / (mass * 9.81) - 1.).abs() < 0.05,
        "Earth pin load {pull_earth} vs {}",
        mass * 9.81
    );
    assert!(
        (pull_moon / (mass * 1.62) - 1.).abs() < 0.05,
        "Moon pin load {pull_moon} vs {}",
        mass * 1.62
    );
    assert!(
        sag_moon < sag_earth * 0.85,
        "Moon elastic sag ({sag_moon:.4} m) should be smaller than Earth ({sag_earth:.4} m)"
    );
}

#[test]
fn moon_free_fall_matches_place_gravity() {
    use oxel_systems::Field;
    let mut y = yard();
    let port = y.world.ports().gravity;
    *y.world.graph_mut().edit(&port) = Field::new(|_, _, _| [0., -1.62, 0.]);
    let f = Fabric::canvas();
    let cut = Weave::new(Sheet::rectangle([9, 9], 0.1, &f), f);
    let mut cloth = Cloth::new(cut, |p| DVec3::new(p.x, 2.0, p.y));
    cloth.air.density = 0.;
    let sheet = y.clothes.add(&mut y.world, cloth, Location::ZERO);
    y.clothes.edit(&mut y.world, sheet, |c| c.air.density = 0.);
    // Force zero air density on the world field so free fall is purely gravitational.
    let air_port = y.world.ports().air;
    *y.world.graph_mut().edit(&air_port) = Field::new(|_, _, _| oxel_systems::Air {
        pressure: 0.,
        ..oxel_systems::Air::default()
    });
    let t = 0.5;
    y.run(t);
    let y_now = y.see(sheet, |c| c.middle().y);
    let expected = 2.0 - 0.5 * 1.62 * t * t;
    assert!(
        (y_now - expected).abs() < 0.03,
        "Moon drop after {t}s: y={y_now:.4} m vs expected {expected:.4} m"
    );
}

#[test]
fn sleeping_cloth_wakes_on_gravity_change() {
    use oxel_systems::Field;
    let mut y = yard();
    let chest = y.chest(0.2, [0.1, 0.23, 0.]);
    y.run(1.);
    let sheet = y.canvas(DVec3::new(0.1, 0.6, 0.));
    y.run(10.);
    assert!(
        y.see(sheet, Cloth::rests),
        "sheet should sleep under Earth g"
    );
    let port = y.world.ports().gravity;
    *y.world.graph_mut().edit(&port) = Field::new(|_, _, _| [0., -1.62, 0.]);
    y.run(TICK);
    assert!(
        !y.see(sheet, Cloth::rests),
        "sleeping sheet must wake immediately when gravity switches to Moon"
    );
    y.run(15.);
    assert!(
        y.see(sheet, Cloth::rests),
        "sheet should settle back to sleep under Moon gravity"
    );
    *y.world.graph_mut().edit(&port) = Field::new(|_, _, _| [0., -5. * 9.81, 0.]);
    y.run(TICK);
    assert!(
        !y.see(sheet, Cloth::rests),
        "sleeping sheet must wake when gravity jumps to 5g"
    );
    let _ = chest;
}
