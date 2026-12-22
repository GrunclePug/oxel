//! Validate the demo examples without rendering the playthroughs.
use oxel_core::InputScript;
use oxel_demo::{Act, crafting, fishing, gather};

#[test]
fn replay_scripts_compile() {
    let scripts = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/scripts");
    for entry in std::fs::read_dir(scripts).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|ext| ext == "ron") {
            let text = std::fs::read_to_string(&path).unwrap();
            InputScript::<Act>::parse(&text)
                .and_then(|script| script.compile())
                .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        }
    }
}

#[test]
fn lifeskill_examples_run() {
    crafting::run(include_str!("../../data/craft-script.ron")).unwrap();
    gather::run(include_str!("../../data/gather-script.ron")).unwrap();
    fishing::run(include_str!("../../data/fishing-script.ron")).unwrap();
}
