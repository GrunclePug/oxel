use super::*;
use crate::{craft, field::Field, maps};
use oxel_ground::systems::clock::Simulation;

fn caller(kind: Kind, id: u64) -> Caller {
    let rule = habitat::RULES.iter().find(|r| r.kind == kind).unwrap();
    Caller::new(rule, Location::new(0., 6., 0.), 6., id, 0.)
}

fn dawn() -> Conditions {
    Conditions {
        sun: Sun {
            day: 166.,
            up: 0.045,
            morning: true,
        },
        celsius: 19.,
        rain: 0.,
        wind: 2.,
    }
}

#[test]
fn the_sun_season_and_weather_choose_who_sings() {
    use Kind::*;
    let mut sky = dawn();
    let early = caller(Blackbird, 1);
    let late = caller(GreatTit, 2);
    let owl = caller(Tawny, 3);
    let cricket = caller(Cricket, 4);
    let buzz = caller(Grasshopper, 5);
    let frog = caller(ChorusFrog, 6);
    assert!(sky.activity(&early) > 0.90 && sky.activity(&late) > 0.90);
    assert_eq!(sky.activity(&owl), 0.);
    sky.sun.up = -0.05;
    assert!(sky.activity(&early) > 0. && sky.activity(&late) == 0.);
    sky.sun.up = 0.8;
    sky.celsius = 26.;
    assert!(sky.activity(&early) < 0.25 && sky.activity(&buzz) > 0.8);
    assert_eq!(sky.activity(&cricket), 0.);
    for bad in [
        Conditions { rain: 8., ..sky },
        Conditions { wind: 12., ..sky },
    ] {
        assert_eq!(bad.activity(&early), 0.);
        assert_eq!(bad.activity(&late), 0.);
    }
    sky.sun.up = -0.3;
    sky.sun.morning = false;
    assert_eq!(
        sky.activity(&early) + sky.activity(&late) + sky.activity(&buzz),
        0.
    );
    assert!(sky.activity(&owl) > 0. && sky.activity(&frog) > 0. && sky.activity(&cricket) > 0.);
    let cold = Conditions { celsius: 0., ..sky };
    assert_eq!(cold.activity(&cricket) + cold.activity(&frog), 0.);
    sky.sun.day = 13.;
    assert_eq!(sky.activity(&cricket) + sky.activity(&frog), 0.);
}

// Compare dates at the source. A snapshot can arrive partway into a phrase.
fn dates(hz: u32, neighbours: bool) -> Vec<(f64, u64, u8)> {
    let mut group = vec![caller(Kind::Chickadee, 123)];
    if neighbours {
        let mut other = caller(Kind::Chickadee, 485);
        other.at = other.at.translated([18., 0., 0.]);
        group.push(other);
        // Crossing a tile from the other side can give a different list order.
        if hz == 144 {
            group.reverse();
        }
    }
    let mut heard = Vec::new();
    let mut last = [None; 2];
    for i in 0..=hz * 300 {
        let now = f64::from(i) / f64::from(hz);
        for _ in 0..2 {
            song::advance(&mut group, now, &[], |_| dawn());
            for (index, c) in group.iter().enumerate() {
                if let Some(p) = c.state.playing
                    && last[index] != Some(p.id)
                {
                    last[index] = Some(p.id);
                    heard.push((p.start, c.id, p.take));
                }
            }
        }
    }
    heard.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    heard
}

#[test]
fn dated_calls_and_replies_match_at_fifteen_sixty_and_144_hz() {
    let joint = dates(60, true);
    assert_eq!(dates(15, true), joint);
    assert_eq!(dates(144, true), joint);
    let solo = dates(60, false);
    assert!(
        (60..=75).contains(&solo.len()),
        "{} songs in five minutes",
        solo.len()
    );
    let mut replies = 0;
    for &(at, id, take) in &joint {
        if id == 123 && !solo.iter().any(|v| v.0 == at) {
            replies += 1;
            assert!(joint.iter().any(|&(start, other, heard)| {
                let pause = at - start - Kind::Chickadee.take(heard).seconds();
                other != id && (0.31..1.73).contains(&pause) && heard != take
            }));
        }
    }
    assert!(replies > 2);
    for id in [123, 485] {
        let own: Vec<_> = joint.iter().filter(|v| v.1 == id).collect();
        assert!(own.windows(2).all(|w| w[0].2 != w[1].2));
    }
}

