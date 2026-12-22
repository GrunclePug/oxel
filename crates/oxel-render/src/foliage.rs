//! Column streaming and surface-dithered foliage LOD, independent of view rotation.

use oxel_asset::ModelId;
use oxel_core::chunk::CHUNK_SIZE;
use oxel_core::glam::{DQuat, DVec2, DVec3};
use oxel_core::{EntityKey, Instance, InstanceFlags};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use crate::TerrainField;
use crate::sun::{Basis, Cascade};

/// One foliage or clutter placement and its three representations.
#[derive(Clone, Debug)]
pub struct Plant {
    /// Unique render key; use a range separate from snapshot entity keys.
    pub key: EntityKey,
    /// Ground contact.
    pub pos: DVec3,
    /// Rotation about +Y.
    pub yaw: f64,
    /// Surface-normal tilt applied over `yaw` (`DQuat::IDENTITY` for upright flora).
    pub tilt: DQuat,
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
    /// Distance where `near` finishes blending into `mid` (m; `0.0` uses the 80 m default).
    pub near_range: f64,
    /// Whether this placement casts sun and point-light shadows.
    pub casts_shadow: bool,
}

impl Plant {
    /// Combined world orientation (`tilt` over `yaw`).
    pub fn placement_rot(&self) -> DQuat {
        self.tilt * DQuat::from_rotation_y(self.yaw)
    }
}

/// An incoming representation uses the opposite Bayer comparison.
pub(crate) const INCOMING: u32 = 1 << 30;
/// Visual foliage uses a cutout depth prepass before expensive lighting.
pub(crate) const VISUAL: u32 = 1 << 29;
/// Fixed foliage proxies can be instanced together in a sun cascade.
pub(crate) const SHADOW: u32 = 1 << 28;
/// Match angular_coverage in world.wgsl. Angular coverage is independent of
/// distance coverage, so the mid mesh can fade into two adjacent views.
const ANGULAR: u32 = 1 << 27;
const ANGULAR_INCOMING: u32 = 1 << 26;
const ANGULAR_SHIFT: u32 = 21;
/// Visual plant instance whose drawn model differs from its TLAS shadow proxy
/// (`model != plant.mid || !plant.casts_shadow`), emitted only in `Tier::Rt`.
pub(crate) const PROXY_MISMATCH: u32 = 1 << 20;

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

/// A lower bound on the eye's distance to any plant rooted in this column.
pub(crate) fn column_distance((x, z): (i32, i32), eye: DVec3) -> f64 {
    let lo = DVec2::new(f64::from(x), f64::from(z)) * CHUNK_SIZE;
    let eye = DVec2::new(eye.x, eye.z);
    eye.distance(eye.clamp(lo, lo + CHUNK_SIZE))
}

pub(crate) fn distance_fade(distance: f64, range: f64) -> u8 {
    if distance >= range {
        return 16;
    }
    transition(distance, range * 0.85, range * 0.15)
}

