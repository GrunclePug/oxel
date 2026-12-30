use super::*;
use crate::{
    grove::{Cover, Grove, Layer, Stem},
    species::{BIRCH, PINE, SPRUCE},
};

/// Loam under trees, neither dry nor wet.
const LOAM: Site = Site {
    height: 0.,
    soil: [0.05, 0.05, 0.6, 0.1],
    moisture: 0.3,
    above: f64::INFINITY,
    slope: 0.,
    paved: 0.,
    trodden: 0.,
    grown: None,
    warm: 5.,
    strand: 0.,
    storm: None,
};
const SHADY: Crowns = Crowns {
    shade: 0.6,
    kinds: [0.35, 0.25, 0.3, 0.1],
};
fn mean(site: &Site, crowns: &Crowns, of: impl Fn(&Floor) -> f64) -> f64 {
    let count = 90;
    let at = |i: i32| 1.37 * f64::from(i);
    let all = (0..count * count).map(|i| {
        let place = Location::new(at(i % count), 0., at(i / count));
        of(&cover(place, site, crowns, Season::Summer, 0.))
    });
    all.sum::<f64>() / f64::from(count * count)
}
fn within(what: &str, value: f64, range: std::ops::RangeInclusive<f64>) {
    assert!(
        range.contains(&value),
        "{what}: {value} is not in {range:?}"
    );
}

/// Kuusipalo 1985, Esseen et al. 1997, Hedwall et al. 2013, Tonteri et al. 2016.
#[test]
fn a_wood_has_the_layers_that_foresters_count() {
    within("moss", mean(&LOAM, &SHADY, |f| f.moss), 0.40..=0.85);
    let shrubs = |f: &Floor| f.fern + f.bilberry + f.heather + f.sorrel + f.celandine;
    within("shrubs and herbs", mean(&LOAM, &SHADY, shrubs), 0.15..=0.50);
    let bare = |f: &Floor| 1. - f.turf().iter().sum::<f64>();
    within("bare soil", mean(&LOAM, &SHADY, bare), 0. ..=0.06);
}
#[test]
fn water_and_light_and_spruce_decide() {
    let wet = Site {
        moisture: 0.7,
        above: 0.4,
        ..LOAM
    };
    let dry = Site {
        soil: [0.02, 0.9, 0.05, 0.],
        moisture: 0.08,
        ..LOAM
    };
    let pines = Crowns {
        shade: 0.35,
        kinds: [0., 1., 0., 0.],
    };
    let dense = Crowns {
        shade: 0.95,
        kinds: [1., 0., 0., 0.],
    };
    let open = Crowns::default();
    let fern = |f: &Floor| f.fern;
    assert!(mean(&wet, &SHADY, fern) > 3. * mean(&dry, &SHADY, fern));
    assert!(mean(&dry, &pines, |f| f.heather) > 5. * mean(&wet, &pines, |f| f.heather));
    assert!(mean(&LOAM, &dense, |f| f.needles) > 0.55);
    assert!(mean(&LOAM, &dense, |f| f.green + f.dry) < 0.05);
    assert!(mean(&LOAM, &open, |f| f.green + f.dry) > 0.6);
    // Straw on sand.
    let straw = |f: &Floor| f.dry / (f.green + f.dry).max(1e-9);
    assert!(mean(&dry, &open, straw) > 2. * mean(&LOAM, &open, straw));
}
#[test]
fn nothing_grows_on_roads_on_rock_or_in_the_lake() {
    for site in [
        Site { paved: 1., ..LOAM },
        Site {
            soil: [0.; 4],
            ..LOAM
        },
        Site {
            above: -0.5,
            ..LOAM
        },
    ] {
        let all = |f: &Floor| f.turf().iter().sum::<f64>() + f.fern + f.bilberry + f.logs;
        assert_eq!(mean(&site, &SHADY, all), 0., "{site:?}");
    }
}
/// A planet knows by its climate how much grows. Grass stood on a beach once that it showed
/// bare from afar.
#[test]
fn the_land_says_how_much_grows() {
    let given = [0.25, 0.10, 0.15, 0.20];
    let site = Site {
        grown: Some(given),
        ..LOAM
    };
    for (k, share) in given.into_iter().enumerate() {
        let near = mean(&site, &SHADY, |f| f.turf()[k]);
        assert!((near - share).abs() < 0.04, "share {k}: {near} for {share}");
        let far = cover(Location::ZERO, &site, &SHADY, Season::Summer, 1000.).turf()[k];
        assert!(
            (far - share).abs() < 0.04,
            "from afar {k}: {far} for {share}"
        );
    }
    // Where it is warm, grass has the place of moss.
    let bay = Site { warm: 20., ..site };
    let [green, _, moss, _] = [0, 1, 2, 3].map(|k| mean(&bay, &SHADY, |f| f.turf()[k]));
    within("moss at 20 °C", moss, 0.0..=0.04);
    within("grass at 20 °C", green, 0.33..=0.43);
    let beach = Site {
        grown: Some([0.; 4]),
        soil: [0.05, 2., 0.05, 0.],
        ..LOAM
    };
    let all = |f: &Floor| {
        let stands = f.fern + f.bilberry + f.heather + f.sorrel + f.logs + f.stumps;
        f.turf().iter().sum::<f64>() + stands + f.seedlings.iter().sum::<f64>()
    };
    assert_eq!(mean(&beach, &Crowns::default(), all), 0.);
}
/// A square kilometre has the colour of what lies on it.
#[test]
fn far_away_is_the_mean_of_near_by() {
    let models = Models::get();
    let far = cover(Location::ZERO, &LOAM, &SHADY, Season::Summer, 1000.);
    for k in 0..4 {
        let near = mean(&LOAM, &SHADY, |f| f.turf()[k]);
        assert!(
            (far.turf()[k] - near).abs() < 0.05,
            "share {k}: {} for {near}",
            far.turf()[k]
        );
    }
    let (hides, colour) = far.colour(models);
    let near = [0, 1, 2].map(|k| {
        mean(&LOAM, &SHADY, |f| {
            let (hides, colour) = f.colour(models);
            hides * colour[k]
        })
    });
    for k in 0..3 {
        let far = hides * colour[k];
        assert!((far / near[k] - 1.).abs() < 0.12, "{far} for {}", near[k]);
    }
}
/// The mean of a stand is what its trees do one by one.
#[test]
fn a_stand_shades_like_its_trees() {
    let stand = Cover::of([Layer::new(
        vec![(&SPRUCE, 0.4), (&PINE, 0.3), (&BIRCH, 0.3)],
        500.,
        50.,
    )]);
    let stems = wood();
    let places = (0..400).map(|i| {
        let at = [i % 20, i / 20].map(|k| 6. + 0.9 * f64::from(k));
        Crowns::over(stems.iter().map(|s| {
            let [x, _, z] = s.at.relative_to(Location::ZERO);
            (&s.tree, (x - at[0]).hypot(z - at[1]))
        }))
    });
    let mean = places.map(|c| c.shade).sum::<f64>() / 400.;
    assert!(
        (Crowns::of(&stand).shade - mean).abs() < 0.15,
        "{} for {mean}",
        Crowns::of(&stand).shade
    );
}
/// Also of what is rare, near by and from afar.
#[test]
fn a_share_is_what_is_there_on_average() {
    for share in [0.01, 0.05, 0.3, 0.9] {
        for detail in [0., 1.7, 3., 50.] {
            let places = (0..120_000_u64).map(|i| {
                let at = [i % 300, i / 300].map(|k| 1.31 * k as f64);
                noise::Field::new(Location::new(at[0], 0., at[1]), 3., i % 40, detail).share(share)
            });
            let mean = places.sum::<f64>() / 120_000.;
            assert!(
                (mean / share - 1.).abs() < 0.12,
                "{mean} for {share} at {detail} m"
            );
        }
    }
}
/// What ends in the warm south of Europe is gone where palms grow, and the rest goes on.
#[test]
fn warmth_changes_the_kinds() {
    let oaks = Crowns {
        shade: 0.6,
        kinds: [0., 0.3, 0., 0.7],
    };
    let at = |warm| {
        let site = Site { warm, ..LOAM };
        cover(Location::ZERO, &site, &oaks, Season::Summer, 100.)
    };
    let [cold, mild, south] = [2., 10., 20.].map(at);
    for of in [
        |f: &Floor| f.bilberry,
        |f: &Floor| f.sorrel,
        |f: &Floor| f.moss,
    ] {
        assert!(of(&cold) > 0.05 && of(&mild) < of(&cold), "{cold:?}");
        assert!(of(&south) < 0.15 * of(&cold), "{south:?}");
    }
    assert!(south.heather < 0.01);
    assert!(south.fern > 0.9 * cold.fern && south.green > 0.8 * cold.green);
    // Leaves lie where no moss hides them.
    assert!(south.leaves > cold.leaves + 0.2);
}
#[test]
fn flowers_are_gone_in_winter() {
    let floor = |season| cover(Location::ZERO, &LOAM, &SHADY, season, 100.);
    let herbs = |f: &Floor| f.sorrel + f.celandine + f.dandelion + f.nettle;
    assert!(herbs(&floor(Season::Summer)) > 0.05);
    assert_eq!(herbs(&floor(Season::Winter)), 0.);
    // Most grass lies flat then.
    let grass = |season| {
        let floor = cover(Location::ZERO, &LOAM, &Crowns::default(), season, 100.);
        floor.green + floor.dry
    };
    assert!(grass(Season::Winter) < 0.5 * grass(Season::Summer));
}
#[test]
fn it_comes_in_patches_and_gaps() {
    let places = (0..4000).map(|i| Location::new(0.31 * f64::from(i), 0., 7.));
    let all: Vec<f64> = places
        .map(|at| cover(at, &LOAM, &SHADY, Season::Summer, 0.).moss)
        .collect();
    let share = |which: &dyn Fn(f64) -> bool| {
        all.iter().filter(|m| which(**m)).count() as f64 / all.len() as f64
    };
    within("full of moss", share(&|m| m > 0.7), 0.25..=0.7);
    within("without moss", share(&|m| m < 0.1), 0.15..=0.5);
}

