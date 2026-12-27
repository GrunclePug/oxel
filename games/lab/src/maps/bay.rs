//! What grows on the planet around the place where a game begins: whatever the planet
//! says for its warmth and its rain, see `oxel_planet::cover`.
use super::noise::{bumps, hills, smooth};
use oxel_ground::{CELL, Column, Geology, Location};
use oxel_planet::places::{PLACES, planet};
use oxel_plants::woods::{Plan, between_cells, feeds};
use oxel_plants::{
    Species,
    floor::Site,
    grove::{Cover, Layer, light},
    species::*,
};
use oxel_space::{ChartGround, Relief};
use std::{cell::RefCell, sync::LazyLock};

pub const PLAN: Plan = Plan {
    cover,
    holds: Some(holds),
    single: Vec::new,
    ground,
    far: Some(lies),
    site,
};
/// Nothing stands so near to the start, m.
const CLEAR: f64 = 14.;
/// The steepest ground that a tree roots in, rise over run, and the cells
/// over which that is measured, 1.4 m.
const STEEP: f64 = 1.1;
const REACH: i128 = 10;

/// The planet around, and how warm the year would be there at the sea, °C. That hardly
/// changes over the few km that anybody sees trees.
struct Here {
    ground: ChartGround,
    sea_warm: f64,
}
/// °C that the air is colder for each metre up.
const LAPSE: f64 = oxel_planet::cover::LAPSE as f64;
static HERE: LazyLock<Here> = LazyLock::new(|| {
    let (land, place) = (planet().expect("the map has made it"), &PLACES[0]);
    let height = land.column(place.up()).height.max(0.);
    Here {
        sea_warm: land.climate(place.up())[1] + LAPSE * height,
        ground: place.ground(&land),
    }
});

