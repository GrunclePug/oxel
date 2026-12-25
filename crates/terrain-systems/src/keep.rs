//! Saving. One method writes and reads, so the two can never disagree.
use crate::slots::AnyInbox;
use std::collections::BTreeMap;

/// Records values, or plays them back into place, bit by bit.
#[derive(Default)]
pub struct Tape {
    pub(crate) bytes: Vec<u8>,
    pub(crate) at: usize,
    pub(crate) plays: bool,
    pub(crate) torn: bool,
    pub(crate) refused: Option<&'static str>,
}
impl Tape {
    /// True while loading.
    pub fn plays(&self) -> bool {
        self.plays
    }
    /// Say why a value cannot be saved. The save then fails with this and nothing
    /// is harmed.
    pub fn refuse(&mut self, why: &'static str) {
        self.refused = Some(why)
    }
    pub fn raw(&mut self, bytes: &mut [u8]) {
        if !self.plays {
            self.bytes.extend_from_slice(bytes);
        } else if let Some(from) = self.bytes.get(self.at..).and_then(|b| b.get(..bytes.len())) {
            bytes.copy_from_slice(from);
            self.at += bytes.len();
        } else {
            bytes.fill(0);
            self.torn = true;
        }
    }
}

/// A value that can go on a [`Tape`]. [`keep!`](crate::keep) writes it for a struct.
pub trait Keep: Send + Sync + 'static {
    fn keep(&mut self, tape: &mut Tape);
    #[doc(hidden)]
    fn inbox(&mut self) -> Option<&mut dyn AnyInbox> {
        None
    }
}
#[macro_export]
macro_rules! keep {
    ($t:ty { $($field:ident),* $(,)? }) => {
        impl $crate::Keep for $t { fn keep(&mut self, tape: &mut $crate::Tape) { $($crate::Keep::keep(&mut self.$field, tape);)* } }
    };
}
macro_rules! numbers { ($($t:ty)*) => { $(impl Keep for $t {
    fn keep(&mut self, tape: &mut Tape) {
        let mut bytes = self.to_le_bytes();
        tape.raw(&mut bytes);
        *self = <$t>::from_le_bytes(bytes);
    }
})* } }
numbers!(f64 f32 i8 u8 i32 u32 i64 u64 i128 u128);
impl Keep for bool {
    fn keep(&mut self, tape: &mut Tape) {
        let mut byte = u8::from(*self);
        byte.keep(tape);
        *self = byte != 0;
    }
}
impl Keep for usize {
    fn keep(&mut self, tape: &mut Tape) {
        let mut wide = *self as u64;
        wide.keep(tape);
        *self = wide as usize;
    }
}
impl<T: Keep, const N: usize> Keep for [T; N] {
    fn keep(&mut self, tape: &mut Tape) {
        self.iter_mut().for_each(|v| v.keep(tape))
    }
}
impl<T: Keep + Default> Keep for Vec<T> {
    fn keep(&mut self, tape: &mut Tape) {
        let mut n = self.len();
        n.keep(tape);
        if tape.plays {
            self.clear();
            while self.len() < n && !tape.torn {
                let mut v = T::default();
                v.keep(tape);
                self.push(v);
            }
        } else {
            self.iter_mut().for_each(|v| v.keep(tape));
        }
    }
}
impl Keep for String {
    fn keep(&mut self, tape: &mut Tape) {
        let mut bytes = std::mem::take(self).into_bytes();
        bytes.keep(tape);
        *self = String::from_utf8(bytes).unwrap_or_else(|_| {
            tape.torn = true;
            String::new()
        });
    }
}
impl<T: Keep + Default> Keep for Option<T> {
    fn keep(&mut self, tape: &mut Tape) {
        let mut some = self.is_some();
        some.keep(tape);
        if tape.plays {
            *self = some.then(T::default)
        }
        if let Some(v) = self {
            v.keep(tape)
        }
    }
}
impl<A: Keep, B: Keep> Keep for (A, B) {
    fn keep(&mut self, tape: &mut Tape) {
        self.0.keep(tape);
        self.1.keep(tape);
    }
}
impl<K: Keep + Default + Ord + Clone, V: Keep + Default> Keep for BTreeMap<K, V> {
    fn keep(&mut self, tape: &mut Tape) {
        let mut all: Vec<(K, V)> = std::mem::take(self).into_iter().collect();
        all.keep(tape);
        *self = all.into_iter().collect();
    }
}