fn wood() -> Vec<Stem> {
    let grove = Grove::new(3, |_| {
        Some(Cover::of([Layer::new(
            vec![(&SPRUCE, 0.4), (&PINE, 0.3), (&BIRCH, 0.3)],
            500.,
            50.,
        )]))
    });
    (0..4).flat_map(|i| grove.stand([i % 2, i / 2])).collect()
}
fn on(tile: Tile, stems: &[Stem], keep: f64) -> Vec<Plant> {
    lay(
        tile,
        &Lay {
            seed: 7,
            site: &|_| LOAM,
            stems,
            season: Season::Summer,
            keep: &|_| keep,
        },
    )
}
#[test]
fn a_tile_is_the_same_whenever_somebody_asks() {
    let stems = wood();
    let first = on([2, 3], &stems, 1.);
    let other = on([3, 3], &stems, 1.);
    // In any order, and also with the trees in another one.
    let mut turned = stems.clone();
    turned.reverse();
    assert_eq!(on([3, 3], &turned, 1.), other);
    assert_eq!(on([2, 3], &stems, 1.), first);
    assert_ne!(first, other);
    // One tile holds what a frame can show of it.
    assert!((800..8000).contains(&first.len()), "{} plants", first.len());
}
#[test]
fn less_of_it_is_a_part_of_all() {
    let stems = wood();
    let all = on([1, 1], &stems, 1.);
    let few = on([1, 1], &stems, 0.3);
    assert!(few.iter().all(|p| all.contains(p)));
    let share = few.len() as f64 / all.len() as f64;
    assert!((share - 0.3).abs() < 0.05, "{share}");
}
/// Counted out as the rule has it: what the cloths of moss hide of a tile.
#[test]
fn plants_hide_as_much_as_the_rule_says() {
    let stems = wood();
    let models = Models::get();
    let (mut got, mut said) = (0., 0.);
    for tile in (1..5).flat_map(|x| (1..5).map(move |z| [x, z])) {
        let mut hidden = 0.;
        for plant in on(tile, &stems, 1.) {
            let kind = Kind::ALL[usize::from(plant.looks[0])];
            if matches!(kind, Kind::MossA | Kind::MossB) {
                let size = f64::from(plant.looks[2]) * 0.01;
                hidden += f64::from(models.look(kind).hides) * size * size;
            }
        }
        got += hidden;
        for i in 0..256 {
            let at = tile_corner(tile).translated([
                0.5625 * f64::from(i % 16),
                0.,
                0.5625 * f64::from(i / 16),
            ]);
            let trees = stems.iter().map(|s| {
                let [x, _, z] = s.at.relative_to(at);
                (&s.tree, x.hypot(z))
            });
            let moss = cover(at, &LOAM, &Crowns::over(trees), Season::Summer, 0.).moss;
            // They lie over each other by chance.
            said -= (1. - moss.min(0.97)).ln() * 0.5625 * 0.5625;
        }
    }
    assert!((got / said - 1.).abs() < 0.15, "{got} m² of {said} m²");
}
#[test]
fn every_kind_has_a_model_of_few_triangles() {
    let models = Models::get();
    let corners = models.corners.len() / VERTEX;
    for (kind, look) in Kind::ALL.iter().zip(models.looks()) {
        assert_eq!(kind.name(), look.name);
        let most = if look.stands == Stands::Solid {
            1500
        } else {
            300
        };
        assert!(look.cuts[0].count / 3 <= most, "{}", look.name);
        assert!(look.cuts.windows(2).all(|c| c[1].count <= c[0].count));
        for cut in &look.cuts {
            let own = &models.indices[cut.first as usize..(cut.first + cut.count) as usize];
            assert!(
                own.iter()
                    .all(|i| usize::from(*i) + (cut.base as usize) < corners)
            );
        }
    }
}
/// A trunk stood on one of its stubs once, and all the rest of its 4 m hung in the air.
#[test]
fn whatever_lies_rests_on_both_sides_of_its_middle() {
    let models = Models::get();
    let solid = models
        .looks()
        .iter()
        .filter(|l| l.stands == Stands::Solid && l.radius > 0.4);
    for look in solid {
        let cut = &look.cuts[0];
        let own = &models.indices[cut.first as usize..(cut.first + cut.count) as usize];
        let corners: Vec<[f64; 2]> = own
            .iter()
            .map(|i| {
                let corner = &models.corners[VERTEX * (usize::from(*i) + cut.base as usize)..];
                [0, 1].map(|k| {
                    f64::from(i16::from_le_bytes([corner[2 * k], corner[2 * k + 1]])) / 8192.
                })
            })
            .collect();
        let middle = corners.iter().map(|c| c[0]).sum::<f64>() / corners.len() as f64;
        let rests = |side: f64| {
            let far = |c: &&[f64; 2]| side * (c[0] - middle) > 0.2 * f64::from(look.radius);
            let low = corners.iter().filter(far).map(|c| c[1]);
            low.fold(f64::INFINITY, f64::min)
        };
        println!("{}: {:.2} and {:.2} m", look.name, rests(-1.), rests(1.));
        assert!(rests(-1.) < 0.04 && rests(1.) < 0.04, "{}", look.name);
    }
}
/// Planet says how far waves come up. Weed lies where the last high water turned.
#[test]
fn weed_marks_the_last_high_water() {
    let line = |strand| {
        let land = Column {
            strand,
            ..Column::default()
        };
        Site::of(&land, 20.).strand
    };
    assert_eq!([0., 1., 2.].map(line), [0., 1., 0.]);
    assert!(line(0.5) > 0.4 && line(1.05) > 0.4 && line(1.3) < 0.02);
}
/// On a beach that rises 1 m on 16 m towards one side, with the line of the last high water.
#[test]
fn a_beach_has_its_line_of_weed_and_its_grass() {
    let away = [0.6, 0.8];
    let up = |at: Location| {
        let [x, _, z] = at.relative_to(Location::ZERO);
        0.062 * (x * away[0] + z * away[1])
    };
    let beach = |at: Location| Site {
        height: up(at),
        soil: [0., 2., 0., 0.],
        moisture: 0.05,
        warm: 20.,
        // The land says that nothing covers it.
        grown: Some([0.; 4]),
        strand: (-((up(at) - 0.7) / 0.035).powi(2)).exp(),
        storm: Some(up(at) - 1.3),
        ..LOAM
    };
    let mut lines = 0;
    let mut tufts = 0;
    for tile in [-1, 0, 1, 2, 3, 4].map(|x| [x, 1]) {
        let plants = lay(
            tile,
            &Lay {
                seed: 7,
                site: &beach,
                stems: &[],
                season: Season::Summer,
                keep: &|_| 1.,
            },
        );
        for plant in plants {
            let at = plant
                .at
                .map(|v| f64::from(v) / 65536. * SIDE as f64 * oxel_ground::CELL);
            let high = up(tile_corner(tile).translated([at[0], 0., at[1]]));
            let kind = Kind::ALL[usize::from(plant.looks[0])];
            match kind {
                Kind::Wrack | Kind::DriftA | Kind::DriftB => {
                    lines += 1;
                    within("height of the line", high, 0.55..=0.85);
                    let (s, c) = (f64::from(plant.looks[1]) / 256. * 2. * PI).sin_cos();
                    within(
                        "across the shore",
                        (c * away[0] + s * away[1]).abs(),
                        0. ..=0.75,
                    );
                }
                Kind::Marram => {
                    tufts += 1;
                    assert!(high > 1.25, "marram at {high} m");
                }
                _ => {}
            }
        }
    }
    assert!(lines > 15 && tufts > 20, "{lines} and {tufts}");
}
/// Planet dunes carry grass turf on dry pure sand behind the strand line; it becomes marram.
#[test]
fn dunes_grow_marram_from_planet_turf() {
    let dune = Site {
        height: 2.5,
        soil: [0., 2., 0., 0.],
        moisture: 0.1,
        warm: 14.,
        grown: Some([0.22, 0.38, 0., 0.]),
        strand: 0.,
        storm: None,
        ..LOAM
    };
    let on_dune = cover(
        Location::ZERO,
        &dune,
        &Crowns::default(),
        Season::Summer,
        10.,
    );
    assert!(
        on_dune.marram > 0.3 && on_dune.green < 0.01 && on_dune.dry < 0.01,
        "expected marram on sand dune, got {on_dune:?}"
    );
    let trough = Site {
        grown: Some([0.; 4]),
        ..dune
    };
    let in_trough = cover(
        Location::ZERO,
        &trough,
        &Crowns::default(),
        Season::Summer,
        10.,
    );
    assert!(in_trough.marram < 0.01, "trough should be bare sand");
    let wet = Site { strand: 1., ..dune };
    let on_strand = cover(
        Location::ZERO,
        &wet,
        &Crowns::default(),
        Season::Summer,
        10.,
    );
    assert!(
        on_strand.wrack > 0.3 && on_strand.marram < 0.01,
        "strand line carries wrack, not marram: {on_strand:?}"
    );
}

