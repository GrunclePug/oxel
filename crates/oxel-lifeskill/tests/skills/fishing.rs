use oxel_core::{
    glam::{DVec2, DVec3},
    *,
};
use oxel_inventory::{Catalog, ChangeLog, Container, Item, ItemId, Stack};
use oxel_lifeskill::fishing::*;
use oxel_water::{Area, Pool, Water, WaterBody};

fn items() -> Catalog<()> {
    let fish = |name: &str| Item {
        name: name.to_owned(),
        weight: 1,
        stack: Some(2),
        kind: (),
    };
    Catalog::new(["silver fish", "rock fish"].map(fish).into()).expect("valid fish items")
}
fn water() -> Water {
    Water {
        bodies: vec![WaterBody::Pool(Pool {
            surface: 1.0,
            area: Area::Rect {
                min: DVec2::splat(-2.0),
                max: DVec2::splat(2.0),
            },
        })],
    }
}
fn timing() -> Timing {
    Timing {
        range: 10.0,
        movement: 1.0,
        casting: 2,
        bite_min: 3,
        bite_max: 3,
        window: 2,
        reeling: 2,
    }
}
fn line() -> FishingLine {
    FishingLine::cast(
        EntityKey(1),
        DVec3::ZERO,
        DVec3::Y * 5.0,
        &water(),
        |_| Some(WaterBodyId(77)),
        timing(),
        CatchTable::new(vec![(ItemId(0), 1), (ItemId(1), 3)], &items())
            .expect("all catches are in the item table"),
        7,
    )
    .expect("test cast reaches water")
}
fn tick(
    l: &mut FishingLine,
    n: u64,
    reaction: u64,
    slots: usize,
) -> (Container<()>, ChangeLog<EntityKey>, Vec<Stack<()>>) {
    let mut pack = Container::open(slots);
    let mut log = ChangeLog::new();
    let mut drops = vec![];
    for t in 1..=n {
        if let Some(s) = l
            .tick(DVec3::ZERO, t == reaction, &mut pack, &items(), &mut log)
            .expect("advance the test cast")
        {
            drops.push(s);
        }
    }
    (pack, log, drops)
}
#[test]
fn surface_range_identity_and_table_validation() {
    let table = CatchTable::new(vec![(ItemId(0), 1)], &items()).unwrap();
    for (target, origin) in [
        (DVec3::X * 20.0, DVec3::ZERO),
        (DVec3::Y * 5.0, DVec3::X * 20.0),
        (DVec3::ZERO, DVec3::ZERO),
    ] {
        assert!(
            FishingLine::cast(
                EntityKey(1),
                origin,
                target,
                &water(),
                |_| Some(WaterBodyId(1)),
                timing(),
                table.clone(),
                0
            )
            .is_none()
        );
    }
    let mut l = line();
    tick(&mut l, 1, 99, 2);
    assert_eq!(l.phase(), Phase::Casting);
    tick(&mut l, 1, 99, 2);
    assert_eq!(l.phase(), Phase::Waiting);
    assert_eq!(l.bobber().unwrap().pos, DVec3::Y);
    assert_eq!(l.bite_tick(), 5);
    for entries in [
        vec![],
        vec![(ItemId(0), 0)],
        vec![(ItemId(2), 1)],
        vec![(ItemId(0), u32::MAX), (ItemId(1), 1)],
    ] {
        assert!(CatchTable::new(entries, &items()).is_err());
    }
    // The surface probe selects the highest surface below it, including equality.
    let mut w = water();
    w.add(WaterBody::Pool(Pool {
        surface: 2.0,
        area: Area::Rect {
            min: DVec2::splat(-2.0),
            max: DVec2::splat(2.0),
        },
    }));
    assert_eq!(w.cast_surface(DVec3::Y * 2.0), Some((1, DVec3::Y * 2.0)));
    assert_eq!(w.cast_surface(DVec3::Y), Some((0, DVec3::Y)));
}
#[test]
fn half_open_window_fixed_durations_and_full_pack() {
    for reaction in [1, 4, 5, 6, 7, 8, 99] {
        let mut l = line();
        let (pack, log, drops) = tick(&mut l, 12, reaction, 2);
        let success = reaction == 5 || reaction == 6;
        assert_eq!(
            pack.count(ItemId(0)) + pack.count(ItemId(1)),
            u64::from(success),
            "reaction {reaction}"
        );
        assert_eq!(log.changes().len(), usize::from(success));
        assert!(drops.is_empty());
        assert_eq!(l.phase(), Phase::Done);
    }
    let mut l = line();
    let (pack, log, drops) = tick(&mut l, 7, 5, 0);
    assert!(pack.slots().is_empty());
    assert!(log.changes().is_empty());
    assert_eq!(drops.len(), 1);
    assert_eq!(drops[0].count, 1);
    assert_eq!(l.phase(), Phase::Done);
    assert!(tick(&mut l, 10, 1, 0).2.is_empty());
    let mut l = line();
    let (p, _, _) = tick(&mut l, 6, 5, 2);
    assert_eq!(l.phase(), Phase::Reeling);
    assert_eq!(p.count(ItemId(0)) + p.count(ItemId(1)), 0);
}
#[test]
fn movement_and_cancellation_end_every_active_phase() {
    for (t, phase) in [
        (0, Phase::Casting),
        (2, Phase::Waiting),
        (5, Phase::Bite),
        (6, Phase::Reeling),
    ] {
        for cancel in [true, false] {
            let mut l = line();
            tick(&mut l, t, 6, 2);
            assert_eq!(l.phase(), phase);
            if cancel {
                l.cancel();
            } else {
                l.tick(
                    DVec3::X * 1.01,
                    false,
                    &mut Container::<()>::open(2),
                    &items(),
                    &mut ChangeLog::new(),
                )
                .unwrap();
            }
            assert_eq!(l.phase(), Phase::Done);
            assert!(l.bobber().is_none());
            assert!(tick(&mut l, 20, 5, 2).1.changes().is_empty());
        }
    }
}
#[test]
fn seeded_bites_are_local_and_weighted_catches_use_the_game_table() {
    let make = |seed, body| {
        let mut time = timing();
        time.bite_max = 100;
        FishingLine::cast(
            EntityKey(1),
            DVec3::ZERO,
            DVec3::Y * 5.0,
            &water(),
            |_| Some(WaterBodyId(body)),
            time,
            CatchTable::new(vec![(ItemId(0), 0), (ItemId(1), 10)], &items()).unwrap(),
            seed,
        )
        .unwrap()
    };
    let expected: Vec<_> = (0..10).map(|seed| make(seed, 77).bite_tick()).collect();
    assert_eq!(
        expected,
        (0..10)
            .map(|seed| make(seed, 77).bite_tick())
            .collect::<Vec<_>>()
    );
    assert!(expected.windows(2).any(|w| w[0] != w[1]));
    assert_ne!(
        expected,
        (0..10)
            .map(|seed| make(seed, 78).bite_tick())
            .collect::<Vec<_>>()
    );
    let mut l = make(7, 77);
    let bite = l.bite_tick();
    let (pack, _, _) = tick(&mut l, bite + 2, bite, 2);
    assert_eq!(pack.count(ItemId(0)), 0);
    assert_eq!(pack.count(ItemId(1)), 1);
}

