//! Motion of the wood above and below a cut. Mass, inertia and contacts follow from the tree.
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
        let joints = body.links.iter().map(|l| Joint {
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
        });
        Self {
            at: body.at,
            speed: body.speed,
            joints: joints.collect(),
            high: body.span()[1],
            plate: body.plate.clone().map(Box::new),
            stands: body.stands,
            splits: body.splits,
        }
    }

    pub fn valid(&self, from: f64, tree: &Tree, cut: Option<f64>) -> bool {
        let finite = |all: &[DVec3]| all.iter().all(|v| v.is_finite());
        let most = |x: f64, most: f64| (0.0..=most).contains(&x);
        let positive = |all: &[f64]| all.iter().all(|x| x.is_finite() && *x >= 0.);
        let strand = |s: &Strand| finite(&[s.at, s.out]) && s.worst.into_iter().all(f64::is_finite);
        let holds = |r: &Roots| {
            (1e-6..=50.).contains(&r.radius)
                && most(r.depth, 50.)
                && [r.mass, r.gravity].into_iter().all(f64::is_finite)
                && !r.pads.is_empty()
                && !r.strands.is_empty()
                && r.strands.iter().all(strand)
                && r.pads.iter().all(|p| p.is_finite())
        };
        let plate = |p: &Plate| {
            p.home.is_finite()
                && (1e-6..=50.).contains(&p.radius)
                && most(p.depth, 50.)
                && most(p.soil, 1e8)
                && most(p.wood, 1e8)
                && p.roots.as_ref().is_none_or(holds)
        };
        let tear = |t: Tear| {
            [t.open, t.most, t.parts, t.energy]
                .into_iter()
                .all(f64::is_finite)
                && t.parts > 0.
                && t.way.is_finite()
        };
        let fits = |j: &Joint, end: f64| {
            (0.0..=end - 1e-6).contains(&j.from)
                && most(j.spring, 1e18)
                && j.turn.is_normalized()
                && finite(&[j.spin, j.set, j.spared])
                && j.bent.is_finite()
                && most(j.leaves, 1.)
                && positive(&j.reach)
                && j.tear.is_none_or(tear)
        };
        let ends = self
            .joints
            .iter()
            .skip(1)
            .map(|j| j.from)
            .chain([self.high]);
        (1..=MOST).contains(&self.joints.len())
            && finite(&[self.at, self.speed, self.stands])
            && self.at.abs().max_element() <= 100_000.
            && self.speed.length() <= 1_000.
            && positive(&self.splits)
            && (from..=tree.height + 1e-6).contains(&self.high)
            && (from - self.joints[0].from).abs() <= 1e-6
            && self.plate.is_some() == (from == 0.)
            && self.plate.as_deref().is_none_or(plate)
            && cut.is_none_or(|h| self.joints[1..].iter().any(|j| (j.from - h).abs() < AT_CUT))
            && self.joints.iter().zip(ends).all(|(j, end)| fits(j, end))
            && self.joints[0].tear.is_none()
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
        let nodes = self.joints.iter().map(|j| j.from).chain([self.high]);
        let spring = self.joints.iter().map(|j| j.spring);
        let chain = Chain::with(tree, nodes.collect(), spring.collect());
        let mut body = Moving::loose(chain, tree, self.at, DQuat::IDENTITY, gravity);
        (body.speed, body.tough) = (self.speed, tough);
        (body.stands, body.splits) = (self.stands, self.splits);
        body.scale_limbs(grip);
        if let Some(plate) = self.plate {
            body.root(*plate);
        }
        for (l, j) in body.links.iter_mut().zip(self.joints) {
            (l.turn, l.spin) = (j.turn, j.spin);
            (l.set, l.bent, l.spared) = (j.set, j.bent, j.spared);
            (l.tear, l.leaves) = (j.tear, j.leaves);
            let reach = l.limbs.reach;
            l.limbs
                .shorten(|i| (j.reach[i] / reach[i].max(1e-9)).min(1.));
        }
        body.pace();
        body
    }
}
