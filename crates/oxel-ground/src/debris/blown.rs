//! What a jet of gas tears off the ground, on its way into the air, and how a
//! heavy cloud of it comes down again.
use super::{haze::Puff, *};
use oxel_soil::{BULK_DENSITY, throw_of_dice};
use oxel_systems::math::{Vec3, norm};
use oxel_vehicle::Cargo;

/// Grains that a jet picks up one by one, medium sand, m.
pub(crate) const GRAIN_M: f64 = 3e-4;
/// What leaves together goes at speeds that differ by this share of the speed
/// upwards, by assumption.
const APART: f64 = 0.4;
/// kg that one cell gets at most from one cloud as long as more cells are there,
/// 2 kg/m² of soil and 0.5 of snow.
const HEAP: f64 = 2. * crate::CELL * crate::CELL;
const SNOW_HEAP: f64 = 0.25 * HEAP;

/// Where something leaves the ground.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Launch {
    /// Without a height of its own.
    pub anchor: Location,
    /// m from there, with the elevation.
    pub at: Vec3,
    pub velocity: Vec3,
    /// m of the patch that it comes from along x and z.
    pub sides: [f64; 2],
}
impl Launch {
    fn patch(&self) -> [Vec3; 2] {
        [[self.sides[0], 0., 0.], [0., 0., self.sides[1]]]
    }
    fn scatter(&self) -> f64 {
        APART * self.velocity[1].abs()
    }
    fn puff(&self) -> Puff {
        // As wide as an even patch of these sides.
        let sigma = 0.1 + 0.29 * self.sides[0].max(self.sides[1]);
        let at = add(self.at, [0., 0.8 * sigma, 0.]);
        Puff {
            sigma,
            // The gas runs along the ground as a sheet, see `HazeParams::sheet`. It does not
            // roll as the air behind a body does.
            stir: 0.,
            ..Puff::new(self.anchor, at, self.velocity, 0)
        }
    }
}

impl Debris {
    /// Grains and stones, by loose volume in m³.
    pub(crate) fn blow_soil(
        &mut self,
        from: Launch,
        volumes: [f64; 4],
        travel: Vec3,
        moisture: f64,
    ) {
        let [strip, arc] = from.patch();
        let lump = |volumes| {
            let mut g = Grain::new(from.at, from.velocity, volumes);
            (g.travel, g.moisture) = (travel, moisture);
            g
        };
        let [stones, sand, dirt, mud] = volumes;
        if stones > 0. {
            let tread = TreadRelease {
                extent: from.sides,
                axle: [0., 0., 1.],
                tangent: [1., 0., 0.],
                ..Default::default()
            };
            let area = from.sides[0] * from.sides[1];
            self.blast(
                from.anchor,
                lump([stones, 0., 0., 0.]),
                tread,
                area,
                0.5 * APART,
            );
        }
        let mut grains = lump([0., sand, dirt, mud]);
        if grains.volume() > 0. {
            grains.crumble(GRAIN_M, grains.mass() / grains.volume());
            self.throw(from.anchor, grains.over(strip, arc, from.scatter()));
        }
    }
    /// Dust, by loose volume in m³ of the ground that it leaves.
    pub(crate) fn blow_dust(&mut self, from: Launch, minerals: [f64; 4]) {
        let all: f64 = DUST.iter().map(|d| d.1).sum();
        for (diameter, share) in DUST {
            let id = self.number();
            let puff = Puff {
                id,
                diameter,
                minerals: minerals.map(|v| v * share / all),
                ..from.puff()
            };
            self.haze.add(puff, self.emission_offset);
        }
    }
    /// Dry snow leaves as grains that hang in the air, wet snow as crumbs.
    pub(crate) fn blow_snow(&mut self, from: Launch, snow: Cargo) {
        let kg = snow::kind(&snow).dry_with(&self.soil.snow_loft) * snow.snow_kg;
        if kg > 0. {
            self.powder(from.puff(), kg, snow.snow_temperature);
        }
        let rest = Cargo {
            snow_kg: snow.snow_kg - kg,
            point: from.at,
            velocity: from.velocity,
            source_extent: from.sides,
            source_axle: [0., 0., 1.],
            source_tangent: [1., 0., 0.],
            ..snow
        };
        if rest.snow_kg > 1e-9 * snow.snow_kg {
            let (id, birth) = (self.number(), self.emission_offset);
            let crumbs = Flakes::crumbs(
                from.anchor,
                rest,
                id,
                birth,
                from.scatter(),
                &self.soil.snow_loft,
            );
            self.flakes.push(crumbs);
        }
    }
    /// Drops of one size in m, with what the water carried.
    pub(crate) fn blow_water(&mut self, from: Launch, water: Spray, diameter: f64) {
        let [strip, arc] = from.patch();
        let drops = Spray {
            position: from.at,
            velocity: from.velocity,
            diameter,
            spray_strip: strip,
            spray_arc: arc,
            scatter_mps: from.scatter(),
            ..water
        };
        self.splash(from.anchor, drops);
    }
}

