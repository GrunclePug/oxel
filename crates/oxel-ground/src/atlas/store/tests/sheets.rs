//! What a tile looks like on the disk, from afar, and while it is read.
use super::{far::*, *};
use bands::{GroundQuantity as Q, Original};
use std::sync::atomic::AtomicUsize;

fn seen_from_afar(site: &Site, key: Key, a: &Archive) -> Far {
    let base = site.tile(key);
    Header::measure(|i| base[i].env.water.bed, a).sample(a)
}

fn encoded(site: &Site, (key, tile): &(Key, Tile)) -> bands::Bands {
    bands::encode(&Original::new(&site.tile(*key)), tile).unwrap()
}

/// A tile saved with `before`, edited with `meanwhile` while it is read.
fn refined(
    ground: fn([f64; 2]) -> Column,
    before: impl FnOnce(&mut [GroundCell]),
    meanwhile: impl FnOnce(&mut [GroundCell]),
) -> Patch {
    let site = site(ground);
    let mut t = Patch::new(HOME, &site, 0);
    before(&mut t.data);
    let exact = Archive::exact(&mut t);
    let (coarse, _) = seen_from_afar(&site, HOME, &exact).preview(&site, HOME);
    coarse.clone().restore(&mut t);
    meanwhile(&mut t.data);
    bands::refine(&mut t, &coarse, &exact, CellMask::default()).unwrap();
    t
}

#[test]
fn a_track_on_a_loading_tile_adds_to_history_but_a_thaw_clears_it() {
    let snow = |_: [f64; 2]| Column {
        snow_depth: 0.12,
        snow_density: 260.,
        steepest: 0.,
        ..Default::default()
    };
    let tracks = |data: &mut [GroundCell]| {
        // The preview misses the tracks. Make the thawed patch thinner
        // than its quarter mean so no ice remains after redistribution.
        data[3].env.snow_depth *= 0.5;
        data[3].env.snow_swe *= 0.5;
        for c in &mut data[2..4] {
            c.env.snow_pressed_m = 0.04;
            c.layer.passes = 2.;
        }
    };
    let t = refined(snow, tracks, |data| {
        data[2].layer.passes += 0.5;
        data[2].env.snow_pressed_m += 0.01;
        let e = &mut data[3].env;
        (e.snow_swe, e.snow_depth, e.snow_pressed_m) = (0., 0., 0.);
    });
    assert_eq!(t.data[2].layer.passes, 2.5);
    assert!((t.data[2].env.snow_pressed_m - 0.05).abs() < 1e-12);
    assert_eq!(t.data[3].env.snow_swe, 0.);
    assert_eq!(t.data[3].env.snow_pressed_m, 0.);
}

#[test]
fn a_new_displacement_over_an_empty_cell_keeps_its_level() {
    let stand = |c: &mut GroundCell, depth, level| {
        c.env.displacement = depth;
        c.env.displacement_level_m = Some(level);
    };
    let t = refined(
        bare,
        |data| stand(&mut data[0], 0.5, 0.25),
        |data| {
            stand(&mut data[3], 0.5, 0.5);
            stand(&mut data[5], 0.125, 0.25);
        },
    );
    let found = |i: usize| {
        let e = &t.data[i].env;
        (e.displacement, e.displacement_level_m)
    };
    assert_eq!(found(0), (0.5, Some(0.25)));
    assert_eq!(found(3), (0.5, Some(0.5)));
    assert_eq!(found(4), (0., None));
    assert_eq!(found(5), (0.125, Some(0.25)));
}

#[test]
fn a_dry_donor_cannot_leave_more_soak_than_pore_water() {
    let wet = |c: &mut GroundCell, depth| (c.env.pore_water, c.env.soak) = (depth, depth);
    let t = refined(soil, |d| wet(&mut d[0], 0.064), |d| wet(&mut d[3], 0.));
    assert!((t.data[0].env.pore_water - 0.063).abs() < 1e-12);
    assert_eq!(t.data[0].env.soak, t.data[0].env.pore_water);
}

