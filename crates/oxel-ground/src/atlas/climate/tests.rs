//! The full column law is the reference. The fixture straddles the phase
//! boundary. Its cold columns reach zero after about nineteen seconds.
use super::*;
use crate::{Column, Domain, Location, Resolution, atlas::SIDE};
use std::io;

const KEY: Key = [-23, 17];
const CELL: Key = [KEY[0] * SIDE as i128, KEY[1] * SIDE as i128];

fn weather() -> Forcing {
    Forcing {
        air_temp_c: 5.,
        heat_transfer_wm2k: 10.,
        ..Default::default()
    }
}

fn world() -> Domain {
    let mut w = Domain::new_empty(|_: [f64; 2]| Column::default());
    assert!(w.set_resolution(Resolution {
        fine: Default::default(),
        half: Default::default(),
        quarter: Default::default(),
        eighth: Default::default(),
        ..Default::default()
    }));
    w
}

#[test]
fn the_wind_sees_cooling_snow_even_without_a_saved_edit() {
    let mut w = Domain::new_empty(|_: [f64; 2]| Column {
        snow_depth: 0.1,
        snow_density: 200.,
        ..Default::default()
    });
    let cooling = Forcing {
        air_temp_c: -15.,
        ..weather()
    };
    let map = &mut w.bed.map;
    map.begin_climate(cooling);
    let t = Patch::new(KEY, &map.site, 0);
    map.climate.retire(&t);
    let mut land = crate::Land(w.bed);
    let before = land.cover(CELL);
    land.0.map.end_climate(cooling, 20.);
    assert!(land.0.map.archived(KEY).is_none());
    assert!(!land.0.map.ids.contains_key(&KEY));
    let cooled = land.cover(CELL);
    assert_ne!(cooled, before);
    let mut covers = [crate::Cover::default(); SIDE * SIDE];
    land.covers(KEY, &mut covers);
    for (i, cover) in covers.iter().enumerate() {
        let cell = [CELL[0] + (i % SIDE) as i128, CELL[1] + (i / SIDE) as i128];
        assert_eq!(*cover, land.cover(cell), "{cell:?}");
    }
}

fn visit(w: &mut Domain) {
    w.set_sampling_seed(73);
    let map = &mut w.bed.map;
    map.begin_climate(weather());
    let slot = map.ensure(KEY, 0);
    let t = &mut map.patches[slot];
    for (i, c) in t.data.iter_mut().enumerate() {
        c.env.snow_depth = 0.10;
        c.env.snow_pressed_m = 0.008;
        c.env.snow_swe = 0.015;
        c.env.snow_temp_c = if i % 2 == 0 { -0.03 } else { 0. };
        c.sync();
    }
    t.touch(2);
    t.seeping = false;
    t.thermal = true;
    map.replan = true;
    map.activate(Location::ZERO, Location::ZERO);
    assert!(!map.ids.contains_key(&KEY));
    assert!(map.climate.held(KEY));
}

fn advance(w: &mut Domain, hz: usize, seconds: usize) {
    let dt = 1. / hz as f64;
    for _ in 0..seconds * hz {
        w.bed.map.end_climate(weather(), dt);
    }
}

#[test]
fn retained_ice_and_liquid_follow_the_column_until_a_wheel_returns() {
    for hz in [30, 60, 144] {
        let mut w = world();
        visit(&mut w);
        let map = &w.bed.map;
        let mut control = [map.full(CELL).env, map.full([CELL[0] + 1, CELL[1]]).env];
        let mass = w.inventory().water_equivalent_m3();
        let dt = 1. / hz as f64;
        for second in 1..=57 {
            advance(&mut w, hz, 1);
            for i in 1..=hz {
                let f = Forcing {
                    time_s: (second - 1) as f64 + i as f64 * dt,
                    ..weather()
                };
                for c in &mut control {
                    oxel_hydro::advance_column(c, f, dt);
                }
            }
            let inv = w.inventory();
            assert!((inv.water_equivalent_m3() - mass).abs() < 2e-15);
            let liquid = 0.5
                * crate::atlas::TILE.powi(2)
                * (control[0].snow_liquid + control[1].snow_liquid);
            assert!(
                (inv.snow_liquid_m3 - liquid).abs() < 1e-9,
                "{hz} Hz, {second} s"
            );
            for (x, expected) in control.iter().enumerate() {
                let c = w.bed.map.full([CELL[0] + x as i128, CELL[1]]).env;
                assert!((c.snow_temp_c - expected.snow_temp_c).abs() < 1e-10);
                assert!((c.snow_liquid - expected.snow_liquid).abs() < 2e-10);
                assert!((c.snow_swe - expected.snow_swe).abs() < 2e-10);
                assert!((c.snow_depth - expected.snow_depth).abs() < 2e-9);
                assert_eq!(c.water.depth, 0.);
            }
        }
        // A double-width contact reservation has to see the fine result
        // immediately, even if this member was last in the draw order.
        let map = &mut w.bed.map;
        let before = map.full(CELL);
        let at = Location::at_cell(CELL[0], CELL[1]);
        map.activate(at, at);
        assert!(!map.climate.held(KEY));
        let slot = map.ids[&KEY];
        assert_eq!(map.patches[slot].level, 0);
        assert_eq!(map.patches[slot].data[0], before);
        assert!((w.inventory().water_equivalent_m3() - mass).abs() < 2e-14);
    }
}

