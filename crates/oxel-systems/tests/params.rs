//! Parameters: orders, configurations and what a menu sees.
use oxel_systems::{
    Graph, Io, Next, Port, Span, Step, Time, params,
    params::{
        Board, Configuration, Fault, Order, Params, Row, Tuned, Value, Walk, Why, unit,
        unit::celsius,
    },
};

params! {
    /// Of a test.
    #[derive(Clone, Debug, PartialEq)]
    pub struct Engine {
        /// Held out of gear.
        pub idle: f64 = 700. * unit::RPM.one, "idle speed" [300. * unit::RPM.one..=2000. * unit::RPM.one, unit::RPM];
        /// In a row.
        pub cylinders: u32 = 4, "cylinders" [1.0..=16.];
        /// Share of the charge,
        /// at rest and at speed.
        pub fill: [f64; 2] = [0.842, 0.0525], "filling" [0.0..=1., unit::PERCENT];
        /// What it burns.
        pub fuel: Fuel = Fuel::Petrol, "fuel";
        /// Never shown.
        pub turns: f64 = 0.;
    }
}
params! {
    #[derive(Debug)]
    pub enum Fuel {
        Petrol = "petrol",
        Diesel = "diesel",
    }
}
params! {
    #[derive(Clone, Debug, PartialEq)]
    pub struct Craft {
        /// One on each side.
        pub engines: [Engine; 2] = [Engine::default(), Engine { idle: 900. * unit::RPM.one, ..Engine::default() }], "engine";
        /// Lights up at night.
        pub lamps: bool = false, "lamps";
        /// Without a load.
        pub mass: f32 = 3200., "mass" [500.0..=2e4, "kg", 50.];
    }
}
struct Fleet {
    boat: Tuned<Craft>,
    truck: Tuned<Craft>,
}
impl Params for Fleet {
    fn params(&mut self, to: &mut Walk<'_>) {
        to.group("boat", |to| self.boat.params(to));
        to.group("truck", |to| self.truck.params(to));
    }
}
fn fleet() -> Fleet {
    let truck = Craft {
        mass: 9000.,
        ..Craft::default()
    };
    Fleet {
        boat: Tuned::default(),
        truck: Tuned::new(truck),
    }
}
fn set(path: &str, value: Value<String>) -> Order {
    Order::Set(path.into(), value)
}
fn number(x: f64) -> Value<String> {
    Value::Number(x)
}
fn board(of: &mut dyn Params) -> Board {
    let mut board = Board::default();
    board.read(of);
    board
}

#[test]
fn every_parameter_has_one_path_and_a_default_inside_its_range() {
    let all = board(&mut fleet()).rows;
    let paths: Vec<_> = all.iter().map(|row| row.path.as_str()).collect();
    assert_eq!(
        paths[..7],
        [
            "boat/engine/1/idle speed",
            "boat/engine/1/cylinders",
            "boat/engine/1/filling/1",
            "boat/engine/1/filling/2",
            "boat/engine/1/fuel",
            "boat/engine/2/idle speed",
            "boat/engine/2/cylinders",
        ]
    );
    assert_eq!(paths.len(), 24);
    assert!(all.iter().all(|row| !row.differs()));
    assert_eq!(board(&mut fleet()).astray().count(), 0);
    let light = Craft {
        mass: 3.,
        ..Craft::default()
    };
    let light = board(&mut Tuned::new(light));
    assert_eq!(light.astray().next().unwrap().path, "mass");
}

