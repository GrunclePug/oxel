//! Validates the assets and generates their typed IDs (SPEC 5.6).

fn main() {
    if let Err(e) = oxel_asset::build::compile("assets") {
        // Cargo fails the build and shows each line as an error.
        for line in e.lines() {
            println!("cargo::error={line}");
        }
    }
}
