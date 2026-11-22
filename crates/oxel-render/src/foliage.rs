//! Column streaming and surface-dithered foliage LOD, independent of view rotation.

use oxel_asset::ModelId;
use oxel_core::chunk::CHUNK_SIZE;
use oxel_core::glam::{DQuat, DVec2, DVec3};
use oxel_core::{EntityKey, Instance, InstanceFlags};
use std::collections::{BTreeMap, BTreeSet};

use crate::TerrainField;
use crate::sun::{Basis, Cascade};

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

/// Thin proxies as their projected diameter approaches a single shadow texel.
/// The fade depends on the caster and the cascade, so it is stable in a map.
pub(crate) fn shadow_fade(radius: f64, texel: f64) -> u8 {
    16 - transition(2.0 * radius / texel, 0.5, 1.5)
}

fn column(p: f64) -> i32 {
    (p / CHUNK_SIZE).floor() as i32
}

fn near_eye(x: i32, z: i32, cx: i32, cz: i32) -> bool {
    (i64::from(x) - i64::from(cx)).abs() <= 7 && (i64::from(z) - i64::from(cz)).abs() <= 7
}

/// Resident columns, evicted on movement; turning never changes residency.
#[derive(Default)]
pub(crate) struct Cache {
    pub(crate) columns: BTreeMap<(i32, i32), Vec<Plant>>,
    pub(crate) revision: u64,
}

impl Cache {
    pub fn wanted(
        &mut self,
        eye: DVec3,
        field: &dyn TerrainField,
        sun: &[(Basis, Cascade)],
    ) -> BTreeSet<(i32, i32)> {
        let (cx, cz) = (column(eye.x), column(eye.z));
        // Seven columns either side cover the existing visual and point-light ranges.
        let mut wanted = BTreeSet::new();
        for z in cz.saturating_sub(7)..=cz.saturating_add(7) {
            for x in cx.saturating_sub(7)..=cx.saturating_add(7) {
                wanted.insert((x, z));
            }
        }
        let (min, max) = field.bounds();
        let [min, max] = [min, max].map(DVec2::from_array);
        // One additional column gives asynchronous workers a lead as the
        // snapped cascade moves into new columns.
        let margin = field.foliage_shadow_radius() + CHUNK_SIZE;
        for (basis, cascade) in sun {
            let [lo, hi] = cascade.caster_columns(basis, margin);
            let lo = lo.max(min);
            let hi = hi.min(max);
            if lo.x > hi.x || lo.y > hi.y {
                continue;
            }
            for z in column(lo.y)..=column(hi.y) {
                for x in column(lo.x)..=column(hi.x) {
                    wanted.insert((x, z));
                }
            }
        }
        let mut removed_plants = false;
        self.columns.retain(|key, plants| {
            let keep = wanted.contains(key);
            removed_plants |= !keep && !plants.is_empty();
            keep
        });
        self.revision += u64::from(removed_plants);
        wanted
    }

    pub fn insert(&mut self, key: (i32, i32), plants: Vec<Plant>) {
        self.revision += u64::from(!plants.is_empty());
        self.columns.insert(key, plants);
    }

    pub fn sun_candidates(&self, bounds: [DVec2; 2]) -> impl Iterator<Item = &Plant> {
        let [lo, hi] = bounds;
        let z = column(lo.y)..=column(hi.y);
        self.columns
            .range((column(lo.x), i32::MIN)..=(column(hi.x), i32::MAX))
            .filter(move |((_, cz), _)| z.contains(cz))
            .flat_map(|(_, plants)| plants)
    }

    pub fn append(
        &self,
        eye: DVec3,
        clip: oxel_core::glam::Mat4,
        point_shadows: bool,
        out: &mut Vec<Instance>,
    ) {
        let planes = crate::terrain::frustum_planes(clip);
        let (cx, cz) = (column(eye.x), column(eye.z));
        let plants = self
            .columns
            .iter()
            .filter(|&(&(x, z), _)| near_eye(x, z, cx, cz));
        for p in plants.flat_map(|(_, plants)| plants) {
            let distance = (p.pos - eye).length();
            let casts_point = point_shadows && distance <= p.range + CHUNK_SIZE;
            let visible = distance < p.range
                && crate::terrain::sphere_visible(
                    &planes,
                    (p.pos + DVec3::Y * f64::from(4.0 * p.scale) - eye)
                        .as_vec3()
                        .extend(6.0 * p.scale),
                );
            if !casts_point && !visible {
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
            if casts_point {
                // The fixed proxy casts even when the eye uses a billboard.
                let shadow_flags = base.flags.0 | InstanceFlags::SHADOW_ONLY.0 | SHADOW;
                out.push(Instance {
                    model: p.mid,
                    flags: InstanceFlags(shadow_flags),
                    ..base
                });
            }
            if !visible {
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
            for key in cache.wanted(eye, &field, &[]) {
                cache
                    .columns
                    .entry(key)
                    .or_insert_with(|| field.foliage(key.0, key.1));
            }
            cache.append(eye, clip, true, &mut out);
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
            cache.append(eye, clip, true, &mut Vec::new());
            assert_eq!(field.0.load(Ordering::Relaxed), calls);
        }
        cache.wanted(DVec3::splat(10000.0), &field, &[]);
        cache.append(DVec3::splat(10000.0), Mat4::IDENTITY, true, &mut Vec::new());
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
    fn sun_column_selection_reaches_roots_outside_visual_residency() {
        let field = Field(AtomicUsize::new(0));
        let mut cache = Cache::default();
        let eye = DVec3::ZERO;
        let basis = Basis::toward(DVec3::new(-0.7, 0.7, 0.1));
        let cascade = crate::sun::cascade(&basis, eye, 300.0);
        let caster = cascade.center - basis.dir * 398.0 - basis.up * 298.0;
        assert!(cascade.reaches(&basis, caster, 1.0));
        let key = (column(caster.x), column(caster.z));
        assert!(!cache.wanted(eye, &field, &[]).contains(&key));
        assert!(
            cache
                .wanted(eye, &field, &[(basis, cascade)])
                .contains(&key)
        );
    }

    #[test]
    fn shadow_fade_sweeps_the_subtexel_interval() {
        let texel = 0.3;
        for step in 0..=16 {
            let diameter = 0.5 + 1.5 * f64::from(step) / 16.0;
            assert_eq!(shadow_fade(diameter * texel / 2.0, texel), 16 - step);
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
