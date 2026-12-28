//! A checked spatial index in the same transaction as the samples. Only
//! bounds are needed to ask which pages a picture is missing.
use crate::{
    Address, Band, Commit, Edit, Feedback, Merge, RayBrick, RayScene, RaySnapshot, WorldStore,
    object::invalid,
    ray::{COLUMN, PACKED, UNIFORM, layout},
};
use std::io;

// The leading object is metadata only. Each other object is a disjoint HZ band.
const STEPS: [u32; 6] = [32, 16, 8, 4, 2, 1];

pub struct RayBands([Vec<u8>; 6]);
impl RayBrick {
    pub fn encode(&self) -> RayBands {
        assert_eq!(self.step(), 1, "persist only complete bricks");
        let l = layout(self.flags & COLUMN != 0);
        let mut bands = RayBands(std::array::from_fn(|_| Vec::new()));
        bands.0[0].extend(self.bounds);
        // Plain materials fit a byte per cell.
        let packed = self.samples.iter().all(|&v| v < 256);
        let kind = self.flags & (COLUMN | UNIFORM);
        bands.0[0].push((kind | if packed { PACKED } else { 0 }) as u8);
        for (dst, step) in bands.0[1..].iter_mut().zip(STEPS[1..].iter().copied()) {
            let span = l.band_range(step).expect("fixed steps");
            if let Some(values) = self.samples.get(span.start / 4..span.end / 4) {
                if packed {
                    for run in values.chunk_by(|a, b| a == b) {
                        for part in run.chunks(256) {
                            dst.extend([(part.len() - 1) as u8, part[0] as u8]);
                        }
                    }
                    if dst.len() >= values.len() {
                        dst.clear();
                        dst.extend(values.iter().map(|&v| v as u8));
                    }
                    continue;
                }
                // Use runs only when they save bytes. Uniform bricks have one word.
                for run in values.chunk_by(|a, b| a == b) {
                    dst.extend((run.len() as u16).to_le_bytes());
                    dst.extend(run[0].to_le_bytes());
                }
                if dst.len() >= span.len() {
                    dst.clear();
                    for x in values {
                        dst.extend(x.to_le_bytes());
                    }
                }
            }
        }
        bands
    }
}
impl RayBands {
    pub fn edits(&self, address: Address, quantity: u16) -> [Edit<'_>; 6] {
        std::array::from_fn(|i| Edit {
            address,
            band: Band {
                quantity,
                step: STEPS[i],
            },
            values: (!self.0[i].is_empty()).then_some(&self.0[i]),
        })
    }
    pub fn reset(address: Address, quantity: u16) -> [Edit<'static>; 6] {
        STEPS.map(|step| Edit {
            address,
            band: Band { quantity, step },
            values: None,
        })
    }
}

pub(super) fn header(data: &[u8]) -> io::Result<RayBrick> {
    let [x, y, z, i, j, k, flags] = <[u8; 7]>::try_from(data).map_err(|_| invalid("ray bounds"))?;
    let bounds = [x, y, z, i, j, k];
    if u32::from(flags) & !(COLUMN | UNIFORM | PACKED) != 0
        || bounds.iter().any(|&x| x > 16)
        || (bounds != [16, 16, 16, 0, 0, 0] && (x >= i || y >= j || z >= k))
    {
        return Err(invalid("invalid ray index"));
    }
    Ok(RayBrick {
        bounds,
        flags: flags.into(),
        samples: vec![],
    })
}