#[test]
fn grass_cuts_only_drop_blades_that_have_closed() {
    let models = Models::get();
    for kind in [
        Kind::GrassTall,
        Kind::GrassShort,
        Kind::GrassDry,
        Kind::Marram,
    ] {
        let look = models.look(kind);
        let full = look.cuts[0];
        let corner = |i: usize| {
            let at = (full.base as usize + i) * VERTEX;
            &models.corners[at..at + VERTEX]
        };
        let word = |i, k: usize| i16::from_le_bytes(corner(i)[k..k + 2].try_into().unwrap());
        let ranks: Vec<_> = (0..full.count as usize / 15)
            .map(|i| {
                let root = i * 7;
                assert!((root..root + 7).all(|j| corner(j)[23] == 127));
                assert_ne!(&corner(root)[16..19], &corner(root + 1)[16..19]);
                assert!(word(root, 2) < word(root + 2, 2));
                assert!(word(root + 2, 2) < word(root + 6, 2));
                f32::from(word(root, 6)) / 32767.
            })
            .collect();
        assert!(ranks.len() >= 40 && ranks.is_sorted());
        for cut in &look.cuts[1..] {
            assert_eq!((cut.first, cut.base), (full.first, full.base));
            let dropped = &ranks[(cut.count / 15) as usize..];
            assert!(dropped.iter().all(|r| *r + 1. / 32767. >= cut.until));
        }
    }
}

