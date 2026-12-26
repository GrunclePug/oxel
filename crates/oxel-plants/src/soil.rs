//! What a root meets at a depth. The strength is the one that `oxel-soil` gives
//! to everybody; here its depths count from the surface on which the tree grew.
use crate::math::*;
pub use oxel_soil::Soil;
use oxel_soil::{Layer, Plate, Profile, Strata, pores};

/// The soil below one place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ground {
    /// As it is now, with depths from the present surface.
    pub now: Profile,
    /// Deepest place where roots can live: rock, a pan or the soil's end. This
    /// and all depths below count from the surface on which the tree grew.
    pub rootable: f64,
    /// Soil that a flood or a shovel took from the top since. Negative where
    /// more came to lie on it.
    pub gone: f64,
    /// How strongly the place pulls down, m/s².
    pub gravity: f64,
}

impl Ground {
    pub fn new(parts: [f64; 4], rootable: f64, moisture: f64) -> Self {
        let mut layer = Layer {
            soil: parts,
            moisture,
            compaction: 0.3,
            ..Default::default()
        };
        // Packed soil lies less deep than the same soil when it is loose.
        let loose = layer.depth();
        // On bare rock there is none to spread.
        let per = if loose > 0. { rootable / loose } else { 0. };
        layer.soil = parts.map(|s| s * per);
        Self {
            now: Profile::new(layer),
            rootable,
            gone: 0.,
            gravity: STANDARD_GRAVITY,
        }
    }
    /// The same soil where something else pulls at it, m/s².
    pub fn under(mut self, gravity: f64) -> Self {
        self.gravity = gravity;
        self
    }
    pub fn wet_below(mut self, table: f64) -> Self {
        self.now.table = table - self.gone;
        self.damp()
    }
    /// Water has had years to rise from the ground water to the roots. Soil that
    /// is drier than that would hold them by a suction that is not there.
    pub fn damp(mut self) -> Self {
        let now = &mut self.now;
        if now.table > 0. && now.table.is_finite() {
            now.damp = now
                .damp
                .max(pores::rises(now.layer.fractions(), 0.5 * now.table));
        }
        self
    }
    pub fn frozen(mut self, depth: f64, celsius: f64) -> Self {
        self.now.frost = [depth - self.gone, celsius];
        self
    }
    /// The same soil after a flood or a spade took its top.
    pub fn without(mut self, gone: f64) -> Self {
        let more = gone - self.gone;
        let left = (self.rootable - gone).max(0.) / (self.rootable - self.gone);
        let now = &mut self.now;
        now.layer.soil = now.layer.soil.map(|s| s * left);
        now.table -= more;
        now.frost[0] -= more;
        now.wetted[0] -= more;
        self.gone = gone;
        self
    }
    /// Depth of the ground water, negative where water stands on the ground.
    pub fn table(&self) -> f64 {
        self.now.table + self.gone
    }
    /// Thickness of the frost that is still there.
    pub fn frost(&self) -> f64 {
        self.now.frost[0].max(0.)
    }
    /// Its strength at a depth.
    pub fn at(&self, depth: f64) -> Soil {
        self.strata().at(depth)
    }
    /// The same with the part worked out that all depths share.
    pub fn strata(&self) -> Below {
        Below {
            strata: self.now.strata(),
            ground: *self,
        }
    }
    /// How it gives way under a plate of this width.
    ///
    /// The crate gives any flooded soil the plate test of a clay, so flooded
    /// sand would carry four times dry sand. Here grains keep their own test
    /// and lose the weight that the water carries. Only mud softens with water.
    pub fn bearing(&self, width: f64) -> Plate {
        let layer = self.now.layer;
        let mud = layer.fractions()[3];
        let soaked = self.table() < self.rootable;
        let [gravel, sand, dirt, clay] = layer.soil.map(|s| s * 20.);
        let sinks = |soil: [f64; 4], moisture: f64, pressure: f64| {
            let deep = Layer {
                soil,
                moisture,
                ..layer
            };
            deep.strength(deep.axial_pressure(pressure), width).sinkage
        };
        let light = if soaked {
            let under = self.at(self.table().max(self.gone) + width);
            (under.density / (under.density - WATER)).powf(1. / 0.7)
        } else {
            1.
        };
        let wet = if soaked { 1. } else { layer.moisture };
        let all = |pressure| {
            (1. - mud) * light * sinks([gravel, sand, dirt, 0.], 0., pressure)
                + mud * sinks([0., 0., 0., clay], wet, pressure)
        };
        Plate::of(1e5, 20. * layer.depth(), all).unwrap_or(Plate::through(1e5, 1e-3))
    }
}

/// A [`Ground`] that is quick to ask at many depths.
#[derive(Clone, Copy, Debug)]
pub struct Below {
    strata: Strata,
    pub ground: Ground,
}
impl Below {
    /// Roots stay above the rock, so below the soil this is still its last bit.
    pub fn at(&self, depth: f64) -> Soil {
        let deep = depth - self.ground.gone;
        let last = self.strata.depth() * (1. - 1e-9);
        if deep <= 0. || last <= 0. {
            return Soil::default();
        }
        let soil = self.strata.at(deep.min(last));
        // Its own weight presses the grains together. What holds clay and damp sand does not
        // come from a weight.
        Soil {
            stress: soil.stress * self.ground.gravity / STANDARD_GRAVITY,
            ..soil
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Beach sand stands while it is damp and not once it is dry or soaked.
    #[test]
    fn only_clay_holds_together_under_water() {
        let holds = |soil, moisture, table| {
            Ground::new(soil, 1., moisture)
                .wet_below(table)
                .at(0.3)
                .cohesion
        };
        let [sand, dirt, mud] = [[0., 1., 0., 0.], [0., 0., 1., 0.], [0., 0., 0., 1.]];
        assert_eq!(holds(sand, 1., 0.), 0.);
        assert_eq!(holds(dirt, 1., 0.), 0.);
        assert!(holds(sand, 0.2, f64::INFINITY) > 100.);
        assert!(holds(dirt, 0.3, f64::INFINITY) > 2e3);
        assert!((1.5e3..3e3).contains(&holds(mud, 1., 0.)));
    }

    /// The game stopped when a tree beside the lake had grown on rock.
    #[test]
    fn bare_rock_holds_nothing() {
        let rock = Ground::new([0.; 4], 1., 0.3);
        let all = rock.strata();
        assert_eq!(all.strata.depth(), 0.);
        let tree = crate::Tree::new(&crate::species::PINE, 0.2, 14.);
        let least = crate::strength::stands(&tree, &rock).force;
        assert!(least.is_finite() && least >= 0., "{least}");
    }

    #[test]
    fn water_carries_part_of_the_weight_and_a_spade_takes_some() {
        let g = Ground::new([0., 1., 0., 0.], 2., 0.2);
        let dry = g.at(1.).stress;
        let half = g.wet_below(0.5).at(1.).stress;
        let soaked = g.wet_below(0.).at(1.).stress;
        assert!(soaked < half && half < dry);
        assert!((0.5..0.75).contains(&(soaked / dry)), "{}", soaked / dry);
        assert!((g.without(0.5).at(1.).stress / dry - 0.5).abs() < 1e-9);
        assert_eq!(g.without(0.5).at(0.4), Soil::default());
        // Water that stands on the ground presses on the water in the pores,
        // and not on the grains.
        let lake = g.wet_below(-3.).at(1.).stress;
        assert!((lake / soaked - 1.).abs() < 1e-9);
    }
}