#[test]
fn delivery_error_leaves_cast_inventory_and_events_unchanged() {
    let mut l = line();
    tick(&mut l, 6, 5, 2);
    let mut pack = Container::<()>::loose(None);
    let mut log = ChangeLog::new();
    let before = (l.clone(), pack.clone(), log.clone());
    assert!(
        l.tick(
            DVec3::ZERO,
            false,
            &mut pack,
            &Catalog::<()>::new(vec![]).unwrap(),
            &mut log
        )
        .is_err()
    );
    assert_eq!((l.clone(), pack.clone(), log.clone()), before);
    l.tick(DVec3::ZERO, false, &mut pack, &items(), &mut log)
        .unwrap();
    assert_eq!(l.phase(), Phase::Done);
    assert_eq!(log.changes().len(), 1);
}
#[test]
fn each_phase_saves_through_registry_and_continues_with_identical_dumps() {
    for (t, phase) in [
        (0, Phase::Casting),
        (2, Phase::Waiting),
        (5, Phase::Bite),
        (6, Phase::Reeling),
        (8, Phase::Done),
    ] {
        let mut l = line();
        let (mut pack, mut log, mut drops) = tick(&mut l, t, 6, 2);
        assert_eq!(l.phase(), phase);
        let mut sim = Sim::new(7);
        let (entity, who) = sim.spawn((l.clone(), pack.clone()));
        sim.tick = Tick(t);
        let mut registry = Registry::engine();
        register(&mut registry);
        registry.component::<Container<()>>("Inventory");
        let kind = SaveKind {
            game: "fishing-test",
            version: 1,
        };
        let mut state = GameState::default();
        state.put("log", &log).unwrap();
        state.put("drops", &drops).unwrap();
        let saved = save::write(kind, &registry, &sim, &[], state).unwrap();
        let mut loaded = save::restore(save::read(&saved, kind).unwrap(), &registry).unwrap();
        let mut restored = loaded
            .sim
            .world
            .query::<&FishingLine>()
            .iter()
            .next()
            .unwrap()
            .clone();
        let mut pack2 = loaded
            .sim
            .world
            .query::<&Container<()>>()
            .iter()
            .next()
            .unwrap()
            .clone();
        let mut log2: ChangeLog<EntityKey> = loaded.state.get("log").unwrap();
        let mut drops2: Vec<Stack<()>> = loaded.state.get("drops").unwrap();
        assert_eq!(l, restored);
        let mut a = Dump::new(&sim);
        dump(&sim, &mut a).unwrap();
        let mut b = Dump::new(&loaded.sim);
        dump(&loaded.sim, &mut b).unwrap();
        assert_eq!(a.finish(), b.finish());
        for at in t + 1..=12 {
            if let Some(left) = l
                .tick(DVec3::ZERO, at == 6, &mut pack, &items(), &mut log)
                .unwrap()
            {
                drops.push(left);
            }
            if let Some(left) = restored
                .tick(DVec3::ZERO, at == 6, &mut pack2, &items(), &mut log2)
                .unwrap()
            {
                drops2.push(left);
            }
        }
        *sim.world.get::<&mut FishingLine>(entity).unwrap() = l;
        *sim.world.get::<&mut Container<()>>(entity).unwrap() = pack;
        let other = loaded.sim.entity(who).unwrap();
        *loaded.sim.world.get::<&mut FishingLine>(other).unwrap() = restored;
        *loaded.sim.world.get::<&mut Container<()>>(other).unwrap() = pack2;
        sim.tick = Tick(12);
        loaded.sim.tick = Tick(12);
        let mut a = Dump::new(&sim);
        dump(&sim, &mut a).unwrap();
        a.resource("items", &log).unwrap();
        a.component::<Container<()>>(&sim, "Inventory").unwrap();
        a.resource("drops", &drops).unwrap();
        let mut b = Dump::new(&loaded.sim);
        dump(&loaded.sim, &mut b).unwrap();
        b.resource("items", &log2).unwrap();
        b.component::<Container<()>>(&loaded.sim, "Inventory")
            .unwrap();
        b.resource("drops", &drops2).unwrap();
        assert_eq!(a.finish(), b.finish(), "continued from phase at tick {t}");
    }
}