#[test]
fn the_outer_tiles_have_the_same_stones() {
    let stems = wood();
    let tile = [2, 3];
    let stone = |kind| matches!(kind, Kind::StoneA | Kind::StoneB | Kind::StoneC);
    let stony_meadow = Site {
        soil: [0.30, 0.25, 0.45, 0.],
        ..LOAM
    };
    for site in [LOAM, stony_meadow] {
        let mut all = lay(
            tile,
            &Lay {
                seed: 7,
                site: &|_| site,
                stems: &stems,
                season: Season::Summer,
                keep: &|_| 1.,
            },
        );
        all.retain(|p| stone(Kind::ALL[p.looks[0] as usize]));
        assert!(!all.is_empty());
        let outer = lay(
            tile,
            &Lay {
                seed: 7,
                site: &|_| site,
                stems: &stems,
                season: Season::Summer,
                keep: &|kind| if stone(kind) { 1. } else { 0. },
            },
        );
        assert_eq!(all, outer);
    }
}

#[test]
fn varied_meadow_and_fern_growth_forms_are_present() {
    let models = Models::get();
    let mut grasses = 0;
    let mut ferns = 0;
    for &kind in Kind::ALL {
        let look = models.look(kind);
        if !kind.blades() && !kind.fern() {
            continue;
        }
        let full = look.cuts[0];
        let at = |n: u32| {
            let i = (full.base as usize + models.indices[n as usize] as usize) * VERTEX;
            &models.corners[i..i + VERTEX]
        };
        if kind.fern() {
            ferns += 1;
            let mut roots = std::collections::BTreeSet::new();
            for i in full.first..full.first + full.count {
                let v = at(i);
                assert!(v[23] >= 128, "{} lost its divided leaflets", look.name);
                if v[6..8] == [0, 0] {
                    roots.insert(&v[8..12]);
                }
            }
            assert!(roots.len() >= 3, "{} loses its spreading fronds", look.name);
            continue;
        }
        grasses += 1;
        for cut in &look.cuts {
            // A flowering stem and its attached parts have to close together.
            assert_eq!((full.first, full.base), (cut.first, cut.base));
            for i in full.first + cut.count..full.first + full.count {
                let v = at(i);
                assert_eq!(v[23], 127);
                let rank = i16::from_le_bytes([v[6], v[7]]);
                assert!(f32::from(rank + 1) / 32767. >= cut.until, "{}", look.name);
            }
        }
    }
    assert!(
        grasses >= 12 && ferns >= 4,
        "only {grasses} meadow forms and {ferns} ferns"
    );
    for kind in [Kind::MossA, Kind::MossB] {
        let m = models.look(kind);
        let start = m.cuts[0].base as usize * VERTEX;
        for v in models.corners[start..]
            .as_chunks::<VERTEX>()
            .0
            .iter()
            .take(7 * 7)
        {
            let axis = |a| f32::from(i16::from_le_bytes([v[a], v[a + 1]])) / 8192.;
            if axis(0).hypot(axis(4)) > 0.32 {
                assert!(axis(2) < 0.005, "exposed ledge on {}", m.name);
            }
        }
        assert!(
            m.high > 0.075 && m.cuts[0].count / 3 > 120,
            "flat {}",
            m.name
        );
    }
}

