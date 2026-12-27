//! Roll back on a substep boundary while wake pressure and spray are pending.
use glam::DVec3;
use oxel_boat::{Boat, body::Sea, vessel::Vessel};
use oxel_ground::{
    Ground, Guest, Jet, Location,
    systems::{
        ground::Surface,
        params::{Order, Value},
    },
};

#[derive(Default)]
struct Lake {
    sheets: Vec<[u64; 5]>,
}
impl Ground for Lake {
    fn sample(&self, _: f64, _: f64) -> Surface {
        Surface {
            height: -8.,
            water_depth: 8.,
            ..Surface::default()
        }
    }
    fn peel(&mut self, jet: &Jet) -> [f64; 3] {
        let [x, y, z] = jet.velocity;
        self.sheets
            .push([jet.volume, x, y, z, jet.thick].map(f64::to_bits));
        [0.; 3]
    }
}

fn underway() -> Boat {
    let mut boat = Boat::landing_craft(Location::at_cell(1 << 56, -123), 0.2);
    let set = Order::Set("engine/total power".into(), Value::Number(2.2e6));
    assert!(set.obey(&mut boat).is_empty());
    boat.controls.throttle = 1.;
    let mut lake = Lake::default();
    let base = boat.at();
    for _ in 0..270 {
        boat.meet(&mut lake, base, 1. / 60.);
    }
    boat.controls.wheel = 0.4;
    boat.meet(&mut lake, base, 1. / 240.);
    boat.vessel.wells[0].volume = 0.12;
    assert!(boat.contact().strips.iter().any(|s| s.flow > 0.));
    boat
}

fn same(a: &Vessel, b: &Vessel) {
    let bits = |v: &Vessel| {
        let mut values = Vec::from(v.body.twist());
        values.extend(v.body.at.to_array());
        values.extend(v.body.turn.to_array());
        values.extend(v.books);
        values.extend(v.gains);
        values.extend(v.given);
        values.extend(v.wet.impulse);
        values.extend(v.wells.iter().map(|w| w.volume));
        for d in &v.drives {
            values.extend([
                d.crank,
                d.spin,
                d.thrust,
                d.motor.p,
                d.motor.metal,
                d.motor.trim,
                d.torque,
                d.gear,
                d.throttle,
            ]);
            values.extend(&d.wake.aft);
            values.extend(&d.wake.swirl);
            values.extend(d.wake.given);
        }
        values.into_iter().map(f64::to_bits).collect::<Vec<_>>()
    };
    assert_eq!(bits(a), bits(b));
    assert_eq!(a.exchange.water, b.exchange.water);
    assert_eq!(a.exchange.race, b.exchange.race);
    assert_eq!(a.exchange.taken, b.exchange.taken);
    let wave = |v: &Vessel| {
        v.patch
            .as_ref()
            .expect("wave patch")
            .picture()
            .1
            .into_iter()
            .map(f32::to_bits)
            .collect::<Vec<_>>()
    };
    assert_eq!(wave(a), wave(b));
}

#[test]
fn restore_the_guest_with_a_push_and_a_partial_sheet() {
    let mut live = underway();
    let base = live.at();
    live.push(base.translated([1., 0., 3.]), DVec3::new(-750., 150., 300.));
    let saved = live.checkpoint();
    let mut lakes = [Lake::default(), Lake::default()];
    // The running boat must not mutate the stored wake or pending impulse.
    live.meet(&mut lakes[0], base, 1. / 80.);
    let mut resumed = Boat::restore(&saved);
    resumed.meet(&mut lakes[1], base, 1. / 80.);
    assert!(!lakes[0].sheets.is_empty());
    for tick in 1..=120 {
        same(&live.vessel, &resumed.vessel);
        assert_eq!(live.pose(), resumed.pose());
        assert_eq!(live.contact(), resumed.contact());
        assert_eq!(
            live.deep().to_array().map(f64::to_bits),
            resumed.deep().to_array().map(f64::to_bits)
        );
        assert_eq!(
            live.gauges().fuel.to_bits(),
            resumed.gauges().fuel.to_bits()
        );
        assert_eq!(lakes[0].sheets, lakes[1].sheets);
        if tick == 120 {
            break;
        }
        let dt = 1. / [30., 60., 144., 240.][tick % 4];
        live.meet(&mut lakes[0], base, dt);
        resumed.meet(&mut lakes[1], base, dt);
    }
    assert_eq!(live.take_race(), resumed.take_race());
}

#[test]
fn restore_the_vessel_with_unclaimed_loads() {
    let mut live = underway().vessel;
    live.given[3] = -45.;
    live.step(&Sea::default(), 1. / 240.);
    assert!(!live.exchange.water.is_empty() && !live.exchange.race.is_empty());
    let saved = live.checkpoint();
    let mut resumed = Vessel::restore(&saved);
    same(&live, &resumed);
    for tick in 0..120 {
        for v in [&mut live, &mut resumed] {
            v.exchange = Default::default();
            if tick == 40 {
                v.body.gravity = 1.62;
            }
            v.step(&Sea::default(), 1. / 120.);
        }
        same(&live, &resumed);
    }
}

#[test]
fn portable_hull_and_guest_keep_the_wake() -> std::io::Result<()> {
    use oxel_boat::state::*;
    let mut live = underway();
    let guest = encode(&live)?;
    let hull = encode_vessel(&live.vessel)?;
    assert!(decode_vessel(&guest).is_err() && decode(&hull).is_err());
    let mut resumed = decode(&guest)?;
    assert_eq!(guest, encode(&resumed)?);
    assert_eq!(hull, encode_vessel(&decode_vessel(&hull)?)?);
    let base = live.at();
    for _ in 0..12 {
        for b in [&mut live, &mut resumed] {
            b.meet(&mut Lake::default(), base, 1. / 60.);
        }
        assert_eq!(
            encode_vessel(&live.vessel)?,
            encode_vessel(&resumed.vessel)?
        );
    }
    live.vessel.drives.pop();
    assert!(encode(&live).is_err());
    Ok(())
}