pub(super) fn append(b: &mut RayBrick, step: u32, bytes: &[u8]) -> io::Result<()> {
    let span = layout(b.flags & COLUMN != 0).band_range(step)?;
    if b.samples.len() != span.start / 4 {
        return Err(invalid("band gap"));
    }
    if b.flags & PACKED != 0 {
        let cells = span.len() / 4;
        if bytes.len() == cells {
            b.samples.extend(bytes.iter().map(|&v| u32::from(v)));
        } else {
            let (runs, rest) = bytes.as_chunks::<2>();
            let sum: usize = runs.iter().map(|r| usize::from(r[0]) + 1).sum();
            if sum != cells || !rest.is_empty() {
                return Err(invalid("bad packed runs"));
            }
            for &[more, v] in runs {
                let end = b.samples.len() + usize::from(more) + 1;
                b.samples.resize(end, v.into());
            }
        }
    } else if bytes.len() == span.len() {
        b.samples.extend(
            bytes
                .as_chunks::<4>()
                .0
                .iter()
                .copied()
                .map(u32::from_le_bytes),
        );
    } else {
        let (runs, rest) = bytes.as_chunks::<6>();
        if bytes.len() > span.len() || !rest.is_empty() {
            return Err(invalid("bad runs"));
        }
        for &[a, b0, c, d, e, f] in runs {
            let n = usize::from(u16::from_le_bytes([a, b0]));
            if n == 0 || b.samples.len() + n > span.end / 4 {
                return Err(invalid("bad run length"));
            }
            b.samples
                .resize(b.samples.len() + n, u32::from_le_bytes([c, d, e, f]));
        }
        if b.samples.len() != span.end / 4 {
            return Err(invalid("short band"));
        }
    }
    b.flags = (b.flags & !31) | if b.flags & UNIFORM != 0 { 1 } else { step };
    Ok(())
}