params! {
    /// Numbers that are not round.
    #[derive(Clone, Debug, PartialEq)]
    pub struct Odd {
        /// Has a range that no `f32` ends on.
        pub grip: f32 = 0.7, "grip" [0.7..=0.9, "", 0.05];
        /// Goes by quarters.
        pub area: f64 = 1.25, "area" [0.0..=10., "m²", 0.25];
        /// Goes by quarters of what the menu shows.
        pub lift: f64 = 2750., "lift" [0.0..=1e4, unit::KILONEWTON, 250.];
        /// Nobody has half of one.
        pub blades: u32 = 3, "blades" [1.0..=7., "", 0.5];
        /// Of what comes out.
        pub exhaust: f64 = celsius(-5.), "exhaust temperature" [celsius(-40.)..=celsius(460.), unit::CELSIUS];
    }
}
/// It is in K for whoever reads it, and nobody who plays has to know that.
#[test]
fn a_temperature_shows_in_degrees_celsius() {
    let mut odd = Tuned::<Odd>::default();
    let row = |odd: &mut Tuned<Odd>| board(odd).search("celsius").next().unwrap().clone();
    assert_eq!(row(&mut odd).to_string(), "-5 °C");
    let unit = row(&mut odd).spec.unit;
    assert_eq!(unit.shown(unit.si(80.)), 80.);
    // Its step and its slider come from the range and not from how far it is from 0 K.
    assert_eq!(row(&mut odd).step(), 5.);
    assert_eq!(row(&mut odd).usual(), [celsius(-40.), celsius(460.)]);
    obeyed(&set("exhaust temperature", number(unit.si(80.))), &mut odd);
    assert_eq!(
        (odd.exhaust, row(&mut odd).to_string()),
        (353.15, "80 °C".into())
    );
    obeyed(&set("exhaust temperature", number(unit.si(-0.2))), &mut odd);
    assert_eq!(row(&mut odd).to_string(), "0 °C");
    let rpm = unit::RPM;
    assert!((rpm.shown(rpm.si(700.)) - 700.).abs() < 1e-9 && rpm.si(700.) == 700. * rpm.one);
}
/// A number shows as exactly as its step.
#[test]
fn a_menu_shows_no_value_that_is_not_there() {
    let all = board(&mut Tuned::<Odd>::default()).rows;
    let shown: Vec<_> = all.iter().map(Row::to_string).collect();
    assert_eq!(shown[..4], ["0.70", "1.25 m²", "2.75 kN", "3"]);
    assert_eq!(all[3].step(), 1.);
}
/// An `f32` of 0.7 is a little less than 0.7.
#[test]
fn the_end_of_a_range_can_be_saved() {
    let mut odd = Tuned::<Odd>::default();
    assert_eq!(board(&mut odd).astray().count(), 0);
    for end in [0.9, 0.7] {
        let mut other = Tuned::new(Odd {
            grip: 0.8,
            ..Odd::default()
        });
        obeyed(&set("grip", number(end)), &mut other);
        let saved = Configuration::read(&Configuration::of("", &mut other).json()).unwrap();
        obeyed(&Order::Load(saved), &mut other);
        assert_eq!(other.grip, end as f32);
    }
    let faults = set("grip", number(0.699)).obey(&mut odd);
    assert_eq!(faults[0].why, Why::Beyond);
}
/// Two things under one path may differ in what they hold. Nobody is told that all is well
/// because the last of them could do it.
#[test]
fn a_fault_of_any_of_two_with_one_path_is_told() {
    params! {
        #[derive(Clone, Debug)]
        pub struct Small {
            /// Next to nothing.
            pub mass: f64 = 1., "mass" [0.0..=5., "kg"];
        }
    }
    struct Two(Tuned<Small>, Tuned<Craft>);
    impl Params for Two {
        fn params(&mut self, to: &mut Walk<'_>) {
            self.0.params(to);
            self.1.params(to);
        }
    }
    let mut two = Two(Tuned::default(), Tuned::default());
    let faults = set("mass", number(4000.)).obey(&mut two);
    assert_eq!((faults.len(), faults[0].why), (1, Why::Beyond));
    assert_eq!((two.0.mass, two.1.mass), (5., 4000.));
}

/// Gives an order that fits.
fn obeyed(order: &Order, by: &mut dyn Params) {
    let faults = order.obey(by);
    assert!(faults.is_empty(), "{order:?}: {faults:?}");
}

#[test]
fn an_order_turns_one_and_a_reset_what_lies_below_a_path() {
    let mut fleet = fleet();
    let mut seen = [0; 3];
    for (path, value) in [
        ("boat/engine/2/idle speed", number(100.)),
        ("boat/engine/2/cylinders", number(5.6)),
        ("boat/engine/1/fuel", Value::Choice("diesel".into())),
        ("boat/lamps", Value::Switch(true)),
        ("truck/mass", number(1e4)),
    ] {
        obeyed(&set(path, value), &mut fleet);
    }
    // Every reader hears of it once.
    let [boat, other, truck] = &mut seen;
    assert!(fleet.boat.news(boat) && !fleet.boat.news(boat));
    assert!(fleet.boat.news(other) && fleet.truck.news(truck));
    let [one, two] = &fleet.boat.engines;
    assert_eq!((one.fuel, two.idle, two.cylinders), (Fuel::Diesel, 100., 6));
    assert!(fleet.boat.lamps && fleet.truck.mass == 1e4);
    // The same values again are no news.
    obeyed(&set("truck/mass", number(1e4)), &mut fleet);
    obeyed(&set("boat/engine/2/cylinders", number(5.6)), &mut fleet);
    let all = Configuration::of("", &mut fleet);
    obeyed(&Order::Load(all), &mut fleet);
    assert!(!fleet.truck.news(truck) && !fleet.boat.news(boat));

    obeyed(&Order::Reset("boat/engine".into()), &mut fleet);
    assert_eq!(fleet.boat.engines, Craft::default().engines);
    assert!(fleet.boat.lamps && fleet.boat.news(boat) && !fleet.truck.news(truck));
    obeyed(&Order::Reset(String::new()), &mut fleet);
    assert_eq!((fleet.boat.lamps, fleet.truck.mass), (false, 9000.));
}

