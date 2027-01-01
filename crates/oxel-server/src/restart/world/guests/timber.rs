//! Free pieces belong to the contact solver. A carried piece follows one
//! person, never two. Leaving the seat puts it back in the same world.
use super::*;
use crate::Action;
use glam::DVec3;
use oxel_bodies::{Pose as Place, Rod, Section, Stuff, state as body};
use oxel_ground::systems::Slot;
use std::collections::BTreeMap;

use crate::BOARD_HALF as HALF;
const REACH: f64 = 1.7;
const LENGTH: f64 = 1.2;

pub(super) enum Wood {
    Free(Slot, f64),
    Held(u8, Box<Rod>, Place),
}

fn middle(rod: &Rod) -> f64 {
    rod.span[0] + rod.length() / 2.
}
fn carried(p: &Person, rod: &Rod) -> Place {
    let yaw = DQuat::from_rotation_y(p.yaw());
    let turn = yaw * DQuat::from_rotation_z(-std::f64::consts::FRAC_PI_2);
    let across = yaw * DVec3::new(0., 0.12, 0.52) - turn * DVec3::Y * middle(rod);
    Place {
        at: p.hips().translated(across.to_array()),
        turn: turn.to_array(),
    }
}
impl Wood {
    pub fn holder(&self) -> Option<u8> {
        match self {
            Self::Held(s, ..) => Some(*s),
            _ => None,
        }
    }
    pub fn length(&self) -> f64 {
        match self {
            Self::Held(_, r, _) => r.length(),
            Self::Free(_, l) => *l,
        }
    }
    pub fn rests(&self, bodies: &Bodies, world: &Domain) -> bool {
        matches!(self,Self::Free(slot,_) if bodies.rests(world,*slot))
    }
    pub fn pose(&self, bodies: &Bodies, world: &Domain) -> Pose {
        let (at, turn, velocity) = match self {
            Self::Free(slot, _) => {
                let state = bodies.state(world, *slot).expect("live timber slot");
                let [x, y, z, ..] = state.twist;
                (state.at, state.turn, [x, y, z])
            }
            Self::Held(_, r, p) => {
                let centre = DQuat::from_array(p.turn) * DVec3::Y * middle(r);
                (p.at.translated(centre.to_array()), p.turn, [0.; 3])
            }
        };
        Pose {
            at,
            turn,
            velocity,
            hubs: vec![],
            stand: 0,
            squat: [0; 2],
            asleep: self.rests(bodies, world),
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Stock {
    groups: Vec<(Vec<usize>, Vec<u8>)>,
    hands: Vec<(usize, Rod, Place)>,
}

impl Roster {
    fn add_wood(&mut self, slot: Slot, length: f64) {
        self.add(
            Tag {
                kind: Kind::Wood,
                owner: None,
            },
            Actor::Wood(Box::new(Wood::Free(slot, length))),
        );
    }
    pub(super) fn place_wood(&mut self, world: &mut Domain, at: Location) {
        let mut start = at.translated([-0.5 * LENGTH, 0., 1.]);
        let bed = world.sample(start);
        start.local[1] = bed.height + bed.water.max(HALF);
        let rod = Rod::new(Stuff::WOOD, Section::board([HALF; 2]), LENGTH);
        let place = Place::at(start).turned([0., 0., 1.], -std::f64::consts::FRAC_PI_2);
        let slot = if bed.water > HALF {
            self.bodies.add_rod(world, rod, place)
        } else {
            self.bodies.lay_rod(world, rod, place)
        };
        self.add_wood(slot, LENGTH);
    }

    pub(super) fn drop_wood(&mut self, seat: u8, world: &mut Domain, cut: bool) -> bool {
        let Some(w) = self.entries.iter_mut().find_map(|e| match &mut e.actor {
            Actor::Wood(w) if w.holder() == Some(seat) => Some(w),
            _ => None,
        }) else {
            return false;
        };
        let Wood::Held(_, r, pose) = w.as_ref() else {
            unreachable!()
        };
        let place = *pose;
        let (one, two) = if cut && r.length() > 0.5 {
            let [a, b] = r.halves();
            (a, Some(b))
        } else {
            ((**r).clone(), None)
        };
        let length = one.length();
        **w = Wood::Free(self.bodies.add_rod(world, one, place), length);
        if let Some(other) = two {
            let length = other.length();
            let slot = self.bodies.add_rod(world, other, place);
            self.add_wood(slot, length);
        }
        self.dirty = true;
        true
    }

    pub(super) fn handle(&mut self, world: &mut Domain, seat: u8, at: Location, action: Action) {
        let cut = matches!(action, Action::Cut);
        if self.drop_wood(seat, world, cut) || cut {
            return;
        }
        let near = self
            .entries
            .iter()
            .enumerate()
            .filter_map(|(i, e)| {
                let Actor::Wood(w) = &e.actor else {
                    return None;
                };
                let Wood::Free(slot, _) = **w else {
                    return None;
                };
                let d = DVec3::from(self.bodies.state(world, slot)?.at.relative_to(at)).length();
                (d <= REACH).then_some((i, slot, d))
            })
            .min_by(|a, b| a.2.total_cmp(&b.2));
        let Some((i, slot, _)) = near else { return };
        let Some((_, rod)) = self.bodies.rods(world).find(|(s, _)| *s == slot) else {
            return;
        };
        let Some(Actor::Feet(person)) = self.current(seat).map(|j| &self.entries[j].actor) else {
            return;
        };
        let place = carried(person, &rod);
        if self.bodies.remove(world, slot) {
            self.entries[i].actor =
                Actor::Wood(Box::new(Wood::Held(seat, Box::new((*rod).clone()), place)));
            self.dirty = true;
        }
    }

    pub(super) fn follow(&mut self, world: &Domain) {
        if !self.entries.iter().any(|e| e.tag.kind == Kind::Wood) {
            return;
        }
        let mut pieces: BTreeMap<_, _> = self
            .bodies
            .rods(world)
            .map(|(s, r)| (s, r.length()))
            .collect();
        for i in 0..self.entries.len() {
            let Actor::Wood(w) = &self.entries[i].actor else {
                continue;
            };
            match **w {
                Wood::Free(s, _) => {
                    if let Some(length) = pieces.remove(&s)
                        && let Actor::Wood(w) = &mut self.entries[i].actor
                    {
                        **w = Wood::Free(s, length);
                    }
                }
                Wood::Held(seat, ref r, _) => {
                    if let Some(Actor::Feet(p)) = self.current(seat).map(|j| &self.entries[j].actor)
                    {
                        let next = carried(p, r);
                        if let Actor::Wood(w) = &mut self.entries[i].actor
                            && let Wood::Held(_, _, place) = w.as_mut()
                        {
                            *place = next;
                        }
                    }
                }
            }
        }
        for (slot, length) in pieces {
            self.add_wood(slot, length);
        }
    }

    pub(super) fn save_wood(&self, world: &Domain, saves: &mut Saves, now: u32) -> Result<()> {
        let mut stock = Stock {
            groups: vec![],
            hands: vec![],
        };
        let mut ids = BTreeMap::new();
        for (i, e) in self.entries.iter().enumerate() {
            if let Actor::Wood(w) = &e.actor {
                match w.as_ref() {
                    Wood::Free(slot, _) => {
                        ids.insert(*slot, i);
                    }
                    Wood::Held(_, r, place) => stock.hands.push((i, (**r).clone(), *place)),
                }
            }
        }
        if ids.is_empty() && stock.hands.is_empty() {
            return Ok(());
        }
        // The local Rapier cache borrows the running world. Capture each
        // contact group once, even when several fragments touch.
        let movers: Vec<_> = (0..self.entries.len())
            .flat_map(|id| self.collisions.slots(id).map(|(_, slot)| slot))
            // The map rebuilds its jetty. Its posts can be in the same
            // contact group as a log without becoming loose timber.
            .chain(self.fixtures.iter().copied())
            .collect();
        while let Some((&slot, _)) = ids.first_key_value() {
            let members = body::group(&self.bodies, world, slot)?;
            let rows = members
                .into_iter()
                .map(|s| ids.remove(&s).context("unlisted body"))
                .collect::<Result<Vec<_>>>()?;
            stock.groups.push((
                rows,
                body::encode_group_with_movers(&self.bodies, world, slot, &movers)?,
            ));
        }
        let size = stock.groups.iter().map(|g| g.1.len()).sum();
        saves.row(now, (THING, 0), size, move || {
            Ok(state::encode(*b"WOOD", 1, &stock)?)
        });
        Ok(())
    }

    pub(super) fn read_wood(
        &self,
        world: &mut Domain,
        db: &oxel_chunks::WorldStore,
        head: oxel_chunks::Commit,
        list: &List,
    ) -> Result<BTreeMap<usize, Wood>> {
        let mut pieces = BTreeMap::new();
        if !list.tags.iter().any(|e| e.kind == Kind::Wood) {
            return Ok(pieces);
        }
        let stock: Stock = state::decode(*b"WOOD", 1, &read(db, head, THING, 0)?)?;
        let mut restored = vec![];
        for (ids, group) in stock.groups {
            let slots = body::restore_group(&self.bodies, world, &group)?;
            ensure!(slots.len() == ids.len(), "missing timber");
            restored.extend(ids.into_iter().zip(slots));
        }
        for (id, rod, place) in stock.hands {
            restored.push((id, self.bodies.add_rod(world, rod, place)));
        }
        let mut attach = |id, slot| -> Result<()> {
            let (_, rod) = self
                .bodies
                .rods(world)
                .find(|(s, _)| *s == slot)
                .context("expected timber")?;
            ensure!(
                pieces.insert(id, Wood::Free(slot, rod.length())).is_none(),
                "duplicate timber"
            );
            Ok(())
        };
        for (id, slot) in restored {
            attach(id, slot)?;
        }
        Ok(pieces)
    }
}
