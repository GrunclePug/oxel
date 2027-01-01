//! The same simulation, listener, note per tick and callback as in the window.
//! Silence the continuous sources to make an accidental repeat easy to detect.
use super::*;
use crate::{
    field::{Field, tests::orders},
    options::Options,
};
use clap::Parser;
use oxel_audio::live::Playback;
use oxel_bodies::{Pose, Shape, Solid};
use oxel_ground::systems::clock::Simulation;

#[test]
fn only_the_view_from_the_cab_uses_its_filter() {
    let options = Options::parse_from(["lab", "--map", "grounds"]);
    let site = options.site().unwrap();
    let mut field = Field::new(options.map, site, 42, None);
    let mut game = Game::new(&options, site, &mut field);
    let pickup = Card::find("pickup").unwrap();
    let cab = |game: &Game| {
        let camera = game.view();
        Ears::new(game, &camera.lens(camera.target, [800, 600], f64::MIN))
            .mix
            .cab
    };
    assert!(!cab(&game));
    for view in ["Cab", "behind", "Bonnet", "Cab", "orbit", "Cab"] {
        game.desk.view_from(pickup, view).unwrap();
        assert_eq!(cab(&game), view == "Cab", "{view}");
    }
    game.desk.camera.following = false;
    assert!(!cab(&game));
}

#[test]
fn cutoff_keeps_the_source_at_the_nozzle_as_the_ship_climbs() {
    let mut ship = crate::craft::Shown::new(&crate::craft::ship::ROCKET, Location::ZERO);
    let mut contacts = Contacts::default();
    assert_eq!(contacts.nozzle(1, &ship), None);
    let from = Location::new(0., -30., 0.);
    ship.blasts.push(oxel_ground::burn::blast::Blast {
        from,
        ..Default::default()
    });
    assert_eq!(contacts.nozzle(1, &ship), Some(from));
    ship.blasts.clear();
    ship.at = Location::new(0., 3., 0.);
    assert_eq!(contacts.nozzle(1, &ship), Some(Location::new(0., -27., 0.)));
    contacts.reset();
    assert_eq!(contacts.nozzle(1, &ship), None);
}

fn record(walk: bool) -> Vec<f32> {
    let options = Options::parse_from(["lab", "--map", "grounds"]);
    let site = options.site().unwrap();
    let mut field = Field::new(options.map, site, 42, None);
    let game = Game::new(&options, site, &mut field);
    let camera = game.view();
    let lens = camera.lens(camera.target, [800, 600], f64::MIN);
    let mut ears = Ears::new(&game, &lens);
    ears.sound.engine = 0.;
    ears.sound.tyres = 0.;
    ears.sound.weather = 0.;
    let (tx, mut play) = Playback::new(Traffic::<SLOTS>::default());
    let Command::Orders(mut drive) = orders(false) else {
        unreachable!()
    };
    drive.helm.controls.brake = true;
    field.command(vec![
        Command::Orders(drive),
        Command::Sound(Some(tx)),
        Command::Listen(ears),
    ]);
    field.state();
    let mut pcm = vec![];
    for i in 0..360 {
        if walk && i == 5 {
            field.command(vec![
                orders(false),
                Command::Enter(Card::find("person").unwrap()),
            ]);
        }
        if walk && i == 45 {
            drive.helm.controls.brake = false;
            drive.helm.controls.throttle = 1.;
            field.command(vec![Command::Orders(drive)]);
        }
        if !walk && i == 60 {
            let pose = field.world.pose();
            let at = pose.position.translated(oxel_ground::systems::math::rotate(
                pose.orientation,
                [0., 0.65, -1.3],
            ));
            field.bodies().unwrap().clone().add(
                &mut field.world,
                Solid::new(Shape::cuboid([0.4, 0.25, 0.4]), 625.),
                Pose {
                    at,
                    turn: pose.orientation,
                },
            );
        }
        assert!(field.step(1. / 60.));
        field.state();
        let mut block = [0.; 1600];
        play.fill(&mut block);
        pcm.extend(block);
    }
    if let Some(dir) = std::env::var_os("OXEL_SOUND") {
        let name = if walk { "walking.wav" } else { "truck-bed.wav" };
        oxel_audio::wav::write(&std::path::PathBuf::from(dir).join(name), &pcm).unwrap();
    }
    pcm
}