#[test]
fn prediction_sheets_use_the_same_nested_bands() {
    for n in [1, 2, 4, 8, 16] {
        let base = vec![GroundCell::default(); n * n];
        let mut data = base.clone();
        for (i, c) in data.iter_mut().enumerate() {
            c.layer.rut = -(i as f64);
            c.env.water.depth = (i + 1) as f64 / 512.;
        }
        let encode = || SheetBands::between(&base, &data, 0.2).unwrap();
        assert!(!encode().unchanged());
        let restored = encode().apply(&base, 0.2).unwrap();
        assert_eq!(&*restored, data);
        assert!(restored[0].layer.rut.is_sign_negative());
        assert!(encode().apply(&base, 0.1).is_err());
        let mut damaged = encode();
        damaged.amounts.water_m3 = 0.;
        assert!(damaged.apply(&base, 0.2).is_err());
        let mut damaged = encode();
        damaged.bands[0].1 = 32;
        assert!(damaged.apply(&base, 0.2).is_err());
    }
}

#[test]
fn a_generated_comparison_keeps_every_bit_of_the_ground() {
    let site = Site::divide(crate::divide::Scenario::ProvingGround, 42);
    for key in [[-1, -7], HOME, [15, 3]] {
        let mut cells = site.tile(key);
        cells[5].env.water.vz = -0.;
        let base = Original::new(&cells);
        let plain = Rubble::new(SIDE * SIDE);
        for (i, cell) in cells.iter().enumerate() {
            assert_eq!(base.at(i), bands::values(cell, &plain, i));
            assert_eq!(base.bed(i).to_bits(), cell.env.water.bed.to_bits());
        }
        assert!(base.bytes() * 1600 <= ORIGINAL_BYTES, "{}", base.bytes());
    }
}

#[test]
fn signed_tile_preserves_all_columns_and_amounts() {
    let site = site(bare);
    let key = [-502, 1 << 80];
    let mut t = Patch::new(key, &site, 0);
    for i in 0..SIDE * SIDE {
        let word = |q| ((bands::COUNT * i + q + 1) as f64 / 65536.).to_bits();
        let mut row = std::array::from_fn(word);
        let level = if i % 2 == 1 { (-0.0_f64).to_bits() } else { 0 };
        let stands = [bands::pair(-1.0, 2.0), bands::pair(3.0, -0.0)];
        row[..4].copy_from_slice(&[i as u64 % 2, level, stands[0], stands[1]]);
        bands::restore(&mut t.data[i], &mut t.rubble, i, row).unwrap();
    }
    let saved = stored((key, Archive::exact(&mut t)));
    let all = encoded(&site, &saved);
    let ice = |step| Band {
        quantity: Q::Ice as u16,
        step,
    };
    for step in [16, 8, 4, 2, 1] {
        let count = bands::cells().iter().filter(|(_, s)| *s == step).count();
        assert_eq!(all[&ice(step)].len() / 9, count);
    }
    let (back, _) = bands::decode(&site, key, all.clone()).unwrap();
    let sheet = back.archive.as_ref().unwrap().sheet();
    let bytes = |data, rubble| postcard::to_allocvec(&(data, rubble)).unwrap();
    assert!(bytes(&t.data, &t.rubble) == bytes(&sheet.data, &sheet.rubble));
    assert_eq!(back.difference(), saved.1.difference());
    assert!(encoded(&site, &(key, back)) == all);
    let mut corrupt = all;
    let wrong = corrupt.remove(&ice(1)).unwrap();
    assert!(bands::decode(&site, key, corrupt.clone()).is_err());
    corrupt.insert(ice(1), wrong.repeat(2));
    assert!(bands::decode(&site, key, corrupt).is_err());
}

#[test]
fn returning_a_quantity_to_the_site_removes_its_old_bands() {
    let (_dir, path) = place();
    let site = site(bare);
    let mut map = atlas(&site, &path);
    let key = [-1, -2];
    let initial = site.tile(key)[0];
    let mut last = initial;
    for i in 1..=32 {
        last.layer.rut = f64::from(i) / 1000.;
        last.env.water.depth = if i == 32 {
            initial.env.water.depth
        } else {
            0.5
        };
        map.sleep([sheet(&site, key, 0, |c| *c = last)]);
        let found = map.saved().read(key).unwrap().unwrap();
        assert_eq!(cells(&found)[0], last);
        if i == 31 {
            map.flush().unwrap();
        }
    }
    drop(map);
    assert!(clouds::open(&path, 1, 43, 1).is_err());
    let store = store(&site, &path);
    let (db, head) = (&store.writer.db, store.head());
    assert!((2..=32).contains(&head.version));
    let water = Band {
        quantity: Q::Water as u16,
        step: 16,
    };
    let read = |root| db.read(root, address(key), water).unwrap();
    assert!(read(head.root).is_none() && read(head.parent).is_some());
    assert_eq!(store.disk_cell(key, 0), last);
}

