//! The person of `oxel-walker`: what the player is between two crafts. They
//! stand beside a craft once the player gets out, and are gone when the player
//! gets into the next.
use super::{
    Camera, Card, Craft, Helm, Shape as DrawShape, Shown, ToolOrder, ToolOut, TreeTool,
    bumps::{Floor, Mover, Moves},
    coats::Coated,
    feet::Feet,
    hands::Hands,
};
use egui::Key;
use glam::{DMat3, DQuat, DVec3};
use oxel_bodies::Bodies;
use oxel_bolts::Worker;
use oxel_ground::{
    Brush, Domain, Ground, Guest, Location, Tool as BrushTool,
    systems::{
        Body, Push, Slot,
        params::{Params, Tuned, Walk as Tour},
        pieces::{Gives, Meets, Piece, Pieces, Shape},
    },
};
use oxel_ground_render::{Part as DrawnPart, SolidVertex};
use oxel_walker::{
    Intent, Person, SawRig, ToolKind, ToolSpec, ToolTuning, Touch, Wield, skeleton::Placed,
};
use std::sync::{Arc, LazyLock};

pub const CARD: Card = Card {
    key: "person",
    label: "On foot",
    stick: ["Walk", "Aside", "Jump, swim up"],
    keys: &[Key::ShiftLeft, Key::Q, Key::F, Key::T],
    help: &[
        ("Run, crouch or dive", "Shift    Q"),
        ("Take hold or let go", "F"),
        ("Throw, longer is harder", "T"),
        ("First person", "Scroll in"),
        ("Saw tree or carry winch hook", "G"),
        ("Einar Rig, Blender Foundation", "CC-BY"),
        ("Backpack by Smallpoly", "CC BY 4.0"),
        ("Boots of the suit by Mindfront", "CC BY 4.0"),
        ("Walk by Ian Mason, 100STYLE", "CC BY 4.0"),
    ],
    camera: Camera {
        range: 3.6,
        lift: 1.25,
        behind: false,
    },
    eyes: &[],
    // They have to come close.
    reach: -1.2,
    only: None,
    build: || {
        Box::new(Walk {
            who: Person::new(Location::ZERO, 0.),
            hands: Hands::default(),
            feet: Feet::default(),
            wield: Wield::default(),
            tool_tuning: Tuned::default(),
            saw_rig: Tuned::default(),
            attending: None,
            tool_pose: None,
            saw_job: None,
            saw_carried: false,
            saw_timer: 0.,
            saw_watch_yaw: None,
            dig_click: None,
            rigging: None,
            floors: vec![],
            placed: 0,
        })
    },
    // `oxel-walker` draws the person and shovel; procedural meshes draw chainsaw, hook and rope.
    shapes: tool_shapes,
    hooks: &[],
    switches: &[],
    bench: false,
};

/// Part of a body, so far over the hips and to the left. A chest gives way by a metre for
/// each 26 kN, from memory of tests on the dead by Kroell.
fn part(shape: Shape, above: f64, left: f64) -> Piece {
    Piece::new(shape).at([left, above, 0.]).gives(Gives {
        stiff: 26e3,
        springs: 0.3,
        grip: 0.4,
    })
}
/// Upright and round, so that nobody catches on an edge. The hips are 0.95 m over the
/// soles. What is lower than half a metre their feet step onto, so for bodies they begin
/// there. Nobody can stand on a trunk.
static UPRIGHT: LazyLock<Pieces> = LazyLock::new(|| {
    let round = |half| Shape::Capsule { radius: 0.21, half };
    Pieces::new([
        part(round(0.415), 0.175, 0.).meets(Meets::BODIES),
        part(round(0.615), -0.025, 0.).meets(Meets::TRUNKS.and(Meets::GRAINS)),
    ])
});
/// Somebody who fell: head, trunk and both legs. It turns, so it tips off what is narrow.
static LYING: LazyLock<Pieces> = LazyLock::new(|| {
    let long = |radius, half| Shape::Capsule { radius, half };
    Pieces::new([
        part(Shape::ball(0.11), 0.70, 0.),
        part(long(0.15, 0.2), 0.27, 0.),
        part(long(0.08, 0.38), -0.45, 0.1),
        part(long(0.08, 0.38), -0.45, -0.1),
    ])
});
/// On hands and knees, on the way up.
static TUCKED: LazyLock<Pieces> = LazyLock::new(|| Pieces::new([part(Shape::ball(0.2), 0.1, 0.)]));

/// The soles from the hips, m.
const SOLES: f64 = -0.95;

/// Procedural tool shapes from `oxel-walker`: chainsaw (0), winch hook (1), rope segment (2).
fn tool_shapes() -> Vec<DrawShape> {
    oxel_walker::tool::shapes()
        .into_iter()
        .map(|m| DrawShape {
            corners: m
                .corners
                .into_iter()
                .map(|c| SolidVertex {
                    position: c.at,
                    normal: c.normal,
                    colour: c.colour,
                    rough: c.rough,
                    metal: c.metal,
                    ..Default::default()
                })
                .collect(),
            indices: m.indices,
            ..Default::default()
        })
        .collect()
}

/// Carried vehicle winch hook: `(vehicle_slot, local_hook_offset)`.
type Rigging = (Slot, [f64; 3]);

