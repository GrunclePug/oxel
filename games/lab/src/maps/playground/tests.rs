use super::*;
use crate::craft::{Card, Helm, bumps::Bumps};
use egui::Key;
use oxel_bodies::Bodies;
use oxel_bodies::props::Things;
use oxel_ground::{Controls, Guest};
use oxel_walker::{Person, skeleton::Joint};

fn station(name: &str) -> Thing {
    things()
        .into_iter()
        .find(|t| t.kind.name.strip_prefix("play_") == Some(name))
        .unwrap()
}

#[test]
fn the_playground_opens_on_foot_at_every_station() {
    let map = crate::maps::find("playground").unwrap();
    for place in &map.sites {
        assert_eq!(place.helm, Some("person"));
        let who = place.crafts().find(|(c, _, _)| c.is_person()).unwrap().1;
        assert_eq!(Yard.column(who.cell).asphalt, 1.);
        for thing in (map.things)(place) {
            let [dx, _, dz] = who.relative_to(Location::new(thing.at[0], 0., thing.at[1]));
            let (sin, cos) = thing.yaw.sin_cos();
            let (x, z) = (dx * cos - dz * sin, dx * sin + dz * cos);
            assert!(
                thing.kind.body().hulls.iter().all(|h| {
                    h.iter().all(|p| x - p.x > 0.35)
                        || h.iter().all(|p| p.x - x > 0.35)
                        || h.iter().all(|p| z - p.z > 0.35)
                        || h.iter().all(|p| p.z - z > 0.35)
                }),
                "{} begins in {}",
                place.key,
                thing.kind.name
            );
        }
    }
    let props = (map.things)(&map.sites[0]);
    assert_eq!(props.iter().filter(|t| t.hold == Hold::Loose).count(), 12);
    for t in props {
        let body = t.kind.body();
        let mesh = oxel_bodies::props::model::mesh(t.kind.glb).unwrap();
        assert!(!mesh.indices.is_empty() && !body.hulls.is_empty());
    }
}

#[test]
fn the_solids_agree_with_the_signs() {
    for (name, height, width) in [
        ("stand_bar", 2.03, 1.8),
        ("stand_tube", 2.03, 1.8),
        ("stoop_bar", 1.65, 1.8),
        ("stoop_tube", 1.65, 1.8),
        ("duck_bar", 1.38, 1.8),
        ("duck_tube", 1.38, 1.8),
        ("crawl_bar", 0.6, 1.8),
        ("crawl_tube", 0.5, 0.5),
    ] {
        let hulls = &station(name).kind.body().hulls;
        let mut clearance = f64::INFINITY;
        // Check the complete opening, including the two edges. Neither a
        // notice nor one of its posts may narrow the approach.
        for hull in hulls {
            let away = width * 0.5 - 1e-5;
            if hull.iter().any(|p| p.x < away) && hull.iter().any(|p| p.x > -away) {
                let low = hull.iter().map(|p| p.y).fold(f64::INFINITY, f64::min);
                clearance = clearance.min(low);
            }
        }
        assert!(
            (clearance - height).abs() < 1e-5,
            "{name} leaves {clearance} m across {width} m"
        );
    }
    for (name, degrees) in [
        ("gentle", 5.),
        ("wood", 10.),
        ("steel", 20.),
        ("rubber", 30.),
        ("steep", 40.),
        ("limit", 50.),
    ] {
        let hulls = &station(name).kind.body().hulls;
        let angle = hulls
            .iter()
            .flat_map(|h| {
                oxel_bodies::props::sides(&h.iter().map(|p| p.to_array()).collect::<Vec<_>>())
            })
            .map(|s| {
                (s.turn * glam::DVec3::Y)
                    .y
                    .clamp(-1., 1.)
                    .acos()
                    .to_degrees()
            })
            .filter(|a| *a < 60.)
            .fold(0., f64::max);
        assert!(
            (angle - degrees).abs() < 1e-4,
            "{name} is at {angle} degrees"
        );
    }
}

#[test]
fn the_stones_are_measured_from_centre_to_centre() {
    let mut stones = station("stones")
        .kind
        .body()
        .hulls
        .iter()
        .filter(|h| h.iter().all(|p| p.y < 0.19))
        .map(|h| h.iter().sum::<glam::DVec3>() / h.len() as f64)
        .collect::<Vec<_>>();
    stones.sort_by(|a, b| a.z.total_cmp(&b.z));
    assert_eq!(stones.len(), 9);
    for pair in stones.windows(2) {
        assert!((pair[0].distance(pair[1]) - 1.33).abs() < 1e-5);
    }
}

#[test]
fn the_run_ups_are_level_and_use_the_ground_on_the_sign() {
    let land = |x| Yard.column(Location::new(x, 0., 24.5).cell);
    assert_eq!(land(7.).asphalt, 1.);
    for (x, strip) in [(11., 1), (15., 2), (19., 0), (23., 3), (27., 4)] {
        let actual = land(x);
        let strip = grounds::column([grounds::strips::middle(strip), 80.]);
        assert_eq!(actual.height, 0.);
        assert_eq!(actual.asphalt, 0.);
        assert_eq!(actual.soil, strip.soil);
        assert_eq!(actual.moisture, strip.moisture);
    }
}