#[test]
fn firmness_and_permanent_loosening_survive_the_store() {
    let forest = |_: [f64; 2]| {
        let mut c = Column {
            soil: [0., 0.36, 0.24, 0.],
            compaction: 0.3,
            moisture: 0.4,
            ..Default::default()
        };
        c.set_ground(crate::GroundKind::ForestFloor);
        c
    };
    let (_dir, path) = place();
    let (site, key) = (site(forest), [2, -3]);
    let intact = site.tile(key)[0].layer.firmness;
    assert!(intact > 600_000., "forest floor has {intact}");
    // Digging loosens cell 1 permanently; cell 0 remains untouched forest floor.
    let dug = sheet(&site, key, 1, |c| {
        c.cut_soil(0.15, crate::edit::Taken::default());
    });
    let loosened = dug.1.sheet().data[1].layer.firmness;
    assert!(loosened < intact * 0.45, "{intact} -> {loosened}");
    let mut map = atlas(&site, &path);
    map.sleep([dug]);
    drop(map);
    let store = store(&site, &path);
    let found = [0, 1].map(|i| store.disk_cell(key, i).layer.firmness.to_bits());
    assert_eq!(found, [intact, loosened].map(f64::to_bits));
}

/// A site, and the number of columns it has made.
fn counted() -> (Site, Arc<AtomicUsize>) {
    let calls = Arc::new(AtomicUsize::default());
    let count = calls.clone();
    let ground = move |_: [f64; 2]| {
        count.fetch_add(1, Relaxed);
        Column::default()
    };
    (site(ground), calls)
}

/// A cell is filled, drained and emptied. The writer makes the ground only for the first save.
#[test]
fn successive_saves_compare_against_the_same_generated_ground() {
    let (_dir, path) = place();
    let (site, calls) = counted();
    let mut map = atlas(&site, &path);
    for depth in [0.5, 0.125, 0.] {
        let saved = sheet(&site, A, 53, |c| c.env.water.depth = depth);
        calls.store(0, Relaxed);
        site.forget();
        map.sleep([saved]);
        map.flush().unwrap();
        assert_eq!(calls.load(Relaxed) > 0, depth == 0.5, "{depth} m");
        assert_eq!(map.saved().disk_cell(A, 53).env.water.depth, depth);
    }
}

/// The middle save omits sleeping tiles. At exit the last interval
/// of heat brings them back into the batch.
#[test]
fn a_long_trail_reuses_the_unchanged_start_of_each_tile() {
    let (_dir, path) = place();
    let (site, calls) = counted();
    let store = store(&site, &path);
    let (_, archive) = sheet(&site, HOME, 0, |_| {});
    let dirty = (-512..512).map(|x| stored(([x, 0], archive.clone())));
    let dirty: Vec<_> = dirty.collect();
    let mut writing = Writing::default();
    for (round, group) in [&dirty[..], &dirty[256..], &dirty[..]].iter().enumerate() {
        calls.store(0, Relaxed);
        site.forget();
        let out = Outbox::default();
        store.writer.commit(group, out, &mut writing).unwrap();
        assert_eq!(calls.load(Relaxed) > 0, round == 0);
    }
    assert_eq!(store.head().version, 1);
}

#[test]
fn distant_physics_reads_real_samples_and_accounts_for_off_grid_stock() {
    let site = site(bare);
    let key = [-5, 12];
    let mut patch = Patch::new(key, &site, 0);
    let corners = [0, 8, 128, 136];
    for (q, i) in corners.into_iter().enumerate() {
        patch.data[i].layer.rut = (q + 1) as f64 / 1024.;
        let c = &mut patch.data[i + 1];
        c.layer.rut = 0.125;
        c.env.water.depth = 0.5;
        c.env.water.cargo[5] = 0.0625;
        c.layer.soil[2] = 0.25;
        c.sync();
    }
    let saved = stored((key, Archive::exact(&mut patch)));
    let mut all = encoded(&site, &saved);
    let mut damaged = all.clone();
    let base = site.tile(key);
    let archive = saved.1.archive.as_ref().unwrap();
    let mut header = Header::measure(|i| base[i].env.water.bed, archive);
    header.volumes[0][WATER] += 1.;
    damaged.insert(BAND, postcard::to_allocvec(&header).unwrap());
    assert!(bands::decode(&site, key, damaged).is_err());
    all.retain(|b, _| b.step >= 8);
    let distant = Far::read(&site, key, all).unwrap();
    let resident = saved.1.page.get().unwrap();
    assert_eq!(distant.rise, resident.rise);
    assert_eq!(distant.land.sheet().data, resident.land.sheet().data);
    for (q, i) in corners.into_iter().enumerate() {
        let c = distant.land.sheet().data[q];
        assert_eq!(c.layer.rut, patch.data[i].layer.rut);
        assert_eq!(c.env.water.depth, 0.5 / 64.);
        assert_eq!(c.env.water.cargo[5], 0.0625 / 64.);
        assert_eq!(c.layer.soil[2], 0.25 / 64.);
        assert!(distant.rise[q] > 0.);
    }
}

