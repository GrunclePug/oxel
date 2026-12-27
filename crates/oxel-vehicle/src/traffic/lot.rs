//! A group of vehicles on one patch of ground. The scene knows when the
//! patch or its gravity changes. In between, it need only visit the moving
//! vehicles, even if a thousand others stand on the same patch.
use crate::{
    Controls, Detail, Road, Vehicle,
    rigid::{Parking, Reaction},
};

struct Entry {
    id: usize,
    vehicle: Vehicle,
    parking: Parking,
    controls: Controls,
    detail: Detail,
    decision: Result<Reaction, Controls>,
}

/// The caller gives each vehicle its own wheel numbers, as for
/// [Vehicle::first]. Indices remain stable for the life of the group.
/// Awake entries occupy the front of the array. Swaps only happen on
/// sleeping or waking, outside the parallel portion of a step.
#[derive(Default)]
pub struct Lot {
    entries: Vec<Entry>,
    index: Vec<usize>,
    awake: usize,
    reordered: bool,
}
impl Lot {
    pub fn add(&mut self, vehicle: Vehicle, controls: Controls, detail: Detail) -> usize {
        let id = self.entries.len();
        self.entries.push(Entry {
            id,
            vehicle,
            parking: Parking::default(),
            controls,
            detail,
            decision: Err(controls),
        });
        self.index.push(id);
        self.activate(id);
        id
    }

    fn swap(&mut self, a: usize, b: usize) {
        self.reordered |= a != b;
        self.entries.swap(a, b);
        self.index[self.entries[a].id] = a;
        self.index[self.entries[b].id] = b;
    }

    fn activate(&mut self, i: usize) {
        if i >= self.awake {
            // Even a sleeper already at the boundary may have a lower ID
            // than the last active vehicle.
            self.reordered |=
                self.awake > 0 && self.entries[self.awake - 1].id > self.entries[i].id;
            self.swap(i, self.awake);
            self.awake += 1;
        }
    }

    pub fn get(&self, id: usize) -> &Vehicle {
        &self.entries[self.index[id]].vehicle
    }

    /// Wake before a push, new load, change of driver, or return to full detail.
    pub fn wake(&mut self, id: usize) -> &mut Vehicle {
        self.activate(self.index[id]);
        let e = &mut self.entries[self.index[id]];
        e.parking.wake();
        &mut e.vehicle
    }

    pub fn drive(&mut self, id: usize, controls: Controls, detail: Detail) {
        self.wake(id);
        let e = &mut self.entries[self.index[id]];
        e.controls = controls;
        e.detail = detail;
    }

    /// Call on ground, climate or gravity changes affecting this group,
    /// before advancing. Changed supports rejoin traffic on the same tick.
    pub fn disturbed(&mut self, road: &dyn Road) {
        for i in self.awake..self.entries.len() {
            let e = &mut self.entries[i];
            if !e.parking.rests(&e.vehicle, road) {
                self.activate(i);
            }
        }
    }

    /// Return the number of vehicles actually integrated. Far axles see
    /// the same starting bed. Submit tracks in stable ID order. Full
    /// vehicles, including rejected far requests, read and change the
    /// ground in that serial pass, just like successive calls to step.
    pub fn step(&mut self, dt: f64, road: &mut impl Road) -> usize {
        let moved = self.awake;
        if moved == 0 || !dt.is_finite() || dt <= 0. {
            return 0;
        }
        let active = &mut self.entries[..moved];
        if self.reordered {
            active.sort_unstable_by_key(|e| e.id);
            for (i, e) in active.iter().enumerate() {
                self.index[e.id] = i;
            }
            self.reordered = false;
        }
        road.traffic(active, |r, e| {
            e.decision = e.vehicle.prepare(e.detail, dt, e.controls, r);
        });
        // A full step reads all preceding tracks. A vehicle settling
        // into a parking place needs its group's final support.
        let batch = |e: &Entry| e.decision.is_ok();
        for group in active.chunk_by_mut(|a, b| batch(a) && batch(b)) {
            if batch(&group[0]) {
                road.tracks(&mut group.iter().flat_map(|e| {
                    let reaction = e
                        .decision
                        .as_ref()
                        .expect("only distant contacts are grouped");
                    e.vehicle.contacts(dt, reaction)
                }));
            } else {
                for e in &mut *group {
                    let result = std::mem::replace(&mut e.decision, Err(e.controls));
                    e.vehicle.finish(dt, result, road);
                }
            }
            for e in group {
                if e.controls.brake && e.controls.throttle == 0. {
                    e.parking.settle(&mut e.vehicle, road, dt);
                }
            }
        }
        for i in (0..moved).rev() {
            if self.entries[i].parking.asleep() {
                self.awake -= 1;
                self.swap(i, self.awake);
            }
        }
        moved
    }
}