#[test]
fn a_new_sky_or_a_large_step_closes_the_old_heat_interval() {
    for changes in [true, false] {
        let mut w = world();
        visit(&mut w);
        advance(&mut w, 60, 17);
        let map = &mut w.bed.map;
        let expected = map.full([CELL[0] + 1, CELL[1]]);
        let f = if changes {
            Forcing {
                air_temp_c: -9.,
                ..weather()
            }
        } else {
            weather()
        };
        map.prepare_climate(f, if changes { 1. / 60. } else { 44. });
        map.activate(Location::ZERO, Location::ZERO);
        assert!(!map.climate.held(KEY));
        assert!(map.patches[map.ids[&KEY]].active);
        assert_eq!(map.full([CELL[0] + 1, CELL[1]]), expected);
    }
}

#[test]
fn a_checkpoint_preserves_the_draw_order_and_the_unbooked_tail() -> io::Result<()> {
    let mut a = world();
    visit(&mut a);
    advance(&mut a, 60, 16);
    a.bed.map.end_climate(weather(), 0.017);
    let bytes = a.checkpoint()?;
    assert!(a.checkpoint_with_body_rows()? == a.freeze_with_body_rows()?()?);
    let mut b = world();
    b.restore(&bytes)?;
    assert_eq!(a.inventory(), b.inventory());
    assert!(b.checkpoint()? == bytes);
    for hz in [30, 60, 144] {
        advance(&mut a, hz, 9);
        advance(&mut b, hz, 9);
        assert_eq!(a.inventory(), b.inventory());
        assert_eq!(a.bed.map.full(CELL), b.bed.map.full(CELL));
        assert!(a.checkpoint()? == b.checkpoint()?);
    }
    Ok(())
}

#[test]
fn a_distant_wheel_compresses_todays_snow() {
    let mut w = world();
    visit(&mut w);
    advance(&mut w, 30, 35);
    let press = crate::archive::Track {
        snow: 0.025,
        time: 35.,
        ..Default::default()
    };
    let map = &mut w.bed.map;
    let mut expected = map.full(CELL);
    press.apply(&mut expected);
    map.track(CELL, press);
    assert!(!map.climate.held(KEY));
    assert_eq!(map.full(CELL), expected);
}

#[test]
fn the_first_overflow_preempts_the_draw_order() {
    let mut w = world();
    visit(&mut w);
    let map = &mut w.bed.map;
    let i = map.ensure(KEY, 0);
    let patch = &mut map.patches[i];
    let wet = &mut patch.data[1].env;
    let rate = Air::new(weather()).heat() / oxel_hydro::MELT_J_M3;
    // At this density it holds 3 mm and loses 0.2 mm of capacity
    // per mm melted. The first release is at t = 4.25 seconds.
    wet.snow_liquid = 0.003 - 1.2 * 4.25 * rate;
    patch.touch_cell(3, 1);
    patch.thermal = true;
    map.replan = true;
    map.activate(Location::ZERO, Location::ZERO);
    assert!(map.climate.held(KEY));
    for _ in 0..37 {
        map.end_climate(weather(), 0.1);
    }
    map.prepare_climate(weather(), 0.1);
    map.activate(Location::ZERO, Location::ZERO);
    assert!(map.climate.held(KEY));
    map.end_climate(weather(), 0.1);
    map.prepare_climate(weather(), 0.1);
    map.activate(Location::ZERO, Location::ZERO);
    assert!(!map.climate.held(KEY));
    assert!(map.patches[map.ids[&KEY]].active);
    let mut wet = map.full([CELL[0] + 1, CELL[1]]).env;
    assert_eq!(wet.water.depth, 0.);
    let mut f = weather();
    f.time_s = 4.249;
    oxel_hydro::advance_column(&mut wet, f, 0.449);
    assert_eq!(wet.water.depth, 0.);
    f.time_s = 4.251;
    oxel_hydro::advance_column(&mut wet, f, 0.002);
    assert!(wet.water.depth > 0.);
}

#[cfg(feature = "store")]
#[test]
fn durable_snow_includes_the_tail_without_advancing_the_live_clock() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("melt");
    let mut w = world();
    w.open_store(&file, 3, 73, 1)?;
    visit(&mut w);
    advance(&mut w, 30, 32);
    let current = w.bed.map.full(CELL);
    let inventory = w.inventory();
    w.flush_store()?;
    assert!(w.bed.map.climate.held(KEY));
    assert_eq!(w.bed.map.full(CELL), current);
    assert_eq!(w.inventory(), inventory);
    drop(w);
    let mut other = world();
    other.open_store(&file, 3, 73, 1)?;
    other.bed.map.ensure(KEY, 0);
    other.flush_store()?;
    let loaded = other.bed.map.full(CELL);
    assert_eq!(loaded.env.snow_liquid, current.env.snow_liquid);
    assert_eq!(loaded.env.snow_swe, current.env.snow_swe);
    assert_eq!(loaded.env.snow_depth, current.env.snow_depth);
    Ok(())
}
