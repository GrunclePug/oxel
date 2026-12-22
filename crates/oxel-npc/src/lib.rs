//! Daily routines and persistent navigation progress, independent of physics.

#[cfg(feature = "hostile")]
pub mod hostile;
#[cfg(feature = "movement")]
pub mod movement;

#[cfg(all(test, feature = "movement"))]
mod door_tests;
#[cfg(all(test, feature = "movement"))]
#[path = "../../oxel-nav/tests/support/yard.rs"]
mod testyard;

use glam::DVec3;
use oxel_core::{EntityKey, Registry, Tick};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Persistent progress through a permitted doorway.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DoorProgress {
    /// Door being approached or crossed.
    pub key: EntityKey,
    /// Validated stand-off on the route entry side (retreat target during recovery).
    pub approach: DVec3,
    /// Route entry side of the doorway plane, either -1 or 1.
    pub side: f64,
    /// This resident requested opening and owns optional closing.
    pub opened: bool,
    /// Arrived at the stand-off with an Open enabled link; moving to far-side clearance.
    pub crossing: bool,
    /// Retreating outward to swing clearance plus a route planning margin.
    #[serde(default)]
    pub recovering: bool,
}

/// An activity selected by a daily routine.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Activity {
    /// Walk to a world position.
    TravelTo(DVec3),
    /// Stand at a game's activity anchor.
    Work(EntityKey),
    /// Rest at a bed anchor.
    Sleep(EntityKey),
    /// Choose destinations within this radius of the activity's starting point.
    Wander(f64),
}

/// One daily transition, with its hour in [0, 24).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Slot {
    /// Local simulation hour.
    pub hour: f64,
    /// Activity beginning at this hour.
    pub activity: Activity,
}

/// A repeating daily routine. Slots must be strictly ordered by hour.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Schedule {
    /// The day's activity transitions.
    pub slots: Vec<Slot>,
}

impl Schedule {
    /// Checks hours, ordering, positions and wander radii.
    ///
    /// # Errors
    /// Returns a description if the routine is empty or invalid.
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.slots.is_empty() {
            return Err("schedule is empty");
        }
        let mut previous = -1.0;
        for slot in &self.slots {
            if !(0.0..24.0).contains(&slot.hour) || slot.hour <= previous {
                return Err("schedule hours must increase within [0, 24)");
            }
            match slot.activity {
                Activity::TravelTo(p) if !p.is_finite() => {
                    return Err("destination must be finite");
                }
                Activity::Wander(r) if !r.is_finite() || r <= 0.0 => {
                    return Err("wander radius must be positive");
                }
                _ => {}
            }
            previous = slot.hour;
        }
        Ok(())
    }

    /// Selects the latest slot, wrapping across midnight. Invalid routines
    /// or nonfinite hours return `None`.
    pub fn at(&self, hour: f64) -> Option<usize> {
        if !hour.is_finite() || self.validate().is_err() {
            return None;
        }
        let hour = hour.rem_euclid(24.0);
        Some(
            self.slots
                .iter()
                .rposition(|s| s.hour <= hour)
                .unwrap_or(self.slots.len() - 1),
        )
    }
}

/// The current autonomous behavior.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NpcState {
    /// At a travel destination or waiting for a route.
    Idle,
    /// Following a path.
    Navigating,
    /// Working or sleeping at an anchor.
    Interacting,
    /// Paused to face a nearby visible player.
    Alarmed,
}

/// Serializable routine progress. Games keep their walker and animation
/// beside this component and resolve entity anchors themselves.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(from = "SavedNpc")]
pub struct Npc {
    /// Game-supplied permission, in stable key order.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub door_keys: BTreeSet<EntityKey>,
    /// Close doors opened by this resident after crossing.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub close_doors: bool,
    /// Saved doorway sequence, independent of navigation mesh indices.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub door_progress: Option<DoorProgress>,
    /// Local detour waypoints, retained across saves.
    #[serde(default)]
    pub avoidance: Vec<DVec3>,
    /// Elapsed ticks without clearance or sufficient detour progress.
    #[serde(default)]
    pub blocked_ticks: u64,
    /// Whether the single extra detour try after a timeout has begun.
    #[serde(default)]
    pub retrying: bool,
    /// Selected routine slot.
    pub slot: Option<usize>,
    /// Current behavior.
    pub state: NpcState,
    /// Tick when the current activity began (used for lateness).
    pub started: Tick,
    /// Current target, retained during reactions.
    pub destination: Option<DVec3>,
    /// World-space waypoints from the navigation query.
    pub path: Vec<DVec3>,
    /// Next waypoint to reach.
    pub waypoint: usize,
    /// Centre for a wander activity.
    pub wander_origin: DVec3,
}

