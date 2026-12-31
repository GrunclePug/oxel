//! Wheel transforms are for drawing. Store millimetre offsets from the
//! exact chassis point so accuracy is independent of world coordinates.
use super::{Location, Pose};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

#[derive(Serialize, Deserialize)]
struct Picture {
    at: Location,
    turn: [f64; 4],
    velocity: [f64; 3],
    hubs: Vec<([i32; 3], [i16; 4])>,
    stand: u8,
    asleep: bool,
}

pub(super) fn serialize<S: Serializer>(p: &Pose, s: S) -> Result<S::Ok, S::Error> {
    Picture {
        at: p.at,
        turn: p.turn,
        velocity: p.velocity,
        hubs: p
            .hubs
            .iter()
            .map(|(at, q)| {
                (
                    at.relative_to(p.at).map(|x| (x * 1000.).round() as i32),
                    q.map(|x| (x * 32767.).round() as i16),
                )
            })
            .collect(),
        stand: p.stand,
        asleep: p.asleep,
    }
    .serialize(s)
}

pub(super) fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Pose, D::Error> {
    let p = Picture::deserialize(d)?;
    let mut hubs = Vec::with_capacity(p.hubs.len());
    for (offset, q) in p.hubs {
        let turn = glam::DQuat::from_array(q.map(f64::from));
        if turn.length_squared() == 0. {
            return Err(serde::de::Error::custom("missing wheel orientation"));
        }
        hubs.push((
            p.at.translated(offset.map(|v| f64::from(v) / 1000.)),
            turn.normalize().to_array(),
        ));
    }
    Ok(Pose {
        at: p.at,
        turn: p.turn,
        velocity: p.velocity,
        hubs,
        stand: p.stand,
        asleep: p.asleep,
    })
}