#[test]
fn what_does_not_fit_is_said_and_harms_nothing() {
    let mut fleet = fleet();
    for (path, value, why) in [
        ("boat/engine", number(1.), Why::Unknown),
        ("boat/mas", number(1.), Why::Unknown),
        ("", number(1.), Why::Unknown),
        ("boat/mass", Value::Switch(true), Why::Unfit),
        ("boat/mass", number(f64::NAN), Why::Unfit),
        (
            "boat/engine/1/fuel",
            Value::Choice("wood".into()),
            Why::Unfit,
        ),
    ] {
        let path = path.to_owned();
        let faults = set(&path, value).obey(&mut fleet);
        assert_eq!(faults, [Fault { path, why }]);
    }
    let gone = Order::Reset("sail".into()).obey(&mut fleet);
    assert_eq!(gone[0].why, Why::Unknown);
    assert!(!fleet.boat.news(&mut 0) && *fleet.boat == Craft::default());
    let far = set("boat/mass", number(1e9)).obey(&mut fleet);
    assert_eq!(far[0].why, Why::Beyond);
    assert_eq!(fleet.boat.mass, 2e4);
}

/// Through their text a configuration and an order come back to the last bit.
#[test]
fn a_configuration_survives_its_file() {
    let mut one = fleet();
    // Digits that a parser which rounds twice gets wrong in every eighth of these.
    for k in 0..200 {
        let x = 40. + 0.777 * f64::from(k) / 0.93;
        let orders = [
            set("boat/engine/1/idle speed", number(x)),
            set("truck/lamps", Value::Switch(true)),
            set("truck/engine/2/fuel", Value::Choice("diesel".into())),
        ];
        let text = serde_json::to_string(&orders).unwrap();
        assert_eq!(serde_json::from_str::<Vec<Order>>(&text).unwrap(), orders);
        orders.iter().for_each(|order| obeyed(order, &mut one));
        let text = Configuration::of("mine", &mut one).json();
        let read = Configuration::read(&text).unwrap();
        assert_eq!(read.values.len(), 3);
        let mut two = fleet();
        obeyed(&set("truck/mass", number(5e3)), &mut two);
        obeyed(&Order::Load(read), &mut two);
        assert_eq!((&*one.boat, &*one.truck), (&*two.boat, &*two.truck));
        assert_eq!(two.boat.engines[0].idle.to_bits(), x.to_bits());
    }
}

/// What a file has that is gone, or that nobody knows yet, is said, and the rest holds.
#[test]
fn an_old_file_keeps_what_still_fits() {
    let mut fleet = fleet();
    obeyed(&set("truck/lamps", Value::Switch(true)), &mut fleet);
    let old = r#"{"name":"old","values":{"boat/sail/area":12,"boat/mass":4000,"truck/lamps":3,
        "truck/mass":[1,2],"boat/lamps":null}}"#;
    let old = Configuration::read(old).unwrap();
    let faults = Order::Load(old).obey(&mut fleet);
    let said: Vec<_> = faults.iter().map(|f| f.to_string()).collect();
    assert_eq!(
        said,
        [
            "boat/lamps: it cannot hold this value",
            "boat/sail/area: there is no such parameter",
            "truck/lamps: it cannot hold this value",
            "truck/mass: it cannot hold this value",
        ]
    );
    assert_eq!((fleet.boat.mass, fleet.truck.lamps), (4000., false));
}

/// Old paths lead to where their values are now, also over several versions.
#[test]
fn a_file_follows_what_has_moved() {
    let old = r#"{"name":"old","values":{"ship/lights":true,"ship/lights left":true,
        "ship/weight":4,"ship/anchor":3,"ship/motor/1/idle speed":100}}"#;
    let (moved, gone) = Configuration::read(old).unwrap().moved(&[
        ("ship/motor", "ship/engine", 1.),
        ("ship/lights left", "", 1.),
        ("ship/anchor", "", 1.),
        ("ship", "boat", 1.),
        ("boat/lights", "boat/lamps", 1.),
        // Once in tons.
        ("boat/weight", "boat/mass", 1000.),
    ]);
    assert_eq!(gone, ["ship/anchor", "ship/lights left"]);
    let mut fleet = fleet();
    obeyed(&Order::Load(moved), &mut fleet);
    let boat = &fleet.boat;
    assert_eq!(
        (boat.lamps, boat.mass, boat.engines[0].idle),
        (true, 4000., 100.)
    );
}

