//! The sky against its measurements. Numbers and sources are in
//! `crates/oxel-sky/data/expected.json`, tables in `crates/oxel-sky/data`.
use crate::{Rig, Targets};
use std::sync::LazyLock;

mod air;
mod body;
mod days;
mod light;
mod pattern;
mod snowline;
mod table;
mod weather;
mod winter;

static TARGETS: LazyLock<Targets> =
    LazyLock::new(|| Targets::read(include_str!("../../../../oxel-sky/data/expected.json")));

pub const RIGS: &[Rig] = &[
    air::EARTH,
    air::MARS,
    air::VENUS,
    air::TITAN,
    air::MADE,
    air::SCATTER,
    air::MAST,
    light::DUSK,
    light::CLEAR,
    body::BALL,
    body::CAPSULE,
    body::WING,
    body::ENTRY,
    body::DROP,
    days::YUMA_JULY,
    days::YUMA_JANUARY,
    days::MERCURY,
    days::BODEGA,
    days::MOON,
    days::MARS,
    days::CALM,
    days::LEIPZIG,
    days::BOOKS,
    days::SPRING,
    snowline::SNOWLINE,
    winter::ALPS,
    weather::EARTH,
    weather::RIDGE,
    weather::BOOKS,
    pattern::COVER,
    pattern::RAIN,
    pattern::BODEGA,
];

#[cfg(test)]
mod tests {
    use super::*;

    /// Targets in `crates/oxel-sky/data/expected.json` that no rig reads yet, by the start of their id.
    const LATER: [(&str, &str); 6] = [
        (
            "t-",
            "times are for `cargo run --release --example cost -p oxel-sky`",
        ),
        ("n-askervein", "no rig compares wind over hills yet"),
        ("n-kettles", "no rig compares wind over hills yet"),
        ("n-blackmountain", "no rig compares wind over hills yet"),
        ("n-bungendore", "no rig compares wind over hills yet"),
        ("n-tunnel", "no rig compares wind over hills yet"),
    ];

    #[test]
    fn every_target_is_read_or_waits_for_a_reason() {
        let rigs = [
            include_str!("sky/air.rs"),
            include_str!("sky/body.rs"),
            include_str!("sky/days.rs"),
            include_str!("sky/light.rs"),
            include_str!("sky/pattern.rs"),
            include_str!("sky/snowline.rs"),
            include_str!("sky/winter.rs"),
            include_str!("sky/weather.rs"),
            include_str!("sky/weather/year.rs"),
        ]
        .concat();
        for id in TARGETS.ids() {
            let read = rigs.contains(&format!("\"{id}\"")) || id.starts_with("s-");
            let later = LATER.iter().any(|(l, _)| id.starts_with(l));
            assert!(read != later, "{id} is read: {read}, and later: {later}");
        }
    }
}
