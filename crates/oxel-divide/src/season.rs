//! The survey supplies the shape of the valley. Its climate is that of
//! the Colorado Rockies. Heights on the survey are relative to the ford.
use oxel_ground::sky::{
    climate::{Balance, Biome, Snow, Winter, Year},
    planet::EARTH,
};
use std::sync::LazyLock;

/// Degrees north and east, metres above sea level.
pub const SITE: [f64; 3] = [39.6, -105.9, 2600.];
/// Days from New Year.
pub const DAY: f64 = 154.;
/// Distance to the Pacific and annual precipitation in m, assumed.
const INLAND: f64 = 1.2e6;
const RAIN: f64 = 0.65;

static BELT: LazyLock<oxel_ground::sky::climate::Belt> =
    LazyLock::new(|| Balance::default().belt(EARTH, SITE[0]));
static PACK: LazyLock<Winter> = LazyLock::new(|| {
    Winter::new(
        *BELT,
        INLAND,
        RAIN,
        DAY * EARTH.day,
        0..121,
        50.,
        Snow::default(),
    )
});

pub fn year(height: f64) -> Year {
    BELT.year(INLAND, SITE[2] + height)
}
pub fn biome(height: f64) -> Biome {
    year(height).biome(RAIN)
}
pub fn temperature() -> f64 {
    year(0.).temperature(DAY * EARTH.day)
}

/// Metres of water. Only the ridge and wind terms redistribute snowfall.
/// A hidden horizon cuts the direct part of melt alone.
pub(super) fn snow(
    height: f64,
    rise: [f64; 2],
    slope: f64,
    wind: f64,
    rib: f64,
    canopy: f64,
    light: f64,
) -> f64 {
    PACK.at(SITE[2] + height, rise)
        .left(Snow::default(), slope, wind, rib, canopy, light)
}
