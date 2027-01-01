//! How older saves kept somebody who rides.
use super::*;

/// What one of version 10 holds, in its order.
#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct Tenth {
    height: f64,
    empty: bool,
    displacement: Vec3,
    velocity: Vec3,
    plants: [Option<Vec3>; 2],
    strides: [f64; 3],
    stand: stand::Stand,
    approach: [f64; 2],
    soil: [Option<[f64; 3]>; 2],
    feet: [Foot; 2],
    shift: f64,
    side: f64,
    loaded: [f64; 2],
    rest: f64,
    level: f64,
    slope: f64,
    clear: f64,
    travel: [f64; 2],
}
impl From<Tenth> for Stance {
    fn from(old: Tenth) -> Self {
        Self {
            person: Stature { height: old.height },
            body: body::Body::at(old.empty, old.displacement, old.velocity),
            stand: old.stand,
            soil: old.soil,
            knows: old.soil,
            feet: old.feet,
            shift: old.shift,
            side: old.side,
            loaded: old.loaded,
            rest: old.rest,
            level: old.level,
            slope: old.slope,
            clear: old.clear,
            travel: old.travel,
            ..Self::default()
        }
    }
}
#[cfg(test)]
impl From<&Stance> for Tenth {
    fn from(now: &Stance) -> Self {
        Self {
            height: now.person.height,
            empty: now.body.empty,
            displacement: now.body.displacement,
            velocity: now.body.velocity,
            plants: [None; 2],
            strides: [0.; 3],
            stand: now.stand.clone(),
            approach: [0.; 2],
            soil: now.soil,
            feet: now.feet,
            shift: now.shift,
            side: now.side,
            loaded: now.loaded,
            rest: now.rest,
            level: now.level,
            slope: now.slope,
            clear: now.clear,
            travel: now.travel,
        }
    }
}
