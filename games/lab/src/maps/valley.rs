//! What grows and lies beside the track of Divide: groves of spruce and pine where the ground
//! is moist and sheltered, dry grass and heather between them, and the stones that frost has
//! broken from the slopes and the creek has washed out.
use super::{
    noise::{bumps, hills, smooth},
    road::{Paint, Spot},
    things::{Strewn, Thing, kinds, strewn},
};
use oxel_divide::{Divide, Lie, Scenario, season};
use oxel_ground::{CELL, Column, Domain, Geology, GroundCell, GroundKind, Location};
use oxel_ground_render::Mark;
use oxel_plants::woods::{Plan, between_cells};
use oxel_plants::{
    Species,
    floor::{Crowns, Season, Site, turf},
    grove::{Cover, Layer, light},
    species::*,
};
use std::sync::LazyLock;

pub static PLAN: Plan = Plan {
    cover,
    holds: Some(holds),
    single: Vec::new,
    ground,
    far: None,
    site,
};
/// Plants and stones stand on the land of this seed. Another one moves the gravel under
/// them by a few centimetres.
pub const SEED: u32 = 42;
static LAND: LazyLock<Divide> = LazyLock::new(|| Divide::new(Scenario::ProvingGround, SEED));

/// Outside the wheel tracks, out to the shoulder.
const EDGE: f64 = 2.5;
fn off_track(distance: f64) -> f64 {
    smooth(1.7, EDGE, distance)
}
/// Metres from the middle of the track to where the ditch beside it ends.
const CLEAR: f64 = 3.6;
/// No tree stands nearer than this to it, so that one sees around the bends.
const VERGE: f64 = 6.5;
/// The wood ends so far from the ford, m.
const WOODS: [f64; 2] = [560., 760.];
/// Around the ford the view is open, m.
const FORD: [f64; 2] = [0., 16.2];

/// The land with what grows on it.
struct Valley(Divide);
impl Geology for Valley {
    fn column(&self, cell: [i128; 2]) -> Column {
        let trees = canopy(cell);
        let mut land = self.0.under(trees.shade).column(cell);
        let (turf, crowns) = grown(cell, &land, &trees);
        (land.turf, land.crowns) = (turf, crowns);
        apply_ground(middle(cell), &mut land, turf, crowns);
        land
    }
    fn temperature(&self) -> f64 {
        self.0.temperature()
    }
    fn spawn(&self) -> Location {
        self.0.spawn()
    }
    fn still_water(&self, tile: [i128; 2]) -> bool {
        self.0.still_water(tile)
    }
    fn ground(&self, cell: [i128; 2], air_c: f64) -> (GroundCell, f64) {
        let trees = canopy(cell);
        let (mut ground, steepest) = self.0.under(trees.shade).ground(cell, air_c);
        let mut land = Column {
            height: ground.layer.height(),
            soil: ground.layer.soil,
            compaction: ground.layer.compaction,
            moisture: ground.layer.moisture,
            asphalt: ground.asphalt,
            ..Column::default()
        };
        (ground.turf, ground.crowns) = grown(cell, &land, &trees);
        apply_ground(middle(cell), &mut land, ground.turf, ground.crowns);
        ground.layer.firmness = land.firmness;
        (ground, steepest)
    }
    fn flood(&self, cell: [i128; 2], ground: GroundCell) -> GroundCell {
        self.0.flood(cell, ground)
    }
}
pub fn world(seed: u32) -> Domain {
    Domain::new_with_pickup(Valley(Divide::new(Scenario::ProvingGround, seed)))
}

/// Assign published ground firmness from vegetation and track cover; submerged
/// creek beds and paved surfaces stay untouched.
fn apply_ground(at: [f64; 2], land: &mut Column, turf: [f64; 4], shade: f64) {
    if land.asphalt > 0. || over_creek(at, || land.height) <= 0. {
        return;
    }
    let meadow = (turf[0] + turf[1] + turf[2]).clamp(0., 1.);
    land.blend_ground(GroundKind::Meadow, meadow);
    land.blend_ground(GroundKind::ForestFloor, shade);
    let track = 1. - off_track(beside(at));
    land.blend_ground(GroundKind::DirtRoad, track);
}