#[test]
fn invalid_saved_fishing_state_is_rejected() {
    let saved = ron::to_string(&line()).unwrap();
    for (from, to) in [
        ("total:4", "total:0"),
        ("casting:2", "casting:0"),
        ("phase:Casting", "phase:Reeling"),
        ("elapsed:0", "elapsed:18446744073709551615"),
        ("bite:5", "bite:18446744073709551615"),
    ] {
        assert!(saved.contains(from), "{saved}");
        assert!(ron::from_str::<FishingLine>(&saved.replace(from, to)).is_err());
    }
    let mut sim = Sim::new(7);
    sim.spawn((line(),));
    let mut registry = Registry::engine();
    register(&mut registry);
    let kind = SaveKind {
        game: "fishing-test",
        version: 1,
    };
    let text = save::write(kind, &registry, &sim, &[], GameState::default()).unwrap();
    for (from, to) in [
        ("total: 4", "total: 0"),
        ("phase: Casting", "phase: Reeling"),
    ] {
        assert!(text.contains(from));
        let file = save::read(&text.replace(from, to), kind).unwrap();
        assert!(save::restore(file, &registry).is_err());
    }
}

#[test]
fn cast_charge_oscillates_and_dwells_in_max_zone() {
    let mut charge = CastCharge::new();
    let mut saw_max = false;
    let mut returned_low = false;
    for _ in 0..110 {
        charge.tick();
        if charge.is_max() {
            saw_max = true;
        }
        if saw_max && charge.power() < 0.25 {
            returned_low = true;
            break;
        }
    }
    assert!(saw_max, "charge should reach MAX zone");
    assert!(returned_low, "charge should oscillate back down after MAX");
}

