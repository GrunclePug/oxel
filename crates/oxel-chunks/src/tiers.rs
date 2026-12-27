//! Only simulation observers enter this policy. A view can never wake a cube.
use std::time::Duration;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Budget {
    pub bytes: usize,
    pub work: Duration,
}
impl Budget {
    /// Reserve estimated worker time for this tick and additional resident bytes.
    /// Start the next tick with the same byte limit less live and in-flight pages.
    pub fn claim(&mut self, cost: Self) -> bool {
        let Some(work) = self.work.checked_sub(cost.work) else {
            return false;
        };
        let Some(bytes) = self.bytes.checked_sub(cost.bytes) else {
            return false;
        };
        *self = Self { bytes, work };
        true
    }
}

/// One row per format, ordered from fallback (row zero) to finest.
/// Half-widths are measured in metres along the local i,j,h axes.
#[derive(Clone, Copy, Debug)]
pub struct Tier {
    pub radius: [f64; 3],
    pub step: [u32; 3],
    pub limit: Budget,
}

#[derive(Clone, Copy, Debug)]
pub struct Place<'a> {
    /// A site can pin already demanded or edited cubes to a minimum row.
    pub minimum: usize,
    pub min: [f64; 3],
    pub max: [f64; 3],
    pub tiers: &'a [Tier],
}

/// Supply the resolved game, world or scene value. With one row there is
/// nothing to stream and the host creates no loader.
#[derive(Clone, Copy, Debug)]
pub struct Settings<'a> {
    pub tiers: &'a [Tier],
    pub places: &'a [Place<'a>],
    pub ahead: Duration,
    pub margin: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct Observer {
    pub position: [f64; 3],
    pub velocity: [f64; 3],
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Demand {
    /// The simulation wants this row. Work may continue on a lower row.
    pub active: usize,
    /// Lookahead may fill a pool but cannot change physics.
    pub preload: usize,
}

impl<'a> Settings<'a> {
    pub fn resolve(game: Self, world: Option<Self>, scene: Option<Self>) -> Self {
        scene.or(world).unwrap_or(game)
    }

    /// Last matching box wins. Use coordinates relative to a common local
    /// origin on large worlds. Boxes are half open to assign each seam once.
    fn place(&self, position: [f64; 3]) -> Option<&Place<'a>> {
        if self.tiers.len() <= 1 {
            return None;
        }
        self.places
            .iter()
            .rev()
            .find(|p| (0..3).all(|i| (p.min[i]..p.max[i]).contains(&position[i])))
    }
    pub fn table(&self, position: [f64; 3]) -> &'a [Tier] {
        self.place(position).map_or(self.tiers, |p| p.tiers)
    }

    /// Call on changed interest, activity or contact, never to scan the world.
    /// Awake is the lowest acceptable tier for the law, even without observers.
    pub fn demand(
        &self,
        centre: [f64; 3],
        observers: &[Observer],
        current: usize,
        awake: usize,
    ) -> Demand {
        let (rows, minimum) = self
            .place(centre)
            .map_or((self.tiers, 0), |p| (p.tiers, p.minimum));
        let mut active = awake.max(minimum).min(rows.len().saturating_sub(1));
        let mut preload = active;
        for (i, row) in rows.iter().enumerate().skip(active + 1) {
            let margin = if current >= i { self.margin } else { 0. };
            for o in observers {
                let mut enter = 0_f64;
                let mut exit = self.ahead.as_secs_f64();
                // Intersect the swept segment with all three slabs at the same time.
                for (k, &coord) in centre.iter().enumerate() {
                    let r = row.radius[k] + margin;
                    let x = coord - o.position[k];
                    let speed = o.velocity[k];
                    if speed == 0. {
                        if x.abs() > r {
                            exit = -1.;
                            break;
                        }
                    } else {
                        let a = (x - r) / speed;
                        let b = (x + r) / speed;
                        enter = enter.max(a.min(b));
                        exit = exit.min(a.max(b));
                    }
                }
                if enter <= exit {
                    preload = i;
                    if enter == 0. {
                        active = i;
                        break;
                    }
                }
            }
        }
        Demand { active, preload }
    }
}
