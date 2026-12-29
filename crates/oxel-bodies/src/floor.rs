//! The ground as the engine sees it: one height field for each tile that a
//! body is over, read again when that tile has changed.
mod contact;
use crate::{
    guest::{GROUND, floor_groups, private_ground, slot_group},
    seat::Held,
};
pub(crate) use contact::Ground;
use oxel_ground::{CELL, FLOOR, Land, Location};
use oxel_systems::Vec3;
use oxel_systems::math::*;
use rapier3d_f64::parry::{shape::HeightFieldFlags, utils::Array2};
use rapier3d_f64::prelude as engine;
use std::collections::BTreeMap;

/// Cells along a tile, and its length in m.
const SIDE: i128 = FLOOR as i128 - 1;
pub(crate) const TILE: f64 = SIDE as f64 * CELL;
/// A tile by its place among all tiles.
pub(crate) type Key = [i128; 2];

/// Who asks before two things of the ground and of the bodies touch.
const HOOKS: engine::ActiveHooks =
    engine::ActiveHooks::MODIFY_SOLVER_CONTACTS.union(engine::ActiveHooks::FILTER_CONTACT_PAIRS);

/// What a part of the ground is, by the user data of its collider.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Part {
    /// All of it, for everybody.
    World,
    /// The pit, or the plane under a flat side, of the body with this index.
    Pit(u32),
    Plate(u32),
}
impl Part {
    pub fn of(data: u128) -> Self {
        let index = (data >> 2) as u32;
        [Self::World, Self::Pit(index), Self::Plate(index)][(data & 3) as usize]
    }
    pub(crate) fn data(self) -> u128 {
        match self {
            Self::World => 0,
            Self::Pit(i) => u128::from(i) << 2 | 1,
            Self::Plate(i) => u128::from(i) << 2 | 2,
        }
    }
    pub fn collider(self, shape: engine::SharedShape) -> engine::ColliderBuilder {
        let groups = match self {
            Self::World => GROUND,
            Self::Pit(owner) | Self::Plate(owner) => private_ground(owner),
        };
        // The hook gives the friction of a contact.
        engine::ColliderBuilder::new(shape)
            .friction(0.)
            .collision_groups(groups)
            .active_hooks(HOOKS)
            .user_data(self.data())
    }
}
/// The plane on which a flat side stands. A contact with it costs a thirtieth of
/// one with the triangles of the ground under a crate.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug)]
pub(crate) struct Plate {
    pub collider: engine::ColliderHandle,
    wide: f64,
    at: Vec3,
    up: Vec3,
}
impl Plate {
    /// Where a seat is now. `old` is where it was.
    pub fn lay(
        old: Option<Self>,
        world: &mut engine::PhysicsWorld,
        slot: u32,
        held: &Held,
        touch: f64,
    ) -> Self {
        const THICK: f64 = 0.5;
        let wide = 0.5 * (held.high[0] - held.low[0]).hypot(held.high[1] - held.low[1]);
        let pose = || {
            let turn = engine::Rotation::from_rotation_arc(
                engine::Vector::Y,
                engine::Vector::from_array(held.up),
            );
            engine::Pose::from_parts(
                engine::Vector::from_array(sub(held.at, scale(held.up, THICK))),
                turn,
            )
        };
        if let Some(old) = old {
            if wide > old.wide {
                world.remove_collider(old.collider);
            } else {
                // It has a margin, so it need not follow each step to the side, and
                // sub-millimetre soil relaxation must not keep resetting sleep.
                let to = sub(held.at, old.at);
                let same = dot(to, held.up).abs() < 0.1 * touch
                    && dot(held.up, old.up) > 1. - 1e-6
                    && norm(to) < 0.1;
                if same {
                    return old;
                }
                world.colliders[old.collider].set_position(pose());
                return Self {
                    at: held.at,
                    up: held.up,
                    ..old
                };
            }
        }
        let wide = wide + 0.2;
        let shape = engine::SharedShape::cuboid(wide, THICK, wide);
        let collider =
            world.insert_collider(Part::Plate(slot).collider(shape).position(pose()), None);
        Self {
            collider,
            wide,
            at: held.at,
            up: held.up,
        }
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Slab {
    collider: engine::ColliderHandle,
    /// The change of the tile that it shows, and the tick that read it.
    stamp: u64,
    read: u64,
    heights: Box<[f64]>,
    top: f64,
    /// Last tile stamp scanned for deferred height changes outside active footprints.
    #[serde(skip)]
    checked: (u64, u64),
    /// Highest land vertex recorded at `checked`, so a rising mound is never culled by old `top`.
    #[serde(skip)]
    scanned_top: Option<f64>,
    /// Bitmask of vertices (row z, bit x) whose current land height differs from `heights`.
    #[serde(skip)]
    dirty: [u32; FLOOR],
}
#[derive(serde::Serialize, serde::Deserialize, Default)]
pub(crate) struct Floor(BTreeMap<Key, Slab>);

/// Tiles under a box that reaches from `low` to `high`, in m from `origin`.
pub(crate) fn tiles(origin: Location, low: [f64; 2], high: [f64; 2]) -> impl Iterator<Item = Key> {
    // The field of a tile begins at the centre of its first cell.
    let tile = |x: f64, z: f64| {
        let at = origin.translated([x - 0.5 * CELL, 0., z - 0.5 * CELL]);
        at.cell.map(|c| c.div_euclid(SIDE))
    };
    let (a, b) = (tile(low[0], low[1]), tile(high[0], high[1]));
    (a[0]..=b[0]).flat_map(move |x| (a[1]..=b[1]).map(move |z| [x, z]))
}

impl Floor {
    pub(crate) fn fits(&self, world: &engine::PhysicsWorld) -> bool {
        self.0.values().all(|s| {
            s.heights.len() == FLOOR * FLOOR
                && world
                    .colliders
                    .get(s.collider)
                    .is_some_and(|c| c.parent().is_none())
        })
    }

    /// Bring a tile up to date for an awake body in `who` spanning `low..=high`.
    pub fn lay(
        &mut self,
        world: &mut engine::PhysicsWorld,
        origin: Location,
        land: &Land,
        tile: Key,
        (low, high, tol, seat): (Vec3, Vec3, f64, Option<&Held>),
        who: engine::Group,
    ) {
        let (stamp, now) = (land.stamp(tile), land.serial());
        if let Some(slab) = self.0.get_mut(&tile) {
            let mut groups = world.colliders[slab.collider].collision_groups();
            if !groups.filter.contains(who) {
                groups.filter |= who;
                world.colliders[slab.collider].set_collision_groups(groups);
            }
            // It may have changed again in the tick that read it.
            let same = slab.stamp == stamp && stamp < slab.read;
            if same {
                return;
            }
            let scanned = slab.checked.0 == stamp && stamp < slab.checked.1;
            let mut fresh = None;
            if scanned {
                if let Some(peak) = slab.scanned_top
                    && low[1] > slab.top.max(peak) - origin.local[1] + 1.
                {
                    return;
                }
            } else {
                let mut heights = Box::new([0.; FLOOR * FLOOR]);
                land.floor(tile, &mut heights);
                let mut dirty = [0u32; FLOOR];
                let mut any = false;
                for (i, (a, b)) in heights.iter().zip(slab.heights.iter()).enumerate() {
                    if (a - b).abs() >= tol {
                        dirty[i / FLOOR] |= 1u32 << (i % FLOOR);
                        any = true;
                    }
                }
                let next_top = top(&heights[..]);
                slab.checked = (stamp, now);
                slab.scanned_top = Some(next_top);
                slab.dirty = dirty;
                if !any {
                    (slab.stamp, slab.read) = (stamp, now);
                    return;
                }
                if low[1] > slab.top.max(next_top) - origin.local[1] + 1. {
                    return;
                }
                fresh = Some(heights);
            }
            let corner = Location::at_cell(tile[0] * SIDE, tile[1] * SIDE).relative_to(origin);
            let range = |lo: f64, hi: f64, base: f64| {
                let a =
                    (((lo - base) / CELL - 0.5).floor() as isize).clamp(0, SIDE as isize) as usize;
                let b =
                    (((hi - base) / CELL - 0.5).ceil() as isize).clamp(0, SIDE as isize) as usize;
                a..=b
            };
            let (xs, zs) = (
                range(low[0], high[0], corner[0]),
                range(low[2], high[2], corner[2]),
            );
            let x_mask = ((1u32 << (*xs.end() - *xs.start() + 1)) - 1) << *xs.start();
            let mut needs_rebuild = false;
            for z in zs {
                let mut bits = slab.dirty[z] & x_mask;
                while bits != 0 {
                    let x = bits.trailing_zeros() as usize;
                    bits &= bits - 1;
                    let idx = z * FLOOR + x;
                    let old_y = slab.heights[idx] - origin.local[1];
                    let new_y = match &fresh {
                        Some(h) => h[idx] - origin.local[1],
                        None => {
                            land.bed([tile[0] * SIDE + x as i128, tile[1] * SIDE + z as i128])
                                - origin.local[1]
                        }
                    };
                    let peak_y = old_y.max(new_y);
                    // Ground well below a raised body or hidden beneath its own seat plate
                    // cannot contact the body on this heightfield.
                    if peak_y < low[1] - 0.1 {
                        continue;
                    }
                    if let Some(held) = seat {
                        let vx = corner[0] + (x as f64 + 0.5) * CELL;
                        let vz = corner[2] + (z as f64 + 0.5) * CELL;
                        if held.covers([vx, peak_y, vz], [vx, peak_y, vz]) {
                            continue;
                        }
                    }
                    needs_rebuild = true;
                    break;
                }
                if needs_rebuild {
                    break;
                }
            }
            if needs_rebuild {
                let heights = fresh.unwrap_or_else(|| {
                    let mut next = Box::new([0.; FLOOR * FLOOR]);
                    land.floor(tile, &mut next);
                    next
                });
                (slab.stamp, slab.read) = (stamp, now);
                slab.checked = (stamp, now);
                slab.dirty = [0; FLOOR];
                slab.top = top(&heights[..]);
                slab.scanned_top = Some(slab.top);
                world.colliders[slab.collider].set_shape(shape(&heights));
                slab.heights = heights;
            }
            return;
        }
        let mut heights = Box::new([0.; FLOOR * FLOOR]);
        land.floor(tile, &mut heights);
        let corner = Location::at_cell(tile[0] * SIDE, tile[1] * SIDE).relative_to(origin);
        let middle = 0.5 * (TILE + CELL);
        let collider = Part::World
            .collider(shape(&heights))
            .collision_groups(floor_groups(who))
            .translation(engine::Vector::new(
                corner[0] + middle,
                0.,
                corner[2] + middle,
            ));
        let collider = world.insert_collider(collider, None);
        let peak = top(&heights[..]);
        self.0.insert(
            tile,
            Slab {
                collider,
                stamp,
                read: now,
                top: peak,
                heights,
                checked: (stamp, now),
                scanned_top: Some(peak),
                dirty: [0; FLOOR],
            },
        );
    }
    /// Add a rebound slot's private bit to any slab that already filtered for its old slot.
    pub fn rebind(&self, world: &mut engine::PhysicsWorld, old: u32, new: u32) {
        let (old_bit, new_bit) = (slot_group(old), slot_group(new));
        if old_bit == new_bit {
            return;
        }
        for slab in self.0.values() {
            let mut groups = world.colliders[slab.collider].collision_groups();
            if groups.filter.contains(old_bit) && !groups.filter.contains(new_bit) {
                groups.filter |= new_bit;
                world.colliders[slab.collider].set_collision_groups(groups);
            }
        }
    }
    /// Forget the tiles that nothing is over.
    pub fn sweep(&mut self, world: &mut engine::PhysicsWorld, used: impl Fn(&Key) -> bool) {
        self.0.retain(|key, slab| {
            let keep = used(key);
            if !keep {
                world.remove_collider(slab.collider);
            }
            keep
        });
    }
    pub fn len(&self) -> usize {
        self.0.len()
    }
}
fn top(heights: &[f64]) -> f64 {
    heights.iter().copied().fold(f64::NEG_INFINITY, f64::max)
}
fn shape(heights: &[f64; FLOOR * FLOOR]) -> engine::SharedShape {
    let turned = (0..FLOOR * FLOOR)
        .map(|i| heights[(i % FLOOR) * FLOOR + i / FLOOR])
        .collect();
    field(turned, [TILE; 2])
}
/// As many points each way, in rows along Z, one for each step along X, over a
/// rectangle of this size in m around its middle.
pub(crate) fn field(heights: Vec<f64>, size: [f64; 2]) -> engine::SharedShape {
    let side = heights.len().isqrt();
    let size = engine::Vector::new(size[0], 1., size[1]);
    engine::SharedShape::heightfield_with_flags(
        Array2::new(side, side, heights),
        size,
        HeightFieldFlags::FIX_INTERNAL_EDGES,
    )
}