#[test]
fn reel_minigame_physics_behaviors_and_roundtrip() {
    // 1. Catch bar rises when holding, falls when released, bounces on hard floor drop.
    let mut g = ReelMinigame::new(
        ReelParams {
            difficulty: 20.0,
            behavior: FishBehavior::Smooth,
            bar_height: 0.25,
            ..ReelParams::default()
        },
        42,
    );
    let start = g.bar_pos();
    for _ in 0..30 {
        g.tick(true);
    }
    assert!(
        g.bar_pos() > start + 0.15,
        "holding must lift bar: {}",
        g.bar_pos()
    );
    let mut hit_bottom = false;
    let mut bounced_up = false;
    for _ in 0..80 {
        g.tick(false);
        if g.bar_pos() == 0.0 {
            hit_bottom = true;
        } else if hit_bottom && g.bar_pos() > 0.01 {
            bounced_up = true;
            break;
        }
    }
    assert!(hit_bottom && bounced_up, "hard drop must bounce off bottom");

    // 2. Dart fish has much larger vertical movement than a heavy Sinker of lower difficulty.
    let travel = |behavior: FishBehavior, difficulty: f32| -> f32 {
        let mut m = ReelMinigame::new(
            ReelParams {
                difficulty,
                behavior,
                bar_height: 0.50,
                fill_rate: 0.0004,
                drain_rate: 0.0004,
                ..ReelParams::default()
            },
            77,
        );
        let mut prev = m.fish_pos();
        let mut dist = 0.0f32;
        for _ in 0..360 {
            m.tick(false);
            dist += (m.fish_pos() - prev).abs();
            prev = m.fish_pos();
        }
        dist
    };
    let fast_dart = travel(FishBehavior::Dart, 64.0);
    let heavy_sinker = travel(FishBehavior::Sinker, 54.0);
    assert!(
        fast_dart > heavy_sinker * 1.4,
        "Dart ({fast_dart:.3}) should move far more aggressively than Sinker ({heavy_sinker:.3})"
    );

    // 3. Tracking a Smooth fish catches it cleanly, and RON serialization preserves exact trajectory.
    let mut tracked = ReelMinigame::new(
        ReelParams {
            difficulty: 18.0,
            behavior: FishBehavior::Smooth,
            bar_height: 0.30,
            has_treasure: true,
            ..ReelParams::default()
        },
        99,
    );
    for _ in 0..60 {
        let hold = tracked.fish_pos() > tracked.bar_pos() + tracked.bar_height() * 0.5;
        assert_eq!(tracked.tick(hold), ReelOutcome::Active);
    }
    let saved = ron::to_string(&tracked).unwrap();
    let mut restored: ReelMinigame = ron::from_str(&saved).unwrap();
    assert_eq!(tracked, restored);
    let mut outcome = ReelOutcome::Active;
    for _ in 0..600 {
        let hold = tracked.fish_pos() > tracked.bar_pos() + tracked.bar_height() * 0.5;
        let a = tracked.tick(hold);
        let b = restored.tick(hold);
        assert_eq!(a, b);
        if a != ReelOutcome::Active {
            outcome = a;
            break;
        }
    }
    assert!(
        matches!(outcome, ReelOutcome::Caught { .. }),
        "expected catch, got {outcome:?}"
    );
}

#[test]
fn hook_then_begin_reel_in_delivers_item_deterministically() {
    let mut l = line();
    let mut hooked = None;
    for t in 1..=10 {
        match l.tick_until_hook(DVec3::ZERO, t == 6) {
            HookStep::Pending => {}
            HookStep::Hooked { item, seed } => {
                hooked = Some((item, seed));
                break;
            }
            HookStep::Lost => panic!("unexpected loss at tick {t}"),
        }
    }
    let (item, _seed) = hooked.expect("should hook on bite");
    assert_eq!(l.phase(), Phase::Bite);
    assert!(l.hold_hooked(DVec3::ZERO));
    assert!(
        !l.begin_reel_in(ItemId(999)),
        "unknown catch item must be rejected"
    );
    assert_eq!(l.phase(), Phase::Bite);
    assert!(l.begin_reel_in(item));
    assert_eq!(l.phase(), Phase::Reeling);
    let mut pack = Container::<()>::loose(None);
    let mut log = ChangeLog::new();
    for _ in 0..4 {
        l.tick(DVec3::ZERO, false, &mut pack, &items(), &mut log)
            .unwrap();
    }
    assert_eq!(l.phase(), Phase::Done);
    assert_eq!(pack.count(item), 1);
}

