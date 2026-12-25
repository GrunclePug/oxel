//! What is left of a cord that has torn. While it holds it is a [`Pin`](crate::Pin) of
//! its cloth: nothing so light could hand on such a load from step to step. Then it is
//! rope like any other, a chain of bodies on what it was tied to.
use crate::{Cloth, Clothes};
use glam::{DQuat, DVec3};
use std::f64::consts::PI;
use terrain::{Domain, Location};
use terrain_bodies::{Bodies, Joint, Part, Pose, Shape, Solid};
use terrain_systems::{Slot, Vec3};

/// Braided polyester of 8 mm: half of that in m, and kg/m³ of the round rope. Makers
/// give it 42 to 51 g/m (Marlow Doublebraid 48, Gleistein GeminiX 42).
pub const ROPE: f64 = 0.004;
const DENSE: f64 = 950.;
/// The longest piece of it that does not bend, m.
const LINK: f64 = 0.08;
/// So much of it stands out on its own before its yarns slip and it hangs, m. By
/// assumption: nobody was found who has measured that. Without it a link spun about
/// itself for ever.
const STANDS: f64 = 0.05;
/// The scrap of cloth around the eyelet, crumpled to a ball, m. By assumption. It is too
/// soft to stand on.
const RING: f64 = 0.01;
/// Half of the thickness and of the length of a steel peg and how much of it stands out
/// of the ground, m. By assumption.
const PEG: [f64; 2] = [0.008, 0.15];
const OUT: f64 = 0.06;
/// How high above the ground a cord is tied to a peg, m. By assumption.
pub const TIED: f64 = 0.03;

/// A place on a body, in the axes of its solid.
pub type Hold = (Slot, Vec3);

/// So many metres of it, kg.
fn weighs(long: f64) -> f64 {
    DENSE * PI * ROPE * ROPE * long
}
fn ball(radius: f64, kg: f64) -> Part {
    Part::new(
        Shape::ball(radius),
        kg / (4. / 3. * PI * radius * radius * radius),
    )
}
fn drive(world: &mut Domain, bodies: &Bodies, rope: Option<Part>, pose: Pose) -> Slot {
    let [radius, half] = PEG;
    let steel = Part::new(Shape::Cylinder { radius, half }, 7850.);
    let peg = bodies.add(world, Solid::of([steel].into_iter().chain(rope)), pose);
    bodies.lead(world, peg, Some([[0.; 3]; 2]));
    peg
}
/// Drive a peg into the ground at a place on it, for a cord of so many metres. The
/// answer is where that goes around it, [`TIED`] above the place. As long as the cord
/// holds, the peg has its weight.
pub fn peg(world: &mut Domain, bodies: &Bodies, ground: Location, cord: f64) -> Hold {
    let half = PEG[1];
    let tied = [0., half - OUT + TIED, 0.];
    let rope = ball(ROPE, weighs(cord)).at(tied).ballast();
    let pose = Pose::at(ground.translated([0., OUT - half, 0.]));
    (drive(world, bodies, Some(rope), pose), tied)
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
    /// Leave what a torn pin was: its cord on its [`peg`], with the scrap of cloth on its
    /// end that it tore out. Call it once, when [`Pin::torn`](crate::Pin::torn) is new.
    /// The answer is its links from there on. A hook leaves nothing. The peg gives the
    /// rope away, for which another one takes its place.
    ///
    /// # Panics
    /// If the cloth or the peg has left.
    pub fn hang(
        &self,
        world: &mut Domain,
        bodies: &Bodies,
        cloth: Slot,
        pin: usize,
        peg: &mut Hold,
    ) -> Vec<Slot> {
        let look = |c: &Cloth, _| (c.pins[pin].scrap, f64::from(c.pins[pin].cord));
        let (scrap, long) = self.see(world, cloth, look).expect("a cloth that is there");
        let Some(scrap) = scrap else { return vec![] };
        let from = place(world, bodies, *peg);
        let pose = bodies.pose(world, peg.0).expect("a peg that is there");
        bodies.remove(world, peg.0);
        peg.0 = drive(world, bodies, None, pose);
        // It was tight, or it would not have torn. So it is straight, and turned about
        // the place where it is tied.
        let [way, speed] = [scrap.at, scrap.speed].map(|v| v.as_dvec3());
        let way = way.try_normalize().unwrap_or(DVec3::Y);
        let spin = way.cross(speed) / long;
        let turn = DQuat::from_rotation_arc(DVec3::Y, way);
        let count = (long / LINK).ceil() as usize;
        let half = 0.5 * long / count as f64;
        let round = Shape::Capsule {
            radius: ROPE,
            half: (half - ROPE).max(0.25 * ROPE),
        };
        let sticks = weighs(STANDS) * 9.81 * 0.5 * STANDS;
        let mut links = vec![];
        let mut last = *peg;
        for k in 0..count {
            let end = k + 1 == count;
            // The scrap weighs a tenth of a link, and all of the last one bears it. With it
            // on the very end 10 of 192 cords thrown beside a peg never came to rest, and
            // like this all did.
            let more = if end { scrap.mass.into() } else { 0. };
            let mut rope =
                Solid::new(round.clone(), DENSE).weighing(weighs(long) / count as f64 + more);
            if end {
                rope = rope.with(ball(RING, 0.).at([0., half, 0.]).ballast());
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
