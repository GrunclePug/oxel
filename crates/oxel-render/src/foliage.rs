//! Column streaming and surface-dithered foliage LOD, independent of view rotation.

use oxel_asset::ModelId;
use oxel_core::glam::{DQuat, DVec3};
use oxel_core::{EntityKey, Instance, InstanceFlags};
use std::collections::BTreeMap;

/// One foliage placement and its three representations.
#[derive(Clone, Debug)]
pub struct Plant {
    /// Unique render key; use a range separate from snapshot entity keys.
    pub key: EntityKey,
    /// Ground contact.
    pub pos: DVec3,
    /// Rotation about +Y.
    pub yaw: f64,
    /// Uniform scale.
    pub scale: f32,
    /// Branches and leaf cards.
    pub near: ModelId,
    /// Reduced branch and card count.
    pub mid: ModelId,
    /// Eight precomputed views, in 45 degree steps around +Y.
    pub impostors: [ModelId; 8],
    /// Maximum visible distance (m).
    pub range: f64,
}

/// An incoming representation uses the opposite Bayer comparison.
pub(crate) const INCOMING: u32 = 1 << 30;
/// Visual foliage uses a cutout depth prepass before expensive lighting.
pub(crate) const VISUAL: u32 = 1 << 29;
/// Fixed foliage proxies can be instanced together in a sun cascade.
pub(crate) const SHADOW: u32 = 1 << 28;
// Match angular_coverage in world.wgsl. Angular coverage is independent of
// distance coverage, so the mid mesh can fade into two adjacent views.
const ANGULAR: u32 = 1 << 27;
const ANGULAR_INCOMING: u32 = 1 << 26;
const ANGULAR_SHIFT: u32 = 21;

fn views(angle: f64) -> (usize, usize, u8) {
    let sector = angle / std::f64::consts::FRAC_PI_4;
    let lower = sector.floor() as i32;
    let a = usize::try_from(lower.rem_euclid(8)).expect("eight views");
    // An 11.25 degree band centred on the old instant-swap boundary.
    (
        a,
        (a + 1) % 8,
        transition(sector - sector.floor(), 0.375, 0.25),
    )
}

fn transition(distance: f64, start: f64, width: f64) -> u8 {
    (((distance - start) / width).clamp(0.0, 1.0) * 16.0).round() as u8
}

/// Resident columns, evicted on movement; turning never changes residency.
#[derive(Default)]
pub(crate) struct Cache {
    pub(crate) columns: BTreeMap<(i32, i32), Vec<Plant>>,
}

impl Cache {
    pub fn wanted(&mut self, eye: DVec3) -> std::collections::BTreeSet<(i32, i32)> {
        let cx = (eye.x / 64.0).floor() as i32;
        let cz = (eye.z / 64.0).floor() as i32;
        // Seven columns either side cover the 384 m visibility and caster margin.
        self.columns.retain(|&(x, z), _| {
            (i64::from(x) - i64::from(cx)).abs() <= 7 && (i64::from(z) - i64::from(cz)).abs() <= 7
        });
        let mut wanted = std::collections::BTreeSet::new();
        for z in cz.saturating_sub(7)..=cz.saturating_add(7) {
            for x in cx.saturating_sub(7)..=cx.saturating_add(7) {
                wanted.insert((x, z));
            }
        }
        wanted
    }

