use serde::{Deserialize, Serialize};

/// Deterministic grounding selection and work scheduling, owned by simulation.
/// Save it with the game, including its focus and rank hysteresis.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GroundingPolicy {
    /// Number of additional nearby walkers eligible for full planning.
    pub nearest: usize,
    /// Promotion range in world metres.
    pub range: f64,
    /// Extra range retained by an incumbent before demotion.
    pub range_hysteresis: f64,
    /// Consecutive rank changes required before promotion or demotion.
    pub dwell_ticks: u8,
    /// Total splitting work available per simulation tick.
    pub work_budget: u32,
    /// Simulation-owned focus position; never a rendered camera.
    pub focus: [f64; 3],
    /// Player, which is always ranked first.
    pub player: oxel_core::EntityKey,
    /// Stable key-ordered hysteresis records.
    pub ranks: Vec<GroundingRank>,
    /// Unspent work in the current tick.
    pub remaining: u32,
    /// Round-robin offset among selected non-player walkers.
    pub cursor: usize,
}

/// One walker's persisted grounding rank hysteresis.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroundingRank {
    /// Stable simulation identity, also used to break equal-distance ties.
    pub key: oxel_core::EntityKey,
    /// Current full-planner selection.
    pub selected: bool,
    /// Consecutive ticks challenging the current selection.
    pub dwell: u8,
}

impl Default for GroundingPolicy {
    fn default() -> Self {
        Self {
            nearest: 1,
            range: 24.0,
            range_hysteresis: 2.0,
            dwell_ticks: 8,
            work_budget: 128,
            focus: [0.0; 3],
            player: oxel_core::EntityKey(0),
            ranks: Vec::new(),
            remaining: 128,
            cursor: 0,
        }
    }
}

impl GroundingPolicy {
    /// Ranks finite simulation positions, applies range/rank hysteresis, and
    /// starts a fresh deterministic work budget. Candidate order is irrelevant.
    pub fn begin_tick(
        &mut self,
        player: oxel_core::EntityKey,
        focus: oxel_core::glam::DVec3,
        candidates: &[(oxel_core::EntityKey, oxel_core::glam::DVec3)],
    ) {
        self.player = player;
        self.focus = focus.to_array();
        self.remaining = self.work_budget;
        let mut ranked: Vec<_> = candidates
            .iter()
            .filter_map(|&(key, pos)| {
                let distance = pos.distance_squared(focus);
                let incumbent = self.ranks.iter().any(|r| r.key == key && r.selected);
                let range = self.range
                    + if incumbent {
                        self.range_hysteresis
                    } else {
                        0.0
                    };
                (key != player
                    && distance.is_finite()
                    && range.is_finite()
                    && range >= 0.0
                    && distance <= range * range)
                    .then_some((key, distance))
            })
            .collect();
        ranked.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
        ranked.dedup_by_key(|r| r.0);
        ranked.truncate(self.nearest);
        self.ranks
            .retain(|r| r.key != player && candidates.iter().any(|c| c.0 == r.key));
        for &(key, _) in candidates {
            if key == player || self.ranks.iter().any(|r| r.key == key) {
                continue;
            }
            self.ranks.push(GroundingRank {
                key,
                selected: false,
                dwell: 0,
            });
        }
        self.ranks.sort_by_key(|r| r.key);
        for rank in &mut self.ranks {
            let desired = ranked.iter().any(|r| r.0 == rank.key);
            if desired == rank.selected {
                rank.dwell = 0;
            } else {
                rank.dwell = rank.dwell.saturating_add(1);
                if rank.dwell >= self.dwell_ticks.max(1) {
                    rank.selected = desired;
                    rank.dwell = 0;
                }
            }
        }
        let mut selected: Vec<_> = self
            .ranks
            .iter()
            .filter(|r| r.selected)
            .map(|r| r.key)
            .collect();
        selected.sort_by_key(|key| {
            (
                ranked
                    .iter()
                    .position(|r| r.0 == *key)
                    .unwrap_or(usize::MAX),
                *key,
            )
        });
        selected.truncate(self.nearest);
        for rank in &mut self.ranks {
            if rank.selected && !selected.contains(&rank.key) {
                rank.selected = false;
                rank.dwell = 0;
            }
        }
        self.cursor = self.cursor.wrapping_add(1);
    }

    /// Whether this walker should use the planner; the player is unconditional.
    pub fn planned(&self, key: oxel_core::EntityKey) -> bool {
        key == self.player || self.ranks.iter().any(|r| r.key == key && r.selected)
    }

    /// Player first, then selected walkers in a persistent fair rotation.
    /// Call the cheap path for any candidate absent from this order.
    pub fn order(&self) -> Vec<oxel_core::EntityKey> {
        let mut others: Vec<_> = self
            .ranks
            .iter()
            .filter(|r| r.selected)
            .map(|r| r.key)
            .collect();
        if !others.is_empty() {
            let offset = self.cursor % others.len();
            others.rotate_left(offset);
        }
        let mut out = vec![self.player];
        out.extend(others);
        out
    }

    /// Charges measured deterministic work, including failed preparations.
    pub fn charge(&mut self, work: u32) {
        self.remaining = self.remaining.saturating_sub(work);
    }
}

#[cfg(test)]
#[path = "legacy_policy_tests.rs"]
mod tests;
