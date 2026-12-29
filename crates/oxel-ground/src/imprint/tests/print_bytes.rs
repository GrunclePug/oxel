//! Reproducible storage measurements. Move the fitted wheels and the two
//! halves of each actual boot over the same plastic surface. This isolates
//! the print record from solver time, road noise, and changing moisture.
use super::*;
use crate::{Column, atlas::TILE};
use std::{hint::black_box, io, time::Instant};

#[path = "../../../../oxel-walker/src/footing.rs"]
#[expect(dead_code, reason = "the rig uses the outline and tread of a sole")]
mod footing;

const DT: f64 = 1. / 60.;
const SPEED: f64 = 9.;

fn dirt(_: [f64; 2]) -> Column {
    Column {
        soil: [0., 0., 0.35, 0.],
        ..Default::default()
    }
}

fn wheels(build: std::sync::Arc<rig::build::Build>, metres: f64) -> Imprints {
    let load = (build.body.mass + build.mounts.iter().map(|m| m.mass).sum::<f64>()) * 9.81 / 4.;
    let v = rig::Vehicle::new(build);
    let d = Domain::new_empty(dirt);
    let mut im = Imprints::default();
    im.set_capacity(usize::MAX);
    for k in 0..=((metres + 8.) / (SPEED * DT)).ceil() as usize {
        let t = k as f64 * DT;
        let z = SPEED * t - 4.;
        for (i, wheel) in v.wheels.iter().enumerate() {
            let tyre = wheel.mount.tyre;
            let [across, _, along] = wheel.mount.at;
            let (mut c, mut w) = contact([0., 1.], SPEED, 0., -z / tyre.radius);
            c.wheel = Some(TRUCK + i);
            c.point = [across, 0., z + along];
            c.width = tyre.width;
            c.normal_load = load;
            c.pressure = load / (c.width * c.length);
            w.tyre = v.tyre;
            w.size = tyre;
            w.hub = [across, tyre.radius, z + along];
            w.axle = [1., 0., 0.];
            im.note(
                c,
                w,
                Location::ZERO.translated(c.point),
                DT,
                Some(v.tread(i)),
            );
        }
        im.update(&d.bed.map, |_| None, |_| DIRT, [t, DT], 0.);
    }
    im
}

fn soles(metres: f64, tank: bool) -> Imprints {
    // A hypothetical tracked vehicle. Two belts of 600 mm with 150 mm
    // shoes at a pitch of 160 mm and a 12 mm grouser on each.
    let shoe = Underside::new([[-0.075, 0.075], [-0.3, 0.3]], |z, x| {
        (x.abs() < 0.3 && z.abs() < 0.075).then_some([0., if z.abs() < 0.012 { 0. } else { 0.012 }])
    });
    let mut d = Domain::new_empty(dirt);
    let map = &mut d.bed.map;
    let pitch = if tank { 0.16 } else { 0.75 };
    for k in 0..((metres + 2.) / pitch).ceil() as usize {
        let z = k as f64 * pitch - 1.;
        for half in [false, true] {
            let left = k % 2 == 0;
            let (shape, x, z, [length, width], load) = if tank {
                (&shoe, if half { 1.2 } else { -1.2 }, z, [0.15, 0.6], 8100.)
            } else {
                let off = if half {
                    footing::HALVES
                } else {
                    -footing::HALVES
                };
                (
                    footing::sole(left, half),
                    if left { -0.1 } else { 0.1 },
                    z + off,
                    [0.5 * footing::SOLE[0], footing::SOLE[1]],
                    420.,
                )
            };
            let point = [x, -0.025, z];
            let c = Contact {
                wheel: Some(TRUCK + k * 2 + usize::from(half)),
                point,
                normal: [0., 1., 0.],
                forward: [0., 0., 1.],
                normal_load: load,
                pressure: load / (length * width),
                length,
                width,
                sinkage: 0.025,
                dt: DT,
                ..Default::default()
            };
            assert!(Imprints::note_shape(
                map,
                c,
                Location::ZERO.translated(point),
                shape
            ));
        }
        let mut im = std::mem::take(&mut map.imprints);
        im.update(map, |_| None, |_| DIRT, [(k + 1) as f64 * DT, DT], 0.);
        map.imprints = im;
    }
    std::mem::take(&mut map.imprints)
}