#[test]
fn a_bank_a_pasture_and_a_hot_glade_do_not_share_the_same_grasses() {
    use Kind::*;
    let meadow = Site {
        grown: Some([0.76, 0.11, 0.05, 0.02]),
        ..LOAM
    };
    let marsh = Site {
        above: 0.32,
        moisture: 0.81,
        ..meadow
    };
    let hot = Site {
        warm: 26.,
        ..meadow
    };
    let count = |site: Site, season| {
        let mut seen = [0usize; Kind::ALL.len()];
        let ask = Lay {
            seed: 27,
            site: &|_| site,
            stems: &[],
            season,
            keep: &|_| 1.,
        };
        for i in -2..=2 {
            for k in lay([i, 1], &ask) {
                seen[k.looks[0] as usize] += 1;
            }
        }
        move |k: Kind| seen[k as usize]
    };
    let cool = count(meadow, Season::Summer);
    let wet = count(marsh, Season::Summer);
    let warm = count(hot, Season::Summer);
    let bare = count(meadow, Season::Winter);
    for k in [
        Fescue,
        Bent,
        MeadowGrass,
        Timothy,
        Cocksfoot,
        Yarrow,
        Plantain,
    ] {
        assert!(cool(k) > 2, "missing {k:?}");
    }
    assert_eq!(cool(Cogon) + cool(Cattail) + cool(Reed), 0);
    assert_eq!(bare(Plantain) + bare(Yarrow), 0);
    assert!(warm(Cogon) > 20 && wet(Cattail) > 20 && wet(Reed) > 20 && wet(Sedge) > 20);
    assert_eq!(wet(Cogon), 0);
    assert_eq!(
        meadow::choose(meadow::FERNS, &hot, Season::Summer, 0.8, 0., 0.5),
        SwordFern
    );
    assert_eq!(
        meadow::choose(meadow::FERNS, &marsh, Season::Summer, 0.8, 0., 0.5),
        OstrichFern
    );
    assert_eq!(
        meadow::choose(meadow::FERNS, &meadow, Season::Summer, 0.2, 0., 0.5),
        Bracken
    );
}

#[test]
fn sparser_meadows_keep_the_same_plants_in_the_same_places() {
    let sparse = |k: Kind| if k.blades() { 0.18 } else { 0. };
    for tile in [[-5, 2], [9, -15]] {
        let plot = |keep: &dyn Fn(Kind) -> f64| {
            lay(
                tile,
                &Lay {
                    site: &|_| LOAM,
                    keep,
                    stems: &[],
                    seed: 73,
                    season: Season::Summer,
                },
            )
        };
        let subset = plot(&sparse);
        let choose =
            |p: &Plant| f64::from(p.rank) / 65535. < sparse(Kind::ALL[usize::from(p.looks[0])]);
        let full: Vec<_> = plot(&|_| 1.).into_iter().filter(choose).collect();
        assert!(!subset.is_empty());
        assert_eq!(subset, full);
    }
}

/// Gravel shoulders carry graded 32–126 mm oversize stones (many small, few large),
/// wheel tracks hold far fewer, dry dirt carries a sparse scatter, and asphalt, sand,
/// and mud carry none.
#[test]
fn gravel_strews_graded_stones_on_shoulders_and_leaves_sand_mud_and_asphalt_bare() {
    let is_stone = |p: &Plant| {
        matches!(
            Kind::ALL[usize::from(p.looks[0])],
            Kind::StoneA | Kind::StoneB | Kind::StoneC
        )
    };
    let collect = |site: Site| -> Vec<Plant> {
        let ask = Lay {
            seed: 41,
            site: &|_| site,
            stems: &[],
            season: Season::Summer,
            keep: &|_| 1.,
        };
        let mut out = Vec::new();
        for x in 0..4 {
            for z in 0..4 {
                out.extend(lay([x, z], &ask).into_iter().filter(is_stone));
            }
        }
        out
    };
    let bare = Site {
        grown: Some([0.; 4]),
        ..LOAM
    };
    let gravel = Site {
        soil: [0.88, 0.10, 0.02, 0.],
        moisture: 0.08,
        trodden: 0.20,
        ..bare
    };
    let track = Site {
        trodden: 1.0,
        ..gravel
    };
    let dry_dirt = Site {
        soil: [0.06, 0.10, 0.84, 0.],
        moisture: 0.08,
        trodden: 0.20,
        ..bare
    };
    let asphalt = Site {
        paved: 1.,
        ..gravel
    };
    let asphalt_lip = Site {
        paved: 0.15,
        ..gravel
    };
    let asphalt_mid = Site {
        paved: 0.50,
        ..gravel
    };
    let sand = Site {
        soil: [0.003, 0.969, 0.028, 0.],
        ..bare
    };
    let mud = Site {
        soil: [0.04, 0.06, 0.25, 0.65],
        moisture: 0.9,
        ..bare
    };
    assert!(collect(asphalt).is_empty(), "asphalt must stay stone-free");
    assert!(
        collect(asphalt_mid).is_empty(),
        "paved interior must stay stone-free"
    );
    assert!(
        !collect(asphalt_lip).is_empty(),
        "asphalt lip should carry a few stray edge stones"
    );
    assert!(collect(sand).is_empty(), "sand must stay stone-free");
    assert!(collect(mud).is_empty(), "mud must stay stone-free");

    let shoulder = collect(gravel);
    let in_track = collect(track);
    let dirt = collect(dry_dirt);
    let side = SIDE as f64 * oxel_ground::CELL;
    let area = 16. * side * side;
    let shoulder_density = shoulder.len() as f64 / area;
    let track_density = in_track.len() as f64 / area;
    let dirt_density = dirt.len() as f64 / area;
    within("gravel shoulder stones/m²", shoulder_density, 4.0..=15.0);
    assert!(
        shoulder_density > 5. * track_density,
        "shoulder {shoulder_density:.2}/m² must exceed wheel track {track_density:.2}/m²"
    );
    assert!(
        dirt_density > 0.05 && dirt_density < 0.2 * shoulder_density,
        "dry dirt {dirt_density:.2}/m² should carry sparse stones below gravel {shoulder_density:.2}/m²"
    );
    // Every stone sits in the 33–135 mm oversize grading on the 0.30 m rock models,
    // with small pebbles outnumbering coarse 8–12 cm shoulder cobbles while wheel
    // tracks keep only smaller pebbles.
    assert!(
        shoulder.iter().all(|p| (10..=45).contains(&p.looks[2])),
        "gravel stone scale out of 33–135 mm range"
    );
    assert!(
        in_track.iter().all(|p| p.looks[2] <= 34),
        "wheel tracks should not hold the largest shoulder cobbles"
    );
    let small = shoulder.iter().filter(|p| p.looks[2] <= 22).count();
    let large = shoulder.iter().filter(|p| p.looks[2] >= 28).count();
    assert!(
        small > 2 * large && large > 40,
        "expected graded shoulder tail (small {small}, large {large})"
    );
    // Divide and Lake gravel shoulders use `grown: None` (`Site::of`), where `holds == 1`
    // but bare gravel still has low turf cover and must keep full stone density.
    let road_shoulder = Site {
        grown: None,
        soil: [0.85, 0.12, 0.03, 0.],
        moisture: 0.09,
        trodden: 0.25,
        ..LOAM
    };
    let road_density = collect(road_shoulder).len() as f64 / area;
    within(
        "grown:None gravel road shoulder stones/m²",
        road_density,
        4.0..=15.0,
    );
}

