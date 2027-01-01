//! What grows and lies beside the track of Divide: groves of spruce and pine where the ground
//! is moist and sheltered, dry grass and heather between them, and the stones that frost has
//! broken from the slopes and the creek has washed out.
use super::{
    noise::{bumps, hills, smooth},
    road::{Paint, Spot},
    things::{Strewn, Thing, kinds, strewn},
};
use oxel_ground::divide::{Divide, Lie, Scenario, season};
use oxel_ground::{CELL, Column, Domain, Geology, GroundCell, GroundKind, Location};
use oxel_ground_render::Mark;
use oxel_plants::woods::{Plan, between_cells};
use oxel_plants::{
    Species,
    floor::{CanopySum, Crowns, Season, Site, turf},
    grove::{Cover, Layer, light},
    species::*,
};
use std::sync::LazyLock;

pub static PLAN: Plan = Plan {
    cover: Some(cover),
    holds: Some(holds),
    single: None,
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
        let corner = cell.map(|c| c as f64 * CELL);
        let at = middle(cell);
        let off = beside(at);
        let mut trees = Crowns::default();
        let (mut ground, steepest) = self.0.ground_with_canopy(cell, air_c, |lie| {
            let lie = if self.0.seed() == SEED {
                lie
            } else {
                LAND.lie(cell)
            };
            trees = canopy_from(corner, beside(corner), &lie);
            trees.shade
        });
        let mut land = Column {
            height: ground.layer.height(),
            soil: ground.layer.soil,
            compaction: ground.layer.compaction,
            moisture: ground.layer.moisture,
            asphalt: ground.asphalt,
            ..Column::default()
        };
        (ground.turf, ground.crowns) = grown_with(cell, at, off, &land, &trees);
        apply_ground_with(at, off, &mut land, ground.turf, ground.crowns);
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
    apply_ground_with(at, beside(at), land, turf, shade);
}
fn apply_ground_with(at: [f64; 2], off: f64, land: &mut Column, turf: [f64; 4], shade: f64) {
    if land.asphalt > 0. || over_creek(at, || land.height) <= 0. {
        return;
    }
    let meadow = (turf[0] + turf[1] + turf[2]).clamp(0., 1.);
    land.blend_ground(GroundKind::Meadow, meadow);
    land.blend_ground(GroundKind::ForestFloor, shade);
    let track = 1. - off_track(off);
    land.blend_ground(GroundKind::DirtRoad, track);
}

struct LayerSpec {
    stems: f64,
    years: f64,
    spread: f64,
    dead: f64,
    even: f64,
    open: f64,
}

