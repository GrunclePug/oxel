//! The forest owns the wood. A sawyer owns only a stance, the tool in hand
//! and the next place they intend to put it.
#[cfg(test)]
mod tests;

use super::{Intent, Person, Placed, SawRig, ToolSpec, ToolTuning, Wield};
use glam::{DQuat, DVec3};
use oxel_ground::{Domain, Location};
use oxel_plants::forest::{
    Bow, Drawn, Forest, Which, looks,
    saw::{Lay, POWER, Pass},
};
use oxel_walker::skeleton::Joint;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Move {
    SizeUp,
    Walk,
    Work,
    Withdraw,
    Leave,
    Align,
    Insert,
}

#[derive(Clone, Copy, Debug)]
struct Target {
    /// Relative to the foot of the tree, in world axes.
    housing: DVec3,
    rotation: DQuat,
    /// Pull back until the tip clears the near bark.
    withdraw: f64,
}

impl Target {
    fn outside(mut self) -> Self {
        self.housing -= self.rotation * (self.withdraw * DVec3::Z);
        self
    }

    fn pose(&self, base: Location, hips: Location) -> Placed {
        Placed {
            at: base.translated(self.housing.to_array()).relative_to(hips),
            turn: self.rotation.to_array(),
        }
    }

    fn near(&self, actual: Placed, want: Placed) -> bool {
        let rotation = DQuat::from_array(actual.turn);
        rotation.angle_between(self.rotation) < 0.015
            && DVec3::from_array(actual.at).distance(DVec3::from_array(want.at)) < 0.002
    }
}

#[derive(Clone, Copy)]
struct Stance {
    /// Horizontal position and direction in which to face.
    at: DVec3,
    face: DVec3,
    /// First contact from this stance. None for the lever or wedge.
    sweep: Option<Pass>,
}

impl Stance {
    fn new(target: Target, sweep: Option<Pass>) -> Self {
        let bar = level(target.rotation * DVec3::Z);
        // Keep the bar to the right and the front (left) hand farther
        // forward than the throttle hand. Leave room to bend at the hip.
        let face = if sweep.is_some() {
            (bar - 1.1 * DVec3::Y.cross(bar)).normalize()
        } else {
            bar
        };
        // The centre of the soles moves forward as the knees bend.
        // Include that shift in the standing reach.
        let range = if sweep.is_some() { 0.75 } else { 0.65 };
        // Look along the guide from beside the powerhead. Step to the
        // open side to leave room for the helmet when bending forward.
        let across = DVec3::Y.cross(face);
        let shift = if sweep.is_some() {
            0.13 * target.housing.dot(across).signum()
        } else {
            0.
        };
        let at = target.housing.with_y(0.) - range * face + shift * across;
        Self { at, face, sweep }
    }
    /// A bank can put the cut below the soles. Step in far enough
    /// to reach it without straightening the elbow or kneeling in the
    /// soil. Allow the same clearance for the helmet on level ground.
    fn on(target: Target, sweep: Option<Pass>, rise: impl FnOnce(DVec3) -> f64) -> Self {
        let mut stand = Self::new(target, sweep);
        let above = target.housing.y - rise(stand.at);
        let close = (0.08 - above).clamp(0., 0.09);
        stand.at += stand.face * close;
        stand
    }
    /// The left boot leads, on the same side as the front handle.
    /// As the knees fold the weight of the arms and saw moves forward.
    /// Keep the rear ankle under the hips so the knee can bend above it.
    fn feet(&self, origin: Location) -> [Location; 2] {
        let half = 0.15 * DVec3::Y.cross(self.face) + 0.06 * self.face;
        let centre = self.at + 0.09 * self.face;
        [1., -1.].map(|side| origin.translated((centre + side * half).to_array()))
    }

    fn same_sweep(&self, pass: Option<Pass>) -> bool {
        match (self.sweep, pass) {
            (None, None) => true,
            (Some(old), Some(next)) => {
                old.face == next.face
                    && old.side == next.side
                    && old.backwards() == next.backwards()
                    && old.to == next.to
            }
            _ => false,
        }
    }
}

/// The first cut starts only when the person has sized the tree up, reached
/// its side, got the bar into the plane and closed both hands on the handles.
pub struct SawJob {
    forest: Forest,
    which: Which,
    lay: Lay,
    bow: Bow,
    changed: bool,
    action: Move,
    stand: Stance,
    tool: Target,
    escaping: bool,
    pinched: bool,
}