/// The planet works the land out for so many cells, 1.1 m. Between them it is a curve through
/// sixteen such nodes, and a wood that reaches for a kilometre does not need that.
const NODE: i128 = 8;
/// Nodes that a thread worked out last, along both axes.
const KEPT: i128 = 32;
type Node = Option<([i128; 2], Column)>;
thread_local!(static NODES: RefCell<Vec<Node>> = RefCell::new(vec![None; (KEPT * KEPT) as usize]));
fn node(at: [i128; 2]) -> Column {
    let slot = (at[0].rem_euclid(KEPT) * KEPT + at[1].rem_euclid(KEPT)) as usize;
    NODES.with_borrow_mut(|nodes| match nodes[slot] {
        Some((place, column)) if place == at => column,
        _ => {
            let land = &HERE.ground;
            let column = land.relief.column(land.chart.cell(at.map(|n| n * NODE)));
            nodes[slot] = Some((at, column));
            column
        }
    })
}
/// The height of the ground, straight from node to node.
fn lies(at: Location) -> f64 {
    let [x, _, z] = at.local;
    let parts = [(at.cell[0], x), (at.cell[1], z)].map(|(cell, local)| {
        let past = (cell.rem_euclid(NODE) as f64 + local / CELL - 0.5) / NODE as f64;
        (cell.div_euclid(NODE), past)
    });
    let [(i, x), (k, z)] = parts;
    let high = |a, b| node([i + a, k + b]).height;
    let row = |b| high(0, b) * (1. - x) + high(1, b) * x;
    row(0) * (1. - z) + row(1) * z
}
fn ground(at: Location) -> f64 {
    between_cells(at, |at| {
        HERE.ground
            .column(at.map(|m| (m / CELL).floor() as i128))
            .height
    })
}
/// How high waves of a height, m, and a period, s, run up a beach of some slope (Stockdon et
/// al. 2006), m.
fn run_up(slope: f64, high: f64, period: f64) -> f64 {
    let long = high * 9.81 * period * period / (2. * std::f64::consts::PI);
    let swash = (long * (0.563 * slope * slope + 0.004)).sqrt();
    1.1 * (0.35 * slope * long.sqrt() + 0.5 * swash)
}
/// The line of the last storm on land that lies so high over the sea: how much weed it still
/// has, and how far that place lies over it, m.
fn storm(place: Location, height: f64) -> (f64, Option<f64>) {
    if !(0.15..12.).contains(&height) {
        return (0., None);
    }
    // Along 11 m, so that no ripple counts.
    let [x, z] = place.cell;
    let up = |x, z| HERE.ground.column([x, z]).height;
    let rise = |a: f64, b: f64| (a - b) / (80. * CELL);
    let slope = rise(up(x + 40, z), up(x - 40, z)).hypot(rise(up(x, z + 40), up(x, z - 40)));
    let slope = slope.clamp(0.01, 0.12);
    let at = place.cell.map(|c| c as f64 * CELL);
    let over = height - run_up(slope, 2.5, 10.);
    // Half a metre wide, and no two waves come equally far.
    let off = over / slope - 2. * bumps(at, 17., 87);
    let left = 0.8 * smooth(-0.3, 0.3, bumps(at, 23., 86));
    (left * (-(off / 0.6).powi(2)).exp(), Some(over))
}
fn site(place: Location) -> Site {
    let land = HERE.ground.column(place.cell);
    let (weed, storm) = storm(place, land.height);
    let here = Site::of(&land, HERE.sea_warm - LAPSE * land.height.max(0.));
    Site {
        grown: Some(land.turf),
        strand: here.strand.max(weed),
        storm,
        ..here
    }
}
/// Shares of the kinds in a wood, by the warmth of the year in °C and by how high it is
/// over the sea, m.
fn kinds(warm: f64, height: f64, group: f64) -> Vec<(&'static Species, f64)> {
    let ramp = |a: f64, b: f64| ((warm - a) / (b - a)).clamp(0., 1.);
    let cold = 1. - ramp(3., 8.);
    let mild = ramp(3., 8.) * (1. - ramp(20., 25.));
    let palms = ramp(19., 23.) * (1. - (height / 25.).clamp(0., 1.));
    vec![
        (&SPRUCE, cold * (1. + group)),
        (
            &PINE,
            0.35 * cold + (0.35 + 0.3 * ramp(14., 20.)) * (1. - 0.8 * group),
        ),
        (&BIRCH, 0.4 * cold + 0.35 * mild * (1. - ramp(14., 18.))),
        (&OAK, (mild + ramp(20., 25.)) * (1. + group)),
        (&HAZEL, 0.35 * mild),
        (&PALM, 0.6 * palms),
    ]
    .into_iter()
    .filter(|k| k.1 > 0.01)
    .collect()
}
/// A crown reaches over ground that has none, so no tree stands on the rim of a wood.
const RIM: f64 = 0.08;
fn holds(place: Location) -> bool {
    let ground = &HERE.ground;
    let here = ground.column(place.cell);
    // None stands on a cliff.
    let [x, z] = place.cell;
    let rise = |cell| (ground.column(cell).height - here.height) / (REACH as f64 * CELL);
    here.crowns >= RIM && feeds(&here) && rise([x + REACH, z]).hypot(rise([x, z + REACH])) <= STEEP
}
fn cover(place: Location) -> Option<Cover> {
    let [x, _, z] = place.relative_to(Location::ZERO);
    if x.hypot(z) < CLEAR {
        return None;
    }
    // A wood changes little within 4.5 m, and `holds` looks at the very place.
    const POST: i128 = 4;
    let wide = POST * NODE;
    let post = place.cell.map(|c| (c + wide / 2).div_euclid(wide) * POST);
    let here = node(post);
    if here.crowns < RIM {
        return None;
    }
    let warm = HERE.sea_warm - LAPSE * here.height.max(0.);
    let at = place.cell.map(|c| c as f64 * CELL);
    let mix = kinds(warm, here.height, hills(at, 120., 81));
    let years = 45. + 25. * hills(at, 160., 82);
    // Light falls in where a tree is missing and where a wood gets thin, and there the young
    // ones come up in clumps.
    let gap = smooth(0.1, 0.6, bumps(at, 19., 83));
    let clump = smooth(0.05, 0.55, bumps(at, 6., 84));
    let thin = 1. - smooth(0.2, 0.75, here.crowns);
    let main = (30. + 420. * here.crowns) * (1. - 0.7 * gap);
    Some(Cover::of([
        // Old ones that were there before the others.
        Layer {
            spread: 0.18,
            even: 0.7,
            dead: 0.08,
            open: 0.5,
            ..Layer::new(mix.clone(), 14. * here.crowns, 2.4 * years)
        },
        Layer {
            spread: 0.22,
            even: 0.45,
            dead: 0.05,
            open: light(main).max(0.7 * thin),
            ..Layer::new(mix.clone(), main, years)
        },
        // Those that were left behind.
        Layer {
            spread: 0.15,
            even: 0.2,
            dead: 0.14,
            ..Layer::new(mix.clone(), 110. * here.crowns * (1. - gap), 0.45 * years)
        },
        Layer {
            spread: 0.35,
            open: 1.,
            ..Layer::new(mix, 700. * clump * thin.max(0.8 * gap), 9.)
        },
    ]))
}