#[derive(Deserialize)]
struct SavedNpc {
    #[serde(default)]
    door_keys: BTreeSet<EntityKey>,
    #[serde(default)]
    close_doors: bool,
    #[serde(default)]
    door_progress: Option<DoorProgress>,
    /// Local detour waypoints, retained across saves.
    #[serde(default)]
    pub avoidance: Vec<DVec3>,
    /// Elapsed ticks without clearance or sufficient detour progress.
    #[serde(default)]
    pub blocked_ticks: u64,
    /// Whether the single extra detour try after a timeout has begun.
    #[serde(default)]
    pub retrying: bool,
    /// Selected routine slot.
    pub slot: Option<usize>,
    /// Current behavior.
    pub state: NpcState,
    /// Tick when the current activity began (used for lateness).
    pub started: Tick,
    /// Current target, retained during reactions.
    pub destination: Option<DVec3>,
    /// World-space waypoints from the navigation query.
    pub path: Vec<DVec3>,
    /// Next waypoint to reach.
    pub waypoint: usize,
    /// Centre for a wander activity.
    pub wander_origin: DVec3,
}

impl From<SavedNpc> for Npc {
    fn from(saved: SavedNpc) -> Self {
        // Saves predating the separate retry field used bit 62 as its base.
        let legacy = saved.blocked_ticks >= (1_u64 << 62);
        Self {
            door_keys: saved.door_keys,
            close_doors: saved.close_doors,
            door_progress: saved.door_progress,
            avoidance: saved.avoidance,
            blocked_ticks: saved.blocked_ticks - if legacy { 1_u64 << 62 } else { 0 },
            retrying: saved.retrying || legacy,
            slot: saved.slot,
            state: saved.state,
            started: saved.started,
            destination: saved.destination,
            path: saved.path,
            waypoint: saved.waypoint,
            wander_origin: saved.wander_origin,
        }
    }
}

impl Default for Npc {
    fn default() -> Self {
        Self {
            door_keys: BTreeSet::new(),
            close_doors: false,
            door_progress: None,
            avoidance: Vec::new(),
            blocked_ticks: 0,
            retrying: false,
            slot: None,
            state: NpcState::Idle,
            started: Tick(0),
            destination: None,
            path: Vec::new(),
            waypoint: 0,
            wander_origin: DVec3::ZERO,
        }
    }
}

/// Registers the routine and its progress for saves and registry dumps.
pub fn register(registry: &mut Registry) {
    registry
        .component::<Npc>("Npc")
        .component::<Schedule>("Schedule");
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn npc_loads_legacy_retry_counter() {
        for (blocked, retrying, elapsed) in [(7, false, 7), ((1_u64 << 62) + 17, true, 17)] {
            let text = format!(
                "(blocked_ticks:{blocked},slot:None,state:Idle,started:Tick(0),destination:None,path:[],waypoint:0,wander_origin:(0.0,0.0,0.0))"
            );
            let npc: Npc = ron::from_str(&text).expect("legacy NPC");
            assert_eq!(npc.blocked_ticks, elapsed);
            assert_eq!(npc.retrying, retrying);
            assert!(npc.door_keys.is_empty());
            assert!(!npc.close_doors);
            assert!(npc.door_progress.is_none());
            let saved = ron::to_string(&npc).expect("save");
            assert_eq!(ron::from_str::<Npc>(&saved).expect("reload"), npc);
        }
    }

    #[test]
    fn daily_boundaries_and_invalid_data() {
        let mut s = Schedule {
            slots: vec![
                Slot {
                    hour: 6.0,
                    activity: Activity::Wander(2.0),
                },
                Slot {
                    hour: 18.0,
                    activity: Activity::Sleep(EntityKey(1)),
                },
            ],
        };
        for (hour, expected) in [
            (0.0, 1),
            (5.999, 1),
            (6.0, 0),
            (17.999, 0),
            (18.0, 1),
            (24.0, 1),
            (30.0, 0),
        ] {
            assert_eq!(s.at(hour), Some(expected));
        }
        assert_eq!(s.at(f64::NAN), None);
        s.slots[1].hour = 6.0;
        assert!(s.validate().is_err());
        s.slots.clear();
        assert!(s.validate().is_err());
    }
}
