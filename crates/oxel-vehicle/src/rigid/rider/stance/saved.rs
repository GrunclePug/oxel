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

#[test]
fn an_old_lever_reading_cannot_press_the_pedal() -> std::io::Result<()> {
    let v = Vehicle::new(crate::fleet::motorcycle());
    let mut old = v.stance.as_deref().unwrap().clone();
    // Version 11 held three fractions of lost grip, the hand lever
    // and the hill hold here, even with both boots on the ground.
    (old.front, old.rear, old.fork, old.lever) = (0.3, 0.6, 0.7, 0.8);
    old.sampled = true;
    let encode = |version, stance: &Stance| {
        let saved = (&v, crate::rigid::Parking::default(), stance);
        oxel_systems::state::encode(*b"RIGS", version, &saved)
    };
    let bytes = encode(11, &old)?;
    let (w, _) = crate::state::decode(&bytes)?;
    assert!(!w.stance.as_ref().unwrap().on_pedal());
    assert_eq!(w.stance, v.stance);
    old.pedal = 80.;
    let (w, _) = crate::state::decode(&encode(12, &old)?)?;
    let now = w.stance.as_ref().unwrap();
    assert!(!now.on_pedal());
    assert_eq!([now.front, now.rear, now.fork], [0.3, 0.6, 0.7]);
    old.lever = 2.;
    assert!(crate::state::decode(&encode(11, &old)?).is_err());
    old.lever = -1.;
    assert!(crate::state::decode(&encode(12, &old)?).is_err());
    Ok(())
}
