//! Holes live in memory. Every few seconds what piled up is merged and
//! written once, on a worker, as one commit of the world.
use crate::{
    levels::{Hole, address},
    rock::{Brick, Cell, Edits, index},
};
use anyhow::{Context, Result};
use oxel_chunks::{
    Address, Commit, Edit, Merge, Quantity, RayBands, RayBrick, Voxel, WorldStore, Writer,
};
use std::{
    collections::BTreeSet,
    io,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

const ROCK: u16 = 1;
/// A crash loses at most about this much.
const EVERY: Duration = Duration::from_secs(5);

type Holes = Vec<Hole>;

pub struct Save {
    store: Arc<WorldStore>,
    writer: Writer<Holes>,
    path: PathBuf,
    waiting: BTreeSet<Cell>,
    pub failed: Option<String>,
}

fn prepare(store: &WorldStore, holes: &Holes) -> io::Result<oxel_chunks::Prepared> {
    let bands: Vec<(Address, RayBands)> = holes
        .iter()
        .map(|(cube, brick)| {
            let brick = RayBrick::volume(|c| Voxel {
                material: brick[index(c.map(i128::from))].into(),
                density: 0,
            });
            (address(0, *cube), brick.encode())
        })
        .collect();
    let edits: Vec<Edit<'_>> = bands.iter().flat_map(|(a, b)| b.edits(*a, ROCK)).collect();
    store.prepare(store.head()?, &edits, &[])
}
fn untouched(store: &WorldStore) -> io::Result<Commit> {
    store
        .at(0)?
        .ok_or_else(|| io::Error::other("the first commit is gone"))
}

impl Save {
    pub fn open(path: &Path) -> Result<(Self, Edits)> {
        std::fs::create_dir_all(path.parent().context("a file needs a folder")?)?;
        let schema = [Quantity {
            id: ROCK,
            merge: Merge::RayReplace,
        }];
        let store = Arc::new(WorldStore::open(path, 1, 0, 1, &schema)?);
        let head = store.head()?;
        let mut cubes = vec![];
        store.walk(untouched(&store)?.root, head.root, |a| {
            cubes.push(a);
            Ok(())
        })?;
        let mut edits = Edits::new();
        for a in cubes {
            if let Some(saved) = store.ray_brick(head.root, a, ROCK)? {
                let mut brick = [0; size_of::<Brick>()];
                for (i, cell) in brick.iter_mut().enumerate() {
                    let i = i as u32;
                    *cell = saved.voxel([i % 16, i / 16 % 16, i / 256]).material as u8;
                }
                edits.insert(a.ijh(), Arc::new(brick));
            }
        }
        let save = Self {
            writer: Writer::new(store.clone(), EVERY, prepare)?,
            store,
            path: path.into(),
            waiting: BTreeSet::new(),
            failed: None,
        };
        Ok((save, edits))
    }

    pub fn changed(&mut self, holes: &[Hole]) {
        self.waiting.extend(holes.iter().map(|h| h.0));
    }

    /// Call once a picture with the time since the start.
    pub fn update(&mut self, now: Duration, edits: &Edits) {
        if let Some((holes, done)) = self.writer.poll()
            && let Err(e) = done.result
        {
            self.failed = Some(e.to_string());
            self.waiting.extend(holes.into_iter().map(|h| h.0));
        }
        if self.waiting.is_empty() || self.failed.is_some() || !self.writer.idle(now) {
            return;
        }
        let holes = self.take(edits);
        if let Err(holes) = self.writer.try_save(now, holes) {
            self.waiting.extend(holes.into_iter().map(|h| h.0));
        }
    }
    fn take(&mut self, edits: &Edits) -> Holes {
        let waiting = std::mem::take(&mut self.waiting);
        waiting
            .into_iter()
            .map(|c| (c, edits[&c].clone()))
            .collect()
    }

    /// Finish the commit under way, write the rest and drop what is out of date.
    pub fn close(mut self, edits: &Edits) -> Result<()> {
        let holes = self.take(edits);
        // Joins the worker, so its last commit is in the store.
        drop(self.writer);
        if !holes.is_empty() {
            self.store.publish(prepare(&self.store, &holes)?)?;
        }
        // Only the present and the untouched block are ever read again.
        self.store.collect(&[untouched(&self.store)?])?;
        if let Some(store) = Arc::get_mut(&mut self.store) {
            store.compact()?;
        }
        Ok(())
    }

    pub fn megabytes(&self) -> f64 {
        std::fs::metadata(&self.path).map_or(0., |m| m.len() as f64 / 1e6)
    }
    pub fn unsaved(&self) -> usize {
        self.waiting.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rock;

    #[test]
    fn holes_are_there_again_after_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("world.redb");
        let (mut save, edits) = Save::open(&path).unwrap();
        let mut edits = edits;
        for step in 0..3 {
            let changed = rock::drill(
                &mut edits,
                [1 << 70, -7, -3],
                [f64::from(step), 1., 2.],
                1.5,
            );
            save.changed(&changed);
            save.update(EVERY * step, &edits);
        }
        save.close(&edits).unwrap();
        let (_, again) = Save::open(&path).unwrap();
        assert!(!edits.is_empty());
        assert_eq!(edits, again);
    }
}
