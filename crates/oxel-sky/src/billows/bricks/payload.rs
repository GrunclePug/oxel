//! The per-cube payload for a region or a client. The owner supplies the world,
//! address and revision. An untouched cube has no payload. The parent comes
//! first so a distant reader can stop after the time and three totals.
use super::*;

const FORMAT: u8 = 1;
const FINE: u16 = 1 << 15;
const BYTES: usize = 2 + size_of::<Cell>();

fn take<const N: usize>(from: &mut &[u8]) -> Option<[u8; N]> {
    let (bytes, rest) = from.split_first_chunk()?;
    *from = rest;
    Some(*bytes)
}

impl Bricks {
    pub fn changed_since(&self, version: u64) -> impl Iterator<Item = (Key, u64)> + '_ {
        self.cubes
            .iter()
            .filter(move |c| c.revision > version)
            .map(|c| (c.key, c.revision))
    }

    /// Append the cloud part of one change. A leaf lists just its nonzero
    /// cells in increasing order. A mixed cube needs only 35 bytes.
    pub fn write(&self, key: Key, out: &mut Vec<u8>) -> bool {
        let Some(i) = self.find(key) else {
            return false;
        };
        let cube = &self.cubes[i];
        out.push(FORMAT);
        out.extend_from_slice(&cube.touched.to_le_bytes());
        for value in cube.total {
            out.extend_from_slice(&value.to_le_bytes());
        }
        let count_at = out.len();
        out.extend_from_slice(&[0; 2]);
        if let Some(slot) = cube.leaf {
            let mut count = FINE;
            for (i, cell) in self.leaves[slot].iter().enumerate() {
                if *cell == [0.; 3] {
                    continue;
                }
                out.extend_from_slice(&(i as u16).to_le_bytes());
                for value in cell {
                    out.extend_from_slice(&value.to_le_bytes());
                }
                count += 1;
            }
            out[count_at..count_at + 2].copy_from_slice(&count.to_le_bytes());
        }
        true
    }

    /// Validate a complete change before touching the resident copy. The
    /// loader orders revisions. Restoring here wakes the local GPU reader.
    pub fn restore(&mut self, key: Key, mut data: &[u8]) -> Option<()> {
        if self.limit == 0
            || key.iter().any(|v| v.unsigned_abs() > 1 << 48)
            || take::<1>(&mut data)?[0] != FORMAT
        {
            return None;
        }
        let touched = f64::from_le_bytes(take(&mut data)?);
        let mut total = [0.; 3];
        for v in &mut total {
            *v = f64::from_le_bytes(take(&mut data)?);
        }
        let header = u16::from_le_bytes(take(&mut data)?);
        let fine = header & FINE != 0;
        let count = usize::from(header & !FINE);
        if !touched.is_finite()
            || !total.into_iter().all(f64::is_finite)
            || count > CELLS
            || data.len() != count * BYTES
            || (!fine && count != 0)
            || (fine && self.leaves.is_empty())
        {
            return None;
        }
        // Two short passes keep a malformed record from touching a live
        // cube, without needing a second leaf to decode it.
        let read = |mut bytes: &[u8]| -> Option<(usize, Cell)> {
            let n = usize::from(u16::from_le_bytes(take(&mut bytes)?));
            let mut cell = [0.; 3];
            for v in &mut cell {
                *v = f64::from_le_bytes(take(&mut bytes)?);
            }
            Some((n, cell))
        };
        let i = if fine {
            let mut last = None;
            let mut sums = [0.; 3];
            let mut scale = [0.; 3];
            for part in data.as_chunks::<BYTES>().0 {
                let (n, cell) = read(part)?;
                if n >= CELLS
                    || last.is_some_and(|i| i >= n)
                    || cell == [0.; 3]
                    || !cell.into_iter().all(f64::is_finite)
                {
                    return None;
                }
                last = Some(n);
                for k in 0..3 {
                    sums[k] += cell[k];
                    scale[k] += cell[k].abs();
                }
            }
            for k in 0..3 {
                // The order of many additions in the air differs from
                // the order of the cells in a record.
                if !scale[k].is_finite() || (sums[k] - total[k]).abs() > 1e-9 * scale[k].max(1.) {
                    return None;
                }
            }
            let i = self.stir(key, touched);
            let cells = Arc::make_mut(&mut self.leaves[self.cubes[i].leaf?]);
            cells.fill([0.; 3]);
            for part in data.as_chunks::<BYTES>().0 {
                let (n, cell) = read(part)?;
                cells[n] = cell;
            }
            i
        } else {
            // Loading a parent must never borrow another cube's fine slot.
            let i = self.find(key).unwrap_or_else(|| self.insert(key));
            self.mix(i);
            self.revision += 1;
            self.cubes[i].revision = self.revision;
            self.cubes[i].touched = touched;
            i
        };
        self.cubes[i].total = total;
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loading_a_parent_leaves_the_only_fine_cube_alone() {
        let mut world = Bricks::new(112 * 1024);
        let mut source = Bricks::new(112 * 1024);
        let jet = Gust {
            after: 0.,
            lasts: 1.,
            blow: Blow {
                at: [25., 25., 25.],
                wide: 50.,
                heat: 1e10,
                ..Blow::default()
            },
        };
        world.deposit(jet, 0.);
        let first = world.dry([0; 3]);
        source.deposit(jet, 0.);
        source.settle(MIXED);
        let mut bytes = Vec::new();
        source.write([0; 3], &mut bytes);
        world.restore([1, 0, 0], &bytes).unwrap();
        assert_eq!(world.dry([0; 3]), first);
        assert_eq!(world.dry([16, 0, 0]), first / CELLS as f32);
        assert!(world.restore([i64::MAX; 3], &bytes).is_none());
    }

    #[test]
    fn changed_cubes_round_trip_without_a_frame() {
        let mut world = Bricks::new(1 << 20);
        let mut other = Bricks::new(1 << 20);
        let jet = Gust {
            after: 0.,
            lasts: 1.,
            blow: Blow {
                at: [-25., 25., 3025.],
                wide: 70.,
                heat: 1e10,
                vapour: 12.,
                ..Blow::default()
            },
        };
        world.deposit(jet, 0.);
        let saved = world.clone();
        let cell = [-1, 0, 60];
        let first = world.dry(cell);
        let mut since = 0;
        for time in [1., MIXED] {
            world.settle(time);
            let mut seen = 0;
            for (key, version) in world.changed_since(since) {
                assert!(version > since);
                let mut bytes = Vec::new();
                assert!(world.write(key, &mut bytes));
                if time >= MIXED {
                    assert_eq!(bytes.len(), 35);
                }
                other.restore(key, &bytes).unwrap();
                let mut encoded = Vec::new();
                assert!(other.write(key, &mut encoded));
                assert_eq!(bytes, encoded);
                if time < MIXED {
                    let mut corrupt = bytes.clone();
                    corrupt[9..17].copy_from_slice(&1e30_f64.to_le_bytes());
                    assert!(other.restore(key, &corrupt).is_none());
                }
                bytes.pop();
                assert!(other.restore(key, &bytes).is_none());
                seen += 1;
            }
            assert!(seen > 0);
            assert_eq!(other.dry(cell), world.dry(cell));
            since = world.generation();
            assert_eq!(world.changed_since(since).count(), 0);
        }
        assert_eq!(saved.dry(cell), first);
        assert!(world.dry(cell) < first);
    }
}
