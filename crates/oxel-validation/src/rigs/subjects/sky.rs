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
