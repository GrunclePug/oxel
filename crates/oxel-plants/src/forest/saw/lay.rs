//! Size up the standing tree and its surroundings once. The bearing then belongs to the stem.
use super::{STUMP, Sawing, Survey};
use crate::{
    forest::{Forest, Which, site, woods},
    grove::Stem,
    math::*,
};
use oxel_ground::{Domain, Location};

/// The walker's work site and a way to leave it.
pub struct Lay {
    pub stem: Stem,
    pub work: Sawing,
    pub escape: DVec3,
}

impl Survey {
    /// Stump height along the stem, with room for the hand on the throttle uphill of the bark.
    pub fn stump(stem: &Stem, rise: impl Fn(DVec3) -> f64) -> f64 {
        let radius = 0.5 * stem.tree.diameter(STUMP);
        let mut high = 0f64;
        for i in 0..16 {
            let spoke = DQuat::from_rotation_y(f64::from(i) * PI / 8.) * DVec3::Z;
            for r in [radius, radius + 0.16] {
                high = high.max(rise(r * spoke));
            }
        }
        (STUMP + high) / (stem.turn() * DVec3::Y).y
    }
}

impl Forest {
    pub fn lay(&self, world: &Domain, which: Which, wanted: DVec3) -> Option<Lay> {
        let woods = self.see(world);
        let mut stem = if let Some(slot) = woods.slot(which) {
            let p = woods.pieces.get(slot)?;
            if !p.body.is_rooted() || p.body.span()[1] < 0.8 || p.body.lean() > 0.3 {
                return None;
            }
            let at = p.origin.translated(p.body.at.to_array());
            Stem { at, ..p.grew() }
        } else {
            let Which::Stem(name) = which else {
                return None;
            };
            let mut stems = woods.standing(name.tile).into_iter();
            stems.find(|s| s.name == name)?
        };
        stem.at.local[1] = site::soil(&world.sample(stem.at));
        let reach = stem.tree.height;
        let radius = 0.5 * stem.tree.diameter(STUMP);
        if radius < 0.02 || reach <= STUMP || radius > super::BAR {
            return None;
        }
        let mut neighbours = Vec::new();
        let mut offer = |at: Location, r: f64| {
            let offset = DVec3::from_array(at.relative_to(stem.at)).with_y(0.);
            if offset.length() <= reach + r + radius {
                neighbours.push((offset, r));
            }
        };
        for tile in woods::tiles(stem.at, reach + 1.) {
            for other in woods.standing(tile) {
                if other.name != stem.name && other.tree.dbh > 0.04 {
                    offer(other.at, 0.5 * other.tree.dbh);
                }
            }
        }
        for (_, p) in woods.pieces.iter().filter(|(_, p)| p.name != stem.name) {
            for joint in p.body.joints() {
                offer(p.origin.translated(joint.to_array()), 0.5 * p.body.tree.dbh);
            }
        }
        drop(woods);
        let clear = |way: DVec3, length: f64, width: f64| {
            let off = |p: DVec3| (p - way * p.dot(way).clamp(0., length)).length();
            neighbours.iter().all(|&(p, r)| off(p) > width + r)
        };
        let sample = |p: DVec3| world.sample(stem.at.translated(p.to_array()));
        let escape = |way: DVec3| {
            let across = way.cross(DVec3::Y);
            let free = |&out: &DVec3| {
                let mut way = (1..=4).map(|m| sample(f64::from(m) * out));
                clear(out, 4., 0.42) && way.all(|s| s.water < 0.3 && s.normal[1] > 0.8)
            };
            let mut ways = [1., -1.]
                .into_iter()
                .map(|s| (s * across - way).normalize());
            ways.find(free)
        };
        let work = if let Some(held) = self.sawing(world, which) {
            held.work
        } else {
            let height = Survey::stump(&stem, |p| site::soil(&sample(p)) - stem.at.local[1]);
            let wind = DVec3::from_array(world.wind_at(stem.at, stem.tree.height));
            let graph = world.graph();
            let gravity = graph.look(&self.ports.gravity).down(stem.at, graph.now());
            let survey = Survey::new(&stem, height, wind, gravity);
            let way = survey.direction(wanted, |way| {
                clear(way, reach, radius)
                    && escape(way).is_some()
                    && survey.lay(&stem, way).reach_with_bar(2)
            })?;
            survey.lay(&stem, way)
        };
        let escape = escape(work.way)?;
        Some(Lay { stem, work, escape })
    }
}