/// Pending chainsaw cut: walk up to the bark, feed the bar through the trunk, then sever.
#[derive(Clone, Copy, Debug)]
struct SawJob {
    at: Location,
    radius: f64,
    depth: f64,
    reached: f64,
    cutting: bool,
}

struct Walk {
    who: Person,
    hands: Hands,
    feet: Feet,
    wield: Wield,
    tool_tuning: Tuned<ToolTuning>,
    saw_rig: Tuned<SawRig>,
    /// Active bench pose while the player works at a bolt bench.
    attending: Option<Worker>,
    /// Latest world-relative tool pose for drawing chainsaw / hook / rope.
    tool_pose: Option<Placed>,
    /// Active chainsaw approach and bar-in-wood cut job.
    saw_job: Option<SawJob>,
    /// Chainsaw remains visibly carried in both hands until stowed or replaced.
    saw_carried: bool,
    /// Seconds to keep facing the falling trunk after a cut completes.
    saw_timer: f64,
    saw_watch_yaw: Option<f64>,
    /// Single-click shovel stroke waiting for the blade to bite.
    dig_click: Option<(Location, Brush)>,
    /// Vehicle winch hook currently carried in both hands.
    rigging: Option<Rigging>,
    /// Whose each of their decks is. One stays at its place in the list, because a
    /// foot on it goes by that.
    floors: Vec<Floor>,
    placed: u64,
}
impl Craft for Walk {
    fn follow(&mut self, pose: &oxel_server::Pose, age: f64, amount: f64) -> f64 {
        let velocity = glam::DVec3::from(pose.velocity);
        let turn = glam::DQuat::from_array(pose.turn);
        let shift = |from| (glam::DVec3::from(pose.at.relative_to(from)) + velocity * age) * amount;
        let delta = shift(self.who.at());
        let f = glam::DQuat::from_rotation_y(self.who.yaw()).slerp(turn, amount) * glam::DVec3::Z;
        self.who.correct_pose(
            delta.to_array(),
            f.x.atan2(f.z),
            glam::DVec3::from(self.who.velocity())
                .lerp(velocity, amount)
                .to_array(),
        );
        delta.length()
    }
    fn walker(&mut self) -> Option<&mut Person> {
        Some(&mut self.who)
    }
    fn launch(&mut self, _: &mut Domain, bodies: &Bodies) {
        self.hands.launch(bodies);
        self.feet.launch(bodies);
    }
    fn place(&mut self, world: &mut Domain, mut at: Location, heading: f64) {
        at.local[1] = world.sample(at).height;
        self.who.relocate(at, heading);
        self.hands.relocate();
        self.feet.jump();
        self.wield.clear();
        self.attending = None;
        self.tool_pose = None;
        self.saw_job = None;
        self.saw_carried = false;
        self.saw_timer = 0.;
        self.saw_watch_yaw = None;
        self.dig_click = None;
        self.rigging = None;
        self.placed += 1;
    }
    fn steer(&mut self, helm: Option<&Helm>, dt: f64) {
        if let Some(worker) = self.attending {
            let delta = worker.stands.relative_to(self.who.at());
            let dist = delta[0].hypot(delta[2]);
            let go = if dist > self.tool_tuning.bench_close {
                let pace = (dist / 0.25).min(1.);
                [delta[0] / dist * pace, delta[2] / dist * pace]
            } else {
                [0.; 2]
            };
            self.who.intent = Intent {
                go,
                face: Some(worker.heading),
                ..Intent::default()
            };
            return;
        }
        let wants = helm.map_or_else(Intent::default, |helm| {
            let c = &helm.controls;
            // The camera counts its pitch downwards.
            let [yaw, down] = helm.look;
            Intent {
                run: helm.held.has(Key::ShiftLeft),
                crouch: helm.held.has(Key::Q),
                jump: c.brake,
                face: helm.own_eyes.then_some(yaw),
                ..Intent::from_view(c.throttle, c.steer, [yaw, -down])
            }
        });
        let player_moves = wants.go != [0.; 2] || wants.jump || wants.crouch;
        if let Some(job) = self.saw_job {
            if player_moves {
                // Player movement cancels walk-up or cutting while keeping the saw in hand.
                self.saw_job = None;
                self.saw_carried = true;
                self.wield.stop_stroke();
            } else {
                let rel = job.at.relative_to(self.who.at());
                let dist = rel[0].hypot(rel[2]);
                let yaw = rel[0].atan2(rel[2]);
                let want = job.radius + self.tool_tuning.saw_standoff;
                let err = dist - want;
                let go = if !job.cutting && err.abs() > self.tool_tuning.bench_close && dist > 1e-3
                {
                    let step_dir = err.signum();
                    let pace = (err.abs() / self.tool_tuning.saw_pace_span)
                        .min(self.tool_tuning.saw_pace_max);
                    [
                        rel[0] / dist * step_dir * pace,
                        rel[2] / dist * step_dir * pace,
                    ]
                } else {
                    [0.; 2]
                };
                self.who.intent = Intent {
                    go,
                    face: Some(yaw),
                    ..Intent::default()
                };
                return;
            }
        } else if self.saw_timer > 0. && !player_moves && self.saw_watch_yaw.is_some() {
            self.who.intent = Intent {
                face: self.saw_watch_yaw,
                ..wants
            };
            return;
        }
        self.who.intent = self.hands.steer(helm, &self.who, wants, dt);
    }
    fn act(&mut self, world: &mut Domain, dt: f64) {
        if let Some(worker) = self.attending {
            self.hands.drop_load(world);
            self.feet.jump();
            self.who.shovel = None;
            self.tool_pose = None;
            self.apply_worker_hands(worker);
            return;
        }
        self.hands.act(world, &mut self.who, dt);
        self.feet.act(world, &mut self.who, self.hands.holds(), dt);
    }
    fn attend(&mut self, worker: Option<Worker>) {
        if self.attending.is_some() != worker.is_some() {
            self.feet.jump();
        }
        self.attending = worker;
        if let Some(w) = worker {
            self.who.brace = w.pull;
            self.wield.clear();
            self.tool_pose = None;
            self.saw_job = None;
            self.saw_carried = false;
            self.saw_timer = 0.;
            self.saw_watch_yaw = None;
            self.dig_click = None;
            self.rigging = None;
        } else {
            self.who.brace = [0.; 2];
        }
    }
    fn refresh_attend(&mut self, worker: Option<Worker>) {
        self.attending = worker;
        if let Some(worker) = worker {
            self.apply_worker_hands(worker);
        }
    }
    fn tree_tool(&mut self, action: TreeTool) {
        match action {
            TreeTool::Saw { at, radius } => {
                self.rigging = None;
                self.wield.set_anchor(None);
                self.wield.equip(Some(ToolSpec::chainsaw()));
                self.wield.set_saw_cut(None);
                self.saw_carried = true;
                self.saw_job = Some(SawJob {
                    at,
                    radius,
                    depth: 0.,
                    reached: 0.,
                    cutting: false,
                });
                self.saw_timer = 0.;
                self.saw_watch_yaw = None;
                if self.who.intent.go == [0.; 2] {
                    let rel = at.relative_to(self.who.at());
                    if rel[0].hypot(rel[2]) > self.tool_tuning.face_min {
                        self.who.intent.face = Some(rel[0].atan2(rel[2]));
                    }
                }
            }
            TreeTool::PickHook(slot, local) => {
                self.rigging = Some((slot, local));
                self.saw_job = None;
                self.saw_carried = false;
                self.saw_timer = 0.;
                self.saw_watch_yaw = None;
                self.wield.set_saw_cut(None);
                self.wield.equip(Some(ToolSpec::hook()));
            }
            TreeTool::DropHook => {
                self.rigging = None;
                self.wield.set_anchor(None);
                if self.wield.kind() == Some(ToolKind::Hook) {
                    self.wield.stow();
                }
            }
            TreeTool::Stow => {
                self.saw_job = None;
                self.saw_carried = false;
                self.saw_timer = 0.;
                self.saw_watch_yaw = None;
                if self.wield.kind() == Some(ToolKind::Chainsaw) {
                    self.wield.stow();
                }
            }
        }
    }
    fn carried_hook(&self) -> Option<(Slot, [f64; 3])> {
        self.rigging
    }
    fn use_tool(&mut self, world: &Domain, order: ToolOrder, dt: f64) -> ToolOut {
        if self.attending.is_some() || self.hands.holds().is_some() {
            self.saw_carried = false;
            self.who.shovel = None;
            self.tool_pose = None;
            return ToolOut::default();
        }
        self.wield.tuning = *self.tool_tuning;
        self.wield.saw_rig = *self.saw_rig;
        if let Some((slot, local)) = self.rigging {
            let ports = world.ports();
            let bodies = world.graph().look(&ports.bodies);
            if let Some(vehicle) = bodies.last(slot).map(|b| b[0]) {
                let turn = DQuat::from_array(vehicle.turn);
                let anchor = vehicle
                    .at
                    .translated((turn * DVec3::from_array(local)).to_array());
                self.wield.set_anchor(Some(anchor));
            }
            drop(bodies);
            self.wield.equip(Some(ToolSpec::hook()));
            let bite = self.wield.step(&mut self.who, None, false, dt);
            self.tool_pose = bite.filter(|b| b.visible).map(|b| b.pose);
            return ToolOut::default();
        }
        if let Some(mut job) = self.saw_job {
            let rel = job.at.relative_to(self.who.at());
            let dist = rel[0].hypot(rel[2]);
            let yaw = rel[0].atan2(rel[2]);
            let want = job.radius + self.tool_tuning.saw_standoff;
            let yaw_err = (yaw - self.who.yaw())
                .sin()
                .atan2((yaw - self.who.yaw()).cos())
                .abs();
            // Begin cutting only once walked up to the bark and facing the trunk.
            if !job.cutting
                && (dist - want).abs() <= self.tool_tuning.saw_near_band
                && yaw_err <= self.tool_tuning.saw_yaw_tol
            {
                job.cutting = true;
                self.wield.trigger(job.at);
            }
            // Abort cutting without severing if forced out of range; keep saw in carry pose.
            if job.cutting && dist > want + self.tool_tuning.saw_abort_far {
                self.saw_job = None;
                self.saw_carried = true;
                self.wield.stop_stroke();
                return ToolOut {
                    saw_cancelled: true,
                    ..ToolOut::default()
                };
            }
            self.wield.equip(Some(ToolSpec::chainsaw()));
            self.wield
                .set_saw_cut(job.cutting.then_some((job.radius, job.depth)));
            let bite = self.wield.step(&mut self.who, Some(job.at), false, dt);
            self.tool_pose = bite.filter(|b| b.visible).map(|b| b.pose);
            let dir = if dist > 1e-6 {
                [rel[0] / dist, rel[2] / dist]
            } else {
                [yaw.sin(), yaw.cos()]
            };
            if job.cutting
                && let Some([b0, b1]) = bite.and_then(|b| b.bar)
                && let Some(pen) = bar_penetration(
                    b0,
                    b1,
                    job.at,
                    job.radius,
                    self.tool_tuning.saw_pad,
                    dir,
                    self.tool_tuning.saw_vert_band,
                )
            {
                job.reached = job.reached.max(pen);
                let cut_time = (self.tool_tuning.saw_cut_base
                    + self.tool_tuning.saw_cut_per_m * 2. * job.radius)
                    .max(self.tool_tuning.min_cycle);
                job.depth = (job.depth + dt / cut_time).min(1.);
                if job.depth >= 1. {
                    let need = 1.
                        - self.tool_tuning.saw_pad
                            / (2. * job.radius).max(self.tool_tuning.saw_pad);
                    if job.reached >= need {
                        let span = b1.relative_to(b0);
                        let bar_mid = b0.translated([0.5 * span[0], 0.5 * span[1], 0.5 * span[2]]);
                        self.saw_job = None;
                        self.saw_carried = true;
                        self.saw_timer = self.tool_tuning.saw_linger;
                        self.saw_watch_yaw = Some(yaw);
                        self.wield.stop_stroke();
                        return ToolOut {
                            bite: None,
                            sawed: Some(bar_mid),
                            saw_cancelled: false,
                        };
                    }
                    // Bar finished feeding without crossing a too-thick trunk; abort without severing.
                    self.saw_job = None;
                    self.saw_carried = true;
                    self.wield.stop_stroke();
                    return ToolOut {
                        saw_cancelled: true,
                        ..ToolOut::default()
                    };
                }
            }
            self.saw_job = Some(job);
            return ToolOut::default();
        }
        if self.saw_timer > 0. {
            self.saw_timer = (self.saw_timer - dt).max(0.);
            if self.saw_timer <= 0. {
                self.saw_watch_yaw = None;
            }
        }
        let shovel_tool = matches!(
            order.tool,
            BrushTool::Excavate | BrushTool::Grade | BrushTool::PourSoil
        );
        // Keep the chainsaw visibly carried in both hands until stowed or actively digging.
        if self.saw_carried {
            let dig_now = shovel_tool && (order.click.is_some() || order.stroke.is_some());
            if dig_now {
                self.saw_carried = false;
                self.saw_timer = 0.;
                self.saw_watch_yaw = None;
            } else {
                self.wield.equip(Some(ToolSpec::chainsaw()));
                let bite = self.wield.step(&mut self.who, None, false, dt);
                self.tool_pose = bite.filter(|b| b.visible).map(|b| b.pose);
                return ToolOut::default();
            }
        }
        if self.wield.is_stowing() {
            let dig_now = shovel_tool && (order.click.is_some() || order.stroke.is_some());
            if !dig_now {
                let bite = self.wield.step(&mut self.who, None, false, dt);
                self.tool_pose = bite.filter(|b| b.visible).map(|b| b.pose);
                return ToolOut::default();
            }
        }

        if !shovel_tool {
            if self.wield.kind().is_some() {
                self.wield.stow();
                self.dig_click = None;
                let bite = self.wield.step(&mut self.who, None, false, dt);
                self.tool_pose = bite.filter(|b| b.visible).map(|b| b.pose);
            }
            return ToolOut::default();
        }

        self.wield.equip(Some(ToolSpec::shovel()));
        if let Some((at, brush)) = order.click {
            self.dig_click = Some((at, brush));
            self.wield.trigger(at);
        } else if let Some((at, brush)) = order.stroke {
            self.dig_click = Some((at, brush));
        }
        let active_stroke = order.stroke.or(self.dig_click);
        let target = active_stroke.map(|(at, _)| at);
        let continuous = order.stroke.is_some();
        // Face the spot being dug when standing still.
        if let Some(at) = target
            && (continuous || self.dig_click.is_some())
            && self.who.intent.go == [0.; 2]
        {
            let rel = at.relative_to(self.who.at());
            if rel[0].hypot(rel[2]) > self.tool_tuning.face_min {
                self.who.intent.face = Some(rel[0].atan2(rel[2]));
            }
        }
        let bite = self.wield.step(&mut self.who, target, continuous, dt);
        self.tool_pose = bite.filter(|b| b.visible).map(|b| b.pose);
        let mut out = ToolOut::default();
        if let (Some(b), Some((_, brush))) = (bite, active_stroke) {
            if b.bite_dt > 0. {
                // Deliver a rate-independent shovelful across the active bite phase at the blade.
                out.bite = Some((b.at, brush, self.tool_tuning.shovel_rate * b.bite_dt));
            }
            if b.finished && !continuous {
                self.dig_click = None;
            }
        }
        out
    }
    fn params(&mut self) -> Option<&mut dyn Params> {
        Some(self)
    }
    fn moves(&mut self) -> Moves<'_> {
        Moves::Itself(self)
    }
    fn source<'a>(&'a self, _: &'a Domain) -> Option<crate::sound::Source<'a>> {
        Some(crate::sound::Source::Boots(&self.who))
    }
    fn wears(&mut self, _: &mut Domain, coats: &[Option<Arc<Coated>>]) {
        if coats.is_empty() {
            self.who.wear(0., [0.; 3], [0.; 3]);
            return;
        }
        let pose = self.who.shown().pose();
        let inv_yaw = DQuat::from_rotation_y(-self.who.yaw());
        let mut total = oxel_coat::Load::default();
        for (i, coat) in coats.iter().enumerate() {
            let (Some(coat), Some(&joint)) = (coat, oxel_walker::draw::SEGMENTS.get(i)) else {
                continue;
            };
            let (load, _) = coat.weigh();
            if load.kg <= 0. {
                continue;
            }
            let placed = pose.joints[joint as usize];
            let at = inv_yaw * DVec3::from_array(placed.at);
            let turn = inv_yaw * DQuat::from_array(placed.turn);
            total.add(&load.in_frame(at.to_array(), turn.to_array()));
        }
        self.who.wear(total.kg, total.first, total.inertia());
    }
    fn show(&self, world: &Domain) -> Shown {
        let who = &self.who;
        let (sin, cos) = (0.5 * who.yaw()).sin_cos();
        let does = match () {
            () if who.lies() => "down",
            () if who.swims() => "swims",
            () if who.runs() => "runs",
            () => "walks",
        };
        let ground = world.sample(who.at());
        let mut below = who.at();
        below.local[1] = ground.height;
        let mut parts = vec![];
        if let Some(pose) = self.tool_pose {
            let at = who.hips().translated(pose.at);
            match self.wield.kind() {
                Some(ToolKind::Chainsaw) => parts.push(DrawnPart {
                    key: 0,
                    shape: 0,
                    at,
                    turn: pose.turn,
                }),
                Some(ToolKind::Hook) => {
                    parts.push(DrawnPart {
                        key: 0,
                        shape: 1,
                        at,
                        turn: pose.turn,
                    });
                    if let Some(anchor) = self.wield.anchor() {
                        // Draw taut rope segments between the hook thimble and the vehicle hook.
                        let end = at.translated(
                            (DQuat::from_array(pose.turn)
                                * DVec3::new(0., 0., -self.tool_tuning.rope_thimble))
                            .to_array(),
                        );
                        let span = DVec3::from_array(anchor.relative_to(end));
                        let len = span.length();
                        if len > self.tool_tuning.rope_min {
                            let dir = span / len;
                            let turn = DQuat::from_rotation_arc(DVec3::Z, dir).to_array();
                            if len < 1. {
                                // Start behind the vehicle anchor so the unit segment ends at the hook.
                                parts.push(DrawnPart {
                                    key: 0,
                                    shape: 2,
                                    at: anchor.translated((-dir).to_array()),
                                    turn,
                                });
                            } else {
                                let count = (len.ceil() as usize).clamp(1, 64);
                                let step =
                                    (len - 1.).max(0.) / (count.saturating_sub(1).max(1) as f64);
                                for k in 0..count {
                                    let off = dir * (k as f64 * step);
                                    parts.push(DrawnPart {
                                        key: 0,
                                        shape: 2,
                                        at: end.translated(off.to_array()),
                                        turn,
                                    });
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        let mut shown = Shown {
            turn: [0., sin, 0., cos],
            velocity: who.velocity(),
            placed: self.placed,
            parts,
            gauges: vec![
                ("Breath", format!("{:.0} %", 100. * who.stamina())),
                ("Gait", does.into()),
            ],
            person: Some(who.shown()),
            ground: (ground.water <= 0.).then_some((below, ground.normal)),
            held: self.hands.holds(),
            ..Shown::new(&super::FLEET[1], who.at())
        };
        self.hands.show(&mut shown);
        shown
    }
}
/// How far (0 at near bark to 1 at far bark) the rendered chainsaw bar segment `[b0, b1]`
/// penetrates across the trunk cylinder at `trunk` along approach direction `dir`.
fn bar_penetration(
    b0: Location,
    b1: Location,
    trunk: Location,
    radius: f64,
    pad: f64,
    dir: [f64; 2],
    vert: f64,
) -> Option<f64> {
    let p0 = b0.relative_to(trunk);
    let p1 = b1.relative_to(trunk);
    let reach = radius + pad;
    let dx = p1[0] - p0[0];
    let dz = p1[2] - p0[2];
    let a = dx * dx + dz * dz;
    let b = p0[0] * dx + p0[2] * dz;
    let c = p0[0] * p0[0] + p0[2] * p0[2] - reach * reach;
    let (t0, t1) = if a > 1e-9 {
        let disc = b * b - a * c;
        if disc < 0. {
            return None;
        }
        let s = disc.sqrt();
        let r0 = (-b - s) / a;
        let r1 = (-b + s) / a;
        if r1 < 0. || r0 > 1. {
            return None;
        }
        (r0.max(0.), r1.min(1.))
    } else if c <= 0. {
        (0., 1.)
    } else {
        return None;
    };
    let y0 = p0[1] + (p1[1] - p0[1]) * t0;
    let y1 = p0[1] + (p1[1] - p0[1]) * t1;
    if y0.abs().min(y1.abs()) > vert && y0.signum() == y1.signum() {
        return None;
    }
    let along = |t: f64| (p0[0] + dx * t) * dir[0] + (p0[2] + dz * t) * dir[1];
    let deepest = along(t0).max(along(t1));
    Some(((deepest + radius) / (2. * radius).max(pad)).clamp(0., 1.))
}

impl Walk {
    fn apply_worker_hands(&mut self, worker: Worker) {
        self.who.brace = worker.pull;
        let hips = self.who.hips();
        self.who.hands = worker.hands.map(|g| {
            g.map(|g| Touch {
                at: g.at.relative_to(hips),
                palm: g.palm,
                along: g.along,
                curl: g.curl,
            })
        });
    }
}
impl Params for Walk {
    fn params(&mut self, to: &mut Tour<'_>) {
        self.who.params(to);
        to.group("arms", |to| self.hands.params(to));
        to.group("kick", |to| self.feet.params(to));
        to.group("tools", |to| {
            self.tool_tuning.params(to);
            to.group("saw", |to| self.saw_rig.params(to));
        });
    }
}
impl Guest for Walk {
    fn at(&self) -> Location {
        self.who.at()
    }
    fn meet(&mut self, ground: &mut dyn Ground, origin: Location, dt: f64) {
        self.who.meet(ground, origin, dt);
    }
}
impl Mover for Walk {
    fn known(&mut self, _: usize, slot: Slot) {
        self.hands.own = Some(slot);
    }
    fn solid(&mut self) -> Vec<(Body, Pieces)> {
        let who = &self.who;
        let [x, y, z] = who.velocity();
        let mut mobility = [[0.; 6]; 6];
        (0..3).for_each(|i| mobility[i][i] = 1. / who.mass());
        // Only their feet turn them while they stand.
        let (mut turn, mut spin, mut pieces) = ([0., 0., 0., 1.], [0.; 3], &UPRIGHT);
        match who.tumbles() {
            Some((lies, turns)) if !who.rises() => {
                (turn, spin, pieces) = (lies, turns, &LYING);
                let own = DMat3::from_quat(DQuat::from_array(lies));
                let light = DVec3::from_array(who.inertia()).recip();
                let all = own * DMat3::from_diagonal(light) * own.transpose();
                for (i, row) in mobility.iter_mut().skip(3).enumerate() {
                    row[3..].copy_from_slice(&all.row(i).to_array());
                }
            }
            Some(_) => pieces = &TUCKED,
            // They swim as long as they are, but nothing turns them.
            None => {
                if let Some(floats) = who.floats() {
                    (turn, pieces) = (floats, &LYING);
                }
            }
        }
        let body = Body {
            at: who.hips(),
            turn,
            twist: [x, y, z, spin[0], spin[1], spin[2]],
            mobility,
            free: [0.; 6],
        };
        vec![(body, LazyLock::force(pieces).clone())]
    }
    fn shove(&mut self, _: usize, push: Push) {
        let [x, y, z, a, b, c] = push.six;
        if self.who.lies() {
            self.who.strike([x, y, z], [a, b, c]);
            return;
        }
        // The height over the hips at which a push from the side has this moment.
        let height = (a * z - c * x) / (x * x + z * z).max(1e-9);
        let push = DVec3::new(x, y, z);
        // They lean against what they pull at. Where their feet slip they do not topple.
        let pull = self.hands.pulls(push);
        if pull != DVec3::ZERO {
            let left = self.who.brace(pull.to_array(), self.hands.span);
            self.who.shove(left, SOLES);
        }
        if pull != push {
            let blow = (push - pull).to_array();
            self.who.shove(blow, height.clamp(-0.9, 0.9));
        }
    }
}
impl crate::craft::bumps::OnDeck for Walk {
    fn holds(&self) -> Option<Slot> {
        self.hands.holds()
    }
    fn stand(&mut self, around: &dyn Fn(Location) -> Vec<Floor>) -> Vec<(Slot, Push)> {
        let mut gave = vec![];
        for (floor, deck) in self.floors.iter().zip(&mut self.who.decks) {
            let [push, moment] = deck.take().map(DVec3::from_array);
            if push != DVec3::ZERO {
                let [x, y, z] = push.to_array();
                let [a, b, c] = (moment + floor.arm.cross(push)).to_array();
                gave.push((
                    floor.on.0,
                    Push {
                        axes: 0,
                        six: [x, y, z, a, b, c],
                    },
                ));
            }
            // It stays where it is, with nothing to stand on, until it is near again.
            deck.boxes.clear();
            (deck.velocity, deck.spin) = ([0.; 3], [0.; 3]);
        }
        for floor in around(self.who.at()) {
            let place = self
                .floors
                .iter()
                .position(|f| f.on == floor.on)
                .unwrap_or(self.floors.len());
            if place == self.floors.len() {
                self.who.decks.push(floor.deck.clone());
                self.floors.push(floor);
            } else {
                self.who.decks[place] = floor.deck.clone();
                self.floors[place] = floor;
            }
        }
        gave
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::craft::{Helm, Keys, bumps::Bumps};
    use oxel_bodies::{Bodies, Pose, Solid};
    use oxel_bolts::Exhibit;
    use oxel_ground::{Column, Controls};
    use std::f64::consts::{FRAC_PI_4, TAU};

    /// One person on firm ground with things around the origin.
    struct Try {
        world: Domain,
        bumps: Bumps,
        crafts: Vec<(&'static Card, Box<dyn Craft>)>,
        dt: f64,
        /// Whether they lay at any moment.
        fell: bool,
    }
    /// How they go: by foot, at a run, or with a jump again and again.
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum How {
        Walk,
        Run,
        Jump,
    }
    impl Try {
        fn new(things: &[(Solid, Pose)], at: [f64; 3], yaw: f64, rate: f64) -> Self {
            let firm = |_: [f64; 2]| Column {
                hardness: 1.,
                joints: 0.,
                ..Column::default()
            };
            let mut world = Domain::new_box(firm, [[-9., -9.], [9., 9.]]);
            let bodies = Bodies::join(&mut world);
            for (solid, pose) in things {
                bodies.add(&mut world, solid.clone(), *pose);
            }
            let card = Card::find("person").unwrap();
            let mut who = (card.build)();
            who.place(&mut world, Location::new(at[0], at[1], at[2]), yaw);
            Self {
                world,
                bumps: Bumps::default(),
                crafts: vec![(card, who)],
                dt: 1. / rate,
                fell: false,
            }
        }
        fn go(&mut self, yaw: Option<f64>, how: How, seconds: f64) {
            let ticks = (seconds / self.dt).ceil() as usize;
            for tick in 0..ticks {
                let hops = how == How::Jump && (tick as f64 * self.dt) % 0.8 < 0.2;
                let run = [Key::ShiftLeft];
                let helm = Helm {
                    controls: Controls {
                        throttle: f64::from(u8::from(yaw.is_some())),
                        brake: hops,
                        ..Controls::default()
                    },
                    look: [yaw.unwrap_or(0.), 0.],
                    held: run
                        .into_iter()
                        .filter(|_| how != How::Walk)
                        .collect::<Keys>(),
                    ..Helm::default()
                };
                self.crafts[0].1.steer(Some(&helm), self.dt);
                self.bumps.meet(&mut self.world, &mut self.crafts);
                let mut met = self.bumps.guests(&mut self.crafts);
                let focus = met[0].at();
                let mut guests: Vec<&mut (dyn Guest + Send)> =
                    met.iter_mut().map(|m| m as _).collect();
                self.world
                    .step_among(self.dt, Controls::default(), Some(focus), &mut guests);
                drop(guests);
                drop(met);
                self.fell |= self.sees().1;
            }
        }
        /// Where the soles are, and whether they lie.
        fn sees(&self) -> ([f64; 3], bool) {
            let shown = self.crafts[0].1.show(&self.world);
            let down = shown.gauges.iter().any(|(_, text)| text == "down");
            (shown.at.relative_to(Location::ZERO), down)
        }
    }

    /// What there is to run into, by name.
    fn things() -> Vec<(&'static str, Vec<(Solid, Pose)>)> {
        let heavy = 9000.;
        let on = |x: f64, y: f64, z: f64| Pose::at(Location::new(x, y, z));
        let cuboid = |half: [f64; 3]| Solid::new(Shape::cuboid(half), heavy);
        let drum = |radius: f64, half: f64| Solid::new(Shape::Cylinder { radius, half }, heavy);
        // The benches as they stand there: with their braces, and with the lower
        // flange on its nuts or down on the braces.
        let bench = |kind: Exhibit, sunk: f64| {
            let all = kind.ready(9.81);
            let plate = all.all.parts[all.plate].at;
            let nuts = if sunk > 0. { 0 } else { kind.bolts() };
            let solid = kind.stand(kind.weighs(&all), Some(plate), sunk, nuts);
            vec![(solid, on(0., 0., 0.))]
        };
        vec![
            ("flange", bench(Exhibit::Flange, 0.)),
            ("flange that is down", bench(Exhibit::Flange, 0.38)),
            ("wheel", bench(Exhibit::Wheel, 0.)),
            ("box", vec![(cuboid([0.6, 0.5, 0.6]), on(0., 0.5, 0.))]),
            (
                "knee-high box",
                vec![(cuboid([0.4, 0.3, 0.4]), on(0., 0.3, 0.))],
            ),
            ("step", vec![(cuboid([0.5, 0.15, 0.5]), on(0., 0.15, 0.))]),
            ("pole", vec![(drum(0.06, 1.3), on(0., 1.3, 0.))]),
            ("drum", vec![(drum(0.3, 0.45), on(0., 0.45, 0.))]),
            (
                "ball",
                vec![(Solid::new(Shape::ball(0.5), heavy), on(0., 0.5, 0.))],
            ),
            (
                "gap",
                vec![
                    (cuboid([0.5, 0.6, 0.6]), on(0.65, 0.6, 0.)),
                    (cuboid([0.5, 0.6, 0.6]), on(-0.65, 0.6, 0.)),
                ],
            ),
            (
                "corner",
                vec![
                    (cuboid([1.2, 0.9, 0.2]), on(0., 0.9, 0.7)),
                    (cuboid([0.2, 0.9, 1.2]), on(0.7, 0.9, 0.)),
                ],
            ),
            ("rail", vec![(cuboid([1.5, 0.05, 0.05]), on(0., 0.9, 0.))]),
        ]
    }

    /// They walked into a pipe, fell over it and lay on it for good.
    #[test]
    fn whoever_runs_into_something_gets_away_from_it() {
        let mut all = vec![];
        for (name, things) in things() {
            for how in [How::Walk, How::Run, How::Jump] {
                for side in 0..8 {
                    // Not only against the middle.
                    let aside = 0.12 * f64::from(side % 3) - 0.12;
                    let rate = [60., 15., 240., 60.][side as usize % 4];
                    all.push((
                        name,
                        things.clone(),
                        how,
                        FRAC_PI_4 * f64::from(side),
                        aside,
                        rate,
                    ));
                }
            }
        }
        let faults: Vec<String> = std::thread::scope(|scope| {
            let rows = all.chunks(all.len().div_ceil(4));
            let jobs: Vec<_> = rows
                .map(|row| scope.spawn(move || row.iter().filter_map(against).collect::<Vec<_>>()))
                .collect();
            jobs.into_iter()
                .flat_map(|job| job.join().unwrap())
                .collect()
        });
        assert!(
            faults.is_empty(),
            "{} of {}:\n{}",
            faults.len(),
            all.len(),
            faults.join("\n")
        );
    }
    type Case = (&'static str, Vec<(Solid, Pose)>, How, f64, f64, f64);
    fn against((name, things, how, yaw, aside, rate): &Case) -> Option<String> {
        let (sin, cos) = yaw.sin_cos();
        let from = [-3. * sin + aside * cos, 0., -3. * cos - aside * sin];
        let mut it = Try::new(things, from, *yaw, *rate);
        it.go(Some(*yaw), *how, 4.);
        let fell = it.fell;
        it.go(None, How::Walk, 1.2);
        // On if they are past it and back if not. If there is a wall that way, the other.
        let (mut at, _) = it.sees();
        let on = (at[0] * sin + at[2] * cos).signum();
        let (mut to, mut lies, mut gone) = (at, true, 0.);
        for way in [on, -on] {
            if gone < 1.5 {
                (at, _) = it.sees();
                let away = if way > 0. { *yaw } else { yaw + 0.5 * TAU };
                it.go(Some(away), How::Walk, if fell { 6. } else { 3. });
                (to, lies) = it.sees();
                gone = way * ((to[0] - at[0]) * sin + (to[2] - at[2]) * cos);
            }
        }
        // The braces of the flange stand at the shin, and whoever runs trips over them.
        let trips = *how == How::Jump || *how == How::Run && name.starts_with("flange");
        let what = match () {
            () if !to.iter().all(|x| x.is_finite()) => "they are nowhere",
            () if fell && !trips => "they fell",
            () if lies => "they still lie",
            () if gone < 1.5 => "they did not get away",
            () if to[1].abs() > 0.1 && to[0].hypot(to[2]) > 2. => "they are not on the ground",
            () => return None,
        };
        Some(format!(
            "{name}, {how:?}, {:.0} degrees at {rate} Hz: {what}, from {at:.2?} to {to:.2?}",
            yaw.to_degrees()
        ))
    }

    /// Whoever comes down on something narrow lies there no longer than they need to get up.
    #[test]
    fn nobody_stays_on_top_of_a_narrow_thing() {
        for (name, things) in things() {
            for (k, rate) in [15., 60., 240.].into_iter().enumerate() {
                let aside = 0.08 * k as f64;
                let mut it = Try::new(&things, [aside, 0., -2.2], 0., rate);
                it.go(None, How::Walk, 0.5);
                // Knocked over, up and onto it.
                let Moves::Itself(who) = it.crafts[0].1.moves() else {
                    unreachable!()
                };
                let six = [0., 380., 200., 180., 0., 0.];
                who.shove(0, Push { axes: 0, six });
                it.go(None, How::Walk, 7.);
                let (at, lies) = it.sees();
                assert!(!lies, "{name} at {rate} Hz: they lie at {at:.2?}");
                // One way there may be a wall.
                let mut ways = [1., 1. + 0.5 * TAU].into_iter().map(|yaw| {
                    it.go(Some(yaw), How::Walk, 3.);
                    let (to, _) = it.sees();
                    (to[0] - at[0]).hypot(to[2] - at[2])
                });
                let free = ways.any(|gone| gone > 1.5);
                assert!(free, "{name} at {rate} Hz: they stay at {at:.2?}");
            }
        }
    }

    #[test]
    fn bar_penetration_rejects_disjoint_bars_and_tracks_depth() {
        let trunk = Location::new(0., 1., 0.);
        let dir = [0., 1.];
        let (r, pad, vert) = (0.2, 0.02, 0.5);
        // Entirely before the near bark: must not register contact.
        assert_eq!(
            bar_penetration(
                Location::new(0., 1., -0.7),
                Location::new(0., 1., -0.3),
                trunk,
                r,
                pad,
                dir,
                vert
            ),
            None
        );
        // Entirely beyond the far bark: must not register contact.
        assert_eq!(
            bar_penetration(
                Location::new(0., 1., 0.3),
                Location::new(0., 1., 0.7),
                trunk,
                r,
                pad,
                dir,
                vert
            ),
            None
        );
        // Halfway into the trunk (tip at centre): ~0.5.
        let half = bar_penetration(
            Location::new(0., 1., -0.4),
            Location::new(0., 1., 0.0),
            trunk,
            r,
            pad,
            dir,
            vert,
        )
        .expect("bar inside trunk");
        assert!((half - 0.5).abs() < 1e-6, "got {half}");
        // Crosses completely through the far bark: 1.0.
        let full = bar_penetration(
            Location::new(0., 1., -0.3),
            Location::new(0., 1., 0.3),
            trunk,
            r,
            pad,
            dir,
            vert,
        )
        .expect("bar crosses trunk");
        assert!((full - 1.0).abs() < 1e-6, "got {full}");
    }
}
