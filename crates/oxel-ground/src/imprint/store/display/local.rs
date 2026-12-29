//! Join the last reply to the local car. Each received picture replaces
//! every provisional stroke, even where the host has no mark at all.
use super::*;
use crate::{ContactEnd, Domain, Strokes};

#[derive(Default)]
pub struct LocalTracks {
    strokes: Strokes,
    ends: Vec<ContactEnd>,
    view: PrintReader,
    // Host and render clocks are independent. A render can miss both
    // the first provisional press and its replacement by the host.
    source: u64,
    received: u64,
    confirmed: u64,
}

impl LocalTracks {
    fn confirm(&mut self, host: &Imprints) {
        let mut keys: Vec<_> = host
            .changed_since(self.received)
            .chain(self.view.shown.changed_since(self.confirmed))
            .collect();
        self.received = host.revision;
        if keys.is_empty() {
            return;
        }
        keys.sort_unstable();
        keys.dedup();
        let im = self.view.edit();
        let next = im.revision.max(host.revision) + 1;
        for key in keys {
            let Some(tile) = host.store.tiles.get(&key) else {
                im.store.remove(key, next);
                continue;
            };
            // Share the frozen host cells. Only a predicted press on
            // this particular tile will need a writable copy.
            let mut tile = tile.clone();
            tile.stamp = next;
            tile.turned = next;
            im.store.held += tile.cells.len();
            if let Some(old) = im.store.tiles.insert(key, tile) {
                im.store.held -= old.cells.len();
            }
            im.store.removed.remove(&key);
        }
        if im.store.removed.len() > 256 {
            im.owner = crate::imprint::fresh_owner();
            im.store.removed.clear();
        }
        im.store.last = next;
        im.revision = next;
        self.confirmed = next;
    }

    /// Show only contacts inside this seat's subscription. The world
    /// records no local prints. Every reply restarts from the host.
    pub fn show(
        &mut self,
        world: &mut Domain,
        host: &Imprints,
        received: bool,
        inside: impl Fn(Key) -> bool,
    ) -> io::Result<()> {
        // Release the last picture before editing. Any snapshot already
        // handed to the renderer retains its copy.
        world.show_prints(None);
        if self.source != host.owner {
            *self = Self {
                source: host.owner,
                ..Default::default()
            };
        }
        if received || self.received != host.revision {
            self.confirm(host);
        }
        self.ends.clear();
        self.ends.extend(
            world
                .local_contact_ends()
                .filter(|e| inside(e.tile()))
                .take(crate::imprint::TRACKS),
        );
        if received {
            self.strokes.start(&self.ends);
        } else {
            self.strokes.replay(&mut self.view, &self.ends, inside)?;
        }
        world.show_prints(Some(self.view.picture()));
        Ok(())
    }
}
