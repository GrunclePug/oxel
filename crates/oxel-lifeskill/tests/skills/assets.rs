use oxel_lifeskill::gather::parse;
const GOOD: &str = "(\n yields:[(item:\"berry\",weight:1,min:1,max:3)],\n range:2.0,duration:3,harvests:2,respawn_hours:4.0)";
#[test]
fn rejects_invalid_fields_with_locations() {
    for (old, new, field, location) in [
        ("\"berry\"", "\"unknown\"", "/yields/0/item", "2:16"),
        ("weight:1", "weight:0", "/yields/0/weight", "2:31"),
        ("min:1", "min:4", "/yields/0/min", "2:37"),
        ("range:2.0", "range:NaN", "/range", "3:8"),
        (
            "respawn_hours:4.0",
            "respawn_hours:inf",
            "/respawn_hours",
            "3:48",
        ),
        ("harvests:2", "harvests:0", "/harvests", "3:32"),
        (
            "weight:1,min:1,max:3)",
            "weight:4294967295,min:1,max:3),(item:\"berry\",weight:1,min:1,max:3)",
            "/yields/1/weight",
            "2:76",
        ),
    ] {
        let error = parse(
            "assets/gather/bush.ron",
            &GOOD.replace(old, new),
            &["berry"],
        )
        .unwrap_err();
        assert!(error.starts_with("assets/gather/bush.ron:"), "{error}");
        assert!(error.contains(field), "{error}");
        let parts: Vec<_> = error.split(':').collect();
        assert_eq!(format!("{}:{}", parts[1], parts[2]), location, "{error}");
    }
}

#[test]
fn loaders_skip_hidden_and_collect_all_bad_files() {
    let dir = tempfile::tempdir().unwrap();
    for kind in ["recipe", "gather"] {
        std::fs::create_dir(dir.path().join(kind)).unwrap();
        for (name, text) in [
            (".scratch.ron", "garbage"),
            ("Bad.ron", GOOD),
            ("broken.ron", "("),
        ] {
            std::fs::write(dir.path().join(kind).join(name), text).unwrap();
        }
        let error = if kind == "recipe" {
            oxel_lifeskill::recipe::load(dir.path(), &["berry"], &[]).unwrap_err()
        } else {
            oxel_lifeskill::gather::load(dir.path(), &["berry"]).unwrap_err()
        };
        assert!(
            error.contains("Bad.ron") && error.contains("broken.ron"),
            "{error}"
        );
        assert!(!error.contains("scratch"));
        assert!(
            !error.contains(&dir.path().display().to_string()),
            "{error}"
        );
        assert!(error.contains(&format!("{kind}/Bad.ron:1:1:")), "{error}");
    }
    for field in ["inputs", "outputs"] {
        let text = "(inputs:[(item:\"a\",count:1)],outputs:[(item:\"b\",count:1)],duration:0)"
            .replace(
                &format!(
                    "{field}:[(item:\"{}\",count:1)]",
                    if field == "inputs" { "a" } else { "b" }
                ),
                &format!("{field}:[]"),
            );
        assert!(
            oxel_lifeskill::recipe::parse("empty.ron", &text, &["a", "b"], &[])
                .unwrap_err()
                .contains(&format!("/{field}"))
        );
    }
}
