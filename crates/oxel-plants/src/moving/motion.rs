//! Motion of the wood above and below a cut. Rebuild mass, inertia and
//! transient contacts from the known tree, its link spans and the ground.
use super::*;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
struct Joint {
    from: f64,
    spring: f64,
    turn: DQuat,
    spin: DVec3,
    set: DVec3,
    bent: f64,
    spared: DVec3,
    tear: Option<Tear>,
    reach: [f64; WAYS],
    leaves: f64,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Motion {
    at: DVec3,
    speed: DVec3,
    joints: Vec<Joint>,
    high: f64,
    plate: Option<Box<Plate>>,
    stands: DVec3,
    splits: [f64; 2],
}

impl Motion {
    pub fn of(body: &Moving) -> Self {
        let joints = body
            .links
            .iter()
            .map(|l| Joint {
                from: l.from,
                spring: l.spring,
                turn: l.turn,
                spin: l.spin,
                set: l.set,
                bent: l.bent,
                spared: l.spared,
                tear: l.tear,
                reach: l.limbs.reach,
                leaves: l.leaves,
            })
            .collect();
        Self {
            at: body.at,
            speed: body.speed,
            joints,
            high: body.span()[1],
            plate: body.plate.clone().map(Box::new),
            stands: body.stands,
            splits: body.splits,
        }
    }

    pub fn valid(&self, from: f64, tree: &Tree, cut: Option<f64>) -> bool {
        if !(1..=MOST).contains(&self.joints.len())
            || !self.at.is_finite()
            || !self.speed.is_finite()
            || !self.stands.is_finite()
            || self.at.abs().max_element() > 100_000.
            || self.speed.length() > 1_000.
            || !self.splits.iter().all(|x| x.is_finite() && *x >= 0.)
            || !(from..=tree.height + 1e-6).contains(&self.high)
            || (from - self.joints[0].from).abs() > 1e-6
            || self.plate.is_some() != (from == 0.)
            || self.plate.as_ref().is_some_and(|p| {
                !p.home.is_finite()
                    || !(1e-6..=50.).contains(&p.radius)
                    || !(0.0..=50.).contains(&p.depth)
                    || !(0.0..=1e8).contains(&p.soil)
                    || !(0.0..=1e8).contains(&p.wood)
                    || p.roots.as_ref().is_some_and(|r| {
                        !(1e-6..=50.).contains(&r.radius)
                            || !(0.0..=50.).contains(&r.depth)
                            || !r.mass.is_finite()
                            || !r.gravity.is_finite()
                            || r.pads.is_empty()
                            || r.strands.is_empty()
                            || r.strands.iter().any(|s| {
                                !s.at.is_finite()
                                    || !s.out.is_finite()
                                    || !s.worst.into_iter().all(f64::is_finite)
                            })
                            || r.pads.iter().any(|p| {
                                !p.at.is_finite() || !p.sunk.is_finite() || !p.lifted.is_finite()
                            })
                    })
            })
            || cut.is_some_and(|h| !self.joints[1..].iter().any(|j| (j.from - h).abs() < 1e-5))
        {
            return false;
        }
        let mut end = self.high;
        for j in self.joints.iter().rev() {
            if !(0.0..=end - 1e-6).contains(&j.from)
                || !(0.0..=1e18).contains(&j.spring)
                || !j.turn.is_normalized()
                || !j.spin.is_finite()
                || !j.set.is_finite()
                || !j.spared.is_finite()
                || !j.bent.is_finite()
                || !(0.0..=1.).contains(&j.leaves)
                || !j.reach.iter().all(|x| x.is_finite() && *x >= 0.)
                || j.tear.is_some_and(|t| {
                    !t.open.is_finite()
                        || !t.most.is_finite()
                        || !t.parts.is_finite()
                        || t.parts <= 0.
                        || !t.way.is_finite()
                        || !t.energy.is_finite()
                })
            {
                return false;
            }
            end = j.from;
        }
        self.joints[0].tear.is_none()
    }

    #[cfg(test)]
    pub fn remove_pads(&mut self) {
        self.plate
            .as_mut()
            .unwrap()
            .roots
            .as_mut()
            .unwrap()
            .pads
            .clear();
    }

    pub fn plate(&self) -> Option<&Plate> {
        self.plate.as_deref()
    }

    pub fn high(&self) -> f64 {
        self.high
    }

    /// The caller has checked the tree, joint count and all the spans.
    pub fn restore(self, tree: &Tree, gravity: f64, tough: f64, grip: f64) -> Moving {
        let nodes = self
            .joints
            .iter()
            .map(|j| j.from)
            .chain([self.high])
            .collect();
        let spring = self.joints.iter().map(|j| j.spring).collect();
        let mut body = Moving::loose(
            Chain::with(tree, nodes, spring),
            tree,
            self.at,
            DQuat::IDENTITY,
            gravity,
        );
        body.speed = self.speed;
        body.tough = tough;
        body.stands = self.stands;
        body.splits = self.splits;
        body.scale_limbs(grip);
        if let Some(plate) = self.plate {
            body.root(*plate);
        }
        for (l, j) in body.links.iter_mut().zip(self.joints) {
            l.turn = j.turn;
            l.spin = j.spin;
            l.set = j.set;
            l.bent = j.bent;
            l.spared = j.spared;
            l.tear = j.tear;
            l.leaves = j.leaves;
            let reach = l.limbs.reach;
            l.limbs
                .shorten(|i| (j.reach[i] / reach[i].max(1e-9)).min(1.));
        }
        body.pace();
        body
    }
}
