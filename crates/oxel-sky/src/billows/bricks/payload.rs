//! The per-cube payload for a region or a client. The owner supplies the world,
//! address and commit. An untouched cube has no payload. The parent comes
//! first so a distant reader can stop after the time and three totals.
use super::*;

const PLAIN: u8 = 1;
const WITH_REMAINDER: u8 = 2;
const FINE: u16 = 1 << 15;
const BYTES: usize = 2 + size_of::<Cell>();

/// Three separate signed Add quantities, each one little-endian i64 per
/// cube. Heat (J), added vapour (mg), drops displaced outwards (mg).
/// Only the totals count. Fine cells describe where those amounts are.
pub type Amounts = [i64; 3];

fn units([heat, vapour, pushed]: Cell) -> Cell {
    [heat, vapour * 1e6, pushed * 1e6]
}

fn floor(value: f64) -> Option<i64> {
    // i64::MAX rounds up to 2^63 as f64. Never saturate an amount.
    (i64::MIN as f64..-(i64::MIN as f64))
        .contains(&value)
        .then(|| value.floor() as i64)
}

fn check_amounts(values: Cell, amounts: Amounts) -> Option<()> {
    for (value, amount) in values.into_iter().zip(amounts) {
        if amount != floor(value)? && amount != floor(value.ceil())? {
            return None;
        }
    }
    Some(())
}

