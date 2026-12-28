//! Leave the long waves, current, shores and contact water with the flow.
//! Split off travelling short waves while the coarse grid still sees them.
use crate::{
    WaterDetail,
    atlas::{Atlas, tile},
};
use oxel_sea::swell::{
    Swell, Waves,
    transfer::{Handoff, Sample},
};
use std::collections::BTreeMap;

pub(super) fn relay(map: &mut Atlas, swell: &mut Swell, gravity: &dyn Fn(crate::Location) -> f64) {
    if map.water.detail != WaterDetail::Surf || !swell.open() {
        return;
    }
    let mut gifts = Handoff::default();
    let mut changes = BTreeMap::<(usize, usize), [f64; 3]>::new();
    for t in &map.patches {
        if !t.active || !t.wet || !t.runs || t.level == 0 || t.split.is_some() {
            continue;
        }
        let dx = t.spacing();
        // Adjacent six-point stencils keep reading the same neighbours.
        // The widest cells have two to a side, so the stencil can reach
        // two tiles either way. Longer trains can still look further.
        let neighbours = [const { [const { std::cell::OnceCell::new() }; 5] }; 2];
        for (i, c) in t.data.iter().enumerate() {
            if c.env.water.depth < 2. * dx {
                continue;
            }
            let at = t.point(i);
            let g = gravity(at);
            for axis in 0..2 {
                gifts.visit(at, t.level, axis, g, |j| {
                    let mut pos = at.cell;
                    pos[axis] += i128::from(j) << t.level;
                    let key = tile(pos);
                    let find = || {
                        let other = &map.patches[*map.ids.get(&key)?];
                        (other.active && other.level == t.level && other.split.is_none())
                            .then_some(other)
                    };
                    let offset = (key[axis] - t.key[axis] + 2) as usize;
                    let other = if offset == 2 {
                        t
                    } else if let Some(slot) = neighbours[axis].get(offset) {
                        (*slot.get_or_init(find))?
                    } else {
                        find()?
                    };
                    let n = other.index(pos);
                    let e = &other.data[n].env;
                    let w = &e.water;
                    (e.displacement == 0.).then(|| Sample {
                        level: other.stage(n),
                        depth: w.depth,
                        flux: [w.depth * w.vx, w.depth * w.vz],
                    })
                });
            }
        }
    }
    gifts.give(swell, |at, change| {
        let key = map.index(at.cell).expect("a sampled wave cell");
        let delta = changes.entry(key).or_default();
        for i in 0..3 {
            delta[i] += change[i];
        }
    });
    for ((k, i), [dh, x, z]) in changes {
        let t = &mut map.patches[k];
        let w = &mut t.data[i].env.water;
        let depth = w.depth + dh;
        w.vx = (w.depth * w.vx + x) / depth;
        w.vz = (w.depth * w.vz + z) / depth;
        w.depth = depth;
        t.stir_cell(map.serial, i);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{divide::Scenario, site::Site};
    use std::f64::consts::TAU;

    fn train(level: usize, length: f64) -> Atlas {
        let mut map = Atlas::new(Site::divide(Scenario::Rollover, 42));
        for x in -5..5 {
            let k = map.ensure([x, 0], 0);
            let t = &mut map.patches[k];
            for c in t.data.iter_mut() {
                *c = Default::default();
                c.layer.bed = -4.;
                c.sync();
                c.env.water.depth = 4.;
            }
            t.adapt(level);
            t.active = true;
            t.wet = true;
            t.runs = true;
            for i in 0..t.data.len() {
                let at = t.point(i).relative_to(crate::Location::default())[0];
                let eta = 0.05 * (TAU * at / length).cos();
                let c = &mut t.data[i];
                c.env.water.depth = 4. + eta;
                c.env.water.vx = 2.2 * eta / (4. + eta);
            }
        }
        map
    }

    fn totals(map: &Atlas) -> [f64; 2] {
        let mut sum = [0.; 2];
        for t in &map.patches {
            for c in t.data.iter() {
                let w = c.env.water;
                sum[0] += w.depth * t.area();
                sum[1] += w.depth * w.vx * t.area();
            }
        }
        sum
    }

    #[test]
    fn the_short_wave_changes_hands_only_once() {
        for level in 1..=3 {
            let mut map = train(level, 3.);
            let start = totals(&map);
            let mut swell = Swell::default();
            map.water.detail = WaterDetail::Shallow;
            relay(&mut map, &mut swell, &|_| oxel_systems::GRAVITY);
            assert!(swell.is_empty());
            map.water.detail = WaterDetail::Surf;
            relay(&mut map, &mut swell, &|_| oxel_systems::GRAVITY);
            assert!(!swell.is_empty());
            let end = totals(&map);
            for i in 0..2 {
                assert!((end[i] - start[i]).abs() < 1e-10);
            }
            for t in &map.patches[4..6] {
                for c in t.data.iter() {
                    let w = c.env.water;
                    assert!((w.depth - 4.).abs() < 0.01 && w.vx.abs() < 0.006);
                }
            }
            let peak = swell
                .at(crate::Location::default().translated([0., 0., 1.]))
                .height;
            assert!(peak > 0.025 && peak < 0.06, "{level} {peak}");
        }
    }

    #[test]
    fn long_waves_stay_in_the_flow() {
        for level in 0..=3 {
            let mut map = train(level, 18.);
            let mut swell = Swell::default();
            relay(&mut map, &mut swell, &|_| oxel_systems::GRAVITY);
            assert!(swell.is_empty());
        }
    }
}
