//! What is left of a cord that has torn. While it holds it is a [`Pin`](crate::cloth::Pin) of
//! its cloth: nothing so light could hand on such a load from step to step. Then it is
//! rope like any other, a chain of bodies on what it was tied to.
use crate::cloth::Clothes;
use crate::cloth::params::CordSpec;
use crate::{Bodies, Joint, Part, Pose, Shape, Solid};
use glam::{DQuat, DVec3};
use oxel_ground::{Domain, Location};
use oxel_systems::{STANDARD_GRAVITY, Slot, Vec3};
use std::f64::consts::PI;

/// Braided polyester of 8 mm: half of that in m. Makers give it 42 to 51 g/m
/// (Marlow Doublebraid 48, Gleistein GeminiX 42).
pub const ROPE: f64 = 0.004;
/// How high above the ground a cord is tied to a peg, m. By assumption.
pub const TIED: f64 = 0.03;

/// A place on a body, in the axes of its solid.
pub type Hold = (Slot, Vec3);

/// So many metres of rope, kg.
fn weighs(spec: &CordSpec, long: f64) -> f64 {
    spec.rope_density * PI * spec.rope_radius * spec.rope_radius * long
}
fn ball(radius: f64, kg: f64) -> Part {
    let r = radius.max(1e-6);
    let volume = (2. + 2.) / (2. + 1.) * PI * r * r * r;
    Part::new(Shape::ball(r), kg / volume)
}
fn drive(
    world: &mut Domain,
    bodies: &Bodies,
    spec: &CordSpec,
    rope: Option<Part>,
    pose: Pose,
) -> Slot {
    let steel = Part::new(
        Shape::Cylinder {
            radius: spec.peg_radius,
            half: spec.peg_half_len,
        },
        spec.peg_density,
    );
    let peg = bodies.add(world, Solid::of([steel].into_iter().chain(rope)), pose);
    bodies.lead(world, peg, Some([[0.; 3]; 2]));
    peg
}
/// Whether `solid` is a single-use ballast peg created by [`peg`] with its rope ballast
/// still attached at `tied` (independent of any later menu changes to peg dimensions).
fn is_ballast_peg(solid: &Solid, tied: Vec3) -> bool {
    if solid.parts.len() != 2 {
        return false;
    }
    let steel = &solid.parts[0];
    let ballast = &solid.parts[1];
    let matches_steel =
        steel.touches && steel.at == [0.; 3] && matches!(steel.shape, Shape::Cylinder { .. });
    let matches_ballast =
        !ballast.touches && matches!(ballast.shape, Shape::Ball { .. }) && ballast.at == tied;
    matches_steel && matches_ballast
}
/// Drive a peg into the ground with an explicit [`CordSpec`].
pub fn peg_with(
    world: &mut Domain,
    bodies: &Bodies,
    spec: &CordSpec,
    ground: Location,
    cord: f64,
) -> Hold {
    let cord = if cord.is_finite() { cord.max(0.) } else { 0. };
    let (out, tied_h) = spec.peg_heights();
    let half = spec.peg_half_len;
    let tied = [0., half - out + tied_h, 0.];
    let rope = (cord > 0.).then(|| {
        ball(spec.rope_radius, weighs(spec, cord))
            .at(tied)
            .ballast()
    });
    let pose = Pose::at(ground.translated([0., out - half, 0.]));
    (drive(world, bodies, spec, rope, pose), tied)
}
/// Drive a peg into the ground at a place on it, for a cord of so many metres. The
/// answer is where that goes around it, [`TIED`] above the place. As long as the cord
/// holds, the peg has its weight.
pub fn peg(world: &mut Domain, bodies: &Bodies, ground: Location, cord: f64) -> Hold {
    peg_with(world, bodies, &CordSpec::default(), ground, cord)
}
/// Where such a place is now.
///
/// # Panics
/// If the body has left.
pub fn place(world: &Domain, bodies: &Bodies, (body, own): Hold) -> Location {
    let pose = bodies.pose(world, body).expect("a body to hold on to");
    pose.at
        .translated((DQuat::from_array(pose.turn) * DVec3::from_array(own)).to_array())
}

