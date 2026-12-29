//! Byte range coding for small signed changes in a view. The caller
//! supplies a bounded number of symbols and chooses a model from already
//! decoded neighbours. Each model counts the answers to yes/no questions.
//! A packet starts from fresh counts and ends at the low end of its final
//! interval. Reading the exact end detects short and trailing data.
use super::invalid;
use std::io;

// A nonzero change has a sign, a leading one and up to twelve low
// bits. Only the sign, zero and length depend on the local model.
const LOW_BITS: usize = 12;
const LOW_MODELS: usize = (1 + LOW_BITS) * LOW_BITS;
const PER_MODEL: usize = 2 + LOW_BITS;

pub type Encoder = Code<'static, false>;
pub type Decoder<'a> = Code<'a, true>;

/// Share the decision order between encoding and decoding. Pass a
/// fixed model count chosen by the format, independent of packet data.
pub struct Code<'a, const READ: bool> {
    lo: u32,
    hi: u32,
    bytes: Vec<u8>,
    input: &'a [u8],
    word: u32,
    short: bool,
    counts: Vec<[u16; 2]>,
}

impl Encoder {
    pub fn writer(models: usize) -> Self {
        Self::start(&[], models)
    }

    /// Continue in an existing packet, after its uncompressed header.
    pub fn appending(bytes: Vec<u8>, models: usize) -> Self {
        Self {
            bytes,
            ..Self::writer(models)
        }
    }

    pub fn finish(mut self) -> Vec<u8> {
        self.bytes.extend(self.lo.to_be_bytes());
        self.bytes
    }
}

impl<'a> Decoder<'a> {
    pub fn reader(input: &'a [u8], models: usize) -> Self {
        let mut code = Self::start(input, models);
        for _ in 0..4 {
            code.read();
        }
        code
    }
    /// Require the canonical endpoint after the specified symbol count.
    pub fn finish(self) -> io::Result<()> {
        if self.short || !self.input.is_empty() || self.word != self.lo {
            return Err(invalid("incomplete or extra range data"));
        }
        Ok(())
    }
}

impl<'a, const READ: bool> Code<'a, READ> {
    fn start(input: &'a [u8], models: usize) -> Self {
        Self {
            lo: 0,
            hi: u32::MAX,
            input,
            bytes: vec![],
            word: 0,
            short: false,
            counts: vec![[1, 1]; LOW_MODELS + models * PER_MODEL],
        }
    }

    fn read(&mut self) {
        self.word <<= 8;
        if let Some((&next, rest)) = self.input.split_first() {
            self.word |= u32::from(next);
            self.input = rest;
        } else {
            self.short = true;
        }
    }

    #[inline]
    fn bit(&mut self, model: usize, send: bool) -> bool {
        // Both weights stay positive. The magnitude of their sum is
        // bounded by periodically halving them, rounding up.
        let count = &mut self.counts[model];
        let [a, b] = *count;
        let cut = self.lo + (u64::from(self.hi - self.lo) * u64::from(a) / u64::from(a + b)) as u32;
        let right = if READ { self.word > cut } else { send };
        if right {
            self.lo = cut + 1;
        } else {
            self.hi = cut;
        }
        count[usize::from(right)] += 4;
        if a + b > 256 {
            *count = count.map(|v| v.div_ceil(2));
        }
        // Any common leading byte is now final.
        while self.lo ^ self.hi < 1 << 24 {
            if READ {
                self.read();
            } else {
                self.bytes.push((self.lo >> 24) as u8);
            }
            self.lo <<= 8;
            self.hi = self.hi << 8 | 255;
        }
        right
    }

    /// Write a change in -8191..=8191, or recover one (pass zero).
    /// Model the zero, sign and length separately for each context.
    /// The low bits share counts across contexts.
    #[inline]
    pub fn delta(&mut self, model: usize, send: i32) -> i32 {
        debug_assert!(send.unsigned_abs() < 1 << (LOW_BITS + 1));
        let m = LOW_MODELS + model * PER_MODEL;
        if self.bit(m, send == 0) {
            return 0;
        }
        let negative = self.bit(m + 1, send < 0);
        let n = send.unsigned_abs();
        let mut k = 0;
        while k < LOW_BITS && self.bit(m + 2 + k, n >> k > 1) {
            k += 1;
        }
        let mut num = 1;
        for j in (0..k).rev() {
            num = num * 2 + i32::from(self.bit(k * LOW_BITS + j, n & (1 << j) != 0));
        }
        if negative { -num } else { num }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn signed_steps_round_trip_and_require_a_complete_stream() -> io::Result<()> {
        let mut w = Encoder::writer(3);
        for n in -8191_i32..=8191 {
            w.delta(n.rem_euclid(3) as usize, n);
        }
        let data = w.finish();
        let mut r = Decoder::reader(&data, 3);
        for n in -8191_i32..=8191 {
            assert_eq!(r.delta(n.rem_euclid(3) as usize, 0), n);
        }
        r.finish()?;
        let mut w = Encoder::writer(1);
        for _ in 0..1000 {
            w.delta(0, 0);
        }
        w.delta(0, -8191);
        let mut bytes = w.finish();
        let read = |data: &[u8]| {
            let mut r = Decoder::reader(data, 1);
            for _ in 0..=1000 {
                r.delta(0, 0);
            }
            r.finish()
        };
        read(&bytes)?;
        for k in 0..bytes.len() {
            assert!(read(&bytes[..k]).is_err());
        }
        bytes.push(0);
        assert!(read(&bytes).is_err());
        assert!(read(&[255; 128]).is_err());
        Ok(())
    }
}
