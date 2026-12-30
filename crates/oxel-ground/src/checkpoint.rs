//! Binary snapshots between ticks. Variable length records always carry their version.
pub(crate) mod fixed {
    use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};
    pub fn serialize<T: Serialize, S: Serializer, const N: usize>(
        values: &[T; N],
        s: S,
    ) -> Result<S::Ok, S::Error> {
        values.as_slice().serialize(s)
    }
    pub fn deserialize<'de, T: Deserialize<'de>, D: Deserializer<'de>, const N: usize>(
        d: D,
    ) -> Result<Box<[T; N]>, D::Error> {
        let v = Box::<[T]>::deserialize(d)?;
        v.try_into()
            .map_err(|_| D::Error::custom("wrong number of cells"))
    }
}

pub(crate) mod members {
    use crate::atlas::KeyMap;
    use serde::{Serialize, Serializer};
    pub fn serialize<S: Serializer>(v: &KeyMap<usize>, s: S) -> Result<S::Ok, S::Error> {
        v.iter()
            .collect::<std::collections::BTreeMap<_, _>>()
            .serialize(s)
    }
    pub fn deserialize<'de, D: serde::Deserializer<'de>>(d: D) -> Result<KeyMap<usize>, D::Error> {
        serde::Deserialize::deserialize(d)
    }
}

use std::io;

pub(crate) fn invalid(message: impl ToString) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.to_string())
}

pub(crate) fn take<'a, T: serde::Deserialize<'a>>(input: &mut &'a [u8]) -> io::Result<T> {
    let (value, rest) = postcard::take_from_bytes(input).map_err(invalid)?;
    *input = rest;
    Ok(value)
}

/// One declaration fixes field order for both directions. The destination
/// already has its own generator, handles, and empty scratch buffers.
macro_rules! fields {
    ($type:ty, $($name:ident),+ $(,)?) => {
        impl $type {
            pub(crate) fn write_fields(&self, mut out: Vec<u8>) -> std::io::Result<Vec<u8>> {
                $(out = postcard::to_extend(&self.$name, out).map_err($crate::checkpoint::invalid)?;)+
                Ok(out)
            }
            pub(crate) fn read_fields(&mut self, input: &mut &[u8]) -> std::io::Result<()> {
                $(self.$name = $crate::checkpoint::take(input)?;)+
                Ok(())
            }
        }
    };
}
pub(crate) use fields;