#[test]
fn invalid_saved_charge_and_minigame_are_rejected() {
    assert!(ron::from_str::<CastCharge>("(power: 1.5, rising: true, hold_max: 0)").is_err());
    assert!(ron::from_str::<CastCharge>("(power: 0.5, rising: true, hold_max: 99)").is_err());
    let g = ReelMinigame::new(ReelParams::default(), 7);
    let good = ron::to_string(&g).unwrap();
    assert!(ron::from_str::<ReelMinigame>(&good).is_ok());
    let bad_prog = good.replace("progress:0.3", "progress:2.5");
    assert_ne!(bad_prog, good);
    assert!(ron::from_str::<ReelMinigame>(&bad_prog).is_err());
    let bad_bar = good.replace("bar_height:0.22", "bar_height:0.99");
    assert_ne!(bad_bar, good);
    assert!(ron::from_str::<ReelMinigame>(&bad_bar).is_err());
}

#[test]
fn reel_minigame_high_difficulty_behaviors_are_fair_with_reaction_delay() {
    // Realistic ~150ms (9-tick) reaction delay PD tracker must catch high-tier fish
    // across Dart, Floater, Sinker, and Mixed behaviors (regression guard against
    // uncapped Dart teleport loops).
    let win_rate = |behavior: FishBehavior, difficulty: f32, bar_height: f32| -> usize {
        let mut wins = 0;
        for seed in 1_000_u64..1_040 {
            let mut g = ReelMinigame::new(
                ReelParams {
                    difficulty,
                    behavior,
                    bar_height,
                    fill_rate: 0.0021,
                    drain_rate: 0.0023,
                    ..ReelParams::default()
                },
                seed,
            );
            let mut hist = [g.fish_pos(); 10];
            let mut prev_bar = g.bar_pos();
            for _ in 0..3_600 {
                let target = hist[0];
                let bar_vel = g.bar_pos() - prev_bar;
                prev_bar = g.bar_pos();
                let pred = g.bar_pos() + g.bar_height() * 0.5 + bar_vel * 12.0;
                match g.tick(pred < target) {
                    ReelOutcome::Active => {
                        hist.rotate_left(1);
                        hist[9] = g.fish_pos();
                    }
                    ReelOutcome::Caught { .. } => {
                        wins += 1;
                        break;
                    }
                    ReelOutcome::Escaped => break,
                }
            }
        }
        wins
    };

    for (label, behavior, diff, bar) in [
        ("Dart mid", FishBehavior::Dart, 66.0, 0.256),
        ("Dart apex", FishBehavior::Dart, 98.0, 0.295),
        ("Floater apex", FishBehavior::Floater, 90.0, 0.295),
        ("Sinker apex", FishBehavior::Sinker, 94.0, 0.295),
        ("Mixed high", FishBehavior::Mixed, 74.0, 0.268),
    ] {
        let wins = win_rate(behavior, diff, bar);
        assert!(
            wins >= 24,
            "{label} should be fairly catchable with 150ms reaction delay: only {wins}/40 wins"
        );
    }
}

#[test]
fn fishing_adds_models_only_on_request_and_honours_overrides() {
    use oxel_asset::{AssetSet, MeshData, ModelId};

    let mut assets = AssetSet::from_meshes(vec![MeshData::cuboid([1.0; 3], [0.5; 3])], vec![]);
    let models = FishingModels::add_to(&mut assets);
    assert_eq!(
        [models.float, models.bite, models.line],
        [ModelId(1), ModelId(2), ModelId(3)]
    );
    assert_eq!(assets.models.len(), 4);

    let mut bobber = line().bobber().unwrap();
    let default = models.geometry(bobber).unwrap();
    assert_eq!(default.model, models.line);
    assert_eq!(default.end_model, Some(models.float));
    bobber.phase = Phase::Waiting;
    bobber.float_model = Some(ModelId(0));
    bobber.line_model = Some(ModelId(0));
    let waiting = models.geometry(bobber).unwrap();
    assert_eq!(waiting.model, ModelId(0));
    assert_eq!(waiting.end_model, Some(ModelId(0)));
    assert!(waiting.flags.contains(InstanceFlags::STATIC));

    bobber.phase = Phase::Bite;
    let bite = models.geometry(bobber).unwrap();
    assert_eq!(bite.end_model, Some(models.bite));
    assert_eq!(bite.model, waiting.model);
    bobber.phase = Phase::Done;
    assert!(models.geometry(bobber).is_none());
    let mut out = Snapshot::default();
    out.lines.push(bite);
    out.clear();
    assert!(out.lines.is_empty());
}