fn level(v: DVec3) -> DVec3 {
    v.with_y(0.).normalize_or(DVec3::Z)
}

fn yaw(dir: DVec3) -> f64 {
    dir.x.atan2(dir.z)
}

impl SawJob {
    pub fn begin(forest: &Forest, world: &Domain, which: Which, bearing: f64) -> Option<Box<Self>> {
        let requested = DQuat::from_rotation_y(bearing) * DVec3::Z;
        let lay = forest.lay(world, which, requested)?;
        let bow = Bow::new(&lay.stem.tree, looks(lay.stem.seed));
        let changed = requested.angle_between(lay.work.way()) > 0.035;
        let sweep = lay.work.pass();
        let tool = Self::target(&lay, &bow, sweep, SawRig::default());
        Some(Box::new(Self {
            forest: forest.clone(),
            which,
            lay,
            bow,
            changed,
            action: Move::SizeUp,
            stand: Stance::new(tool, sweep),
            tool,
            escaping: false,
            pinched: false,
        }))
    }

    pub fn says(&self) -> Option<&'static str> {
        if self.action == Move::Leave {
            Some("Timber!")
        } else if self.pinched {
            Some("The kerf closed. I'll lift the back.")
        } else if self.stand.sweep.is_none() && self.lay.work.diameter() >= 0.15 {
            Some("I'll set a wedge in the back cut.")
        } else if self.changed && matches!(self.action, Move::SizeUp | Move::Walk) {
            Some("I need a different lay for this tree.")
        } else {
            None
        }
    }

    fn seat(lay: &Lay, bow: &Bow) -> DVec3 {
        let rear = lay.work.cuts.back.expect("lever enters the back cut");
        lay.stem.turn() * rear.entry(&lay.stem.tree, bow)
    }

    /// The tool left in the cut belongs to the tree even after the
    /// operator has walked away, changed craft, or reloaded the world.
    pub fn wedge(
        forest: &Forest,
        world: &Domain,
        piece: &Drawn,
    ) -> Option<oxel_ground_render::Part> {
        let rear = piece.cuts.back?;
        let work = forest.sawing(world, Which::Piece(piece.slot))?.work;
        if work.diameter() < 0.15 || work.lift <= 0. {
            return None;
        }
        let bow = Bow::new(&piece.tree, piece.looks);
        let seat = piece.links.first()?.put(rear.entry(&piece.tree, &bow));
        let at = seat + (work.insertion() - 0.085) * work.way();
        Some(oxel_ground_render::Part {
            key: u64::from(piece.slot.index()) + 8,
            shape: 4,
            at: piece.origin.translated(at.to_array()),
            turn: DQuat::from_rotation_y(yaw(work.way())).to_array(),
        })
    }

    fn target(lay: &Lay, bow: &Bow, pass: Option<Pass>, rig: SawRig) -> Target {
        let Some(pass) = pass else {
            let back = lay.work.way();
            let seat = Self::seat(lay, bow);
            let angle = (lay.work.lift / 0.15).clamp(0., 0.75).asin();
            let rotation = DQuat::from_rotation_y(yaw(back)) * DQuat::from_rotation_x(angle);
            return Target {
                housing: seat - rotation * (0.22 * DVec3::Z),
                rotation,
                withdraw: 0.12,
            };
        };
        let stem = &lay.stem;
        let chain = pass.chain(&stem.tree, bow);
        let r = chain.radius;
        let edge = rig.edge() * chain.rail;
        let [base, tip] = rig.bar().map(DVec3::from_array);
        let offset = if pass.half {
            // At the seam both straight rails meet. The sprocket
            // runs a nose radius past the centre.
            tip.z
        } else {
            let free = (tip.z - base.z - 2. * r).max(0.);
            // Use the spare bar to stand off the trunk. The helmet
            // projects beyond the wrists when bowing into the low face.
            base.z + r + (0.85 * free).min(0.20)
        };
        let housing = chain.centre - chain.turn * DVec3::new(base.x, base.y + edge, offset);
        Target {
            housing: stem.turn() * housing,
            rotation: stem.turn() * chain.turn,
            withdraw: rig.nose() - offset + chain.near + 0.035,
        }
    }

    fn pass(&self) -> Option<Pass> {
        if self.pinched || self.lay.work.needs_lift() {
            None
        } else {
            self.lay.work.pass()
        }
    }

    fn ready(&mut self, rig: SawRig) {
        let pass = self.pass();
        self.tool = Self::target(&self.lay, &self.bow, pass, rig);
        self.stand = Stance::new(self.tool, pass);
        self.action = Move::Walk;
    }

    fn offset_from_tree(&self, who: &Person) -> DVec3 {
        DVec3::from_array(who.at().relative_to(self.lay.stem.at)).with_y(0.)
    }

    /// A short arc on the near side keeps feet and knees out of the stem
    /// when the back cut calls for the opposite side.
    fn approach(&self, from: DVec3, goal: DVec3) -> DVec3 {
        let limit = (0.5 * self.lay.work.diameter() + 0.70).min(goal.length() - 0.025);
        let delta = goal - from;
        let near =
            from + delta * (-from.dot(delta) / delta.length_squared().max(1e-8)).clamp(0., 1.);
        if near.length() >= limit || delta.length() < 0.18 {
            return delta;
        }
        let axis = level(from);
        let across = DVec3::Y.cross(axis);
        let side = if across.dot(goal) < 0. { -1. } else { 1. };
        (limit + 0.11) * axis + side * 0.40 * across - from
    }

    fn stance(&self) -> Stance {
        if matches!(self.action, Move::Walk | Move::Align | Move::Withdraw) {
            let retreat = (self.tool.outside().housing - self.tool.housing).with_y(0.);
            Stance {
                at: self.stand.at + retreat,
                ..self.stand
            }
        } else {
            self.stand
        }
    }

    pub fn steer(&mut self, who: &Person, tuning: &ToolTuning) -> Intent {
        let pos = self.offset_from_tree(who);
        let watch = if self.action == Move::Leave {
            0.65
        } else {
            1.35
        };
        let mut intent = Intent {
            face: Some(yaw(-pos)),
            gaze: watch,
            ..Intent::default()
        };
        match self.action {
            Move::SizeUp => {
                let head = who.shown().pose().joints[Joint::Head as usize];
                let ahead = DQuat::from_array(head.turn) * DVec3::Z;
                if ahead.y > 0.44 && level(ahead).dot(level(-pos)) > 0.8 {
                    self.ready(SawRig::default());
                }
            }
            Move::Walk | Move::Leave => {
                let out = self.action == Move::Leave;
                let goal = if out {
                    4. * self.lay.escape
                } else {
                    self.stance().at
                };
                let delta = self.approach(pos, goal);
                let pace = (delta.length() / tuning.saw_pace_span).min(if out {
                    1.
                } else {
                    tuning.saw_pace_max
                });
                if (goal - pos).length() > 0.12 {
                    let go = pace * level(delta);
                    intent.go = [go.x, go.z];
                }
                if out {
                    intent.run = true;
                } else {
                    intent.face = Some(yaw(self.stand.face));
                    intent.gaze = -0.65;
                    intent.crouch = intent.go == [0.; 2];
                    if intent.go == [0.; 2]
                        && self.settled(who)
                        && (who.yaw() - yaw(self.stand.face)).cos() > 0.99
                    {
                        self.action = Move::Align;
                    }
                }
            }
            Move::Align | Move::Insert | Move::Work | Move::Withdraw => {
                intent.face = Some(yaw(self.stand.face));
                intent.gaze = -0.95;
                // Reach into a deep kerf and pull clear along its rail.
                // The boots move only with the chain unloaded.
                if matches!(self.action, Move::Insert | Move::Withdraw) {
                    let delta = self.stance().at - pos;
                    if delta.length() > 0.08 {
                        let go = (delta / tuning.saw_pace_span).clamp_length_max(0.25);
                        intent.go = [go.x, go.z];
                    }
                }
            }
        }
        intent
    }

    fn settled(&self, who: &Person) -> bool {
        let [vx, _, vz] = who.velocity();
        vx.hypot(vz) < 0.05
            && who.planted(self.stance().feet(self.lay.stem.at), yaw(self.stand.face))
    }

    /// Drive the same squat and shoulder solver used for lifting loads.
    fn bend(
        who: &mut Person,
        floor: f64,
        tool: ToolSpec,
        pose: Placed,
        tuning: &ToolTuning,
    ) -> bool {
        let [down, bow] = tool.stoop(who, pose, floor, tuning);
        who.heave = Some([down, bow]);
        who.heaving()
            .is_some_and(|[squat, tilt]| (squat - down).abs() < 0.012 && (tilt - bow).abs() < 0.035)
    }

    pub fn done(&self, who: &Person) -> bool {
        who.lies()
            || who.swims()
            || (self.action == Move::Leave
                && self.offset_from_tree(who).dot(self.lay.escape) >= 3.85)
    }

    pub fn step(
        &mut self,
        world: &mut Domain,
        who: &mut Person,
        wield: &mut Wield,
        dt: f64,
    ) -> Option<Placed> {
        let rig = wield.saw_rig;
        if let Some(seen) = self.forest.sawing(world, self.which) {
            self.lay.work = seen.work;
            self.pinched = seen.pinched;
            // A moving hinge continues under its own load after withdrawal.
            self.escaping |= seen.yielding;
        } else if self.lay.work.operator.is_some() {
            self.escaping = true;
        }
        if self.escaping && self.action != Move::Withdraw {
            self.action = if matches!(self.action, Move::Work | Move::Insert) {
                Move::Withdraw
            } else {
                Move::Leave
            };
        }
        let pass = self.pass();
        let rise = |offset: DVec3| {
            let root = self.lay.stem.at;
            world.sample(root.translated(offset.to_array())).height - root.local[1]
        };
        if self.action == Move::Walk {
            self.stand = Stance::on(self.tool, self.stand.sweep, rise);
        }
        if self.action == Move::Work {
            let next = Self::target(&self.lay, &self.bow, pass, rig);
            let mark = Stance::on(next, pass, rise);
            if !self.stand.same_sweep(pass)
                || self.offset_from_tree(who).distance(self.stand.at) > 0.16
            {
                self.action = Move::Withdraw;
            } else {
                self.tool = next;
                self.stand.sweep = pass;
                // On a long stroke follow the guide with the feet.
                // Unload the chain while stepping, keeping both rails
                // on the existing plane. Only pull clear to turn the saw.
                if self.stand.at.distance(mark.at) > 0.085 {
                    self.action = Move::Insert;
                    self.stand = mark;
                }
            }
        }
        let working = matches!(
            self.action,
            Move::Align | Move::Insert | Move::Work | Move::Withdraw
        );
        if who.intent.go == [0.; 2]
            && (working
                || (self.action == Move::Walk
                    && self.stance().at.distance(self.offset_from_tree(who)) < 0.15))
        {
            who.stance = Some(self.stance().feet(self.lay.stem.at));
        }
        let lever = working && self.stand.sweep.is_none();
        let spec = if lever {
            ToolSpec::felling_lever()
        } else {
            ToolSpec::chainsaw_with(rig)
        };
        wield.equip(Some(spec));
        if !working {
            let grip = wield.step(who, None, false, dt);
            return grip.filter(|b| b.visible).map(|b| b.pose);
        }
        let tool = if matches!(self.action, Move::Align | Move::Withdraw) {
            self.tool.outside()
        } else {
            self.tool
        };
        let target = tool.pose(self.lay.stem.at, who.shown().place);
        let bent = Self::bend(
            who,
            world.sample(who.at()).height,
            spec,
            target,
            &wield.tuning,
        );
        let bite = wield.guide(who, target, dt)?;
        if bite.visible && tool.near(bite.pose, target) {
            if self.action == Move::Align {
                self.action = Move::Insert;
            } else if self.action == Move::Insert {
                if self.settled(who) {
                    self.action = Move::Work;
                }
            } else if self.action == Move::Withdraw {
                if self.escaping {
                    self.action = Move::Leave;
                } else {
                    self.ready(rig);
                }
            } else if bent && self.settled(who) && spec.grip_gap(who, bite.pose) < 0.008 {
                let id = who.prints as u64;
                self.forest.work(
                    world,
                    self.which,
                    id,
                    &self.lay.work,
                    pass,
                    if pass.is_some() { POWER } else { 60. },
                );
            }
        }
        bite.visible.then_some(bite.pose)
    }
}