/// A boat that comes into the world later gets what was ordered before.
#[test]
fn orders_are_remembered_for_later() {
    let mut standing = Configuration::default();
    let orders = [
        set("boat/lamps", Value::Switch(true)),
        set("boat/mass", number(700.)),
        set("truck/mass", number(800.)),
        Order::Reset("boat/mass".into()),
    ];
    orders.iter().for_each(|order| standing.note(order));
    let mut late = fleet();
    obeyed(&Order::Load(standing), &mut late);
    assert_eq!(
        (late.boat.lamps, late.boat.mass, late.truck.mass),
        (true, 3200., 800.)
    );
}

/// Somebody tries the boat of a friend and keeps their own truck.
#[test]
fn a_configuration_is_added_to_what_is_there() {
    let mut friend = fleet();
    obeyed(&set("boat/mass", number(700.)), &mut friend);
    let theirs = Configuration::of("theirs", &mut friend);
    let orders = [
        set("truck/mass", number(800.)),
        set("boat/lamps", Value::Switch(true)),
        Order::Add(theirs),
    ];
    let (mut mine, mut standing) = (fleet(), Configuration::default());
    for order in &orders {
        obeyed(order, &mut mine);
        standing.note(order);
    }
    assert_eq!(
        (mine.boat.lamps, mine.boat.mass, mine.truck.mass),
        (true, 700., 800.)
    );
    // A boat that comes later gets the same.
    assert_eq!(standing, Configuration::of("", &mut mine));
}

#[test]
fn a_menu_finds_and_shows_them() {
    let mut fleet = fleet();
    let board = board(&mut fleet);
    let found =
        |words: &str| -> Vec<&str> { board.search(words).map(|row| row.path.as_str()).collect() };
    assert_eq!(found("BOAT mass"), ["boat/mass"]);
    // By its unit, its sentence and its options.
    assert_eq!(found("truck kg"), ["truck/mass"]);
    assert_eq!(found("boat night"), ["boat/lamps"]);
    assert_eq!(found("truck rpm 1"), ["truck/engine/1/idle speed"]);
    assert_eq!(found("diesel boat 2"), ["boat/engine/2/fuel"]);
    assert_eq!(found("").len(), 24);
    assert!(found("sail").is_empty());
    let shown = |path: &str| {
        let row = board.rows.iter().find(|row| row.path == path).unwrap();
        (row.to_string(), row.step() / row.spec.unit.one)
    };
    let near = |(text, step): (String, f64), wanted: &str, by: f64| {
        assert_eq!(text, wanted);
        assert!((step / by - 1.).abs() < 1e-9, "{step} for {wanted}");
    };
    near(shown("boat/engine/1/idle speed"), "700 rev/min", 5.);
    near(shown("boat/engine/1/filling/1"), "84.2%", 0.5);
    near(shown("boat/engine/1/filling/2"), "5.25%", 0.05);
    near(shown("boat/engine/1/cylinders"), "4", 1.);
    let mass = board.search("boat mass").next().unwrap();
    assert_eq!((mass.usual(), mass.spec.range), ([500., 16e3], [500., 2e4]));
    near(shown("boat/mass"), "3200 kg", 50.);
    assert_eq!(shown("boat/engine/1/fuel").0, "petrol");
    let help = board.rows[2].spec.help();
    assert_eq!(help, "Share of the charge, at rest and at speed.");
}

/// A board that is read again shows the new values, also when there are other things.
#[test]
fn a_board_keeps_up() {
    let mut fleet = fleet();
    let mut board = board(&mut fleet);
    let memory = board.rows.as_ptr();
    obeyed(&set("truck/mass", number(1e4)), &mut fleet);
    board.read(&mut fleet);
    let last = board.rows.last().unwrap();
    assert!(last.differs() && last.now == Value::Number(1e4));
    assert_eq!(memory, board.rows.as_ptr());
    board.read(&mut fleet.truck);
    assert_eq!(
        (board.rows.len(), &*board.rows[0].path),
        (12, "engine/1/idle speed")
    );
}

