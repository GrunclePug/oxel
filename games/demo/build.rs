//! Validates the assets and generates their typed IDs (SPEC 5.6).

fn main() {
    for path in ["data/melee.ron", "data/archer.ron"] {
        println!("cargo::rerun-if-changed={path}");
        let result = std::fs::read_to_string(path)
            .map_err(|e| format!("{path}: {e}"))
            .and_then(|text| oxel_core::hostile::Kind::parse(path, &text));
        if let Err(e) = result {
            println!("cargo::error={e}");
        }
    }
    if let Err(e) = oxel_asset::build::compile("assets") {
        // Cargo fails the build and shows each line as an error.
        for line in e.lines() {
            println!("cargo::error={line}");
        }
    }
}