fn median(mut run: impl FnMut()) -> f64 {
    run();
    let mut samples = [0.; 11];
    for elapsed in &mut samples {
        let start = Instant::now();
        for _ in 0..16 {
            run();
        }
        *elapsed = start.elapsed().as_secs_f64() * 1e6 / 16.;
    }
    samples.sort_by(f64::total_cmp);
    samples[5]
}

fn report(label: &str, mut im: Imprints, rows: i128) -> io::Result<()> {
    let length = rows as f64 * TILE;
    let keys: Vec<_> = im
        .store
        .tiles
        .keys()
        .copied()
        .filter(|k| (0..rows).contains(&k[1]))
        .collect();
    let raw = keys
        .iter()
        .map(|k| im.store.tiles[k].cells.len() * 512)
        .sum::<usize>();
    let saved: Vec<_> = keys.iter().map(|&k| im.capture(k).unwrap()).collect();
    let packed: Vec<_> = saved.iter().map(Saved::encode).collect::<io::Result<_>>()?;
    let bytes: usize = packed.iter().map(Vec::len).sum();
    assert!(0 < bytes && bytes < raw);
    for bytes in &packed {
        assert_eq!(Saved::decode(bytes)?.encode()?, *bytes);
    }
    let encode = median(|| {
        for tile in &saved {
            black_box(tile.encode().unwrap());
        }
    });
    let decode = median(|| {
        for bytes in &packed {
            black_box(Saved::decode(bytes).unwrap());
        }
    });
    println!(
        "{label} {length:.3} m, {} tiles, raw {raw} B ({:.0} B/m), packed {bytes} B ({:.0} B/m), encode {:.2} us/m, decode {:.2} us/m",
        keys.len(),
        raw as f64 / length,
        bytes as f64 / length,
        encode / length,
        decode / length,
    );
    Ok(())
}

#[test]
#[ignore = "storage and time per metre, run in the timed profile"]
fn storage_of_a_metre_of_track() -> io::Result<()> {
    let rows = 16;
    let length = rows as f64 * TILE;
    report("buggy", wheels(rig::fleet::buggy(), length), rows)?;
    report("pickup", wheels(rig::fleet::pickup(), length), rows)?;
    report("boots", soles(length, false), rows)?;
    report("tank fixture", soles(length, true), rows)
}

#[test]
#[ignore = "write two scratch world slots for a 2 km tyre trail"]
fn two_kilometres_of_tread_in_a_world_slot() -> io::Result<()> {
    let mut im = wheels(rig::fleet::buggy(), 2000.);
    let mut keys: Vec<_> = im
        .store
        .tiles
        .keys()
        .copied()
        .filter(|k| k[1] >= 0 && (k[1] as f64) * TILE < 2000.)
        .collect();
    keys.sort_by_key(|k| (k[1], k[0]));
    let rows: Vec<_> = keys.iter().map(|&k| (k, im.capture(k).unwrap())).collect();
    let mut packed = 0;
    for (_, tile) in &rows {
        packed += tile.encode()?.len();
    }
    let dir = tempfile::tempdir()?;
    let without = crate::atlas::store::prints::print_slot(dir.path().join("bare"), &rows, false)?;
    let with = crate::atlas::store::prints::print_slot(dir.path().join("tread"), &rows, true)?;
    println!(
        "2 km buggy, {} tiles, {packed} B packed, slot {without} B without, {with} B with, {} B extra",
        rows.len(),
        with - without
    );
    Ok(())
}
