//! Test-only crossfade geometry bake and interpolation of its scalar tables.
use super::*;
use std::cell::RefCell;
use std::collections::BTreeMap;

thread_local! {
    static TABLES: RefCell<BTreeMap<(u32,u32,u32), Table>> = const { RefCell::new(BTreeMap::new()) };
}

struct Table {
    from: Vec<f64>,
    to: Vec<f64>,
    frames: Vec<[LegReach; 2]>,
}

fn lerp(a: LegReach, b: LegReach, w: f64) -> LegReach {
    let v = |a, b| {
        DVec3::from_array(a)
            .lerp(DVec3::from_array(b), w)
            .to_array()
    };
    LegReach {
        hip: v(a.hip, b.hip),
        ankle: v(a.ankle, b.ankle),
        sole: v(a.sole, b.sole),
        axis: v(a.axis, b.axis),
        inactive_bias: v(a.inactive_bias, b.inactive_bias),
        upper: a.upper + (b.upper - a.upper) * w,
        length: a.length + (b.length - a.length) * w,
        flex: a.flex + (b.flex - a.flex) * w,
    }
}

fn phases(length: u32, stride: u32) -> Vec<f64> {
    let mut phases: Vec<_> = (0..length)
        .step_by(usize::try_from(stride).unwrap())
        .map(f64::from)
        .collect();
    phases.push(f64::from(length));
    phases
}

impl Table {
    fn bake(from: usize, to: usize, stride: u32) -> Self {
        let set = asset_set();
        let skeleton = &set.skeletons[usize::try_from(assets::skeleton::WOMAN.0).unwrap()];
        let rig = Rig::new(assets::skeleton::WOMAN, skeleton);
        let indices = ["l", "r"].map(|side| {
            ["thigh", "calf", "foot", "ball"].map(|name| {
                skeleton
                    .bones
                    .iter()
                    .position(|b| b.name == format!("{name}_{side}"))
                    .unwrap()
            })
        });
        let mut from_phases = phases(set.anims[from].length, stride);
        let mut to_phases = phases(set.anims[to].length, stride);
        // Collapse constant leg geometry; idle's upper body still breathes.
        for (anim, phases) in [(from, &mut from_phases), (to, &mut to_phases)] {
            let legs: Vec<_> = phases
                .iter()
                .map(|t| {
                    let p = oxel_anim::sample_clip(&rig, &set.anims[anim], *t).unwrap();
                    exact_legs(indices, &compose(&rig, &p).unwrap())
                })
                .collect();
            if legs.windows(2).all(|pair| {
                (0..2).all(|i| {
                    let (a, b) = (pair[0][i], pair[1][i]);
                    [a.hip, a.ankle, a.sole, a.axis, a.inactive_bias]
                        .into_iter()
                        .zip([b.hip, b.ankle, b.sole, b.axis, b.inactive_bias])
                        .all(|(a, b)| DVec3::from_array(a).distance(DVec3::from_array(b)) < 1e-12)
                        && (a.flex - b.flex).abs() < 1e-12
                })
            }) {
                *phases = vec![0.0, f64::from(set.anims[anim].length)];
            }
        }
        let mut frames = Vec::new();
        for from_tick in &from_phases {
            let a = oxel_anim::sample_clip(&rig, &set.anims[from], *from_tick).unwrap();
            for to_tick in &to_phases {
                let b = oxel_anim::sample_clip(&rig, &set.anims[to], *to_tick).unwrap();
                for weight in 0..=8 {
                    let pose = oxel_anim::crossfade(&a, &b, f64::from(weight) / 8.0).unwrap();
                    frames.push(exact_legs(indices, &compose(&rig, &pose).unwrap()));
                }
            }
        }
        Self {
            from: from_phases,
            to: to_phases,
            frames,
        }
    }

    fn sample(&self, from: f64, to: f64, weight: f64) -> [LegReach; 2] {
        let locate = |phases: &[f64], t: f64| {
            let i = phases
                .partition_point(|v| *v <= t)
                .saturating_sub(1)
                .min(phases.len() - 2);
            (i, (t - phases[i]) / (phases[i + 1] - phases[i]))
        };
        let (a, aw) = locate(&self.from, from);
        let (b, bw) = locate(&self.to, to);
        let w = weight * 8.0;
        let interval = (0..8_u32).rev().find(|i| f64::from(*i) <= w).unwrap();
        let cw = w - f64::from(interval);
        let c = usize::try_from(interval).unwrap();
        let at = |a: usize, b: usize, c: usize| self.frames[(a * self.to.len() + b) * 9 + c];
        let weight_at = |a: usize, b: usize, i: usize| lerp(at(a, b, c)[i], at(a, b, c + 1)[i], cw);
        std::array::from_fn(|i| {
            lerp(
                lerp(weight_at(a, b, i), weight_at(a + 1, b, i), aw),
                lerp(weight_at(a, b + 1, i), weight_at(a + 1, b + 1, i), aw),
                bw,
            )
        })
    }
}

pub(super) fn sample(state: &AnimState, tick: Tick, stride: u32) -> [LegReach; 2] {
    let from = state.previous.unwrap();
    let to = state.current;
    let key = (from.anim.0, to.anim.0, stride);
    let tick = f64::from(u32::try_from(tick.0).unwrap());
    let time = |clip: Clip| {
        let anim = &asset_set().anims[usize::try_from(clip.anim.0).unwrap()];
        let t = oxel_anim::clip_elapsed(&clip, tick);
        if anim.looped {
            t.rem_euclid(f64::from(anim.length))
        } else {
            t.min(f64::from(anim.length))
        }
    };
    TABLES.with_borrow_mut(|tables| {
        tables
            .entry(key)
            .or_insert_with(|| {
                Table::bake(
                    usize::try_from(from.anim.0).unwrap(),
                    usize::try_from(to.anim.0).unwrap(),
                    stride,
                )
            })
            .sample(time(from), time(to), oxel_anim::fade_weight(state, tick))
    })
}