/// Somebody drives off with the sound on, and a worker takes the picture of the ground
/// meanwhile. The ears hear the same samples as when they listen alone.
#[test]
fn the_ears_hear_the_same_beside_the_picture_of_the_ground() {
    let drive = |beside: bool| {
        let options = Options::parse_from(["lab", "--map", "grounds"]);
        let site = options.site().unwrap();
        let mut field = Field::new(options.map, site, 42, None);
        field.patient = true;
        let game = Game::new(&options, site, &mut field);
        let camera = game.view();
        let ears = Ears::new(&game, &camera.lens(camera.target, [800, 600], f64::MIN));
        let (tx, mut play) = Playback::new(Traffic::<SLOTS>::default());
        let Command::Orders(mut drive) = orders(false) else {
            unreachable!()
        };
        drive.helm.controls.throttle = 1.;
        field.command(vec![
            Command::Orders(drive),
            Command::Sound(Some(tx)),
            Command::Listen(ears),
        ]);
        let here = std::thread::current().id();
        let mut mesh = oxel_ground::Mesh::default();
        let mut pcm = vec![];
        for _ in 0..60 {
            assert!(field.step(1. / 30.));
            if beside {
                let (_, aside) = field.read(|view| {
                    view.world.look(view.centre, 60., 2, &mut mesh);
                    std::thread::current().id() != here
                });
                assert!(aside, "the picture held up the ears");
            } else {
                field.state();
            }
            let mut block = [0.; 3200];
            play.fill(&mut block);
            pcm.extend(block);
        }
        pcm
    };
    let (alone, beside) = (drive(false), drive(true));
    assert!(alone.iter().any(|s| s.abs() > 0.005));
    assert!(alone == beside, "other samples");
}

#[test]
fn a_crate_rings_in_the_loading_bed_then_falls_quiet() {
    let pcm = record(false);
    assert!(pcm[96_000..288_000].iter().any(|s| s.abs() > 0.01));
    assert!(pcm[480_000..].iter().all(|&s| s == 0.));
}

#[test]
fn the_walker_plants_one_boot_after_another() {
    let pcm = record(true);
    let mut steps = 0;
    let mut sounding = false;
    for block in pcm[96_000..].chunks(1600) {
        let on = block.iter().any(|s| s.abs() > 0.003);
        if on && !sounding {
            steps += 1;
        }
        sounding = on;
    }
    assert!((4..=18).contains(&steps), "{steps} steps");
}

/// Exercise selection, the moving ears, and the mixer without an audio device.
#[test]
fn the_sedan_is_audible_from_the_cab_and_behind() {
    let options = Options::parse_from(["lab", "--map", "grounds", "--craft", "sedan"]);
    let site = options.site().unwrap();
    let mut field = Field::new(options.map, site, 42, options.craft);
    let mut game = Game::new(&options, site, &mut field);
    let sedan = options.craft.unwrap();
    assert_eq!(game.here().card, sedan);
    let (tx, mut play) = Playback::new(Traffic::<SLOTS>::default());
    field.command(vec![Command::Sound(Some(tx))]);
    let Command::Orders(mut drive) = orders(false) else {
        unreachable!()
    };
    let mut pcm = Vec::new();
    for view in ["Cab", "behind"] {
        game.desk.view_from(sedan, view).unwrap();
        let start = pcm.len();
        for i in 0..120 {
            if i == 30 {
                drive.helm.controls.throttle = 0.65;
            }
            game.watch(&mut field, 1. / 60.);
            let camera = game.view();
            let mut ears = Ears::new(&game, &camera.lens(camera.target, [800, 600], f64::MIN));
            assert_eq!(ears.mix.cab, view == "Cab");
            ears.sound.tyres = 0.;
            ears.sound.weather = 0.;
            ears.sound.knocks = 0.;
            field.command(vec![Command::Orders(drive), Command::Listen(ears)]);
            assert!(field.step(1. / 60.));
            let report = field.state();
            let body = report.crafts[report.helm].obstacle.expect("sedan body");
            assert!(report.obstacles[body].own);
            let mut block = [0.; 1600];
            play.fill(&mut block);
            pcm.extend(block);
        }
        assert!(
            pcm[start + 96_000..].iter().any(|s| s.abs() > 0.005),
            "{view}"
        );
    }
    if let Some(dir) = std::env::var_os("OXEL_SOUND") {
        oxel_audio::wav::write(&std::path::PathBuf::from(dir).join("sedan.wav"), &pcm).unwrap();
    }
}

#[test]
fn a_ridge_and_a_body_screen_the_same_sound() {
    use oxel_camera::sight::Obstacle;
    use oxel_ground::{
        Column,
        systems::pieces::{Piece, Pieces},
    };
    let options = Options::parse_from(["lab", "--map", "grounds"]);
    let mut field = Field::new(options.map, options.site().unwrap(), 42, None);
    let mut report = field.state();
    report.obstacles = Default::default();
    let world = Domain::new_empty(|[x, _]: [f64; 2]| Column {
        height: if x.abs() < 1. { 4. } else { 0. },
        ..Default::default()
    });
    let from = Location::new(-5., 2., 0.);
    let to = Location::new(5., 2., 0.);
    assert!(air::blocked(&world, &report, from, to));
    let high = |p: Location| p.translated([0., 5., 0.]);
    assert!(!air::blocked(&world, &report, high(from), high(to)));
    report.obstacles = vec![Obstacle {
        at: Location::new(0., 7., 0.),
        turn: glam::DQuat::from_rotation_y(0.7).to_array(),
        pieces: Pieces::new([Piece::new(Shape::cuboid([0.12, 1., 1.]))]),
        own: false,
    }]
    .into();
    assert!(air::blocked(&world, &report, high(from), high(to)));
}

mod listening;

mod boots;

mod mud;