// Lay the actual fixture by itself so the approach and the run-out are clear.
// The player, the hulls and the ground meet just as in Field::step.
fn walk(
    name: &str,
    hz: i32,
    z: f64,
    seconds: f64,
    mut input: impl FnMut(&Person, f64) -> Helm,
) -> Person {
    let dt = 1. / f64::from(hz);
    let mut thing = station(name);
    thing.at = [0., 0.];
    let mut world = Domain::new_box(Yard, [[-4., z - 2.], [4., 14.]]);
    let bodies = Bodies::join(&mut world);
    let mut things = Things::lay(&world, &bodies, &[thing]);
    let card = Card::find("person").unwrap();
    let mut crafts = vec![(card, (card.build)())];
    crafts[0].1.place(&mut world, Location::new(0., 0., z), 0.);
    let mut bumps = Bumps::default();
    for i in 0..(seconds * f64::from(hz)).ceil() as i32 {
        let who = crafts[0].1.walker().unwrap();
        let helm = input(who, f64::from(i) * dt);
        crafts[0].1.steer(Some(&helm), dt);
        bumps.meet(&mut world, &mut crafts);
        let mut met = bumps.guests(&mut crafts);
        let focus = met[0].at();
        let mut guests: Vec<&mut (dyn Guest + Send)> = met.iter_mut().map(|m| m as _).collect();
        things.gather(&mut world);
        world.step_among(dt, Controls::default(), Some(focus), &mut guests);
        things.follow(&mut world);
    }
    crafts[0].1.walker().unwrap().clone()
}

fn ahead() -> Helm {
    Helm {
        controls: Controls {
            throttle: 1.,
            ..Controls::default()
        },
        ..Helm::default()
    }
}
fn forward(who: &Person) -> f64 {
    who.at().relative_to(Location::ZERO)[2]
}

#[test]
fn a_walker_goes_up_over_a_landing_and_down_the_other_flight() {
    let mut high: f64 = 0.;
    let who = walk("garden", 60, -1.4, 8.5, |p, _| {
        for sole in p.soles().iter().filter(|s| s.down) {
            high = high.max(sole.at.local[1]);
        }
        ahead()
    });
    assert!((high - 0.66).abs() < 0.01, "highest step taken was {high}");
    assert!(
        forward(&who) > 7.4 && who.at().local[1].abs() < 0.15,
        "{:?}",
        who.at()
    );
    assert_eq!(who.books().falls, 0);
}

#[test]
fn under_a_ceiling_the_head_stays_low_until_it_is_clear() {
    let mut top: f64 = 0.;
    let who = walk("duck_tube", 60, -2.5, 7., |p, _| {
        let z = forward(p);
        if z.abs() < 1. {
            top = top.max(crown(p));
        }
        Helm {
            held: [Key::Q].into_iter().filter(|_| z < -0.5).collect(),
            ..ahead()
        }
    });
    assert!(forward(&who) > 1.8, "stuck at {}", forward(&who));
    assert!((0.95..=1.38).contains(&top), "top of the head at {top} m");
    assert!(who.hips().local[1] > 0.8);
    assert_eq!(who.books().falls, 0);
}

#[test]
fn space_and_a_step_forward_mount_a_waist_high_ledge() {
    let mut jumped = false;
    let who = walk("ledges", 60, -2.8, 4., |p, t| {
        let mut helm = if forward(p) < -0.45 {
            ahead()
        } else {
            Helm::default()
        };
        if t > 1.65 && !jumped {
            helm.controls.brake = true;
            jumped = true;
        }
        helm
    });
    let at = who.at().relative_to(Location::ZERO);
    assert!(
        at[2] > -0.9 && at[2] < 0.95 && (at[1] - 0.95).abs() < 0.1,
        "standing at {at:?}"
    );
    assert_eq!(who.books().falls, 0);
}

#[test]
fn the_slippery_patch_has_its_own_friction_under_a_boot() {
    let who = walk("slide", 60, -4.8, 2., |_, _| ahead());
    assert!(forward(&who) > -3.8);
    assert!(
        who.decks
            .iter()
            .any(|d| !d.boxes.is_empty() && d.grip < 0.2)
    );
}

#[test]
fn somebody_walking_towards_a_low_beam_stoops_in_time() {
    let mut height = 0_f64;
    let who = walk("stoop_bar", 60, -2., 4., |p, _| {
        if forward(p).abs() < 0.22 {
            height = height.max(crown(p));
        }
        ahead()
    });
    assert!(
        forward(&who) > 1. && (1.25..=1.65).contains(&height),
        "at {} crown at {height}",
        forward(&who)
    );
    assert!(crown(&who) > 1.67);
    assert_eq!(who.books().falls, 0);
}

fn crown(p: &Person) -> f64 {
    let pose = p.shown().pose();
    pose.place.relative_to(Location::ZERO)[1] + pose.joints[Joint::Head as usize].at[1] + 0.14
}