/// On a mixed gravel/sand boundary (like the west sand strip on the Grounds at `x = 1.5 m`),
/// bilinear interpolation across cell posts must never place stones on the dry-sand side.
#[test]
fn mixed_gravel_and_sand_tile_keeps_stones_out_of_sand() {
    let bare = Site {
        grown: Some([0.; 4]),
        ..LOAM
    };
    let gravel = Site {
        soil: [0.88, 0.10, 0.02, 0.],
        moisture: 0.08,
        trodden: 0.72,
        ..bare
    };
    let sand = Site {
        soil: [0.003, 0.969, 0.028, 0.],
        moisture: 0.08,
        ..bare
    };
    let boundary_x = 1.5;
    let site_at = |loc: Location| {
        let [x, _, _] = loc.relative_to(Location::ZERO);
        if x < boundary_x { gravel } else { sand }
    };
    let ask = Lay {
        seed: 11,
        site: &site_at,
        stems: &[],
        season: Season::Summer,
        keep: &|_| 1.,
    };
    let side = SIDE as f64 * oxel_ground::CELL;
    let mut on_gravel = 0usize;
    let mut in_sand = Vec::new();
    for tz in 2..19 {
        for p in lay([0, tz], &ask) {
            if !matches!(
                Kind::ALL[usize::from(p.looks[0])],
                Kind::StoneA | Kind::StoneB | Kind::StoneC
            ) {
                continue;
            }
            let x = f64::from(p.at[0]) / 65536. * side;
            let z = tz as f64 * side + f64::from(p.at[1]) / 65536. * side;
            if x >= boundary_x {
                in_sand.push((tz, x, z, p.looks[2]));
            } else {
                on_gravel += 1;
            }
        }
    }
    assert!(
        on_gravel > 100,
        "expected gravel stones on x < {boundary_x}, got {on_gravel}"
    );
    assert!(
        in_sand.is_empty(),
        "found {} stones intruding into dry sand (x >= {boundary_x}), first: {:?}",
        in_sand.len(),
        in_sand.first()
    );
}

#[test]
fn bracken_uses_sourced_fronds_and_keeps_cuts_ordered() {
    let models = Models::get();
    let look = models.look(Kind::Bracken);
    assert_eq!(look.stands, Stands::Plant);
    assert_eq!(look.cuts.len(), 4);
    assert!(look.cuts[0].count / 3 <= 224);
    assert!(look.high > 0.5 && look.radius > 0.45);
    let full = look.cuts[0];
    let at = |n: u32| {
        let i = (full.base as usize + usize::from(models.indices[n as usize])) * VERTEX;
        &models.corners[i..i + VERTEX]
    };
    let mut roots = std::collections::BTreeSet::new();
    for i in full.first..full.first + full.count {
        let v = at(i);
        assert_eq!(v[23], 128 | super::bracken::BRACKEN_PAGE);
        if v[6..8] == [0, 0] {
            roots.insert(&v[8..12]);
        }
    }
    assert!(
        roots.len() >= 3,
        "expected >= 3 distinct scattered bracken frond roots, got {}",
        roots.len()
    );
    for cut in &look.cuts[1..] {
        assert_eq!((cut.first, cut.base), (full.first, full.base));
        for i in full.first + cut.count..full.first + full.count {
            let v = at(i);
            let rank = f32::from(i16::from_le_bytes([v[6], v[7]])) / 32767.;
            assert!(
                rank >= cut.until,
                "dropped bracken triangle rank {rank} below cut.until {}",
                cut.until
            );
        }
    }
    let (colour, relief) =
        super::bracken::bake_page(256, |v| (v.clamp(0., 1.) * 255.).round() as u8);
    assert_eq!(colour.len(), 256 * 256 * 3);
    assert_eq!(relief.len(), 256 * 256 * 3);
    let covered = relief
        .as_chunks::<3>()
        .0
        .iter()
        .filter(|px| px[2] >= 128)
        .count();
    let frac = covered as f32 / (256. * 256.);
    assert!(
        (0.18..=0.45).contains(&frac),
        "pinna atlas coverage {frac:.3} should stay feathery and open"
    );
    // Every pinna quadrant tapers cleanly to a pointed tip and differs from its neighbours.
    let quad_mask = |q: usize| -> Vec<bool> {
        let (x0, y0) = ((q % 2) * 128, (q / 2) * 128);
        let mut bits = Vec::with_capacity(128 * 112);
        for y in 0..112 {
            for x in 0..128 {
                bits.push(relief[((y0 + y) * 256 + x0 + x) * 3 + 2] >= 128);
            }
        }
        bits
    };
    let masks = [quad_mask(0), quad_mask(1), quad_mask(2), quad_mask(3)];
    for q in 0..4 {
        let top: usize = masks[q][..128 * 28].iter().filter(|&&b| b).count();
        let bot: usize = masks[q][128 * 80..128 * 108].iter().filter(|&&b| b).count();
        assert!(
            top * 2 < bot,
            "pinna quad {q} should taper toward its tip: top={top} bot={bot}"
        );
        for other in (q + 1)..4 {
            let diff = masks[q]
                .iter()
                .zip(&masks[other])
                .filter(|(a, b)| a != b)
                .count();
            assert!(
                diff > 200,
                "pinna quads {q} and {other} should be distinct (diff={diff})"
            );
        }
    }
}