#[test]
fn footsteps_and_an_engine_interrupt_a_phrase_and_departure_allows_another() {
    let mut truck = craft::Shown::new(
        craft::Card::find("pickup").unwrap(),
        Location::new(21., 1., 0.),
    );
    truck.engine = Some(craft::Engine {
        turns: 260.,
        limit: 550.,
        gear: Some(3),
        stalled: false,
    });
    let running = Disturbance::from(&truck).unwrap();
    truck.engine.as_mut().unwrap().stalled = true;
    assert!(Disturbance::from(&truck).is_none());
    let boots = Disturbance {
        at: Location::ZERO,
        engine: false,
        radius: 7.,
    };
    for disturbance in [boots, running] {
        let mut birds = [caller(Kind::GreatTit, 3564)];
        for i in 0..100 {
            song::advance(&mut birds, f64::from(i) / 10., &[], |_| dawn());
            if birds[0].state.playing.is_some() {
                break;
            }
        }
        let started = birds[0].state.playing.unwrap().start;
        let arrival = started + 0.20;
        for dt in [0., 1., 4., 10.] {
            let now = arrival + dt;
            song::advance(&mut birds, now, std::slice::from_ref(&disturbance), |_| {
                dawn()
            });
            assert!(
                birds[0]
                    .state
                    .playing
                    .is_none_or(|p| p.kind == Kind::Wings && p.start == arrival)
            );
        }
        for dt in [10.5, 12., 14.] {
            song::advance(&mut birds, arrival + dt, &[], |_| dawn());
            assert!(
                birds[0]
                    .state
                    .playing
                    .is_none_or(|p| p.end() < arrival + dt)
            );
        }
        song::advance(&mut birds, arrival + 31., &[], |_| dawn());
        let p = birds[0].state.playing.unwrap();
        assert_eq!(p.kind, Kind::GreatTit);
        assert!(p.start > arrival + 14.);
    }
}

fn site(map: &str) -> (Field, Report) {
    let map = maps::find(map).unwrap();
    let mut field = Field::new(map, map.site(None).unwrap(), 42, None);
    let report = field.state();
    (field, report)
}

fn standing(world: &Domain, x: f64, z: f64) -> Location {
    let p = Location::new(x, 0., z);
    let bed = world.sample(p);
    p.translated([0., bed.height + bed.water + 1.65, 0.])
}

#[test]
fn felling_the_trees_removes_their_callers_but_leaves_the_grass() {
    use std::sync::Arc;
    let (field, report) = site("lake");
    let eye = standing(&field.world, -55., -37.);
    let mut banks = Banks::default();
    banks.survey(&field.world, &report, &Listener::default(), eye);
    let mut woods = report.woods.unwrap();
    let mut residents = Vec::new();
    let mut habitat = Habitat::default();
    habitat.settle(&woods, &banks, true, eye, 0., &mut residents);
    habitat.settle(&woods, &banks, true, eye, 0.5, &mut residents);
    let before: Vec<_> = residents.iter().map(|c| (c.id, c.at)).collect();
    let mut again = Vec::new();
    let mut later = Habitat::default();
    for now in [21., 21.1, 21.25, 21.5] {
        later.settle(&woods, &banks, true, eye, now, &mut again);
    }
    assert_eq!(
        before,
        again.iter().map(|c| (c.id, c.at)).collect::<Vec<_>>()
    );
    let mut perches = 0;
    let mut grass = 0;
    for c in &residents {
        if let Some(tile) = c.tile {
            perches += 1;
            Arc::make_mut(&mut woods.known).insert(tile, (100, Arc::from([])));
        } else if c.rule.home == habitat::Home::Grass {
            let bed = field.world.sample(c.at);
            assert!(bed.water <= 0.02 && bed.turf[0] + bed.turf[1] > 0.2);
            grass += 1;
        }
    }
    assert!(perches > 0 && grass > 0);
    habitat.settle(&woods, &banks, true, eye, 22., &mut residents);
    assert_eq!(before.len() - residents.len(), perches);
    assert!(residents.iter().all(|c| c.tile.is_none()));
}

#[path = "scenes.rs"]
mod scenes;