/// A stale or narrow bound can hide a surface. Recompute before any new
/// root can be published, including through the generic commit API.
pub(super) fn validate(edits: &[Edit<'_>]) -> io::Result<()> {
    if !edits.iter().map(|e| e.band.step).eq(STEPS) {
        return Err(invalid("expected all ray bands"));
    }
    if edits.iter().all(|e| e.values.is_none()) {
        return Ok(());
    }
    let mut b = header(edits[0].values.ok_or_else(|| invalid("missing bounds"))?)?;
    let columns = b.flags & COLUMN != 0;
    let uniform = b.flags & UNIFORM != 0;
    for e in &edits[1..] {
        match (uniform && e.band.step != 16, e.values) {
            (true, None) => (),
            (false, Some(bytes)) => append(&mut b, e.band.step, bytes)?,
            _ => return Err(invalid("incomplete ray brick")),
        }
    }
    if columns
        && b.samples.iter().any(|&v| {
            let h = (v >> 8) & 4095;
            h > 2048 || v >> 20 > 2048 || h > 0 && v & 255 == 0
        })
    {
        return Err(invalid("column out of range"));
    }
    let l = layout(columns);
    let exact = RayBrick::build(columns, |p| {
        b.samples[if uniform {
            0
        } else {
            l.index(p).expect("local cell")
        }]
    });
    if exact.bounds != b.bounds || exact.flags != b.flags & !PACKED {
        return Err(invalid("stale ray bounds"));
    }
    Ok(())
}

impl WorldStore {
    /// Read one complete brick, for a host that edits it further.
    pub fn ray_brick(
        &self,
        root: crate::Digest,
        address: Address,
        quantity: u16,
    ) -> io::Result<Option<RayBrick>> {
        let bands = self.read_cube(root, address)?;
        let read = |step| bands.get(&Band { quantity, step });
        let Some(bounds) = read(32) else {
            return Ok(None);
        };
        let mut brick = header(bounds)?;
        for step in STEPS[1..].iter().copied() {
            if let Some(bytes) = read(step) {
                append(&mut brick, step, bytes)?;
            }
        }
        if brick.step() != 1 {
            return Err(invalid("incomplete ray brick"));
        }
        Ok(Some(brick))
    }
}

/// Keep the root pinned until all outstanding requests have been resolved.
/// Construction, advance and fills run on workers. Only snapshot rays run
/// on the calling thread, with no references to simulation state or disk.
pub struct RayCache {
    scene: RayScene,
    commit: Commit,
    radius: [u32; 3],
}
impl RayCache {
    pub fn snapshot(&self) -> RaySnapshot {
        self.scene.snapshot()
    }
    /// A generated scene uses the same chart and pitch. Explicit all-air edits
    /// hide the generator until a reset. Neither source is changed by a ray.
    pub fn snapshot_over(&self, generated: &RayScene) -> RaySnapshot {
        self.scene.over(Some(generated))
    }
    pub fn stored(&self, address: Address) -> bool {
        self.scene.bricks.contains_key(&address)
    }
    pub fn loaded(&self) -> usize {
        self.scene.bricks.values().filter(|b| b.step() != 0).count()
    }
    pub(super) fn open(scene: RayScene, commit: Commit, radius: [u32; 3]) -> Self {
        Self {
            scene,
            commit,
            radius,
        }
    }
    pub(super) fn index(&mut self, address: Address, data: &[u8]) -> io::Result<()> {
        self.scene.bricks.insert(address, header(data)?);
        Ok(())
    }
    /// Read only missing prefix bands. A failed load leaves the best known
    /// answer in place. Feedback from a previous snapshot is ignored.
    pub fn fill(&mut self, store: &WorldStore, f: Feedback) -> io::Result<usize> {
        if f.known != self.commit.version
            || f.brick.quantity != self.scene.quantity
            || f.brick.index != 0
        {
            return Ok(0);
        }
        let Some(brick) = self.scene.bricks.get_mut(&f.address) else {
            return Ok(0);
        };
        let wanted = 16 / f.pixels.clamp(1, 16).next_power_of_two();
        let mut bytes = 0;
        for step in STEPS[1..].iter().copied() {
            if step < wanted || (brick.step() != 0 && step >= brick.step()) {
                continue;
            }
            let before = brick.samples.len();
            let read = store.with_band(
                self.commit.root,
                f.address,
                Band {
                    quantity: f.brick.quantity,
                    step,
                },
                |data| {
                    bytes += data.len();
                    append(brick, step, data)
                },
            )?;
            if let Err(e) = read.ok_or_else(|| invalid("missing prefix"))? {
                brick.samples.truncate(before);
                return Err(e);
            }
        }
        Ok(bytes)
    }
    /// Keep resident data for unchanged addresses. Install new bounds and
    /// invalidate changed pages together, including removals and rollbacks.
    pub fn advance(&mut self, store: &WorldStore, next: Commit) -> io::Result<()> {
        if store.at(next.version)? != Some(next) {
            return Err(invalid("unavailable ray commit"));
        }
        let mut changes = vec![];
        let origin = self.scene.origin;
        store.walk(self.commit.root, next.root, |a| {
            if a.face() == origin.face()
                && a.level() == origin.level()
                && (0..3)
                    .all(|k| a.ijh()[k].abs_diff(origin.ijh()[k]) <= u128::from(self.radius[k]))
            {
                if store.ray_links(self.commit.root, a, self.scene.quantity)?
                    == store.ray_links(next.root, a, self.scene.quantity)?
                {
                    return Ok(());
                }
                let b = store
                    .with_band(
                        next.root,
                        a,
                        Band {
                            quantity: self.scene.quantity,
                            step: 32,
                        },
                        header,
                    )?
                    .transpose()?;
                changes.push((a, b));
            }
            Ok(())
        })?;
        for (a, b) in changes {
            if let Some(b) = b {
                self.scene.bricks.insert(a, b);
            } else {
                self.scene.bricks.remove(&a);
            }
        }
        self.commit = next;
        self.scene.version = next.version;
        Ok(())
    }
}

pub(super) fn check(store: &WorldStore, c: Commit, quantity: u16) -> io::Result<()> {
    if store.rule(quantity)? != Merge::RayReplace || store.at(c.version)? != Some(c) {
        return Err(invalid("wrong ray quantity or commit"));
    }
    Ok(())
}