    pub fn append(&self, eye: DVec3, clip: oxel_core::glam::Mat4, out: &mut Vec<Instance>) {
        let planes = crate::terrain::frustum_planes(clip);
        for p in self.columns.values().flatten() {
            let distance = (p.pos - eye).length();
            if distance > p.range + 64.0 {
                continue;
            }
            let base = Instance {
                key: p.key,
                model: p.near,
                pos: p.pos,
                rot: DQuat::from_rotation_y(p.yaw),
                scale: p.scale,
                flags: InstanceFlags(InstanceFlags::STATIC.0 | InstanceFlags::CASTS_SHADOW.0),
                fade: 0,
                skinned: None,
            };
            // A fixed mesh casts even when the eye uses a billboard. Shadow
            // signatures and cached cascades never depend on billboard facing.
            out.push(Instance {
                model: p.mid,
                flags: InstanceFlags(base.flags.0 | InstanceFlags::SHADOW_ONLY.0 | SHADOW),
                ..base
            });
            if distance >= p.range {
                continue;
            }
            if !crate::terrain::sphere_visible(
                &planes,
                (p.pos + DVec3::Y * f64::from(4.0 * p.scale) - eye)
                    .as_vec3()
                    .extend(6.0 * p.scale),
            ) {
                continue;
            }
            let mut visual = base;
            visual.flags = InstanceFlags(InstanceFlags::STATIC.0 | VISUAL);
            let (from, to, t) = if distance < 80.0 {
                (p.near, p.mid, transition(distance, 56.0, 24.0))
            } else {
                let angle = oxel_core::libm::atan2(eye.x - p.pos.x, eye.z - p.pos.z);
                let (a, b, t) = views(angle - p.yaw);
                let view = if t == 16 { b } else { a };
                (p.mid, p.impostors[view], transition(distance, 144.0, 48.0))
            };
            let far_fade = transition(distance, p.range * 0.85, p.range * 0.15);
            if t < 16 {
                out.push(Instance {
                    model: from,
                    fade: t.max(far_fade),
                    ..visual
                });
            }
            if t > 0 {
                // Key is only used for render LOD history, never the simulation.
                let mut incoming = Instance {
                    key: EntityKey(p.key.0 ^ (1 << 61)),
                    model: to,
                    fade: 16 - t,
                    ..visual
                };
                incoming.flags.0 |= INCOMING;
                // The billboard plane follows the selected world angle, never
                // camera yaw. Rotation in place cannot move a plant's texels.
                if distance >= 80.0 {
                    let angle = oxel_core::libm::atan2(eye.x - p.pos.x, eye.z - p.pos.z);
                    incoming.rot = DQuat::from_rotation_y(
                        p.yaw
                            + ((angle - p.yaw) / std::f64::consts::FRAC_PI_4).round()
                                * std::f64::consts::FRAC_PI_4,
                    );
                }
                if far_fade > 0 {
                    incoming.flags.0 &= !INCOMING;
                    incoming.fade = incoming.fade.max(far_fade);
                }
                if distance >= 80.0 && p.impostors.iter().any(|m| *m != p.impostors[0]) {
                    let angle = oxel_core::libm::atan2(eye.x - p.pos.x, eye.z - p.pos.z);
                    let (a, b, weight) = views(angle - p.yaw);
                    for (view, upper) in [(a, false), (b, true)] {
                        if (!upper && weight == 16) || (upper && weight == 0) {
                            continue;
                        }
                        let mut part = incoming;
                        part.model = p.impostors[view];
                        part.rot = DQuat::from_rotation_y(
                            p.yaw + view as f64 * std::f64::consts::FRAC_PI_4,
                        );
                        if upper {
                            part.key.0 ^= 1 << 60;
                        }
                        if weight > 0 && weight < 16 {
                            part.flags.0 |= ANGULAR | (u32::from(weight) << ANGULAR_SHIFT);
                            if upper {
                                part.flags.0 |= ANGULAR_INCOMING;
                            }
                        }
                        out.push(part);
                    }
                } else {
                    out.push(incoming);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TerrainField;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Field(AtomicUsize);
    impl TerrainField for Field {
        fn bounds(&self) -> ([f64; 2], [f64; 2]) {
            ([-10000.0; 2], [10000.0; 2])
        }
        fn sea_level(&self) -> Option<f64> {
            None
        }
        fn ocean_domain(&self) -> Option<crate::terrain::OceanDomain> {
            None
        }
        fn sea_look(&self) -> oxel_core::water::WaterLook {
            Default::default()
        }
        fn water_geometry(&self) -> Option<oxel_core::water::WaterScene> {
            None
        }
        fn sample(&self, _: [f64; 2], _: f64, _: usize) -> crate::TerrainSamples {
            panic!("foliage never samples terrain patches")
        }
        fn foliage(&self, cx: i32, cz: i32) -> Vec<Plant> {
            self.0.fetch_add(1, Ordering::Relaxed);
            if (cx, cz) != (0, 0) {
                return vec![];
            }
            vec![Plant {
                key: EntityKey(1),
                pos: DVec3::ZERO,
                yaw: 0.0,
                scale: 1.0,
                near: ModelId(0),
                mid: ModelId(1),
                impostors: [ModelId(2); 8],
                range: 384.0,
            }]
        }
    }

    #[test]
    fn residency_is_bounded_and_visual_lod_cannot_change_shadow_proxies() {
        use oxel_core::glam::Mat4;
        let field = Field(AtomicUsize::new(0));
        let mut cache = Cache::default();
        let mut previous_shadow = None;
        for (d, expected) in [(14.0, 0), (68.0, 0), (110.0, 1), (168.0, 1), (220.0, 2)] {
            let eye = DVec3::new(0.0, 4.0, d);
            let clip = oxel_core::glam::camera::rh::proj::directx::perspective_infinite_reverse(
                1.0, 1.0, 0.01,
            );
            let mut out = Vec::new();
            for key in cache.wanted(eye) {
                cache
                    .columns
                    .entry(key)
                    .or_insert_with(|| field.foliage(key.0, key.1));
            }
            cache.append(eye, clip, &mut out);
            let shadow = out
                .iter()
                .find(|p| p.flags.contains(InstanceFlags::SHADOW_ONLY))
                .unwrap();
            assert_eq!(shadow.model, ModelId(1));
            if let Some(p) = previous_shadow {
                assert_eq!(*shadow, p);
            }
            previous_shadow = Some(*shadow);
            let visual: Vec<_> = out
                .iter()
                .filter(|p| !p.flags.contains(InstanceFlags::SHADOW_ONLY))
                .collect();
            assert!(
                visual.iter().any(|p| p.model == ModelId(expected)),
                "distance {d}: {visual:?}"
            );
            assert_eq!(visual.len(), if d == 68.0 || d == 168.0 { 2 } else { 1 });
            assert!(
                visual
                    .iter()
                    .all(|p| !p.flags.contains(InstanceFlags::CASTS_SHADOW))
            );
            assert_eq!(cache.columns.len(), 225);
            let calls = field.0.load(Ordering::Relaxed);
            cache.append(eye, clip, &mut Vec::new());
            assert_eq!(field.0.load(Ordering::Relaxed), calls);
        }
        cache.wanted(DVec3::splat(10000.0));
        cache.append(DVec3::splat(10000.0), Mat4::IDENTITY, &mut Vec::new());
        assert!(cache.columns.len() <= 225);
        assert!(!cache.columns.contains_key(&(0, 0)));
    }
    #[test]
    fn crossfade_covers_both_ends_and_every_intermediate_threshold() {
        assert_eq!(transition(55.0, 56.0, 24.0), 0);
        assert_eq!(transition(81.0, 56.0, 24.0), 16);
        for t in 0..=16 {
            assert_eq!(transition(56.0 + f64::from(t) * 1.5, 56.0, 24.0), t);
        }
    }

    #[test]
    fn adjacent_views_blend_at_the_old_sector_swap_including_wraparound() {
        for sector in -8..8 {
            let boundary = (f64::from(sector) + 0.5) * std::f64::consts::FRAC_PI_4;
            let (a, b, t) = views(boundary);
            assert_eq!(b, (a + 1) % 8);
            assert_eq!(t, 8);
            assert_eq!(views(boundary - 0.001), (a, b, 8));
            assert_eq!(views(boundary + 0.001), (a, b, 8));
        }
    }
}
