//! A single rear tyre, so an earlier front wheel cannot fill the gap.
//! Use real view pages and the live player's correction at 60 km/h.
use super::*;
use crate::{
    Pose,
    presentation::{blend, correct},
};
use oxel_ground::{CELL, Ground, Guest, LocalTracks, Road, Rolling, Tread};

const V: f64 = 60. / 3.6;
const DT: f64 = 1. / 60.;

struct Rear<'a> {
    z: f64,
    tread: &'a Tread,
}
impl Guest for Rear<'_> {
    fn at(&self) -> Location {
        Location::new(0.75, -0.025, self.z)
    }
    fn meet(&mut self, _: &mut dyn Ground, _: Location, _: f64) {
        unreachable!()
    }
    fn drive(&mut self, road: &mut dyn Road, origin: Location, dt: f64) {
        let c = load(self.at(), V, dt, origin);
        let [x, y, z] = c.point;
        let wheel = Rolling {
            tread_speed: V,
            patch_angle: -self.z / self.tread.radius,
            axle: [1., 0., 0.],
            hub: [x, y + self.tread.radius, z],
            ..Default::default()
        };
        road.roll(c, wheel, Some(self.tread));
    }
}
impl Rear<'_> {
    fn advance(&mut self, w: &mut Domain, dt: f64) {
        w.step_among(dt, Default::default(), Some(self.at()), &mut [self]);
    }
}

/// Air between the back edge of the 200 mm patch and the latest
/// marked texel on its centre line, in metres.
fn gap(shown: &Imprints, z: f64, scratch: &mut [Texel]) -> f64 {
    let pixel = CELL / 16.;
    let x = (0.75 / pixel) as usize;
    let rear = z - 0.1;
    let tile = (rear / (CELL * 16.)).floor() as i128;
    for k in (tile - 3..=tile).rev() {
        if shown.read([0, k], scratch) {
            for i in (0..256).rev() {
                let edge = (k as f64 * 256. + (i + 1) as f64) * pixel;
                if edge <= rear + pixel && scratch[i * 256 + x].mark() > 0. {
                    return (rear - edge).max(0.);
                }
            }
        }
    }
    f64::INFINITY
}

#[test]
fn own_tracks_reach_the_predicted_rear_tyre() -> io::Result<()> {
    let tread = Tread::from_asset(Default::default(), false, &Default::default());
    let mut scratch = vec![Texel::default(); 256 * 256];
    let mut worst = 0_f64;
    for (hz, rtt) in [30, 60, 144]
        .into_iter()
        .flat_map(|hz| [0, 50, 100].map(|rtt| (hz, rtt)))
    {
        let dt = 1. / f64::from(hz);
        let mut world = Domain::new_empty(dirt);
        let mut viewer = Viewer::default();
        let mut local = Domain::new_empty(dirt);
        local.observe_print_contacts();
        let mut tracks = LocalTracks::default();
        let mut renderer = Imprints::default();
        let mut area = Window::new(Location::ZERO, [1; 32]);
        let mut car = Domain::new_with_pickup(dirt);
        let mut target = Pose {
            at: Location::ZERO,
            turn: [0., 0., 0., 1.],
            velocity: [0., 0., V],
            hubs: vec![],
            stand: 0,
            squat: [0; 2],
            asleep: false,
        };
        correct(&mut car, &target, 0., 1.);
        let mut got = 0.;
        let mut flight = None;
        let mut host = Arc::new(Imprints::default());
        let mut gaps = Vec::new();
        let mut tick = 0;
        for i in 1..=2 * hz {
            let now = f64::from(i) * dt;
            let mut rear = Rear {
                z: 0.,
                tread: &tread,
            };
            while (tick + 1) * hz <= i * 60 {
                tick += 1;
                let sent = f64::from(tick) * DT;
                rear.z = V * sent;
                rear.advance(&mut world, DT);
                // One outstanding request. The next request reaches the
                // first 50 ms batch strictly after a round trip.
                if tick % (3 * (1 + rtt / 50)) == 0 {
                    let area = Window::new(rear.at(), [1; 32]);
                    let arrival = sent + f64::from(rtt) / 2000.;
                    flight = Some((arrival, rear.z, area, viewer.see(area, &world)?));
                }
            }
            car.correct_pickup(|_, c| c.translate([0., 0., V * dt]));
            rear.z = car.pose().position.relative_to(Location::ZERO)[2];
            rear.advance(&mut local, dt);
            let received = flight.as_ref().is_some_and(|(at, ..)| *at <= now + 1e-9);
            if received {
                let (_, z, window, shown) = flight.take().unwrap();
                area = window;
                target.at = Location::new(0., 0., z);
                got = now;
                host = shown;
            }
            correct(&mut car, &target, now - got, blend(dt));
            tracks.show(&mut local, &host, received, |k| area.contains(k))?;
            let picture = local.imprints();
            renderer.apply(picture.patch_since(renderer.owner(), renderer.revision()));
            if received && !host.is_empty() {
                assert!(same(&host, &renderer, area));
            }
            if now > 0.5 {
                let z = car.pose().position.relative_to(Location::ZERO)[2];
                gaps.push(gap(&renderer, z, &mut scratch));
            }
        }
        // No new host marks. A reply must erase even those provisional
        // cells that the host never touched.
        local.step_empty(dt, target.at);
        tracks.show(&mut local, &host, true, |k| area.contains(k))?;
        renderer.apply(
            local
                .imprints()
                .patch_since(renderer.owner(), renderer.revision()),
        );
        assert!(same(&host, &renderer, area));
        gaps.sort_by(f64::total_cmp);
        let max = *gaps.last().unwrap();
        println!(
            "{hz} Hz, 60 km/h, {rtt} ms round trip, gap median {:.3} m max {max:.3} m",
            gaps[gaps.len() / 2]
        );
        worst = worst.max(max);
    }
    assert!(worst <= 0.5, "rear tyre left a gap of {worst} m");
    Ok(())
}

