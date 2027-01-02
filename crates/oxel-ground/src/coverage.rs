//! Project snow in horizontal area. Keep both the support fraction and
//! the mean optical response. Taking opacity after averaging water mass
//! would turn small, deep drifts into continuous bright sheets.
#[cfg(test)]
use crate::divide::Scenario;
#[cfg(test)]
use crate::{Location, archive::Archive, atlas::Atlas, view::Look};
use oxel_soil::snow::opacity;

#[inline]
pub(crate) fn point(swe: f64) -> [f32; 2] {
    if swe > 0. && swe.is_finite() {
        [1., opacity(swe) as f32]
    } else {
        [0.; 2]
    }
}

// The independent snow oracle below must exercise the actual joint
// optical projector. Its snow result depends only on the supplied
// central SWE and the surrounding fine columns.
#[cfg(test)]
impl Atlas {
    fn cover(&self, p: Location, level: usize, swe: f64) -> [f32; 2] {
        Look {
            originals: None,
            map: self,
            weather: self.weather.as_ref(),
        }
        .project(p, level, [swe, 0.], Default::default())
        .snow
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::site::Site;

    #[test]
    fn a_positive_fine_ice_footprint_survives_a_rounded_zero_mean() {
        let mut atlas = Atlas::new(Site::divide(Scenario::ProvingGround, 42));
        let t = atlas.ensure([0, 0], 0);
        let ice = f64::from_bits(1);
        let patch = &mut atlas.patches[t];
        patch.data[0].env.snow_swe = ice;
        patch.data[0].env.snow_depth = ice / 0.15;
        patch.touch(3);
        patch.adapt(2);
        assert_eq!(patch.data[0].env.snow_swe, 0.);
        assert_eq!(patch.fine(0).env.snow_swe, ice);
        for archived in [false, true] {
            if archived {
                let entry = Archive::encode(&mut atlas.patches[t], &atlas.site, 4, 0.).unwrap();
                atlas.patches.remove(t);
                atlas.ids.remove(&[0, 0]);
                atlas.dormant.insert([0, 0], entry);
            }
            assert_eq!(atlas.full([0, 0]).env.snow_swe, ice);
            for (level, offset) in [(1, 1), (3, 3)] {
                let p = Location::at_cell(offset, offset);
                let cov = atlas.cover(p, level, 0.);
                // The corner has quarter weight over four unit cells
                // at L1, and one of sixteen equal-area strata at L3.
                assert_eq!(cov, [1. / 16., 0.], "archive={archived} level={level}");
            }
        }
    }
}
