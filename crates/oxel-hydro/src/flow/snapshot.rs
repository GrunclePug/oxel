//! Between steps, preserve the agenda, rows and pending flux on each face.
//! Rebuild the spatial index and links. Work buffers and CPU-specific kernels
//! are local to the process that resumes the simulation.
use super::{Alone, Flow, ties};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};

pub fn serialize<S: Serializer>(flow: &Flow, out: S) -> Result<S::Ok, S::Error> {
    (
        flow.cell,
        flow.now,
        &flow.chunks,
        &flow.agenda,
        flow.endless,
        &flow.touched,
        &flow.presses,
        flow.crowded,
        flow.brakes,
        flow.waves,
        flow.together,
        flow.done,
    )
        .serialize(out)
}

pub fn deserialize<'de, D: Deserializer<'de>>(input: D) -> Result<Flow, D::Error> {
    let (
        cell,
        now,
        chunks,
        agenda,
        endless,
        touched,
        presses,
        crowded,
        brakes,
        waves,
        together,
        done,
    ) = Deserialize::deserialize(input)?;
    let mut f = Flow::new(cell, now);
    f.chunks = chunks;
    f.agenda = agenda;
    f.endless = endless;
    f.touched = touched;
    f.presses = presses;
    f.crowded = crowded;
    f.brakes = brakes;
    f.waves = waves;
    f.together = together;
    f.done = done;
    let mut all = Vec::new();
    for (slot, chunk) in f.chunks.iter().enumerate() {
        if let Some(c) = chunk {
            if c.place.level >= 32 || f.places.insert(c.place, slot as u32).is_some() {
                return Err(D::Error::custom("invalid flow chunk"));
            }
            all.push(c.place);
        }
    }
    ties::renew(&mut f.ties, &f.chunks, &f.places, &all, endless, &Alone);
    Ok(f)
}

/// Fixed grids can exceed the array sizes implemented directly by serde.
pub mod array {
    use super::*;
    pub fn serialize<T: Serialize, S: Serializer, const N: usize>(
        a: &[T; N],
        out: S,
    ) -> Result<S::Ok, S::Error> {
        a.as_slice().serialize(out)
    }
    pub fn deserialize<'de, T: Deserialize<'de>, D: Deserializer<'de>, const N: usize>(
        input: D,
    ) -> Result<[T; N], D::Error> {
        Vec::<T>::deserialize(input)?
            .try_into()
            .map_err(|_| D::Error::custom("wrong grid size"))
    }
}
pub(super) mod optional {
    use super::*;
    pub fn serialize<T: Serialize, S: Serializer, const N: usize>(
        a: &Option<Box<[T; N]>>,
        out: S,
    ) -> Result<S::Ok, S::Error> {
        a.as_ref().map(|v| v.as_slice()).serialize(out)
    }
    pub fn deserialize<'de, T: Deserialize<'de>, D: Deserializer<'de>, const N: usize>(
        input: D,
    ) -> Result<Option<Box<[T; N]>>, D::Error> {
        Option::<Box<[T]>>::deserialize(input)?
            .map(|v| {
                v.try_into()
                    .map_err(|_| D::Error::custom("wrong grid size"))
            })
            .transpose()
    }
}
pub(super) mod pair {
    use super::super::kernel::Pair;
    use super::*;
    pub fn serialize<S: Serializer>(a: &Pair, out: S) -> Result<S::Ok, S::Error> {
        a.each_ref().map(|row| row.as_slice()).serialize(out)
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(input: D) -> Result<Pair, D::Error> {
        let [x, z] = <[Vec<f64>; 2]>::deserialize(input)?;
        let row = |v: Vec<f64>| v.try_into().map_err(|_| D::Error::custom("wrong row size"));
        Ok([row(x)?, row(z)?])
    }
}