#[derive(Clone, Copy, Default)]
struct Share {
    index: usize,
    parent: Amounts,
    amounts: Amounts,
}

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

    /// Append complete Add values in key order. Pair each with [Self::write]
    /// from this same snapshot as a Replace in one world commit. Supply is
    /// the named input since `generation`, with zero for displaced drops.
    ///
    /// Pin the fractional cubes that balanced earlier commits across ticks.
    /// Read their Add values and those of dirty cubes from the same parent,
    /// returning Some([0; 3]) for untouched air and None on a read failure.
    /// Only dirty cubes and changed allocations are emitted. A missing read
    /// or impossible balance leaves the batch untouched.
    pub fn amounts_since(
        &self,
        generation: u64,
        supply: [i128; 3],
        mut parent: impl FnMut(Key) -> Option<Amounts>,
        out: &mut Vec<(Key, Amounts)>,
    ) -> Option<()> {
        if supply[2] != 0 {
            return None;
        }
        let mut work = [Share::default(); MAX_KEYS];
        let mut dirty = 0;
        for (index, cube) in self.cubes.iter().enumerate() {
            if cube.revision > generation {
                work[dirty] = Share {
                    index,
                    parent: parent(cube.key)?,
                    amounts: [0; 3],
                };
                dirty += 1;
            }
        }
        if dirty == 0 {
            return (supply == [0; 3]).then_some(());
        }

        let mut count = dirty;
        for (k, added) in supply.into_iter().enumerate() {
            if self.apportion(&mut work[..dirty], k, added).is_some() {
                continue;
            }
            // Old rounding errors need not cancel within the dirty subset.
            // Only widen a band that cannot balance on its own.
            if count == dirty {
                for (index, cube) in self.cubes.iter().enumerate() {
                    if cube.revision > generation {
                        continue;
                    }
                    let values = units(cube.total);
                    if values.iter().any(|v| v.fract() != 0.) {
                        let amounts = parent(cube.key)?;
                        check_amounts(values, amounts)?;
                        work[count] = Share {
                            index,
                            parent: amounts,
                            amounts,
                        };
                        count += 1;
                    }
                }
            }
            self.apportion(&mut work[..count], k, added)?;
        }
        let batch = &mut work[..count];
        batch.sort_unstable_by_key(|s| self.cubes[s.index].key);
        out.extend(batch.iter().filter_map(|s| {
            let cube = &self.cubes[s.index];
            (cube.revision > generation || s.amounts != s.parent).then_some((cube.key, s.amounts))
        }));
        Some(())
    }

    fn apportion(&self, work: &mut [Share], k: usize, added: i128) -> Option<()> {
        // Rank separately so the dirty prefix stays intact for the next band.
        let mut rank = [(0usize, 0.); MAX_KEYS];
        let mut count = 0;
        let mut extra = added;
        for (i, s) in work.iter_mut().enumerate() {
            let value = units(self.cubes[s.index].total)[k];
            s.amounts[k] = floor(value)?;
            extra = extra.checked_add(i128::from(s.parent[k]) - i128::from(s.amounts[k]))?;
            let fraction = value - value.floor();
            if fraction > 0. {
                rank[count] = (i, fraction);
                count += 1;
            }
        }
        let extra = usize::try_from(extra).ok()?;
        if extra > count {
            return None;
        }
        let rank = &mut rank[..count];
        let key = |i: usize| self.cubes[work[i].index].key;
        rank.sort_unstable_by(|a, b| b.1.total_cmp(&a.1).then_with(|| key(a.0).cmp(&key(b.0))));
        for &(i, _) in &rank[..extra] {
            work[i].amounts[k] = work[i].amounts[k].checked_add(1)?;
        }
        Some(())
    }

    /// Append the cloud part of one change. A leaf lists just its nonzero
    /// cells in increasing order. A mixed cube needs 35 bytes plus
    /// 24 when it carries a rounding remainder into the next tick.
    pub fn write(&self, key: Key, out: &mut Vec<u8>) -> bool {
        let Some(i) = self.find(key) else {
            return false;
        };
        let cube = &self.cubes[i];
        let carry = cube.remainder != [0.; 3];
        out.push(if carry { WITH_REMAINDER } else { PLAIN });
        out.extend_from_slice(&cube.touched.to_le_bytes());
        for value in cube.total {
            out.extend_from_slice(&value.to_le_bytes());
        }
        if carry {
            for value in cube.remainder {
                out.extend_from_slice(&value.to_le_bytes());
            }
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
    pub fn restore(&mut self, key: Key, data: &[u8]) -> Option<()> {
        self.decode(key, data, None)
    }

    /// Check the store's three Add bands against the full-precision Replace
    /// payload before installing either a mixed cube or a fine one.
    pub fn restore_checked(&mut self, key: Key, data: &[u8], amounts: Amounts) -> Option<()> {
        self.decode(key, data, Some(amounts))
    }

    fn decode(&mut self, key: Key, mut data: &[u8], amounts: Option<Amounts>) -> Option<()> {
        if self.limit == 0 || key.iter().any(|v| v.unsigned_abs() > 1 << 48) {
            return None;
        }
        let version = take::<1>(&mut data)?[0];
        if !matches!(version, PLAIN | WITH_REMAINDER) {
            return None;
        }
        let touched = f64::from_le_bytes(take(&mut data)?);
        let mut total = [0.; 3];
        for v in &mut total {
            *v = f64::from_le_bytes(take(&mut data)?);
        }
        let mut remainder = [0.; 3];
        if version == WITH_REMAINDER {
            for (v, sum) in remainder.iter_mut().zip(total) {
                *v = f64::from_le_bytes(take(&mut data)?);
                if !v.is_finite() || v.abs() > f64::EPSILON * sum.abs() {
                    return None;
                }
            }
            if remainder == [0.; 3] {
                return None;
            }
        }
        if let Some(amounts) = amounts {
            check_amounts(units(total), amounts)?;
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
        self.cubes[i].remainder = remainder;
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn untouched(_: Key) -> Option<Amounts> {
        Some([0; 3])
    }

    #[test]
    fn sustained_heat_balances_each_world_commit() {
        let mut world = Bricks::new(24 << 20);
        let mut batch = Vec::new();
        let joules = 90_000_000_000i64;
        for second in 0..180 {
            let cursor = world.generation();
            world.deposit(
                Gust {
                    after: 0.,
                    lasts: 1.,
                    blow: Blow {
                        at: [400.3, 400.7, 1200.1],
                        wide: 240.,
                        heat: joules as f64,
                        ..Blow::default()
                    },
                },
                second as f64,
            );
            batch.clear();
            let parent = second * joules;
            world
                .amounts_since(
                    cursor,
                    [joules.into(), 0, 0],
                    |_| Some([parent, 0, 0]),
                    &mut batch,
                )
                .unwrap_or_else(|| panic!("unbalanced after {} seconds", second + 1));
            assert_eq!(batch, [([0, 0, 1], [parent + joules, 0, 0])]);
        }
    }

    #[test]
    fn a_sustained_jet_across_a_face_balances_after_reload() {
        let mut world = Bricks::new(1 << 20);
        let mut parent = [[0; 3]; 2];
        let mut batch = Vec::new();
        let jet = Gust {
            after: 0.,
            lasts: 1. / 60.,
            blow: Blow {
                at: [600.1, 400.7, 1200.1],
                wide: 240.,
                heat: 9e10,
                ..Blow::default()
            },
        };
        for tick in 1..=6000 {
            let cursor = world.generation();
            world.deposit(jet, f64::from(tick) / 60.);
            batch.clear();
            world
                .amounts_since(
                    cursor,
                    [1_500_000_000, 0, 0],
                    |[x, _, _]| Some(parent[x as usize]),
                    &mut batch,
                )
                .unwrap_or_else(|| panic!("unbalanced at tick {tick}"));
            assert_eq!(batch.len(), 2);
            for &([x, _, _], amounts) in &batch {
                parent[x as usize] = amounts;
            }
            assert_eq!(parent[0][0] + parent[1][0], i64::from(tick) * 1_500_000_000);
            if tick == 3000 {
                let mut fresh = Bricks::new(1 << 20);
                for &(key, amounts) in &batch {
                    let mut bytes = Vec::new();
                    assert!(world.write(key, &mut bytes));
                    assert_eq!(bytes[0], WITH_REMAINDER);
                    let mut invalid = bytes.clone();
                    invalid[33..41].copy_from_slice(&1_f64.to_le_bytes());
                    assert!(fresh.restore_checked(key, &invalid, amounts).is_none());
                    assert!(fresh.find(key).is_none());
                    fresh.restore_checked(key, &bytes, amounts).unwrap();
                    let mut copy = Vec::new();
                    assert!(fresh.write(key, &mut copy));
                    assert_eq!(copy, bytes);
                }
                world = fresh;
            }
        }
    }

    fn corner() -> Bricks {
        // Eight cubes share one fine slot. Neither the joules nor the
        // milligrams divide evenly, and the push crosses the east face.
        let mut world = Bricks::new(112 * 1024);
        world.deposit(
            Gust {
                after: 0.,
                lasts: 1.,
                blow: Blow {
                    at: [-WIDTH; 3],
                    wide: STEP,
                    heat: 1001.,
                    vapour: 7e-6,
                    force: [50_000.025, 0., 0.],
                },
            },
            4.,
        );
        world
    }

    #[test]
    fn one_commit_keeps_both_sides_of_a_push_through_mixing() {
        let mut world = corner();
        let expected = [1001, 7, 0];
        let mut changes = Vec::new();
        world
            .amounts_since(0, expected, untouched, &mut changes)
            .unwrap();
        assert_eq!(changes.len(), 8);
        assert!(changes.windows(2).all(|w| w[0].0 < w[1].0));
        assert_eq!(changes[0].1[0], 126);
        let mut other = Bricks::new(112 * 1024);
        let mut sum = [0i128; 3];
        let mut fine = 0;
        for &(key, amounts) in changes.iter().rev() {
            for (s, amount) in sum.iter_mut().zip(amounts) {
                *s += i128::from(amount);
            }
            assert_eq!(amounts[2].signum(), if key[0] == -2 { 1 } else { -1 });
            let mut bytes = Vec::new();
            assert!(world.write(key, &mut bytes));
            other.restore_checked(key, &bytes, amounts).unwrap();
            assert_eq!(other.coarse(key), world.coarse(key));
            fine += usize::from(other.coarse(key).1);
            let mut saved = Vec::new();
            assert!(other.write(key, &mut saved));
            assert_eq!(saved, bytes);
        }
        assert_eq!(fine, 1);
        assert_eq!(sum, expected);
        let mut reversed = Vec::new();
        other
            .amounts_since(0, expected, untouched, &mut reversed)
            .unwrap();
        assert_eq!(reversed, changes);

        let since = world.generation();
        let (key, parent) = changes
            .into_iter()
            .find(|&(key, _)| world.coarse(key).1)
            .unwrap();
        world.settle(4. + MIXED);
        let mut mixed = Vec::new();
        world
            .amounts_since(since, [0; 3], |k| (key == k).then_some(parent), &mut mixed)
            .unwrap();
        assert_eq!(mixed, [(key, parent)]);
        assert!(!world.coarse(key).1);
    }

    #[test]
    fn two_floors_exceed_the_dirty_target() {
        second_deposit(5, -425., -1, [-1, -2, 0]);
    }

    #[test]
    fn two_ceilings_fall_short_of_the_dirty_target() {
        second_deposit(3, -1225., -2, [-2, -1, 1]);
    }

    fn second_deposit(first: i64, at: f64, xy: i64, balanced: Key) {
        let jet = |pos, heat| Gust {
            after: 0.,
            lasts: 1.,
            blow: Blow {
                at: [pos, pos, WIDTH],
                wide: STEP,
                heat,
                ..Blow::default()
            },
        };
        let mut world = Bricks::new(1 << 20);
        world.deposit(jet(-WIDTH, first as f64), 0.);
        let mut parent = Vec::new();
        world
            .amounts_since(0, [first.into(), 0, 0], untouched, &mut parent)
            .unwrap();
        assert_eq!(parent.len(), 8);
        for (i, &(_, amounts)) in parent.iter().enumerate() {
            assert_eq!(amounts, [i64::from(i < first as usize), 0, 0]);
        }

        let cursor = world.generation();
        world.deposit(jet(at, 1.), 1.);
        let next = world.generation();
        assert_eq!(world.changed_since(cursor).count(), 2);
        let mut changes = Vec::new();
        let read = |key| parent.iter().find(|p| p.0 == key).map(|p| p.1);
        for missing_or_invalid in [None, Some([2, 0, 0])] {
            let bad = |key| {
                if key == balanced {
                    missing_or_invalid
                } else {
                    read(key)
                }
            };
            assert!(
                world
                    .amounts_since(cursor, [1, 0, 0], bad, &mut changes)
                    .is_none()
            );
            assert!(changes.is_empty());
        }
        world
            .amounts_since(cursor, [1, 0, 0], read, &mut changes)
            .unwrap();
        assert_eq!(changes.len(), 3);
        assert!(changes.windows(2).all(|w| w[0].0 < w[1].0));
        for z in 0..=1 {
            assert!(changes.contains(&([xy, xy, z], [1, 0, 0])));
        }
        assert!(changes.contains(&(balanced, [i64::from(first == 3), 0, 0])));
        let mut reader = Bricks::new(1 << 20);
        for (key, amounts) in changes {
            let mut bytes = Vec::new();
            assert!(world.write(key, &mut bytes));
            reader.restore_checked(key, &bytes, amounts).unwrap();
            parent.iter_mut().find(|p| p.0 == key).unwrap().1 = amounts;
        }
        assert_eq!(parent.iter().map(|p| p.1[0]).sum::<i64>(), first + 1);
        assert_eq!(world.generation(), next);
        let mut idle = Vec::new();
        world
            .amounts_since(next, [0; 3], |_| panic!("idle read"), &mut idle)
            .unwrap();
        assert!(idle.is_empty());
    }

    #[test]
    fn bad_amounts_or_bytes_leave_the_batch_and_resident_cube_untouched() {
        let mut world = corner();
        let mut batch = vec![([0; 3], [0; 3])];
        // Selecting only the last receiver leaves out the donors.
        let last = world.generation() - 1;
        assert!(
            world
                .amounts_since(last, [125, 1, 0], untouched, &mut batch)
                .is_none()
        );
        for expected in [[1001, 7, 250_000], [i128::MIN, 7, 0], [0; 3]] {
            assert!(
                world
                    .amounts_since(0, expected, untouched, &mut batch)
                    .is_none()
            );
            assert_eq!(batch.len(), 1);
        }
        world
            .amounts_since(0, [1001, 7, 0], untouched, &mut batch)
            .unwrap();
        let (key, amounts) = batch
            .into_iter()
            .find(|&(key, _)| world.coarse(key).1)
            .unwrap();
        let generation = world.generation();
        let mut bytes = Vec::new();
        assert!(world.write(key, &mut bytes));
        for k in 0..3 {
            let mut wrong = amounts;
            wrong[k] += 2;
            assert!(world.restore_checked(key, &bytes, wrong).is_none());
        }
        let mut bad = bytes.clone();
        bad[0] = WITH_REMAINDER + 1;
        assert!(world.restore_checked(key, &bad, amounts).is_none());
        bad.clone_from(&bytes);
        bad[35..37].copy_from_slice(&(CELLS as u16).to_le_bytes());
        assert!(world.restore_checked(key, &bad, amounts).is_none());
        assert_eq!(world.generation(), generation);
        let mut after = Vec::new();
        assert!(world.write(key, &mut after));
        assert_eq!(after, bytes);
    }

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
