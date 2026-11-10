//! Health and damage (SPEC 5.16): a health component, damage collected during
//! a tick and applied once, in a fixed order, and the events that produced.
//!
//! The engine holds no game rules: how much a hit takes, and from whom, is the
//! game's to decide. It pushes [`Damage`] into [`Damages`] from any system,
//! then calls [`Damages::apply`] once a tick, after every system that deals
//! damage, so the order the systems ran in never changes who dies first.

use serde::{Deserialize, Serialize};

use crate::dump::{Dump, DumpError};
use crate::sim::{EntityKey, Sim};

/// An entity's health: from 0 (dead) to `max`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Health {
    /// Health left.
    pub current: u32,
    /// Full health.
    pub max: u32,
}

impl Health {
    /// Full health of `max`.
    pub fn new(max: u32) -> Self {
        Self { current: max, max }
    }

    /// Whether any health is left.
    pub fn alive(&self) -> bool {
        self.current > 0
    }
}

/// Damage waiting to be applied.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Damage {
    /// Who takes it.
    pub target: EntityKey,
    /// Who deals it, if anyone (a fall or a trap has no source).
    pub source: Option<EntityKey>,
    /// How much health it takes.
    pub amount: u32,
    /// Its place among this tick's damage, in the order it was pushed.
    pub seq: u32,
}

/// Damage that was applied.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dealt {
    /// Who took it.
    pub target: EntityKey,
    /// Who dealt it.
    pub source: Option<EntityKey>,
    /// Its [`Damage::seq`].
    pub seq: u32,
    /// The health it took: its amount, or what was left if that was less.
    pub taken: u32,
    /// The target's health after it.
    pub left: u32,
}

/// A target whose health reached zero.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Died {
    /// Who died.
    pub target: EntityKey,
    /// The source of the damage that took the last of its health.
    pub source: Option<EntityKey>,
}

/// The tick's damage: pushed by systems, applied once by [`Damages::apply`],
/// and the events of the last apply, kept until the next.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Damages {
    pending: Vec<Damage>,
    next_seq: u32,
    dealt: Vec<Dealt>,
    died: Vec<Died>,
}

impl Damages {
    /// No damage pending and no events.
    pub fn new() -> Self {
        Self::default()
    }

    /// Queues `amount` of damage to `target` from `source`, numbered in push order.
    pub fn push(&mut self, target: EntityKey, source: Option<EntityKey>, amount: u32) {
        self.pending.push(Damage {
            target,
            source,
            amount,
            seq: self.next_seq,
        });
        self.next_seq += 1;
    }

    /// Damage pushed since the last apply.
    pub fn pending(&self) -> &[Damage] {
        &self.pending
    }

    /// What the last apply dealt, in the order it applied it.
    pub fn dealt(&self) -> &[Dealt] {
        &self.dealt
    }

    /// Who the last apply killed, in the order they died.
    pub fn died(&self) -> &[Died] {
        &self.died
    }

    /// Applies the pending damage to the targets' [`Health`], sorted by
    /// target key, then source (none first), then push order, and replaces
    /// the last apply's events with this one's. Damage to an entity with no
    /// `Health`, or none left, is dropped without an event. A target whose
    /// health reaches zero gets one [`Died`] event, from the damage that did it.
    pub fn apply(&mut self, sim: &mut Sim) {
        self.dealt.clear();
        self.died.clear();
        // `None` sorts before any key.
        self.pending.sort_by_key(|d| (d.target, d.source, d.seq));
        for d in self.pending.drain(..) {
            let Some(entity) = sim.entity(d.target) else {
                continue;
            };
            let Ok(mut health) = sim.world.get::<&mut Health>(entity) else {
                continue;
            };
            if !health.alive() {
                continue;
            }
            let taken = d.amount.min(health.current);
            health.current -= taken;
            self.dealt.push(Dealt {
                target: d.target,
                source: d.source,
                seq: d.seq,
                taken,
                left: health.current,
            });
            if !health.alive() {
                self.died.push(Died {
                    target: d.target,
                    source: d.source,
                });
            }
        }
        self.next_seq = 0;
    }

