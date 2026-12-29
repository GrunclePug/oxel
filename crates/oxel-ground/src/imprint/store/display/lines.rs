//! Follow occupied cells a line at a time. A run of tread tends to
//! repeat the last value. The two differences beside the next sample
//! tell us whether to expect a steady stretch or another edge.
use super::*;
use oxel_systems::state::range::{Decoder, Encoder};

const MODELS: usize = 128;

/// One-based indices into the host or guest's own array. The order of
/// that array need not match; only the addresses go on the wire.
pub(super) struct Lines(pub [u16; CELLS]);

impl Lines {
    fn rows(&self) -> impl Iterator<Item = usize> + '_ {
        self.0.iter().filter_map(|&i| usize::from(i).checked_sub(1))
    }

    fn walk(
        &self,
        mut visit: impl FnMut(usize, usize, usize, i32) -> io::Result<i32>,
    ) -> io::Result<()> {
        // Walk along Z in the columns that contain a changed cell.
        // This also predicts across cell boundaries. A missing cell
        // supplies zero at both ends, identically on both machines.
        let mut previous = [0; EDGE];
        let scale = |v: i32| match v.abs() {
            0 => 0,
            1 => 1,
            2..=3 => 2,
            _ => 3,
        };
        let mut occupied = 0u16;
        for (i, &row) in self.0.iter().enumerate() {
            if row != 0 {
                occupied |= 1 << (i % SIDE);
            }
        }
        for x in 0..EDGE {
            if occupied & (1 << (x / IMPRINT_TEXELS)) == 0 {
                if x.is_multiple_of(IMPRINT_TEXELS) {
                    previous.fill(0);
                }
                continue;
            }
            let (mut last, mut behind, mut diagonal) = (0, 0, 0);
            for (z, col) in previous
                .as_chunks_mut::<IMPRINT_TEXELS>()
                .0
                .iter_mut()
                .enumerate()
            {
                let row = self.0[z * SIDE + x / IMPRINT_TEXELS];
                if row == 0 {
                    diagonal = col[IMPRINT_TEXELS - 1];
                    col.fill(0);
                    (last, behind) = (0, 0);
                    continue;
                }
                for (j, left) in col.iter_mut().enumerate() {
                    let at = j * IMPRINT_TEXELS + x % IMPRINT_TEXELS;
                    let model = 32 * usize::from(last != 0)
                        + 8 * scale(*left - diagonal)
                        + 2 * scale(last - behind)
                        + usize::from(last != diagonal);
                    let v = visit(usize::from(row - 1), at, model, last)?;
                    (behind, last, diagonal) = (last, v, *left);
                    *left = v;
                }
            }
        }
        Ok(())
    }

    pub fn write(&self, cells: &[Cell], out: &mut Vec<u8>) {
        let size = (out.len() - 3) as u16;
        out[1..3].copy_from_slice(&size.to_le_bytes());
        let n = self.rows().count();
        if n == 0 {
            return;
        }
        let pass = out[0];
        let start = out.len();
        let mut code = Encoder::appending(std::mem::take(out), MODELS);
        let get = |i: usize, j: usize| {
            let t = cells[i].texels[j];
            if pass == DETAIL {
                t.detail()
            } else if pass & BROAD != 0 {
                t.broad()
            } else {
                t
            }
        };
        for lane in 0..if pass == DETAIL { 1 } else { 2 } {
            self.walk(|i, j, ctx, pred| {
                let t = get(i, j);
                let v = if lane == 0 {
                    i32::from(t.0 & 31)
                } else if pass & BROAD != 0 {
                    t.steps() / 9
                } else {
                    t.steps()
                };
                code.delta(lane * 64 + ctx, v - pred);
                Ok(v)
            })
            .expect("writing a known cell");
        }
        *out = code.finish();
        if out.len() - start >= n * TEXELS * 2 {
            // No image, however noisy, can cost more than dense words.
            out.truncate(start);
            out[0] |= DENSE;
            for i in self.rows() {
                for j in 0..TEXELS {
                    out.extend(get(i, j).0.to_le_bytes());
                }
            }
        }
    }

    pub fn read(&self, cells: &mut [Cell], pass: u8, body: &[u8]) -> io::Result<()> {
        let n = self.rows().count();
        if n == 0 {
            return if body.is_empty() && pass & (DENSE | DETAIL) == 0 {
                Ok(())
            } else {
                Err(invalid("unexpected image without print shapes"))
            };
        }
        let dense = pass & DENSE != 0;
        let pass = pass & !DENSE;
        if dense && body.len() != n * TEXELS * 2 || !dense && body.len() >= n * TEXELS * 2 {
            return Err(invalid("wrong print image size"));
        }
        if dense {
            for (i, row) in self.rows().zip(body.as_chunks::<{ TEXELS * 2 }>().0) {
                for (t, &word) in cells[i].texels.iter_mut().zip(row.as_chunks::<2>().0) {
                    let sample = Texel(u16::from_le_bytes(word));
                    if pass & BROAD != 0 && sample != sample.broad() {
                        return Err(invalid("invalid print centre"));
                    }
                    if pass == DETAIL {
                        t.refine(sample)?;
                    } else {
                        *t = sample;
                    }
                }
            }
        } else {
            let mut code = Decoder::reader(body, MODELS);
            for lane in 0..if pass == DETAIL { 1 } else { 2 } {
                self.walk(|i, j, ctx, pred| {
                    let v = pred + code.delta(lane * 64 + ctx, 0);
                    let t = &mut cells[i].texels[j];
                    if pass == DETAIL {
                        t.refine(Texel(v as u16))?;
                    } else if lane == 0 {
                        if !(0..32).contains(&v) {
                            return Err(invalid("invalid mark"));
                        }
                        *t = Texel(v as u16);
                    } else {
                        let h = if pass & BROAD != 0 { v * 9 } else { v };
                        if !(0..2048).contains(&(h + Texel::DEEP)) {
                            return Err(invalid("invalid relief"));
                        }
                        *t = t.height_at(h);
                    }
                    Ok(v)
                })?;
            }
            code.finish()?;
        }
        for i in self.rows() {
            cells[i].measure();
        }
        Ok(())
    }
}