/// The fade and its distance to the next step in either direction.
pub(crate) fn proxy_fade(distance: f64, range: f64, size_fade: u8) -> (u8, f64) {
    let fade = distance_fade(distance, range).max(size_fade);
    let start = range * 0.85;
    let step = range * 0.15 / 16.0;
    let upper = if fade < 16 {
        start + (f64::from(fade) + 0.5) * step - distance
    } else {
        f64::INFINITY
    };
    let lower = if fade > size_fade {
        distance - (start + (f64::from(fade) - 0.5) * step)
    } else {
        f64::INFINITY
    };
    (fade, upper.min(lower))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Columns {
    lo: (i32, i32),
    hi: (i32, i32),
}

impl Columns {
    pub fn cover([lo, hi]: [DVec2; 2]) -> Self {
        Self {
            lo: (column(lo.x), column(lo.y)),
            hi: (column(hi.x), column(hi.y)),
        }
    }

    fn contains(self, (x, z): (i32, i32)) -> bool {
        (self.lo.0..=self.hi.0).contains(&x) && (self.lo.1..=self.hi.1).contains(&z)
    }

    pub(crate) fn keys(self) -> impl Iterator<Item = (i32, i32)> {
        (self.lo.0..=self.hi.0).flat_map(move |x| (self.lo.1..=self.hi.1).map(move |z| (x, z)))
    }
}

pub(crate) struct Resident {
    pub plants: Vec<Plant>,
    pub max_range: f64,
    revision: u64,
}

pub(crate) type ColumnKeys = Arc<BTreeSet<(i32, i32)>>;

/// Resident columns, evicted on movement; turning never changes residency.
#[derive(Default)]
pub(crate) struct Cache {
    rt: bool,
    pub columns: BTreeMap<(i32, i32), Resident>,
    pub revision: u64,
    pub margin: f64,
    /// Conservative AO extent bound across all plants (`near` and `mid`),
    /// initialized from `TerrainField::foliage_ao_radius` in `Tier::Rt`.
    pub ao_margin: f64,
    draw: Option<Columns>,
    shadow: Vec<Option<Columns>>,
    wanted: ColumnKeys,
    warned: bool,
    ao_warned: bool,
}

impl Cache {
    pub fn new(rt: bool) -> Self {
        Self {
            rt,
            ..Self::default()
        }
    }

    pub fn wanted(
        &mut self,
        eye: DVec3,
        field: &dyn TerrainField,
        sun: &[(Basis, Cascade)],
    ) -> ColumnKeys {
        let (cx, cz) = (column(eye.x), column(eye.z));
        if self.rt {
            self.ao_margin = self.ao_margin.max(field.foliage_ao_radius());
        }
        // Seven columns either side cover the existing visual and point-light ranges;
        // in `Tier::Rt`, expand if `ao_margin` exceeds that reach.
        let draw_radius = if self.rt {
            (((f64::from(crate::rt::RING) + self.ao_margin) / CHUNK_SIZE).ceil() as i32).max(7)
        } else {
            7
        };
        let draw = Columns {
            lo: (
                cx.saturating_sub(draw_radius),
                cz.saturating_sub(draw_radius),
            ),
            hi: (
                cx.saturating_add(draw_radius),
                cz.saturating_add(draw_radius),
            ),
        };
        let (min, max) = field.bounds();
        let [min, max] = [min, max].map(DVec2::from_array);
        // One additional column gives asynchronous workers a lead as the
        // snapped cascade moves into new columns.
        self.margin = self.margin.max(field.foliage_shadow_radius());
        let margin = self.margin + CHUNK_SIZE;
        let shadow: Vec<_> = sun
            .iter()
            .map(|(basis, cascade)| {
                let [lo, hi] = cascade.caster_columns(basis, margin);
                let lo = lo.max(min);
                let hi = hi.min(max);
                lo.cmple(hi).all().then(|| Columns::cover([lo, hi]))
            })
            .collect();
        if self.draw != Some(draw) || self.shadow != shadow {
            let wanted = draw
                .keys()
                .chain(shadow.iter().flatten().flat_map(|rect| rect.keys()))
                .collect::<BTreeSet<_>>();
            self.columns.retain(|key, resident| {
                let keep = wanted.contains(key);
                self.revision += u64::from(!keep && !resident.plants.is_empty());
                keep
            });
            self.wanted = Arc::new(wanted);
            self.draw = Some(draw);
            self.shadow = shadow;
        }
        Arc::clone(&self.wanted)
    }

    /// Wanted column keys within a fixed square radius `radius` around `eye` (no shadow expansion).
    pub fn wanted_radius(&mut self, eye: DVec3, radius: i32) -> ColumnKeys {
        let (cx, cz) = (column(eye.x), column(eye.z));
        let draw = Columns {
            lo: (cx.saturating_sub(radius), cz.saturating_sub(radius)),
            hi: (cx.saturating_add(radius), cz.saturating_add(radius)),
        };
        if self.draw != Some(draw) || !self.shadow.is_empty() {
            let wanted: BTreeSet<_> = draw.keys().collect();
            self.columns.retain(|key, resident| {
                let keep = wanted.contains(key);
                self.revision += u64::from(!keep && !resident.plants.is_empty());
                keep
            });
            self.wanted = Arc::new(wanted);
            self.draw = Some(draw);
            self.shadow.clear();
        }
        Arc::clone(&self.wanted)
    }

    pub fn insert(
        &mut self,
        key: (i32, i32),
        plants: Vec<Plant>,
        model_radius: &impl Fn(ModelId) -> f64,
    ) {
        let mut max_range = 0.0_f64;
        for p in &plants {
            max_range = max_range.max(p.range);
            if self.rt {
                let ao_extent = model_radius(p.near).max(model_radius(p.mid)) * f64::from(p.scale);
                if ao_extent > self.ao_margin && !self.ao_warned {
                    log::warn!(
                        "plant {:?} in column {key:?} reaches {ao_extent:.2} m from its root, \
                         beyond the {:.2} m AO margin. Increase TerrainField::foliage_ao_radius \
                         to cover oversized AO blockers before their columns stream in",
                        p.key,
                        self.ao_margin
                    );
                    self.ao_warned = true;
                }
                self.ao_margin = self.ao_margin.max(ao_extent);
            }
            if !p.casts_shadow {
                continue;
            }
            let extent = model_radius(p.mid) * f64::from(p.scale);
            if extent > self.margin && !self.warned {
                log::warn!(
                    "foliage proxy {:?} in column {key:?} reaches {extent:.2} m from its root, \
                     beyond the {:.2} m shadow margin. Increase TerrainField::foliage_shadow_radius \
                     to cover oversized proxies before their columns stream in",
                    p.key,
                    self.margin
                );
                self.warned = true;
            }
            self.margin = self.margin.max(extent);
        }
        self.revision += 1;
        self.columns.insert(
            key,
            Resident {
                plants,
                max_range,
                revision: self.revision,
            },
        );
    }

    pub fn residents(&self, rect: Columns) -> impl Iterator<Item = (&(i32, i32), &Resident)> {
        self.columns
            .range((rect.lo.0, i32::MIN)..=(rect.hi.0, i32::MAX))
            .filter(move |(key, _)| rect.contains(**key))
    }

    pub fn caster_revision(&self, coverage: Columns) -> u64 {
        let mut signature = crate::shadow::Signature::default();
        for (_, resident) in self
            .residents(coverage)
            .filter(|(_, r)| !r.plants.is_empty())
        {
            signature.add(resident.revision);
        }
        signature.value()
    }

    /// Two bits per column in the 32 by 32 receiver window around the eye.
    /// See the matching indexing and palette in world.wgsl.
    pub fn debug_columns(&self, eye: DVec3) -> ([f32; 2], [[u32; 4]; 16]) {
        let (cx, cz) = (column(eye.x), column(eye.z));
        let offset = [
            (eye.x - f64::from(cx) * CHUNK_SIZE) as f32,
            (eye.z - f64::from(cz) * CHUNK_SIZE) as f32,
        ];
        let mut packed = [[0; 4]; 16];
        for z in 0..32_usize {
            for x in 0..32_usize {
                let key = (
                    cx.saturating_add(x as i32 - 16),
                    cz.saturating_add(z as i32 - 16),
                );
                let state = if self.columns.contains_key(&key) {
                    if self.draw.is_some_and(|draw| draw.contains(key)) {
                        1
                    } else {
                        2
                    }
                } else if self.wanted.contains(&key) {
                    3
                } else {
                    0
                };
                let index = x + 32 * z;
                packed[index / 64][(index / 16) % 4] |= state << (2 * (index % 16));
            }
        }
        (offset, packed)
    }

    pub fn append(
        &self,
        eye: DVec3,
        clip: oxel_core::glam::Mat4,
        point_shadows: bool,
        model_bounds: &impl Fn(ModelId) -> Option<(oxel_core::glam::Vec3, f32)>,
        out: &mut Vec<Instance>,
    ) {
        let planes = crate::terrain::frustum_planes(clip);
        let Some(draw) = self.draw else { return };
        let pad = if point_shadows { CHUNK_SIZE } else { 0.0 };
        let plants = self
            .residents(draw)
            .filter(|(key, r)| column_distance(**key, eye) <= r.max_range + pad)
            .flat_map(|(_, r)| &r.plants);
        for p in plants {
            let distance = (p.pos - eye).length();
            let casts_point = point_shadows && p.casts_shadow && distance <= p.range + CHUNK_SIZE;
            let in_range = distance < p.range;
            if !casts_point && !in_range {
                continue;
            }
            let rot = p.placement_rot();
            let base = Instance {
                key: p.key,
                model: p.near,
                pos: p.pos,
                rot,
                scale: p.scale,
                flags: InstanceFlags(
                    InstanceFlags::STATIC.0
                        | if p.casts_shadow {
                            InstanceFlags::CASTS_SHADOW.0
                        } else {
                            0
                        },
                ),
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
            if !in_range {
                continue;
            }
            let model_visible = |model: ModelId, inst_rot: DQuat| -> bool {
                let sphere = if let Some((center, radius)) = model_bounds(model) {
                    let world_center = p.pos + inst_rot * (center.as_dvec3() * f64::from(p.scale));
                    (world_center - eye).as_vec3().extend(radius * p.scale)
                } else {
                    (p.pos + DVec3::Y * f64::from(4.0 * p.scale) - eye)
                        .as_vec3()
                        .extend(6.0 * p.scale)
                };
                crate::terrain::sphere_visible(&planes, sphere)
            };
            let mut visual = base;
            visual.flags = InstanceFlags(InstanceFlags::STATIC.0 | VISUAL);
            let near_end = if p.near_range > 0.0 {
                p.near_range
            } else {
                80.0
            };
            let near_start = near_end * 0.7;
            let mid_start = near_end * 1.8;
            let mid_width = near_end * 0.6;
            let (from, to, t) = if distance < near_end {
                (
                    p.near,
                    p.mid,
                    transition(distance, near_start, near_end - near_start),
                )
            } else {
                let angle = oxel_core::libm::atan2(eye.x - p.pos.x, eye.z - p.pos.z);
                let (a, b, t) = views(angle - p.yaw);
                let view = if t == 16 { b } else { a };
                (
                    p.mid,
                    p.impostors[view],
                    transition(distance, mid_start, mid_width),
                )
            };
            let far_fade = distance_fade(distance, p.range);
            let proxy_mismatch = |model: ModelId| {
                if self.rt && (model != p.mid || !p.casts_shadow) {
                    PROXY_MISMATCH
                } else {
                    0
                }
            };
            if t < 16 && model_visible(from, rot) {
                out.push(Instance {
                    model: from,
                    fade: t.max(far_fade),
                    flags: InstanceFlags(visual.flags.0 | proxy_mismatch(from)),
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
                let directional = p.impostors.iter().any(|m| *m != p.impostors[0]);
                // The billboard plane follows the selected world angle, never
                // camera yaw. Rotation in place cannot move a plant's texels.
                // Non-directional 3D meshes (all impostor slots identical) keep their placed rot.
                if distance >= near_end && directional {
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
                if distance >= near_end && directional {
                    let angle = oxel_core::libm::atan2(eye.x - p.pos.x, eye.z - p.pos.z);
                    let (a, b, weight) = views(angle - p.yaw);
                    for (view, upper) in [(a, false), (b, true)] {
                        if (!upper && weight == 16) || (upper && weight == 0) {
                            continue;
                        }
                        let mut part = incoming;
                        part.model = p.impostors[view];
                        part.flags.0 |= proxy_mismatch(part.model);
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
                        if model_visible(part.model, part.rot) {
                            out.push(part);
                        }
                    }
                } else if model_visible(incoming.model, incoming.rot) {
                    incoming.flags.0 |= proxy_mismatch(incoming.model);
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
        fn sea_look(&self) -> oxel_water::WaterLook {
            Default::default()
        }
        fn water_geometry(&self) -> Option<oxel_water::WaterScene> {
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
                tilt: DQuat::IDENTITY,
                scale: 1.0,
                near: ModelId(0),
                mid: ModelId(1),
                impostors: [ModelId(2); 8],
                range: 384.0,
                near_range: 0.0,
                casts_shadow: true,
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
            for &key in cache.wanted(eye, &field, &[]).iter() {
                if !cache.columns.contains_key(&key) {
                    cache.insert(key, field.foliage(key.0, key.1), &|_| 0.0);
                }
            }
            cache.append(eye, clip, true, &|_| None, &mut out);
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
            cache.append(eye, clip, true, &|_| None, &mut Vec::new());
            assert_eq!(field.0.load(Ordering::Relaxed), calls);
        }
        cache.wanted(DVec3::splat(10000.0), &field, &[]);
        cache.append(
            DVec3::splat(10000.0),
            Mat4::IDENTITY,
            true,
            &|_| None,
            &mut Vec::new(),
        );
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
    fn sun_proxies_share_the_per_plant_distance_fade() {
        for (distance, expected) in [(40.0, 0), (43.0, 5), (45.0, 9), (48.0, 16)] {
            let (fade, movement) = proxy_fade(distance, 48.0, 0);
            assert_eq!(fade, expected);
            assert_eq!(distance_fade(distance, 48.0), fade);
            assert_eq!(proxy_fade(distance, 48.0, 7).0, fade.max(7));
            assert!(movement > 0.0);
            assert_eq!(proxy_fade(distance + movement * 0.99, 48.0, 0).0, fade);
            assert_eq!(proxy_fade(distance - movement * 0.99, 48.0, 0).0, fade);
        }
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
    fn non_directional_impostors_keep_placed_yaw() {
        struct RockField;
        impl TerrainField for RockField {
            fn bounds(&self) -> ([f64; 2], [f64; 2]) {
                ([-1000.0; 2], [1000.0; 2])
            }
            fn sea_level(&self) -> Option<f64> {
                None
            }
            fn ocean_domain(&self) -> Option<crate::terrain::OceanDomain> {
                None
            }
            fn sea_look(&self) -> oxel_water::WaterLook {
                Default::default()
            }
            fn water_geometry(&self) -> Option<oxel_water::WaterScene> {
                None
            }
            fn sample(&self, _: [f64; 2], _: f64, _: usize) -> crate::TerrainSamples {
                unreachable!()
            }
            fn foliage(&self, cx: i32, cz: i32) -> Vec<Plant> {
                if (cx, cz) != (0, 0) {
                    return vec![];
                }
                vec![Plant {
                    key: EntityKey(7),
                    pos: DVec3::ZERO,
                    yaw: 1.1,
                    tilt: DQuat::IDENTITY,
                    scale: 1.0,
                    near: ModelId(0),
                    mid: ModelId(1),
                    impostors: [ModelId(2); 8],
                    range: 300.0,
                    near_range: 0.0,
                    casts_shadow: true,
                }]
            }
        }
        let field = RockField;
        let mut cache = Cache::default();
        let eye = DVec3::new(0.0, 4.0, 210.0);
        let clip = oxel_core::glam::camera::rh::proj::directx::perspective_infinite_reverse(
            1.0, 1.0, 0.01,
        );
        for &key in cache.wanted(eye, &field, &[]).iter() {
            cache.insert(key, field.foliage(key.0, key.1), &|_| 0.0);
        }
        let mut out = Vec::new();
        cache.append(eye, clip, false, &|_| None, &mut out);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].model, ModelId(2));
        assert_eq!(out[0].rot, DQuat::from_rotation_y(1.1));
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

    #[test]
    fn clutter_tilt_custom_near_range_and_no_shadows() {
        let mut cache = Cache::default();
        let eye = DVec3::new(0.0, 2.0, 20.0);
        let wanted = cache.wanted_radius(eye, 2);
        assert_eq!(wanted.len(), 25, "±2 ring covers 5×5 columns");
        let tilt = DQuat::from_rotation_x(0.25);
        let plant = Plant {
            key: EntityKey(42),
            pos: DVec3::ZERO,
            yaw: 0.5,
            tilt,
            scale: 1.0,
            near: ModelId(0),
            mid: ModelId(1),
            impostors: [ModelId(2); 8],
            range: 48.0,
            near_range: 16.0,
            casts_shadow: false,
        };
        cache.insert((0, 0), vec![plant.clone()], &|_| 10.0);
        assert_eq!(
            cache.ao_margin, 0.0,
            "raster does not track ray-query bounds"
        );
        let mut traced = Cache::new(true);
        traced.insert((0, 0), vec![plant.clone()], &|_| 10.0);
        assert_eq!(traced.ao_margin, 10.0, "clutter can occlude traced rays");
        assert_eq!(
            cache.margin, 0.0,
            "non-shadow-casting clutter must not grow shadow margin"
        );
        let clip = oxel_core::glam::camera::rh::proj::directx::perspective_infinite_reverse(
            1.0, 1.0, 0.01,
        );
        let mut out = Vec::new();
        cache.append(eye, clip, true, &|_| None, &mut out);
        assert!(
            out.iter()
                .all(|i| !i.flags.contains(InstanceFlags::SHADOW_ONLY)),
            "casts_shadow: false emits no point-shadow proxy"
        );
        assert_eq!(out.len(), 1);
        assert_eq!(
            out[0].model,
            ModelId(1),
            "distance 20 > near_range 16 uses mid"
        );
        assert_eq!(out[0].rot, plant.placement_rot());
    }

    #[test]
    fn wide_branch_plant_uses_model_bounds_when_trunk_is_offscreen() {
        use oxel_core::glam::Vec3;
        let mut cache = Cache::default();
        // Eye at origin looking down -Z (90 deg vertical/horizontal FOV, aspect 1.0:
        // left frustum plane is x = z, i.e. at z = -10 the left edge is x = -10).
        let eye = DVec3::new(0.0, 2.0, 0.0);
        cache.wanted_radius(eye, 2);
        let clip = oxel_core::glam::camera::rh::proj::directx::perspective_infinite_reverse(
            std::f32::consts::FRAC_PI_2,
            1.0,
            0.05,
        );
        // Trunk stands at x = -22, z = -10: 12 m left of the frustum plane (distance
        // to the 45 deg left plane is (22 - 10)/sqrt(2) = 8.49 m > old 6.0 m sphere),
        // while its wide canopy sphere (center y = 9, radius = 15 m) reaches 6.5 m
        // inside the left edge of the screen.
        let wide_tree = Plant {
            key: EntityKey(99),
            pos: DVec3::new(-22.0, 0.0, -10.0),
            yaw: 0.0,
            tilt: DQuat::IDENTITY,
            scale: 1.0,
            near: ModelId(10),
            mid: ModelId(11),
            impostors: [ModelId(12); 8],
            range: 200.0,
            near_range: 80.0,
            casts_shadow: true,
        };
        cache.insert((-1, -1), vec![wide_tree], &|_| 24.0);

        let mut with_fallback = Vec::new();
        cache.append(eye, clip, false, &|_| None, &mut with_fallback);
        assert!(
            with_fallback.is_empty(),
            "old 6 m fallback sphere wrongly culled the wide tree"
        );

        let bounds = |id: ModelId| {
            if id == ModelId(10) || id == ModelId(11) {
                Some((Vec3::new(0.0, 9.0, 0.0), 15.0))
            } else {
                None
            }
        };
        let mut with_model_bounds = Vec::new();
        cache.append(eye, clip, false, &bounds, &mut with_model_bounds);
        assert_eq!(
            with_model_bounds.len(),
            1,
            "wide tree with branches inside the frustum must stay visible"
        );

        // Once the tree is far enough off-screen (x = -40, plane dist = 21.2 m > 15 m),
        // it still culls cleanly.
        let mut far_cache = Cache::default();
        far_cache.wanted_radius(eye, 2);
        far_cache.insert(
            (-2, -1),
            vec![Plant {
                key: EntityKey(100),
                pos: DVec3::new(-40.0, 0.0, -10.0),
                yaw: 0.0,
                tilt: DQuat::IDENTITY,
                scale: 1.0,
                near: ModelId(10),
                mid: ModelId(11),
                impostors: [ModelId(12); 8],
                range: 200.0,
                near_range: 80.0,
                casts_shadow: true,
            }],
            &|_| 24.0,
        );
        let mut culled = Vec::new();
        far_cache.append(eye, clip, false, &bounds, &mut culled);
        assert!(
            culled.is_empty(),
            "tree whose full model sphere is outside the frustum must cull"
        );
    }
}