/// A shore on a slope, and a beach whose coarse column is a rock outcrop in a deep bed of sand.
/// They look the same asleep, as a preview, and once they have been read.
#[test]
fn a_cold_sheet_keeps_its_shore_and_its_beach() {
    let shore = |[x, _]: [f64; 2]| Column {
        height: 0.1 * x,
        hardness: 1.,
        ..Default::default()
    };
    let beach = |[x, z]: [f64; 2]| Column {
        height: 1. + 0.05 * z,
        soil: [0., if x < CELL { 0.1 } else { 2.5 }, 0., 0.],
        ..Default::default()
    };
    for (key, site) in [([-1, 0], site(shore)), (HOME, site(beach))] {
        let (_dir, path) = place();
        let mut t = Patch::new(key, &site, 0);
        for c in &mut t.data {
            if key == HOME {
                c.layer.bed += 0.025;
                c.sync();
            } else {
                let w = &mut c.env.water;
                w.depth = (-0.06 - w.bed).max(0.);
                w.cargo[5] = w.depth / 8.;
            }
        }
        let mut map = atlas(&site, &path);
        map.sleep([(key, Archive::exact(&mut t))]);
        drop(map);
        let mut map = atlas(&site, &path);
        let writer = map.saved().writer.clone();
        let gate = writer.disk.lock().unwrap();
        let check = |map: &Atlas| {
            let mut sand = 0.;
            for (i, c) in t.data.iter().enumerate() {
                let found = map.full(t.point(i).cell);
                let (w, expected) = (&found.env.water, &c.env.water);
                assert!((w.bed - expected.bed).abs() < 1e-10, "cell {i}: {w:?}");
                assert!((w.depth - expected.depth).abs() < 1e-12, "cell {i}: {w:?}");
                assert!((w.cargo[5] - expected.cargo[5]).abs() < 1e-12);
                sand += found.layer.soil[1] - c.layer.soil[1];
            }
            assert!(sand.abs() < 1e-9);
        };
        check(&map);
        map.ensure(key, 0);
        check(&map);
        // An edit while loading is relative to that same sloping preview.
        map.patch(key).data[0].env.water.depth += 0.02;
        let serial = map.serial;
        map.patch(key).touch_cell(serial, 0);
        drop(gate);
        map.flush().unwrap();
        let more = map.cell(key, 0).env.water.depth - t.data[0].env.water.depth;
        assert!((more - 0.02).abs() < 1e-12);
        assert_eq!(map.patch(key).data[1..], t.data[1..]);
    }
}

fn rise(map: &Atlas, centre: Key, level: usize) -> f64 {
    let mut height = map.full(centre).env.water.bed;
    map.distant_height(&Active::default(), centre, level, &mut height);
    height
}

