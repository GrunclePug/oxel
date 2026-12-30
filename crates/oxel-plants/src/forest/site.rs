//! The ground of a [`Domain`](oxel_ground::Domain) as a tree meets it. Nobody else in
//! this crate asks the ground for anything.
use crate::{
    LAW, Roots,
    around::{Bed, Flow},
    math::*,
    moving::SLIDES,
    soil::Ground,
    species::Tree,
};
use oxel_ground::{CELL, Land, Location, TerrainSample};
use oxel_soil::{Plate, grading::surface};
use std::{cell::RefCell, collections::BTreeMap};

/// Water that is shallower than this wets the ground and carries nothing, m.
pub const FILM: f64 = 0.01;

/// Elevation of the soil below any snow.
pub fn soil(s: &TerrainSample) -> f64 {
    s.height - s.snow
}
/// Soil in which a tree grew.
pub fn home(land: &Land, at: Location, gravity: f64) -> Ground {
    let now = land.virgin_soil(at);
    let rootable = now.layer.depth().max(0.05);
    Ground {
        now,
        rootable,
        gone: 0.,
        gravity,
    }
    .damp()
}
/// What is there now. The depths count from where the surface was.
pub fn now(land: &Land, at: Location, gravity: f64) -> Ground {
    let gone = soil(&land.virgin(at)) - soil(&land.glance(at));
    let now = land.soil_at(at);
    let rootable = (now.layer.depth() + gone).max(0.05);
    Ground {
        now,
        rootable,
        gone,
        gravity,
    }
    .damp()
}
/// Roots of a tree that stands at a place, in the soil that is there now.
pub fn roots(land: &Land, tree: &Tree, at: Location, gravity: f64, grip: f64) -> Roots {
    // Many roots leave through one patch of ground.
    const PATCH: f64 = 2. * CELL;
    let known = RefCell::new(BTreeMap::new());
    let here = |p: DVec3| {
        let key = [p.x, p.z].map(|v| (v / PATCH).round() as i32);
        let mut known = known.borrow_mut();
        *known.entry(key).or_insert_with(|| {
            let [x, z] = key.map(|k| f64::from(k) * PATCH);
            now(land, at.translated([x, 0., z]), gravity).strata()
        })
    };
    let law = crate::roots::Law {
        section: LAW.section * grip.max(1e-6),
        ..LAW
    };
    Roots::grow(tree, &home(land, at, gravity), here, &law)
}

/// The bed below a point, and the water that stands there.
pub fn bed(s: &TerrainSample, p: DVec3) -> (Bed, Option<Flow>) {
    let bed = Bed {
        at: dvec3(p.x, s.height, p.z),
        normal: DVec3::from_array(s.normal),
        grip: SLIDES,
        rut: s.rut.max(0.),
        rough: (0.5 * surface(s.soil).d50).max(0.01),
        // A trunk packs fresh snow to firn before it carries, 500 kg/m³.
        soft: Plate::through(1e5, (s.snow * (1. - s.snow_density / 500.)).max(0.001)),
    };
    let [x, z] = s.flow;
    let flow = Flow {
        level: s.height + s.water,
        speed: dvec3(x, 0., z),
    };
    (bed, (s.water > FILM).then_some(flow))
}
/// What the ground below snow, or without it, gives way under a trunk at `p`.
pub fn soften(bed: &mut Bed, ground: &dyn oxel_systems::ground::Ground, p: DVec3) {
    let end = ground.sample(p.x, p.z).soil_depth + bed.rut;
    let sinks = |pressure| {
        ground
            .strength(p.x, p.z, pressure, 0.3)
            .map_or(0., |s| s.sinkage)
    };
    if let Some(soil) =
        Plate::of(1e5, end, sinks).filter(|soil| soil.depth(1e5) > bed.soft.depth(1e5))
    {
        bed.soft = soil;
    }
}