#[test]
fn provisional_contacts_never_enter_the_world() -> io::Result<()> {
    let tread = Tread::from_asset(Default::default(), false, &Default::default());
    let mut plain = Domain::new_empty(dirt);
    let mut local = Domain::new_empty(dirt);
    plain.set_imprints_enabled(false);
    local.observe_print_contacts();
    let mut tracks = LocalTracks::default();
    let host = Imprints::default();
    for i in 1..=6 {
        let mut rear = Rear {
            z: V * f64::from(i) * DT,
            tread: &tread,
        };
        rear.advance(&mut plain, DT);
        rear.advance(&mut local, DT);
        tracks.show(&mut local, &host, i == 1, |_| true)?;
    }
    assert!(!local.imprints().is_empty());
    assert!(plain.imprints().is_empty());
    assert!(plain.checkpoint()? == local.checkpoint()?);
    local.step_empty(DT, Location::ZERO);
    tracks.show(&mut local, &host, true, |_| true)?;
    assert!(local.imprints().is_empty());
    Ok(())
}

#[test]
fn a_numbered_sole_does_not_predict_a_rolling_strip() -> io::Result<()> {
    let mut w = Domain::new_empty(dirt);
    w.observe_print_contacts();
    let mut tracks = LocalTracks::default();
    let host = Imprints::default();
    let sole = Underside::block(0.24, 0.11);
    for i in 0..6 {
        let at = Location::new(0.3, -0.025, V * f64::from(i) * DT);
        w.step_with(DT, at, |g, o, d| g.apply_shape(load(at, V, d, o), &sole));
        tracks.show(&mut w, &host, i == 0, |_| true)?;
    }
    assert!(w.imprints().is_empty());
    Ok(())
}

/// Actual support boots go through the same stream as the tyres. A
/// spectator who arrives after the stop sees the same marks on the floor.
#[test]
fn a_late_joiner_sees_the_riders_boot_beside_the_tyres() -> io::Result<()> {
    use oxel_vehicle::{Vehicle, fleet};
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("slot");
    let mut host = Domain::new_empty(dirt);
    host.open_slot(&path, 77, 42, 1, 2_000_000_000)?;
    let mut bike = crate::rig::Car::new(1, 0., 0.);
    bike.body = Vehicle {
        first: 8,
        ..Vehicle::new(fleet::motorcycle())
    };
    bike.controls.brake = true;
    bike.controls.handbrake = true;
    let mut seen = Viewer::default();
    let area = Window::new(Location::ZERO, [7; 32]);
    for i in 0..120 {
        host.step_among(
            DT,
            Default::default(),
            Some(Location::ZERO),
            &mut [&mut bike],
        );
        if i % 30 == 29 {
            let view = seen.see(area, &host)?;
            assert!(same(host.imprints(), &view, area));
        }
    }
    let view = Viewer::default().see(area, &host)?;
    assert!(same(host.imprints(), &view, area));
    let sole = bike
        .body
        .feels
        .soles
        .into_iter()
        .flatten()
        .next()
        .expect("standing on one foot");
    let p = oxel_ground::systems::math::rotate(bike.body.orientation, sole);
    let at = bike.at().translated(p);
    let floor = |x: f64, z: f64| view.relief(at.translated([x, 0., z]));
    let bottom = (-4..=4)
        .flat_map(|x| (-6..=6).map(move |z| floor(f64::from(x) * 0.01, f64::from(z) * 0.01)))
        .fold(0_f64, f64::min);
    assert!(bottom < -0.001, "no loaded boot {bottom} m");
    host.close_store()?;
    drop(host);
    let mut back = Domain::new_empty(dirt);
    back.open_slot(&path, 77, 42, 1, 2_000_000_000)?;
    back.step_empty(DT, at);
    assert!(same(back.imprints(), &view, area));
    back.close_store()?;
    Ok(())
}