struct StandSpec {
    mix: [(&'static Species, f64); 2],
    layers: [LayerSpec; 4],
}

fn stand_layers(at: [f64; 2], off: f64, lie: &Lie) -> Option<StandSpec> {
    if off < VERGE - 2. {
        return None;
    }
    let dense = thrives(at, lie);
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
    Some(StandSpec {
        mix,
        layers: [
            LayerSpec {
                stems: 14. * dense,
                years: 170.,
                spread: 0.2,
                dead: 0.12,
                even: 0.7,
                open: 0.6,
            },
            LayerSpec {
                stems: main,
                years: 58. + 16. * hills(at, 90., 92),
                spread: 0.28,
                dead: 0.06,
                even: 0.35,
                open: light(main).max(0.8 * open),
            },
            LayerSpec {
                stems: 90. * dense * (1. - gap),
                years: 28.,
                spread: 0.18,
                dead: 0.15,
                even: 0.1,
                open: 0.,
            },
            LayerSpec {
                stems: (60. + 640. * clump)
                    * smooth(0.01, 0.2, dense)
                    * (0.2 + 0.8 * gap.max(open)),
                years: 11.,
                spread: 0.4,
                dead: 0.,
                even: 0.,
                open: 1.,
            },
        ],
    })
}

fn canopy(cell: [i128; 2]) -> Crowns {
    let corner = cell.map(|c| c as f64 * CELL);
    let off = beside(corner);
    if off < VERGE - 2. {
        return Crowns::default();
    }
    canopy_from(corner, off, &LAND.lie(cell))
}
fn canopy_from(at: [f64; 2], off: f64, lie: &Lie) -> Crowns {
    let Some(stand) = stand_layers(at, off, lie) else {
        return Crowns::default();
    };
    let mut sum = CanopySum::default();
    for layer in stand.layers {
        sum.add_layer(&stand.mix, layer.stems, layer.years, layer.open, layer.dead);
    }
    sum.finish()
}
/// Shares under grass, straw, moss and litter, and under crowns.
fn grown(cell: [i128; 2], land: &Column, crowns: &Crowns) -> ([f64; 4], f64) {
    let at = middle(cell);
    grown_with(cell, at, beside(at), land, crowns)
}
fn grown_with(
    cell: [i128; 2],
    at: [f64; 2],
    off: f64,
    land: &Column,
    crowns: &Crowns,
) -> ([f64; 4], f64) {
    let place = Location::at_cell(cell[0], cell[1]);
    let turf = turf(place, &on_with(at, off, land), crowns, Season::Summer, 0.);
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
    on_with(at, beside(at), land)
}
fn on_with(at: [f64; 2], off: f64, land: &Column) -> Site {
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
    let stand = stand_layers(at, off, &lie)?;
    Some(Cover::of(stand.layers.map(|l| Layer {
        mix: stand.mix.to_vec(),
        stems: l.stems,
        years: l.years,
        spread: l.spread,
        dead: l.dead,
        even: l.even,
        open: l.open,
    })))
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

    const DURATION: f64 = 0.4;

    fn landing(start: Location, [pitch, roll]: [f64; 2], speed: f64, hz: u32) {
        drive(
            start,
            [-0.87, pitch, roll],
            [-14.81, -3.71, 11.37],
            [-3.72, 0.14, -0.3],
            speed,
            hz,
        );
    }

    /// Farthest a broken stem gets from the start, in metres.
    fn drive(
        start: Location,
        [heading, pitch, roll]: [f64; 3],
        velocity: [f64; 3],
        spin: [f64; 3],
        speed: f64,
        hz: u32,
    ) -> f64 {
        use glam::{DQuat, DVec3, EulerRot};
        use oxel_ground::Controls;
        use oxel_plants::woods::Woods;

        let direction = DVec3::from_array(velocity).normalize();
        let controls = Controls {
            throttle: 1.,
            keys: true,
            ..Default::default()
        };
        let mut land = world(SEED);
        land.set_sampling_seed(u64::from(SEED));
        let mut trees = Woods::new(&mut land, &PLAN);
        trees.grow(&mut land);
        land.relocate(start, heading);
        land.correct_pickup(|origin, truck| {
            truck.position = start.relative_to(origin);
            truck.orientation = DQuat::from_euler(EulerRot::YXZ, heading, pitch, roll).to_array();
            truck.angular_velocity = spin;
            truck.velocity = (direction * speed).to_array();
            for w in &mut truck.wheels {
                w.omega = speed / w.mount.tyre.radius;
            }
            truck.sync_wheels();
        });
        let mut landed = false;
        let mut far = 0_f64;
        let dt = 1. / f64::from(hz);
        while land.graph().now().seconds() < DURATION {
            land.step(dt, controls);
            let truck = land.pickup().expect("pickup on the Divide");
            let wheels = truck.wheels.iter().all(|w| {
                [w.normal_load, w.sinkage, w.pressure, w.slip]
                    .into_iter()
                    .chain(w.point)
                    .chain(w.normal)
                    .all(f64::is_finite)
            });
            assert!(
                truck.is_sound() && truck.power.drive.crank.is_finite() && wheels,
                "{speed} m/s at {hz} Hz"
            );
            landed |= truck.wheels.iter().any(|w| w.grounded);
            for piece in trees.forest.moved(&land) {
                let shift = DVec3::from_array(piece.origin.relative_to(start));
                for link in piece.links {
                    let (at, turn) = link.body;
                    assert!(
                        at.is_finite() && turn.is_finite(),
                        "tree at {speed} m/s and {hz} Hz"
                    );
                    if !piece.rooted {
                        far = far.max((shift + at).length());
                    }
                }
            }
        }
        assert!(
            landed && far > 0.,
            "missed the landing or trees at {speed} m/s and {hz} Hz"
        );
        far
    }

    /// A tyre once threw a treetop nearly two kilometres during this
    /// landing. Allow a full flight at twice the pickup speed, as for
    /// an elastic blow against a light, still piece of wood.
    #[test]
    fn the_broken_spruce_stays_near_the_impact() {
        let speed = 18.;
        let far = drive(
            Location::new(-67.42 + 0.06, 8.09 + 0.04, 183.64 + 0.06),
            [-0.85, -0.02 + 0.05, 0.3 - 0.06],
            [-14.79, -4.33, 11.41],
            [-3.69, 0.32, -0.12],
            speed,
            30,
        );
        assert!(far < 2. * speed * DURATION, "wood {far} m from the start");
    }

    /// The pickup drops onto a slope on the Divide. At 18.5 m/s and 30 Hz
    /// a broken stump once sent a non-finite impulse back to the pickup.
    #[test]
    fn the_pickup_lands_among_the_spruces() {
        let start = Location::new(-66.43, 8.33, 182.91);
        for speed in [15., 18.5, 21., 24., 27., 30.] {
            for hz in [20, 30, 40, 60, 120, 240] {
                landing(start, [0.15, 0.18], speed, hz);
            }
        }
    }

    /// With a little less roll, a piece of the stem once spun out of control
    /// before the pickup showed any sign of it.
    #[test]
    fn a_flying_splinter_stays_finite() {
        landing(Location::new(-66.43, 8.36, 182.88), [0.16, 0.12], 30., 60);
    }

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

    #[test]
    fn single_pass_valley_ground_matches_cover_reference() {
        let valley = Valley(*LAND);
        for i in 0..400 {
            let cell = [i * 37 % 901 - 450, i * 53 % 1301 - 650];
            let expected_trees = cover(Location::at_cell(cell[0], cell[1]))
                .map_or(Crowns::default(), |stand| Crowns::of(&stand));
            let corner = cell.map(|c| c as f64 * CELL);
            let at = middle(cell);
            let fast_trees = canopy_from(corner, beside(corner), &LAND.lie(cell));
            assert_eq!(fast_trees, expected_trees, "canopy mismatch at {cell:?}");
            let (fast_cell, fast_steep) = valley.ground(cell, 0.);
            let (mut ref_cell, ref_steep) = LAND.under(expected_trees.shade).ground(cell, 0.);
            let mut land = Column {
                height: ref_cell.layer.height(),
                soil: ref_cell.layer.soil,
                compaction: ref_cell.layer.compaction,
                moisture: ref_cell.layer.moisture,
                asphalt: ref_cell.asphalt,
                ..Column::default()
            };
            (ref_cell.turf, ref_cell.crowns) = grown(cell, &land, &expected_trees);
            apply_ground(at, &mut land, ref_cell.turf, ref_cell.crowns);
            ref_cell.layer.firmness = land.firmness;
            assert_eq!(fast_cell, ref_cell, "ground mismatch at {cell:?}");
            assert_eq!(fast_steep, ref_steep, "steepest mismatch at {cell:?}");
        }
    }

    /// Decorative loose gravel stones remain graded and active along Divide's road shoulders
    /// even after restoring exact legacy generated soil beneath saves.
    #[test]
    fn divide_road_shoulder_strews_graded_stones() {
        use oxel_plants::floor::{Kind, Lay, lay};

        let is_stone = |k: Kind| matches!(k, Kind::StoneA | Kind::StoneB | Kind::StoneC);
        let ask = Lay {
            seed: oxel_plants::woods::SEED,
            site: &PLAN.site,
            stems: &[],
            season: Season::Summer,
            keep: &|k| if is_stone(k) { 1. } else { 0. },
        };
        let mut small = 0usize;
        let mut large = 0usize;
        for tile in [[-1, -2], [0, -2], [0, -1], [0, 0]] {
            for p in lay(tile, &ask) {
                if is_stone(Kind::ALL[usize::from(p.looks[0])]) {
                    if p.looks[2] <= 22 {
                        small += 1;
                    } else if p.looks[2] >= 28 {
                        large += 1;
                    }
                }
            }
        }
        assert!(
            small > large && large > 10,
            "expected graded loose stones on Divide road tiles (small={small}, large={large})"
        );
    }
}
