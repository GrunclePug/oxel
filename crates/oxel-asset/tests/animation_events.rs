use oxel_asset::{AnimId, AssetSet};

fn clip(events: &str, looped: bool) -> Result<AssetSet, String> {
    AssetSet::build(&[
        ("skeleton/test.ron", "Skeleton(bones: [(name: \"root\")])"),
        ("anim/test.ron", &format!("Anim(skeleton: \"test\", length: 4, looped: {looped}, interp: Linear, tracks: [], events: {events})")),
    ]).map_err(|e| e.to_string())
}

#[test]
fn invalid_events_report_the_asset_and_reason() {
    for (events, looped, reason) in [
        ("[(5, \"strike\")]", false, "outside 0..=length"),
        ("[(4, \"strike\")]", true, "outside 0..length"),
        (
            "[(2, \"strike\"), (2, \"strike\")]",
            false,
            "duplicate event \"strike\" at tick 2",
        ),
        ("[(0, \"\")]", false, "non-empty name"),
        ("[(0, \"  \")]", true, "non-empty name"),
        ("[(-1, \"strike\")]", false, "anim/test.ron"),
        ("[(1.5, \"strike\")]", false, "anim/test.ron"),
    ] {
        let error = clip(events, looped).unwrap_err();
        assert!(
            error.contains("anim/test.ron:1:") && error.contains(reason),
            "{error}"
        );
    }
}

#[test]
fn endpoints_and_loop_wraps_have_exact_occurrences() {
    let set = clip(
        "[(4, \"end\"), (0, \"start\"), (2, \"strike\"), (2, \"sound\"), (3, \"strike\")]",
        false,
    )
    .unwrap();
    // Generated IDs are AnimId constants: the same lookup exposes asset data.
    const TEST: AnimId = AnimId(0);
    let a = &set.anims[usize::try_from(TEST.0).unwrap()];
    assert_eq!(a.events[0], (4, "end".into()));
    let occurrences: Vec<_> = (0..=9)
        .flat_map(|tick| a.events_at(tick).map(move |name| (tick, name)))
        .collect();
    assert_eq!(
        occurrences,
        [
            (0, "start"),
            (2, "strike"),
            (2, "sound"),
            (3, "strike"),
            (4, "end")
        ]
    );
    assert_eq!(a.events_at(u64::MAX).count(), 0);

    let set = clip("[(0, \"start\"), (3, \"strike\")]", true).unwrap();
    let a = &set.anims[0];
    let occurrences: Vec<_> = (0..=9)
        .flat_map(|tick| a.events_at(tick).map(move |name| (tick, name)))
        .collect();
    assert_eq!(
        occurrences,
        [
            (0, "start"),
            (3, "strike"),
            (4, "start"),
            (7, "strike"),
            (8, "start")
        ]
    );
    assert_eq!(a.events_at(u64::MAX).collect::<Vec<_>>(), ["strike"]);
}

#[test]
fn absent_events_default_to_empty() {
    let set = AssetSet::build(&[
        ("skeleton/test.ron", "Skeleton(bones: [(name: \"root\")])"),
        (
            "anim/test.ron",
            "Anim(skeleton: \"test\", length: 1, looped: false, interp: Step, tracks: [])",
        ),
    ])
    .unwrap();
    assert!(set.anims[0].events.is_empty());
    assert_eq!(set.anims[0].events_at(0).count(), 0);
}
