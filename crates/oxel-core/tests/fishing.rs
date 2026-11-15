use oxel_core::{
    fishing::*,
    glam::{DVec2, DVec3},
    *,
};

fn items() -> ItemTable<()> {
    ItemTable::new([0, 1].map(|i| {
        (
            ItemId(i),
            ItemDef {
                max_stack: 2,
                weight: 1,
                slots: vec![],
                kind: (),
                garments: vec![],
                held: None,
            },
        )
    }))
    .unwrap()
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
        CatchTable::new(vec![(ItemId(0), 1), (ItemId(1), 3)], &items()).unwrap(),
        7,
    )
    .unwrap()
}
fn tick(
    l: &mut FishingLine,
    n: u64,
    reaction: u64,
    slots: usize,
) -> (Inventory<()>, ItemLog, Vec<Stack<()>>) {
    let mut pack = Inventory::fixed(slots, None);
    let mut log = ItemLog::new();
    let mut drops = vec![];
    for t in 1..=n {
        if let Some(s) = l
            .tick(DVec3::ZERO, t == reaction, &mut pack, &items(), &mut log)
            .unwrap()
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
            u32::from(success),
            "reaction {reaction}"
        );
        assert_eq!(log.events().len(), usize::from(success));
        assert!(drops.is_empty());
        assert_eq!(l.phase(), Phase::Done);
    }
    let mut l = line();
    let (pack, log, drops) = tick(&mut l, 7, 5, 0);
    assert!(pack.slots().is_empty());
    assert!(log.events().is_empty());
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
                    &mut Inventory::<()>::fixed(2, None),
                    &items(),
                    &mut ItemLog::new(),
                )
                .unwrap();
            }
            assert_eq!(l.phase(), Phase::Done);
            assert!(l.bobber().is_none());
            assert!(tick(&mut l, 20, 5, 2).1.events().is_empty());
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
    let mut pack = Inventory::<()>::unbounded(None);
    let mut log = ItemLog::new();
    let before = (l.clone(), pack.clone(), log.clone());
    assert!(
        l.tick(
            DVec3::ZERO,
            false,
            &mut pack,
            &ItemTable::<()>::new([]).unwrap(),
            &mut log
        )
        .is_err()
    );
    assert_eq!((l.clone(), pack.clone(), log.clone()), before);
    l.tick(DVec3::ZERO, false, &mut pack, &items(), &mut log)
        .unwrap();
    assert_eq!(l.phase(), Phase::Done);
    assert_eq!(log.events().len(), 1);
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
        registry.component::<Inventory<()>>("Inventory");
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
            .query::<&Inventory<()>>()
            .iter()
            .next()
            .unwrap()
            .clone();
        let mut log2: ItemLog = loaded.state.get("log").unwrap();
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
        *sim.world.get::<&mut Inventory<()>>(entity).unwrap() = pack;
        let other = loaded.sim.entity(who).unwrap();
        *loaded.sim.world.get::<&mut FishingLine>(other).unwrap() = restored;
        *loaded.sim.world.get::<&mut Inventory<()>>(other).unwrap() = pack2;
        sim.tick = Tick(12);
        loaded.sim.tick = Tick(12);
        let mut a = Dump::new(&sim);
        dump(&sim, &mut a).unwrap();
        log.dump::<()>(&sim, &mut a).unwrap();
        a.resource("drops", &drops).unwrap();
        let mut b = Dump::new(&loaded.sim);
        dump(&loaded.sim, &mut b).unwrap();
        log2.dump::<()>(&loaded.sim, &mut b).unwrap();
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