    /// Adds every entity's `Health` (as "Health") and this queue, pending
    /// damage and the last apply's events (as the resource "damage"), to a dump.
    ///
    /// # Errors
    ///
    /// Returns [`DumpError::Serialize`] if a value can't be written as RON.
    pub fn dump(&self, sim: &Sim, out: &mut Dump) -> Result<(), DumpError> {
        out.resource("damage", self)?;
        out.component::<Health>(sim, "Health")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spawn(sim: &mut Sim, max: u32) -> EntityKey {
        sim.spawn((Health::new(max),)).1
    }

    fn health(sim: &Sim, key: EntityKey) -> Health {
        let e = sim.entity(key).expect("alive");
        *sim.world.get::<&Health>(e).expect("has health")
    }

    #[test]
    fn damage_waits_for_apply_and_takes_health() {
        let mut sim = Sim::new(1);
        let a = spawn(&mut sim, 10);
        let mut d = Damages::new();
        d.push(a, None, 3);
        assert_eq!(health(&sim, a).current, 10, "nothing happens before apply");
        assert_eq!(d.pending().len(), 1);
        d.apply(&mut sim);
        assert_eq!(
            health(&sim, a),
            Health {
                current: 7,
                max: 10
            }
        );
        assert!(d.pending().is_empty());
        assert_eq!(
            d.dealt(),
            [Dealt {
                target: a,
                source: None,
                seq: 0,
                taken: 3,
                left: 7
            }]
        );
        assert!(d.died().is_empty());
        // Events last until the next apply, which clears them.
        d.apply(&mut sim);
        assert!(d.dealt().is_empty());
    }

    #[test]
    fn hits_in_one_tick_apply_in_key_order_whatever_the_push_order() {
        let mut sim = Sim::new(1);
        let attacker = spawn(&mut sim, 5);
        let other = spawn(&mut sim, 5);
        let low = spawn(&mut sim, 4);
        let high = spawn(&mut sim, 4);
        // Pushed high target first, later source first, a sourceless one last.
        let mut d = Damages::new();
        d.push(high, Some(other), 1);
        d.push(low, Some(other), 2);
        d.push(low, Some(attacker), 3);
        d.push(low, None, 1);
        d.push(low, Some(attacker), 1);
        d.apply(&mut sim);
        let order: Vec<_> = d
            .dealt()
            .iter()
            .map(|e| (e.target, e.source, e.seq, e.taken, e.left))
            .collect();
        assert_eq!(
            order,
            [
                (low, None, 3, 1, 3),
                (low, Some(attacker), 2, 3, 0),
                (high, Some(other), 0, 1, 3),
            ],
            "the target's later hits are dropped once it is dead"
        );
        // The second attacker hit (seq 4) and the other's (seq 1) came after death.
        assert_eq!(
            d.died(),
            [Died {
                target: low,
                source: Some(attacker)
            }]
        );
        assert_eq!(health(&sim, low).current, 0);
        assert_eq!(health(&sim, high).current, 3);
    }

    #[test]
    fn death_happens_once_and_the_dead_take_no_more() {
        let mut sim = Sim::new(1);
        let a = spawn(&mut sim, 3);
        let src = spawn(&mut sim, 1);
        let mut d = Damages::new();
        d.push(a, Some(src), 5);
        d.apply(&mut sim);
        assert_eq!(d.dealt()[0].taken, 3, "takes only what is left");
        assert_eq!(
            d.died(),
            [Died {
                target: a,
                source: Some(src)
            }]
        );
        d.push(a, Some(src), 1);
        d.apply(&mut sim);
        assert!(d.dealt().is_empty() && d.died().is_empty());
        // Damage to something without health, or no longer there, is dropped.
        let rock = sim.spawn((7u8,)).1;
        d.push(rock, None, 1);
        d.push(EntityKey(999), None, 1);
        d.apply(&mut sim);
        assert!(d.dealt().is_empty());
    }

    #[test]
    fn dumps_carry_health_and_the_ticks_events() {
        let mut sim = Sim::new(3);
        let a = spawn(&mut sim, 2);
        let b = spawn(&mut sim, 9);
        let mut d = Damages::new();
        d.push(b, Some(a), 4);
        d.push(a, Some(b), 2);
        d.apply(&mut sim);
        d.push(b, None, 1);
        let mut dump = Dump::new(&sim);
        d.dump(&sim, &mut dump).expect("serializes");
        let text = dump.finish();
        let want = "\
    resources: {
        \"damage\": (pending: [(target: (2), source: None, amount: 1, seq: 0)], next_seq: 1, \
dealt: [(target: (1), source: Some((2)), seq: 1, taken: 2, left: 0), \
(target: (2), source: Some((1)), seq: 0, taken: 4, left: 5)], died: [(target: (1), source: Some((2)))]),
    },
    entities: [
        (key: 1, components: {
            \"Health\": (current: 0, max: 2),
        }),
        (key: 2, components: {
            \"Health\": (current: 5, max: 9),
        }),
    ],
";
        assert!(text.contains(want), "{text}");
    }
}