/// Every bracken pinna and apical tip must anchor directly on the drawn rachis chord, match its
/// linearly interpolated wind bend at the joint, and share its frond's rank so distant shrinking
/// never rips leaflets off their stem.
#[test]
fn bracken_pinnae_stay_attached_to_drawn_stem_at_all_distances() {
    use glam::Vec3;
    #[derive(Clone, Copy)]
    struct Corner {
        pos: Vec3,
        rank: f32,
        foot: [f32; 2],
        uv: [f32; 2],
        bend: f32,
    }
    #[derive(Clone, Copy)]
    struct Seg {
        a: Vec3,
        b: Vec3,
        ba: f32,
        bb: f32,
        ra: f32,
        rb: f32,
    }
    let models = Models::get();
    let look = models.look(Kind::Bracken);
    let full = look.cuts[0];
    let decode = |n: u32| -> Corner {
        let i = (full.base as usize + usize::from(models.indices[n as usize])) * VERTEX;
        let v = &models.corners[i..i + VERTEX];
        let i16_at = |o: usize| f32::from(i16::from_le_bytes([v[o], v[o + 1]])) / 8192.;
        let u16_at = |o: usize| f32::from(u16::from_le_bytes([v[o], v[o + 1]])) / 65535.;
        Corner {
            pos: Vec3::new(i16_at(0), i16_at(2), i16_at(4)),
            rank: f32::from(i16::from_le_bytes([v[6], v[7]])) / 32767.,
            foot: [i16_at(8), i16_at(10)],
            uv: [u16_at(12), u16_at(14)],
            bend: f32::from(v[20]) / 255.,
        }
    };
    let floor_piece = |keep: f32, rank: f32| -> f32 {
        if rank < 0.005 {
            1.
        } else {
            let soft = (0.2 * keep).max(1e-4);
            ((keep + soft - rank) / soft).clamp(0., 1.)
        }
    };
    let at_distance = |raw: Vec3, foot: [f32; 2], rank: f32, pieces: f32| -> Vec3 {
        let spread = 1.15 + (1. - 1.15) * pieces;
        let left = floor_piece(pieces, rank);
        let root = Vec3::new(foot[0], 0., foot[1]);
        let arm = raw - root;
        root + Vec3::new(arm.x * spread, arm.y, arm.z * spread) * left
    };
    let in_wind = |raw: Vec3, foot: [f32; 2], bend: f32, wind: [f32; 2], tall: f32| -> Vec3 {
        let speed = wind[0].hypot(wind[1]);
        if speed <= 0.05 || bend <= 0. {
            return raw;
        }
        let way = [wind[0] / speed, wind[1] / speed];
        let gust = 32768_f32 / 65535_f32;
        let blows = speed * (0.35 + 1.5 * gust);
        let pushed = blows * blows / (blows * blows + 45.);
        let phase = (foot[0] * 7.13 + foot[1] * 13.7).rem_euclid(1.);
        let own_beat = std::f32::consts::TAU * (phase + 10. * 0.37);
        let shakes = 0.10 * pushed * own_beat.sin() + 0.05 * blows.min(3.) * 0.3 * own_beat.sin();
        let out = bend * tall * (0.75 * pushed + shakes).min(1.);
        let side = bend * tall * 0.06 * pushed * (1.7 * own_beat).sin();
        Vec3::new(
            raw.x + way[0] * out - way[1] * side,
            (raw.y - 0.5 * out * out / tall).max(0.01 * tall),
            raw.z + way[1] * out + way[0] * side,
        )
    };

    // Group triangles into quads (pairs of triangles sharing 2 vertices) per frond foot.
    let mut fronds: std::collections::BTreeMap<[i16; 2], Vec<[Corner; 3]>> =
        std::collections::BTreeMap::new();
    for tri in (full.first..full.first + full.count).step_by(3) {
        let verts = [decode(tri), decode(tri + 1), decode(tri + 2)];
        let key = [
            (verts[0].foot[0] * 8192.).round() as i16,
            (verts[0].foot[1] * 8192.).round() as i16,
        ];
        fronds.entry(key).or_default().push(verts);
    }
    assert_eq!(
        fronds.len(),
        3,
        "expected 3 scattered fronds per bracken patch"
    );

    let mut checked_bases = 0usize;
    for (foot_key, tris) in &fronds {
        // Drawn rachis quads sit in quadrant 3's woody stipe strip (`uv.x > 0.5`, `uv.y >= 0.96`)
        // above the ground foot (`min y > 0.2 m`).
        let mut rachis_segs: Vec<Seg> = Vec::new();
        let mut stem_rank: Option<f32> = None;
        for pair in tris.as_chunks::<2>().0 {
            let vs = [
                pair[0][0], pair[0][1], pair[0][2], pair[1][0], pair[1][1], pair[1][2],
            ];
            let is_rachis = vs
                .iter()
                .all(|v| v.uv[0] > 0.5 && v.uv[1] >= 0.96 && v.pos.y > 0.2);
            if !is_rachis {
                continue;
            }
            let unique: Vec<Corner> = vs.iter().copied().fold(Vec::new(), |mut acc, v| {
                if acc.iter().all(|u: &Corner| u.pos.distance(v.pos) > 1e-4) {
                    acc.push(v);
                }
                acc
            });
            assert_eq!(unique.len(), 4, "rachis segment should be a quad");
            // Pair each station's two opposite-edge vertices (nearest neighbour ~4 mm apart vs ~350 mm segment).
            let mate = (1..4)
                .min_by(|&i, &j| {
                    unique[0]
                        .pos
                        .distance(unique[i].pos)
                        .total_cmp(&unique[0].pos.distance(unique[j].pos))
                })
                .unwrap();
            let rest: Vec<usize> = (1..4).filter(|&i| i != mate).collect();
            let a = 0.5 * (unique[0].pos + unique[mate].pos);
            let ba = 0.5 * (unique[0].bend + unique[mate].bend);
            let ra = unique[0].rank;
            let b = 0.5 * (unique[rest[0]].pos + unique[rest[1]].pos);
            let bb = 0.5 * (unique[rest[0]].bend + unique[rest[1]].bend);
            let rb = unique[rest[0]].rank;
            stem_rank = Some(ra);
            rachis_segs.push(Seg {
                a,
                b,
                ba,
                bb,
                ra,
                rb,
            });
        }
        assert_eq!(
            rachis_segs.len(),
            2,
            "expected 2 drawn rachis segments on frond {foot_key:?}"
        );
        let stem_rank = stem_rank.unwrap();
        assert!(
            stem_rank.abs() < 1e-4,
            "all 3 spreading bracken fronds should stay intact at rank 0 (got {stem_rank} on {foot_key:?})"
        );

        // Check every leaflet quad (pinnae + apex): row 0 sits at the highest local V of its quadrant.
        for pair in tris.as_chunks::<2>().0 {
            let verts = [
                pair[0][0], pair[0][1], pair[0][2], pair[1][0], pair[1][1], pair[1][2],
            ];
            if verts.iter().all(|v| v.uv[0] > 0.5 && v.uv[1] >= 0.96) {
                continue;
            }
            for v in &verts {
                assert!(
                    (v.rank - stem_rank).abs() < 1e-4,
                    "leaflet rank {} differs from frond stem rank {stem_rank} on {foot_key:?}",
                    v.rank
                );
            }
            let local_v = |uv: [f32; 2]| (uv[1] * 2.).fract();
            let max_v = verts.iter().map(|v| local_v(v.uv)).fold(0_f32, f32::max);
            if max_v < 0.88 {
                continue;
            }
            let base_verts: Vec<Corner> = verts
                .iter()
                .copied()
                .filter(|v| (local_v(v.uv) - max_v).abs() < 0.02)
                .fold(Vec::new(), |mut acc, v| {
                    if acc.iter().all(|u: &Corner| u.pos.distance(v.pos) > 1e-4) {
                        acc.push(v);
                    }
                    acc
                });
            if base_verts.len() != 2 {
                continue;
            }
            checked_bases += 1;
            let foot = base_verts[0].foot;
            let base_mid = 0.5 * (base_verts[0].pos + base_verts[1].pos);
            let base_bend = 0.5 * (base_verts[0].bend + base_verts[1].bend);
            let base_rank = base_verts[0].rank;

            let project = |p: Vec3, segs: &[Seg]| -> (f32, f32) {
                let mut best = (f32::INFINITY, 0_f32);
                for s in segs {
                    let ab = s.b - s.a;
                    let t = ((p - s.a).dot(ab) / ab.length_squared().max(1e-9)).clamp(0., 1.);
                    let q = s.a + ab * t;
                    let d = p.distance(q);
                    if d < best.0 {
                        best = (d, s.ba + (s.bb - s.ba) * t);
                    }
                }
                best
            };
            let (rest_gap, stem_bend) = project(base_mid, &rachis_segs);
            assert!(
                rest_gap <= 0.002,
                "pinna/apex base sits {:.1} mm off drawn rachis chord",
                rest_gap * 1000.
            );
            assert!(
                (base_bend - stem_bend).abs() <= 0.015,
                "pinna/apex base bend {base_bend:.3} differs from drawn rachis bend {stem_bend:.3}"
            );

            // At 60.91 m (`pieces = 0.25`), transformed pinna anchor must stay on transformed rachis.
            let far_segs: Vec<Seg> = rachis_segs
                .iter()
                .map(|s| Seg {
                    a: at_distance(s.a, foot, s.ra, 0.25),
                    b: at_distance(s.b, foot, s.rb, 0.25),
                    ..*s
                })
                .collect();
            let far_mid = at_distance(base_mid, foot, base_rank, 0.25);
            let (far_gap, _) = project(far_mid, &far_segs);
            assert!(
                far_gap <= 0.002,
                "at 60 m pinna/apex base drifts {:.1} mm off drawn rachis",
                far_gap * 1000.
            );

            // Displaced positions under `crowd_floor.wgsl` wind sway (including quadratic vertical
            // drop `-0.5 * out^2 / tall`) at 0, 5, and 10 m/s along both +Z and +X must keep every
            // leaflet base welded to the displaced drawn rachis chord.
            for speed in [0_f32, 5., 10.] {
                for wind in [[0., speed], [speed, 0.]] {
                    let wind_segs: Vec<Seg> = rachis_segs
                        .iter()
                        .map(|s| Seg {
                            a: in_wind(s.a, foot, s.ba, wind, look.high),
                            b: in_wind(s.b, foot, s.bb, wind, look.high),
                            ..*s
                        })
                        .collect();
                    let wind_mid = in_wind(base_mid, foot, base_bend, wind, look.high);
                    let (wind_gap, _) = project(wind_mid, &wind_segs);
                    assert!(
                        wind_gap <= 0.001,
                        "in {speed} m/s wind ({wind:?}) pinna/apex base clears drawn rachis by {:.2} mm",
                        wind_gap * 1000.
                    );
                }
            }
        }
    }
    assert!(
        checked_bases >= 60,
        "expected >= 60 pinna + apex base joints across 3 fronds, checked {checked_bases}"
    );
}