/// The parameters in a port of a place.
struct Yard {
    place: Graph,
    craft: Port<Tuned<Craft>>,
    /// Mass that the system read, and how often it ran.
    seen: Port<(f64, u64)>,
}
impl Params for Yard {
    fn params(&mut self, to: &mut Walk<'_>) {
        self.place.params(&self.craft, to);
    }
}
fn yard() -> Yard {
    let mut place = Graph::new(Time(0));
    let craft = place.port("craft", "", Tuned::<Craft>::default());
    let seen = place.port("seen", "", (0., 0));
    place.add("scale", Step::new(0), |w| {
        let (craft, seen) = (w.reads(&craft), w.writes(&seen));
        move |io: &Io, _: Span| {
            let mut seen = io.write(&seen);
            *seen = (f64::from(io.read(&craft).mass), seen.1 + 1);
            Next::Sleep
        }
    });
    Yard { place, craft, seen }
}

/// A system sleeps on while a menu looks, and wakes when somebody turns something.
#[test]
fn only_an_order_wakes_who_reads_them() {
    let mut yard = yard();
    yard.place.advance();
    for _ in 0..10 {
        assert_eq!(board(&mut yard).rows.len(), 12);
        Configuration::of("", &mut yard);
        yard.place.advance();
    }
    assert_eq!(*yard.place.look(&yard.seen), (3200., 1));
    obeyed(&set("mass", number(700.)), &mut yard);
    yard.place.advance();
    yard.place.advance();
    assert_eq!(*yard.place.look(&yard.seen), (700., 2));
}

/// A save of a graph holds them, and what a reader has derived from them stays valid.
#[test]
fn a_save_holds_them() {
    let (mut one, mut two) = (yard(), yard());
    for order in [
        set("mass", number(700.)),
        set("lamps", Value::Switch(true)),
        set("engine/2/fuel", Value::Choice("diesel".into())),
    ] {
        obeyed(&order, &mut one);
    }
    let mut derived = 0;
    assert!(one.place.look(&one.craft).news(&mut derived));
    let saved = one.place.save().unwrap();
    two.place.load(&saved).unwrap();
    let there = two.place.look(&two.craft);
    assert_eq!(**there, **one.place.look(&one.craft));
    assert!(there.lamps && !there.news(&mut derived));
}

#[test]
fn a_scene_belongs_to_one_world_and_can_pin_the_factory_value() {
    use oxel_systems::params::{Layer::*, Scope};
    let mut settings =
        Configuration::read(r#"{"name":"Night","values":{"boat/lamps":true}}"#).unwrap();
    let lake = Scope {
        world: "lake",
        scene: "dock",
    };
    let bay = Scope {
        world: "bay",
        ..lake
    };
    let path = "boat/lamps";
    settings.edit(lake, World, &set(path, Value::Switch(false)));
    settings.edit(lake, Scene, &set(path, Value::Switch(true)));
    assert_eq!(
        settings.lookup(lake, Scene, path),
        Some((Scene, &Value::Switch(true)))
    );
    assert_eq!(
        settings.lookup(lake, World, path),
        Some((World, &Value::Switch(false)))
    );
    assert_eq!(
        settings.lookup(bay, Scene, path),
        Some((Game, &Value::Switch(true)))
    );
    let mut copy = Configuration::read(&settings.json()).unwrap();
    assert_eq!(copy, settings);
    let mut game = fleet();
    for (place, lit) in [
        (lake, true),
        (
            Scope {
                scene: "island",
                ..lake
            },
            false,
        ),
        (bay, true),
    ] {
        assert!(Order::Load(copy.resolved(place)).obey(&mut game).is_empty());
        assert_eq!(game.boat.lamps, lit);
    }
    copy.edit(lake, Scene, &Order::Reset("boat".into()));
    assert_eq!(
        copy.lookup(lake, Scene, path),
        Some((World, &Value::Switch(false)))
    );
    copy.edit(lake, World, &Order::Reset(String::new()));
    assert!(copy.worlds.is_empty());
}

#[test]
fn merging_and_renaming_reaches_even_scenes_that_are_away() {
    use oxel_systems::params::{Layer::*, Scope};
    let here = Scope {
        world: "hills",
        scene: "ford",
    };
    let mut base = Configuration::default();
    base.edit(here, Scene, &set("boat/lamps", Value::Switch(true)));
    let mut more = Configuration::default();
    more.edit(here, Scene, &set("boat/kg", number(5500.)));
    base.note(&Order::Add(more));
    let (new, gone) = base.moved(&[("boat/kg", "boat/mass", 1.)]);
    assert!(gone.is_empty());
    let mut game = fleet();
    assert!(Order::Load(new.resolved(here)).obey(&mut game).is_empty());
    assert!(game.boat.lamps);
    assert_eq!(game.boat.mass, 5500.);
}