impl Clothes {
    /// Drive a peg into the ground using the world's current tuned [`CordSpec`].
    pub fn peg(&self, world: &mut Domain, bodies: &Bodies, ground: Location, cord: f64) -> Hold {
        let spec = world.graph().look(&self.tuning).cords;
        peg_with(world, bodies, &spec, ground, cord)
    }
    /// Leave what a torn pin was: its cord on its [`peg`] (or attached body), with the
    /// scrap of cloth on its end that it tore out. Idempotent: calling it again on the
    /// same pin returns an empty list without spawning duplicate links. Only replaces a
    /// single-use ballast [`peg`] that no other active pin shares; shared pegs and
    /// ordinary bodies are never destroyed.
    ///
    /// # Panics
    /// If the cloth or the hold body has left.
    pub fn hang(
        &self,
        world: &mut Domain,
        bodies: &Bodies,
        cloth: Slot,
        pin: usize,
        peg: &mut Hold,
    ) -> Vec<Slot> {
        let spec = world.graph().look(&self.tuning).cords;
        let from = place(world, bodies, *peg);
        let (scrap, raw_long, shared, already_hung) = {
            let mut yard = world.graph_mut().edit(&self.yard);
            let laid = yard.cloths.get_mut(cloth).expect("a cloth that is there");
            let Some(p) = laid.cloth.pins.get_mut(pin) else {
                return vec![];
            };
            let Some(scrap) = p.scrap.take() else {
                return vec![];
            };
            let raw_long = f64::from(p.cord);
            let tol = spec.peg_radius.max(0.01);
            let mut shared = false;
            for (slot, other) in yard.cloths.iter() {
                for (idx, (op, tied)) in other.cloth.pins.iter().zip(&other.tied).enumerate() {
                    if (slot == cloth && idx == pin) || (op.torn && op.scrap.is_none()) {
                        continue;
                    }
                    match tied {
                        Some((body, _)) if *body == peg.0 => {
                            shared = true;
                        }
                        None => {
                            let at = other.home.translated(op.arm.as_dvec3().to_array());
                            if DVec3::from_array(at.relative_to(from)).length() <= tol {
                                shared = true;
                            }
                        }
                        _ => {}
                    }
                }
            }
            let already_hung = yard.hung_pegs.contains(&peg.0);
            (scrap, raw_long, shared, already_hung)
        };
        let pose = bodies.pose(world, peg.0).expect("a peg that is there");
        let ballast_steel = (!shared && !already_hung)
            .then(|| bodies.solid(world, peg.0))
            .flatten()
            .filter(|s| is_ballast_peg(s, peg.1))
            .map(|s| s.parts[0].clone());
        if let Some(steel) = ballast_steel {
            bodies.remove(world, peg.0);
            let bare = bodies.add(world, Solid::of([steel]), pose);
            bodies.lead(world, bare, Some([[0.; 3]; 2]));
            peg.0 = bare;
        }
        world.graph_mut().edit(&self.yard).hung_pegs.insert(peg.0);
        // It was tight, or it would not have torn. So it is straight, and turned about
        // the place where it is tied.
        let [way, speed] = [scrap.at, scrap.speed].map(|v| v.as_dvec3());
        let way = way.try_normalize().unwrap_or(DVec3::Y);
        let raw_long = if raw_long.is_finite() {
            raw_long.max(0.)
        } else {
            0.
        };
        let long = raw_long.max(2. * spec.rope_radius);
        let link_len = spec.effective_link_len();
        let spin = way.cross(speed) / long.max(link_len);
        let turn = DQuat::from_rotation_arc(DVec3::Y, way);
        let count = (long / link_len).ceil().max(1.) as usize;
        let half = 0.5 * long / count as f64;
        let round = Shape::Capsule {
            radius: spec.rope_radius,
            half: (half - spec.rope_radius).max(0.25 * spec.rope_radius),
        };
        // Internal yarn-bending friction of braided polyester rope, estimated from its
        // Earth cantilever length (`cantilever_stand`). This is a material property, so it
        // uses standard gravity rather than local place gravity.
        let sticks =
            weighs(&spec, spec.cantilever_stand) * STANDARD_GRAVITY * 0.5 * spec.cantilever_stand;
        let mut links = vec![];
        let mut last = *peg;
        for k in 0..count {
            let end = k + 1 == count;
            // The scrap weighs a tenth of a link, and all of the last one bears it. With it
            // on the very end 10 of 192 cords thrown beside a peg never came to rest, and
            // like this all did.
            let more = if end { scrap.mass.into() } else { 0. };
            let mut rope = Solid::new(round.clone(), spec.rope_density)
                .weighing(weighs(&spec, long) / count as f64 + more);
            if end {
                rope = rope.with(ball(spec.scrap_radius, 0.).at([0., half, 0.]).ballast());
            }
            let middle = way * (half * (2 * k + 1) as f64);
            let goes = spin.cross(middle + turn * DVec3::from_array(rope.centre_of_mass()));
            let pose = Pose {
                at: from.translated(middle.to_array()),
                turn: turn.to_array(),
            };
            let link = bodies.throw(world, rope, pose, goes.to_array(), spin.to_array());
            let joint = Joint::ball(last.1, [0., -half, 0.]).rubbing(sticks);
            bodies.link(world, last.0, link, joint);
            last = (link, [0., half, 0.]);
            links.push(link);
        }
        links
    }
}