#[test]
fn two_neighbours_never_play_the_same_recording_over_itself() {
    let mut birds = [caller(Kind::Blackbird, 414), caller(Kind::Blackbird, 217)];
    birds[1].at = birds[1].at.translated([16., 0., 0.]);
    let mut overlaps = 0;
    for i in 0..5000 {
        let now = f64::from(i) / 10.;
        song::advance(&mut birds, now, &[], |_| dawn());
        if let [Some(a), Some(b)] = birds.each_ref().map(|c| c.state.playing)
            && a.end() > now
            && b.end() > now
        {
            assert_ne!(a.take, b.take, "two copies at {now} s");
            overlaps += 1;
        }
    }
    assert!(overlaps > 30);
}

#[test]
fn a_walker_hears_calls_above_the_weather_at_both_starting_points() {
    use crate::field::{Command, tests::orders};
    use crate::sound::air::Surroundings;
    use oxel_audio::live::{Mix, calls::Voices};
    for map in ["lake", "divide"] {
        let map = maps::find(map).unwrap();
        let mut field = Field::new(map, map.site(None).unwrap(), 42, None);
        let Command::Orders(mut order) = orders(false) else {
            unreachable!()
        };
        order.wind = map.wind;
        order.temperature = map.temperature;
        field.command(vec![
            Command::Enter(craft::Card::find("person").unwrap()),
            Command::Orders(order),
        ]);
        assert!(field.step(1. / 60.));
        let report = field.state();
        let here = &report.crafts[report.helm];
        let eye = here.person.as_ref().unwrap().eye();
        let world = &field.world;
        let mut a = Animals::default();
        let mut surroundings = Surroundings::default();
        let listener = Listener::default();
        let view = || View {
            world,
            report: &report,
            eye,
            listener: &listener,
            velocity: DVec3::ZERO,
            underwater: false,
        };
        let c = world.graph().now();
        let sun = Sun::at(&report, c);
        let weather = surroundings.weather(world, &report, &listener, eye, None, Mix::default());
        let mut air = oxel_audio::weather::Air::default();
        air.tune(weather);
        let mut voices = Voices::default();
        voices.tune(&a.hear(&surroundings.banks, view()));
        let (mut background, mut calls) = (0_f64, 0_f64);
        let mut windows = [0_f64; 6];
        let power = |pair: [f32; 2]| pair.into_iter().map(|x| f64::from(x).powi(2)).sum::<f64>();
        // Date the next half minute on the same map with the walker still.
        for i in 0..900 {
            let now = c.after(f64::from(i) / 30.);
            voices.tune(&a.at(&surroundings.banks, view(), now, sun));
            for _ in 0..1600 {
                let mut pair = [0.; 2];
                voices.mix(&mut pair, 1.);
                let energy = power(pair);
                calls += energy;
                windows[i as usize / 150] += energy;
                background += power(air.mix(1., 1.));
            }
        }
        let over = 10. * (calls / background).log10();
        println!("{} calls {over:.1} dB over wind and water", map.key);
        assert!((0. ..24.).contains(&over), "{} {over}", map.key);
        assert!(windows.iter().filter(|&&energy| energy > 0.001).count() >= 4);
    }
}

#[test]
fn a_disturbance_and_a_shower_do_not_move_the_song_clock() {
    let listen = |hz: u32| {
        let mut birds = [caller(Kind::GreatTit, 124), caller(Kind::GreatTit, 268)];
        birds[1].at = birds[1].at.translated([12., 0., 0.]);
        let truck = [Disturbance {
            at: Location::ZERO,
            engine: true,
            radius: 30.,
        }];
        let mut notes = Vec::new();
        let mut previous = [None; 2];
        for i in 0..100 * hz {
            let now = f64::from(i) / f64::from(hz);
            let present = (9. ..13.).contains(&now);
            let rain = (45. ..62.).contains(&now);
            song::advance(&mut birds, now, if present { &truck } else { &[] }, |_| {
                Conditions {
                    rain: if rain { 12. } else { 0. },
                    ..dawn()
                }
            });
            for (c, last) in birds.iter().zip(&mut previous) {
                if rain {
                    assert!(c.state.playing.is_none());
                }
                if let Some(p) = c.state.playing
                    && *last != Some(p.id)
                {
                    *last = Some(p.id);
                    if p.kind != Kind::Wings {
                        assert!(!(9. ..17.).contains(&p.start));
                    }
                    notes.push((p.start.to_bits(), c.id, p.kind, p.take));
                }
            }
        }
        notes.sort_unstable_by_key(|p| (p.0, p.1));
        assert!(notes.len() > 18);
        notes
    };
    assert_eq!(listen(15), listen(144));
}