#[test]
fn a_distant_square_reads_each_family_once() {
    use crate::ground::GROUP_READS;
    for water_only in [true, false] {
        let (_dir, path) = place();
        let mut map = atlas(
            &site(|[x, z]: [f64; 2]| Column {
                height: (0.7 * x - z).sin(),
                soil: [0.1, 0.2, 0.14, 0.03],
                compaction: 0.4,
                water_level: Some(0.4),
                snow_depth: 0.15,
                ..Default::default()
            }),
            &path,
        );
        let key = [-47, 20];
        map.ensure(key, 0);
        let original = crate::site::beds::heights(&map.site.tile(key));
        let centre = key.map(|x| 16 * x + 8);
        // The solver reads one column at a time, from left to right.
        let check = |map: &Atlas, most: usize| {
            let patch = &map.patches[map.ids[&key]];
            let mut expected = [0.; 4];
            for (i, &bed) in original.iter().enumerate() {
                expected[quarter(i)] += (patch.fine(i).env.water.bed - bed) / 64.;
            }
            let mut shown = patch.fine(local(centre)).env.water.bed;
            let area = expected.into_iter().fold(0., |s, d| s + d * 64.);
            let wanted = shown + (area / 256. - (shown - original[local(centre)]));
            GROUP_READS.set(0);
            map.distant_height(&Active::default(), centre, 4, &mut shown);
            assert_eq!(shown.to_bits(), wanted.to_bits(), "{water_only} {most}");
            let read = GROUP_READS.get();
            assert!(read <= most, "{read} groups, not {most} ({water_only})");
        };
        for level in [0, 1, 2, 3, 1, 3] {
            map.serial += 1;
            let serial = map.serial;
            let patch = map.patch(key);
            patch.adapt(level);
            for (i, cell) in patch.data.iter_mut().enumerate() {
                if !water_only {
                    cell.layer.soil[i % 4] += 0.002;
                    cell.layer.compaction *= 0.93;
                    cell.env.snow_swe *= 0.9;
                    cell.env.snow_depth *= 0.87;
                }
                cell.env.water.depth += 0.01;
                cell.env.water.vx += 0.05;
                cell.sync();
            }
            patch.touch(serial);
            // A separate reading of the centre can descend one more path.
            let families = (1..=level).map(|l| (SIDE >> l).pow(2)).sum::<usize>();
            check(&map, level + if water_only { 0 } else { families });
        }
        // A water-only coarse edit on top of a lower-level solid edit must
        // keep exact beds without expanding unchanged solid families.
        if !water_only {
            map.serial += 1;
            let serial = map.serial;
            let patch = map.patch(key);
            patch.adapt(0);
            patch.adapt(1);
            patch.data[0].layer.soil[0] += 0.003;
            patch.data[0].sync();
            patch.adapt(3);
            for cell in &mut patch.data {
                cell.env.water.depth += 0.02;
            }
            patch.touch(serial);
            check(&map, 4);
            assert!(GROUP_READS.get() > 0);
        }
    }
}

#[test]
fn a_late_open_over_the_bed_budget_matches_uncached_ground() {
    let (_dir, path) = place();
    let mut w = Domain::new_empty(|[x, z]: [f64; 2]| Column {
        height: 0.03 * x - 0.05 * z,
        ..Default::default()
    });
    for x in -32..32 {
        for z in -17..17 {
            w.bed.map.ensure([x, z], 0);
            let by = (2 * x + z) as f64 * 0.001;
            w.bed.map.alter([x, z], 136, |c| c.layer.bed += by);
        }
    }
    w.open_store(&path, 7, 42, 1).unwrap();
    let map = &mut w.bed.map;
    // One square across all 2,176 tiles, then centres at opposite ends.
    let squares = [(HOME, 11), ([-504, -264], 4), ([504, 264], 4)];
    let read = |map: &Atlas| squares.map(|(c, level)| rise(map, c, level));
    let mixed = read(map);
    let kept = |t: &&Patch| t.altered && t.original.get(&map.site, t.key).is_some();
    assert_eq!(map.patches.iter().filter(kept).count(), 2048);
    map.site.beds = None;
    for t in &mut map.patches {
        t.original = Default::default();
    }
    assert_eq!(read(map), mixed);
}

#[test]
fn distant_cuts_keep_the_settled_bed_across_restriction_and_a_late_open() {
    let (_dir, path) = place();
    let mut w = Domain::new_empty(|[x, z]: [f64; 2]| Column {
        height: (x * 2.).sin() + (z * 1.1).cos(),
        soil: [0., 0.3, 0., 0.],
        snow_depth: 0.12,
        water_level: Some(0.3),
        ..Default::default()
    });
    let key = [-23, 32];
    w.bed.map.ensure(key, 0);
    let expected = crate::site::beds::heights(&w.bed.map.site.tile(key));
    w.open_store(&path, 7, 42, 1).unwrap();
    let map = &mut w.bed.map;
    map.alter(key, 136, |c| c.layer.bed -= 0.25);
    let c = map.patch(key).point(136).cell;
    map.patch(key).adapt(2);
    let slot = map.ids[&key];
    assert!(map.patches[slot].original.get(&map.site, key).unwrap() == &expected);
    let kept = rise(map, c, 4);
    // The uncached path is also the reference when the budget is full.
    map.patch(key).original = Default::default();
    map.site.beds = None;
    assert_eq!(rise(map, c, 4), kept);
}