fn canopy(cell: [i128; 2]) -> Crowns {
    cover(Location::at_cell(cell[0], cell[1])).map_or(Crowns::default(), |stand| Crowns::of(&stand))
}
/// Shares under grass, straw, moss and litter, and under crowns.
fn grown(cell: [i128; 2], land: &Column, crowns: &Crowns) -> ([f64; 4], f64) {
    let at = middle(cell);
    let place = Location::at_cell(cell[0], cell[1]);
    let turf = turf(place, &on(at, land), crowns, Season::Summer, 0.);
    (turf, crowns.shade)
}
fn middle(cell: [i128; 2]) -> [f64; 2] {
    cell.map(|c| (c as f64 + 0.5) * CELL)
}
fn metres(at: Location) -> [f64; 2] {
    let [x, _, z] = at.relative_to(Location::ZERO);
    [x, z]
}
fn cell([x, z]: [f64; 2]) -> [i128; 2] {
    Location::new(x, 0., z).cell
}
fn ground(at: Location) -> f64 {
    let high = |at| LAND.ground(cell(at), 0.).0.layer.height();
    between_cells(at, high)
}
fn site(place: Location) -> Site {
    on(metres(place), &LAND.column(place.cell))
}
/// Wheels keep the track bare, and little grows on the banks that a grader cuts.
fn on(at: [f64; 2], land: &Column) -> Site {
    let off = beside(at);
    Site {
        above: over_creek(at, || land.height),
        trodden: 1. - 0.7 * off_track(off) - 0.3 * smooth(EDGE, CLEAR + 1., off),
        ..Site::of(land, season::year(land.height).mean)
    }
}
/// Metres from the middle of the track. Infinite where it has ended.
fn beside([x, z]: [f64; 2]) -> f64 {
    LAND.track_at(z)
        .map_or(f64::INFINITY, |[middle, _]| (x - middle).abs())
}
/// Metres over the water of the ford, where the creek runs past it.
fn over_creek([x, z]: [f64; 2], height: impl FnOnce() -> f64) -> f64 {
    let near = x.abs() < 60. && (z - FORD[1]).abs() < 30.;
    if near {
        height() - LAND.water()
    } else {
        f64::INFINITY
    }
}
/// How well trees do there, from none to 1. They want soil that holds water and shelter from
/// the wind, and find neither on ribs and faces.
fn thrives(at: [f64; 2], lie: &Lie) -> f64 {
    let far = (at[0] - FORD[0]).hypot(at[1] - FORD[1]);
    let chance = 0.9 * hills(at, 95., 91) + 0.25 * lie.wet - 0.16 * lie.position
        + 0.9 * lie.shelter
        - 0.1 * (lie.sun - 1.)
        - 0.08;
    season::biome(lie.elevation).woodland()
        * smooth(0., 0.45, chance)
        * (1. - smooth(0.5, 0.85, lie.slope))
        * smooth(14., 75., far).max(0.12)
        * (1. - smooth(WOODS[0], WOODS[1], far))
}
/// Whether a stem stands clear of the track, of the creek and of bare rock.
fn holds(place: Location) -> bool {
    let at = metres(place);
    let land = LAND.column(place.cell);
    let clear = beside(at) > VERGE && over_creek(at, || land.height) > 0.35;
    clear && land.soil.iter().sum::<f64>() > 0.04
}
fn cover(place: Location) -> Option<Cover> {
    let at = metres(place);
    let off = beside(at);
    if off < VERGE - 2. {
        return None;
    }
    let lie = LAND.lie(place.cell);
    let dense = thrives(at, &lie);
    // Single small trees come up far out in the open.
    if dense < 0.01 {
        return None;
    }
    let open = 1. - smooth(0.2, 0.8, dense);
    let dry = 1. - smooth(0.05, 0.5, lie.wet);
    let mix: [(&'static Species, f64); 2] = [(&SPRUCE, 1.), (&PINE, 0.1 + 0.9 * dry * open)];
    let gap = smooth(0.1, 0.6, bumps(at, 18., 93));
    let clump = smooth(0., 0.5, bumps(at, 7., 94));
    let main = 300. * dense * dense * (1. - 0.75 * gap);
    let layer = |stems, years, open| Layer {
        open,
        ..Layer::new(mix.to_vec(), stems, years)
    };
    Some(Cover::of([
        Layer {
            spread: 0.2,
            even: 0.7,
            dead: 0.12,
            ..layer(14. * dense, 170., 0.6)
        },
        Layer {
            spread: 0.28,
            even: 0.35,
            dead: 0.06,
            ..layer(
                main,
                58. + 16. * hills(at, 90., 92),
                light(main).max(0.8 * open),
            )
        },
        Layer {
            spread: 0.18,
            even: 0.1,
            dead: 0.15,
            ..layer(90. * dense * (1. - gap), 28., 0.)
        },
        Layer {
            spread: 0.4,
            even: 0.,
            ..layer(
                (60. + 640. * clump) * smooth(0.01, 0.2, dense) * (0.2 + 0.8 * gap.max(open)),
                11.,
                1.,
            )
        },
    ]))
}

/// Blocks that rolled down to the track, as Z along it, side, how far beyond the ditch and
/// how wide they are, m. Chance puts few of this size where somebody comes by.
const ROLLED: [[f64; 4]; 7] = [
    [4.5, 1., 1.6, 1.7],
    [-11.5, -1., 1.1, 1.3],
    [-27., 1., 1.4, 2.4],
    [34., -1., 1.2, 2.1],
    [47., 1., 1.8, 3.2],
    [-58., -1., 1.5, 2.8],
    [83., -1., 1.3, 2.2],
];

/// The lane that leads up to the ramp of Divide. Its other places have no road.
pub fn to_the_ramp(site: &super::Site) -> Vec<Mark> {
    let mut paint = Paint::default();
    if site.scenario == Scenario::Rollover {
        for side in [-2.2, 2.2] {
            paint.line(|z| [side, z], [-24., 0.5], [1., 0.], 0.7);
        }
        paint.stop([[-2.1, 0.3], [2.1, 0.3]], 0.75);
        paint.arrow(Spot::new([0., -3.2], 0.), 0.7);
        paint.patch(Spot::new([1.9, -14.], 0.05), [1.9, 3.4], 0.8);
    }
    paint.done()
}

pub fn things() -> Vec<Thing> {
    let large = [&kinds::BOULDER_A, &kinds::BOULDER_B, &kinds::BOULDER_C];
    let mut all = vec![];
    for (k, [z, side, out, wide]) in ROLLED.into_iter().enumerate() {
        let Some([middle, _]) = LAND.track_at(z) else {
            continue;
        };
        let x = middle + side * (CLEAR + out + 0.5 * wide);
        // The block, and what broke off it.
        for (n, (share, [a, b])) in [(1., [0., 0.]), (0.38, [0.75, 0.55]), (0.2, [0.5, -0.7])]
            .into_iter()
            .enumerate()
        {
            let kind = large[(k + n) % large.len()];
            let scale = share * wide / (2. * kind.body().wide);
            all.push(
                Thing::new(
                    kind,
                    [x + side * a * wide, z + b * wide],
                    2.1 * (k + n) as f64,
                )
                .scaled(scale)
                .sunk(0.28 * kind.body().high * scale),
            );
        }
    }
    let wide = |t: &Thing| t.kind.body().wide * t.scale;
    let rocks = strewn(kinds::ROCKS, 19, [[-190., -210.], [190., 240.]], |at| {
        let free = all
            .iter()
            .all(|t: &Thing| (at[0] - t.at[0]).hypot(at[1] - t.at[1]) > wide(t) + 0.6);
        if free { rocky(at) } else { None }
    });
    let clear = |rock: &Thing| beside(rock.at) > CLEAR + wide(rock);
    all.extend(rocks.into_iter().filter(clear));
    all
}

/// How many stones lie around a place, and how large they get. Frost breaks them from the
/// faces, they gather below, and the creek has washed the fines from between them.
fn rocky(at: [f64; 2]) -> Option<Strewn> {
    let off = beside(at);
    if off < CLEAR {
        return None;
    }
    let lie = LAND.lie(cell(at));
    let steep = smooth(0.18, 0.5, lie.slope);
    let rib = smooth(0.3, 1.5, lie.position);
    let field = smooth(0., 0.5, hills(at, 60., 95));
    let creek = over_creek(at, || LAND.column(cell(at)).height);
    let wash = if creek.is_finite() {
        // Nothing lies in the way through the ford.
        smooth(-0.5, 0., creek) * (1. - smooth(0.3, 1.1, creek)) * smooth(4., 8., off)
    } else {
        0.
    };
    let stones = 0.7 + 3. * steep + 1.5 * rib + 2.6 * field + 8. * wash;
    Some(Strewn {
        stones,
        largest: 1. + 1.8 * steep.max(field) - 0.5 * wash,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The track is what one drives on, at its full width and through the ford.
    #[test]
    fn nothing_grows_or_lies_on_the_track() {
        let stones = things();
        assert!(stones.len() > 500, "{} stones", stones.len());
        for stone in &stones {
            let wide = stone.kind.body().wide * stone.scale;
            assert!(beside(stone.at) > CLEAR + wide - 1e-9, "{:?}", stone.at);
        }
        let grove = oxel_plants::grove::Grove::new(11, cover).where_it_holds(holds);
        let tiles = (-8..8).flat_map(|x| (-8..8).map(move |z| [x, z]));
        let stems: Vec<_> = tiles.flat_map(|t| grove.stand(t)).collect();
        println!("{} stones, {} trees", stones.len(), stems.len());
        assert!(stems.len() > 1500, "{} trees", stems.len());
        for stem in &stems {
            let at = metres(stem.at);
            assert!(beside(at) > VERGE, "{at:?}");
            assert!(
                LAND.column(stem.at.cell)
                    .water_level
                    .is_none_or(|l| { l < LAND.column(stem.at.cell).height })
            );
        }
    }
    /// Plants change the firmness and the snow beneath them.
    #[test]
    fn the_valley_is_the_land_of_divide() {
        let valley = Valley(*LAND);
        let mut green = 0;
        let mut shaded = 0;
        for i in 0..4000 {
            let cell = [i * 37 % 901 - 450, i * 53 % 1301 - 650];
            let land = valley.column(cell);
            let plain = LAND.under(land.crowns).column(cell);
            if land.crowns > 0. && land.snow_depth != LAND.column(cell).snow_depth {
                shaded += 1;
                let actual = valley.ground(cell, 0.).0.env;
                assert_eq!(land.snow_depth, actual.snow_depth);
            }
            green += usize::from(land.turf.iter().sum::<f64>() > 0.3);
            let bare = Column {
                turf: plain.turf,
                crowns: plain.crowns,
                firmness: plain.firmness,
                ..land
            };
            assert_eq!(bare, plain);
        }
        assert!(green > 1000, "{green} of 4000 places are grown over");
        assert!(shaded > 0, "no canopy affected the snow");
    }

    #[test]
    fn the_survey_and_the_live_sun_agree_on_north() {
        use oxel_ground::sky::planet::EARTH;
        let map = super::super::MAPS
            .iter()
            .find(|map| map.key == "divide")
            .expect("Divide");
        assert!(map.sun.elevation > 0. && (0.0..180.).contains(&map.sun.azimuth));
        let site = map.climate.site();
        let season = EARTH.season(map.climate.day * EARTH.day);
        let noon = site.axes(EARTH.stands(site.latitude, season, 0.5).at);
        assert!(noon[2] < 0., "the sun must be south of the ford at noon");
    }
}