/// Where the parts of a cloud of `kg` come down, in m from its middle. One that
/// is no wider than two cells lands in one place.
fn places(
    kg: f64,
    heap: f64,
    strip: Vec3,
    arc: Vec3,
    scatter: f64,
    key: u32,
) -> impl ExactSizeIterator<Item = Vec3> {
    let wide = norm(strip) * norm(arc) > 2. * crate::CELL * crate::CELL;
    let parts = if wide {
        (kg / heap).ceil().clamp(1., 64.) as u32
    } else {
        1
    };
    (0..parts).map(move |k| {
        if parts == 1 {
            return [0.; 3];
        }
        let dice = |j: u32| throw_of_dice(key, 4 * k + j);
        let own = scale([dice(2), 0., dice(3)], 3f64.sqrt() * scatter);
        let sides = add(scale(strip, 0.5 * dice(0)), scale(arc, 0.5 * dice(1)));
        let [x, _, z] = add(sides, own);
        [x, 0., z]
    })
}

/// Lay a population on the ground that it covers.
pub(super) fn strew(grain: &mut Grain, previous: Vec3, origin: Location, map: &mut Atlas) {
    let key = grain.position.iter().fold(0u32, |k, v| {
        let bits = v.to_bits();
        (k ^ bits as u32 ^ (bits >> 32) as u32).wrapping_mul(0x9e37_79b9)
    });
    let (strip, arc) = (grain.source_strip_m(), grain.source_arc_m());
    let arc = add(arc, scale(grain.spread_m(), 12f64.sqrt()));
    let parts = places(grain.mass(), HEAP, strip, arc, grain.scatter_m(), key);
    let count = parts.len();
    if count == 1 {
        return lay(grain, previous, origin, map);
    }
    for off in parts {
        let mut part = *grain;
        part.volumes = grain.volumes.map(|v| v / count as f64);
        part.position = add(part.position, off);
        part.travel = add(part.travel, off);
        lay(&mut part, add(previous, off), origin, map);
    }
}

/// Lay snow that landed at a place, by its way since the start.
pub(super) fn drift(
    snow: &Cargo,
    [strip, arc]: [Vec3; 2],
    scatter: f64,
    key: u32,
    at: Location,
    start: Location,
    map: &mut Atlas,
) {
    let parts = places(snow.snow_kg, SNOW_HEAP, strip, arc, scatter, key);
    let part = Cargo {
        snow_kg: snow.snow_kg / parts.len() as f64,
        ..*snow
    };
    for off in parts {
        let (t, i) = receiver(map, at.translated(off));
        let tile = &mut map.patches[t];
        let offset = tile.point(i).relative_to(start.translated(off));
        let area = tile.area();
        let travel = [offset[0], offset[2]];
        crate::cargo::deposit_snow(&mut tile.data[i], &part, area, travel, map.now, &map.soil);
        map.replan |= !tile.snow_active;
        tile.disturb_snow(i);
        tile.strew(map.serial, i);
        tile.awake = 1.;
    }
}

/// kg/m³ of loose ground in the order of [`BULK_DENSITY`], and the share of each
/// that is fine enough to hang in the air once it is dry: `water` is kg per kg.
pub(crate) fn fines(water: f64) -> [f64; 4] {
    // As behind a wheel, see `dust_kg_per_m`.
    let dry = 1. / (1. + (water.max(0.) / 0.019).powf(2.5));
    roost::SILT.map(|s| s * dry)
}
pub(crate) const LOOSE: [f64; 4] = BULK_DENSITY;
