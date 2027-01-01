//! What flies when a stem breaks, a crown is shaken or a plate of roots comes out: chips,
//! bark, leaves, needles, twigs and crumbs of soil. Each is a body of its own that air slows
//! and wind carries, falls, lies on the ground and is gone after a while.
//!
//! They weigh nothing for the rest of the world. The soil that a plate loses is booked by the
//! law of the plate, and a tree is no lighter for some leaves.
use crate::{
    forest::{BlastWave, Drawn, saw::Cutting},
    limbs::Limbs,
    math::*,
    species::{Species, Tree},
};
use oxel_ground::Location;
use oxel_systems::{Slot, params};

params! {
    /// What flies when trees break and fall.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Flies {
        /// How many wood chips, leaves, needles and crumbs of soil fly off a tree. 0 is none.
        pub many: f64 = 1., "chips and leaves" [0.0..=3., "×", 0.1];
        /// How long they stay on the ground.
        pub lasts: f64 = 90., "time they lie" [2.0..=600., "s", 5.];
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Chip,
    Bark,
    Leaf,
    Needles,
    Twig,
    /// Of the soil of a plate.
    Crumb,
}
impl Kind {
    /// Speed at which one of a size, m, falls in still air, m/s. A leaf of birch falls at 1 m/s,
    /// and what is solid faster with the root of its size.
    fn falls(self, size: f64) -> f64 {
        let [flat, solid] = match self {
            Self::Leaf => [1.1, 0.],
            Self::Needles => [2., 0.],
            Self::Bark => [1.5, 10.],
            Self::Twig => [1., 12.],
            Self::Chip => [1., 18.],
            Self::Crumb => [2., 70.],
        };
        flat + solid * size.sqrt()
    }
    /// Share of its speed that it keeps as it hits the ground.
    fn hops(self) -> f64 {
        match self {
            Self::Chip | Self::Twig => 0.3,
            Self::Crumb | Self::Bark => 0.15,
            Self::Leaf | Self::Needles => 0.,
        }
    }
}

/// One of them.
#[derive(Clone, Copy, Debug)]
pub struct Bit {
    pub kind: Kind,
    /// The tree it comes from, and which of the looks and colours it has, 0 to 1.
    pub tree: &'static Species,
    pub tone: f64,
    /// Name of the place whose soil a crumb is.
    pub of: crate::grove::Name,
    /// Its length, m.
    pub size: f64,
    /// From the [`origin`](Bits::origin), m.
    pub at: DVec3,
    pub turn: DQuat,
    pub speed: DVec3,
    spin: DVec3,
    /// Seconds since it flew off, and since it came to rest.
    age: f64,
    lies: Option<f64>,
}
impl Bit {
    /// How much of its size is left, as it goes in its last seconds.
    pub fn left(&self, lasts: f64) -> f64 {
        const FADES: f64 = 3.;
        self.lies
            .map_or(1., |since| ((lasts - since) / FADES).clamp(0., 1.))
    }
    pub fn is_at_rest(&self) -> bool {
        self.lies.is_some()
    }
}
/// What is below a place.
pub trait Under {
    /// Where something stops. Every bit in the air asks for this in each step.
    fn height(&self, at: Location) -> f64;
    /// Which way is up there, for one that comes down.
    fn normal(&self, at: Location) -> DVec3;
}

/// What was seen of a piece a moment ago.
#[derive(Clone, Debug)]
struct Was {
    slot: Slot,
    origin: Location,
    broke: [bool; 2],
    hinges: usize,
    /// Of each link: where its middle was, how fast it moved, how far its limbs were pressed,
    /// and the share of leaves kept.
    links: Vec<(DVec3, DVec3, f64, f64)>,
}
/// All that fly or lie, at most [`Bits::MOST`]. Then new ones take the place of the oldest.
#[derive(Clone, Debug)]
pub struct Bits {
    pub origin: Location,
    pub all: Vec<Bit>,
    oldest: usize,
    draw: Draw,
    was: Vec<Was>,
    turn: usize,
}
impl Default for Bits {
    fn default() -> Self {
        Self {
            origin: Location::ZERO,
            all: Vec::with_capacity(Self::MOST),
            oldest: 0,
            draw: Draw(7),
            was: vec![],
            turn: 0,
        }
    }
}
/// No step of the law is longer, s.
const STEP: f64 = 1. / 60.;
/// Leaves hold on in what is gentler, m/s². No gust and no fall is as rough.
const SHAKES: f64 = 48.;
/// One that lies looks for the ground below it once in so many steps.
const LOOKS: usize = 32;

impl Bits {
    pub const MOST: usize = 1600;

    fn any(&mut self) -> DVec3 {
        let mut one = || self.draw.next() - 0.5;
        dvec3(one(), one(), one())
    }
    fn add(&mut self, bit: Bit) {
        if self.all.len() < Self::MOST {
            self.all.push(bit);
            return;
        }
        self.all[self.oldest] = bit;
        self.oldest = (self.oldest + 1) % Self::MOST;
    }
    /// Lets one fly.
    fn send(&mut self, kind: Kind, from: &Drawn, at: DVec3, speed: DVec3, size: f64) {
        let turn = 2. * self.any();
        let spin = 30. * self.any() * (0.1 / size.max(0.05)).min(2.);
        let tone = self.draw.next();
        let shift = DVec3::from_array(from.origin.relative_to(self.origin));
        self.add(Bit {
            kind,
            tree: from.tree.kind,
            tone,
            of: from.name,
            size,
            at: at + shift,
            turn: DQuat::from_scaled_axis(PI * turn),
            speed,
            spin,
            age: 0.,
            lies: None,
        });
    }

    /// `count` of something, where a share of one more is a matter of chance.
    fn whole(&mut self, count: f64) -> usize {
        (count + self.draw.next()) as usize
    }
    /// Return the point at which the teeth come out, also the source of
    /// the motor sound. One visible flake represents about 0.4 cm³ of dust.
    pub fn chips(&mut self, cut: &Cutting, piece: &Drawn, law: &Flies) -> Location {
        let chain = &cut.chain;
        let link = piece
            .links
            .iter()
            .find(|l| l.span[1] >= chain.end.y)
            .unwrap_or_else(|| piece.links.last().expect("a piece has a link"));
        let at = link.put(chain.end);
        let out = link.turn * (chain.turn * (DVec3::Z * chain.rail));
        if self.all.is_empty() {
            self.origin = piece.origin;
        }
        let count = law.many * cut.volume / 4e-7;
        for _ in 0..self.whole(count.min(24.)) {
            let size = 0.006 + self.draw.next() * 0.010;
            let speed = (2. + 3. * self.draw.next()) * out + 2. * self.any();
            self.send(Kind::Chip, piece, at, speed, size);
        }
        piece.origin.translated(at.to_array())
    }
    /// Sends off what the pieces lose, `dt` after they were looked at last. Trees that are
    /// bare lose no leaves.
    pub fn watch(
        &mut self,
        pieces: &[Drawn],
        dt: f64,
        bare: bool,
        law: &Flies,
        blasts: &[BlastWave],
    ) {
        if let (true, Some(piece)) = (self.all.is_empty(), pieces.first()) {
            self.origin = piece.origin;
        }
        let mut before = std::mem::take(&mut self.was);
        for piece in pieces {
            let was = before.iter().position(|w| w.slot == piece.slot);
            let was = was.map(|i| before.swap_remove(i));
            // One that sleeps loses nothing.
            let was = match was {
                Some(was) if piece.asleep && was.links.iter().all(|l| l.1 == DVec3::ZERO) => {
                    self.was.push(was);
                    continue;
                }
                was => was,
            };
            let now = self.one(piece, was, dt, bare, law, blasts);
            self.was.push(now);
        }
    }
    fn one(
        &mut self,
        piece: &Drawn,
        was: Option<Was>,
        dt: f64,
        bare: bool,
        law: &Flies,
        blasts: &[BlastWave],
    ) -> Was {
        let green = piece.tree.dead == 0.;
        let leaf = match piece.tree.kind.shape {
            _ if !green => None,
            "spruce" | "pine" => Some(Kind::Needles),
            "palm" => None,
            _ => (!bare).then_some(Kind::Leaf),
        };
        let shift = was.as_ref().map_or(DVec3::ZERO, |w| {
            DVec3::from_array(w.origin.relative_to(piece.origin))
        });
        let mut links = Vec::with_capacity(piece.links.len());
        for (i, link) in piece.links.iter().enumerate() {
            let middle = link.at + 0.5 * (link.span[1] - link.span[0]) * (link.turn * DVec3::Y);
            let press: f64 = link.press.iter().map(|p| p.length()).sum();
            let old = was.as_ref().filter(|w| w.links.len() == piece.links.len());
            let old = old.map(|w| w.links[i]);
            let speed = match old {
                Some((at, ..)) if dt > 0. && !piece.asleep => (middle - at - shift) / dt,
                _ => DVec3::ZERO,
            };
            links.push((middle, speed, press, link.leaves));
            let Some((_, before, pressed, was_leaves)) = old.filter(|_| link.widest > 0.05) else {
                continue;
            };
            // Shaken off by a jolt, stripped by something in the crown, or torn off by exhaust.
            let jolt = ((speed - before).length() - SHAKES * dt).max(0.) * 9.;
            let strips = (press - pressed).abs() * 9. + 1.2 * dt * press * speed.length();
            let blown_off = (was_leaves - link.leaves).max(0.) * f64::from(40);
            let count =
                law.many * (jolt + strips + blown_off).min(1600. * dt) * link.widest.min(2.5);
            for _ in 0..self.whole(count) {
                let kind = if self.draw.next() < 0.12 {
                    Some(Kind::Twig)
                } else {
                    leaf
                };
                let Some(kind) = kind else { continue };
                let way = (8. * self.draw.next()) as usize % link.reach.len();
                let out = Limbs::ways().nth(way).unwrap_or(DVec3::X);
                let far = link.reach[way] * self.draw.next().sqrt();
                let up = (link.span[1] - link.span[0]) * (self.draw.next() - 0.5);
                let at = middle + link.turn * (far * out + up * DVec3::Y);
                let size = match kind {
                    Kind::Twig => 0.08 + 0.25 * self.draw.next(),
                    _ => leaf_size(&piece.tree) * (0.75 + 0.5 * self.draw.next()),
                };
                let blown = if blasts.is_empty() {
                    DVec3::ZERO
                } else {
                    0.25 * blast_wind(blasts, piece.origin.translated(at.to_array()))
                };
                let speed = 0.7 * before + blown + 1.6 * self.any();
                self.send(kind, piece, at, speed, size);
            }
        }
        // Where it broke, chips jump off with a share of the work that the stem had stored.
        let last = piece.links.len() - 1;
        let broke = piece.breaks.map(|b| b.is_some());
        for end in 0..2 {
            let fresh = piece.breaks[end].filter(|b| b.age < 0.3);
            if was.as_ref().is_some_and(|w| w.broke[end]) {
                continue;
            }
            if let Some(b) = fresh {
                let link = &piece.links[[0, last][end]];
                let at = link.put(link.span[end] * DVec3::Y);
                let thick = piece.tree.diameter(link.span[end]);
                self.burst(piece, at, thick, b.energy, law.many * (30. + 130. * thick));
            }
        }
        let hinges = piece.links.iter().filter(|l| l.hinge.is_some()).count();
        if hinges > was.as_ref().map_or(0, |w| w.hinges) {
            for link in piece
                .links
                .iter()
                .filter(|l| l.hinge.is_some_and(|h| h.open < 0.5))
            {
                let thick = piece.tree.diameter(link.span[0]);
                let energy = link.hinge.map_or(0., |h| h.energy);
                self.burst(piece, link.at, thick, 0.5 * energy, law.many * 40. * thick);
            }
        }
        // Soil trickles off a plate that moves.
        if let (Some([radius, depth, kept]), Some(&(_, speed, _, _))) = (piece.plate, links.first())
            && kept > 0.05
        {
            let moves = speed.length().min(3.) * dt;
            let count = law.many * 45. * moves * radius * radius * kept;
            let first = &piece.links[0];
            for _ in 0..self.whole(count.min(12.)) {
                let (s, c) = (2. * PI * self.draw.next()).sin_cos();
                let far = self.draw.next().sqrt();
                let at = dvec3(
                    c * far * radius,
                    -depth * (1. - far * far) - 0.05,
                    s * far * radius,
                );
                let size = 0.012 + 0.07 * self.draw.next().powi(3);
                let at = first.at + first.turn * at;
                let speed = 0.6 * speed + 0.5 * self.any();
                self.send(Kind::Crumb, piece, at, speed, size);
            }
        }
        Was {
            slot: piece.slot,
            origin: piece.origin,
            broke,
            hinges,
            links,
        }
    }
    fn burst(&mut self, piece: &Drawn, at: DVec3, thick: f64, energy: f64, count: f64) {
        // A hundredth of it in a tenth of a kilogram, and nobody has filmed more than 12 m/s.
        let fast = (0.2 * energy.max(0.)).sqrt().clamp(1.5, 12.);
        for _ in 0..self.whole(count.min(110.)) {
            let kind = if self.draw.next() < 0.3 {
                Kind::Bark
            } else {
                Kind::Chip
            };
            let size = match kind {
                Kind::Bark => thick * (0.12 + 0.4 * self.draw.next()),
                _ => thick * (0.14 + 0.95 * self.draw.next().powi(2)),
            };
            let way = self.any();
            let speed = fast * (0.25 + 0.75 * self.draw.next()) * (2. * way + 0.6 * DVec3::Y);
            self.send(kind, piece, at + thick * way, speed, size.clamp(0.02, 0.45));
        }
    }

    /// All of them go on by `dt` in a wind, m/s. `under` is asked where they come down.
    /// `gravity` pulls them down, m/s².
    pub fn step(
        &mut self,
        dt: f64,
        wind: DVec3,
        blasts: &[BlastWave],
        gravity: f64,
        law: &Flies,
        under: &impl Under,
    ) {
        let steps = (dt / STEP).ceil().clamp(1., 16.);
        let part = dt / steps;
        self.turn = (self.turn + 1) % LOOKS;
        let (origin, turn) = (self.origin, self.turn);
        for (i, bit) in self.all.iter_mut().enumerate() {
            let below = |at: DVec3| under.height(origin.translated(at.to_array()));
            // Heights count from the ground and not from the origin.
            let high = |at: DVec3| origin.translated(at.to_array()).local[1];
            if let Some(since) = &mut bit.lies {
                *since += dt;
                // Something dug it away, or an exhaust blast lifted it.
                if i % LOOKS == turn && high(bit.at) - below(bit.at) > 0.06 {
                    bit.lies = None;
                } else if !blasts.is_empty() {
                    let blown = blast_wind(blasts, origin.translated(bit.at.to_array()));
                    if blown.length() > 10. {
                        bit.lies = None;
                        bit.speed = 0.25 * blown + DVec3::Y;
                    }
                }
                continue;
            }
            let falls = bit.kind.falls(bit.size);
            for _ in 0..steps as usize {
                let local = if blasts.is_empty() {
                    wind
                } else {
                    wind + blast_wind(blasts, origin.translated(bit.at.to_array()))
                };
                bit.age += part;
                let past = local - bit.speed;
                // Drag by the square of the speed, implicit, so that no step is too long.
                // They were seen to fall on Earth, and the air holds them as well anywhere.
                let drag = STANDARD_GRAVITY * past.length() / (falls * falls);
                let mut pull = -gravity * DVec3::Y;
                if matches!(bit.kind, Kind::Leaf) {
                    // It rocks from side to side, with the beat of its own.
                    let beat = (7. + 4. * bit.tone) * bit.age + 40. * bit.tone;
                    pull += 5. * dvec3(beat.sin(), 0.4 * (2. * beat).cos(), (0.8 * beat).cos());
                }
                bit.speed = (bit.speed + part * (pull + drag * local)) / (1. + part * drag);
                bit.at += part * bit.speed;
                bit.turn = (DQuat::from_scaled_axis(part * bit.spin) * bit.turn).normalize();
            }
            let deep = below(bit.at) - high(bit.at);
            if deep < 0. {
                continue;
            }
            let normal = under.normal(origin.translated(bit.at.to_array()));
            bit.at.y += deep;
            let into = bit.speed.dot(normal);
            let hops = bit.kind.hops();
            if hops * -into > 0.4 {
                let along = bit.speed - into * normal;
                bit.speed = 0.6 * along - hops * into * normal;
                bit.spin *= 0.6;
            } else {
                // Flat on the ground, turned as it came.
                let up = bit.turn * DVec3::Y;
                let up = if up.dot(normal) < 0. { -up } else { up };
                bit.turn = (DQuat::from_rotation_arc(up, normal) * bit.turn).normalize();
                bit.speed = DVec3::ZERO;
                bit.at += 0.004 * normal;
                bit.lies = Some(0.);
            }
        }
        let is_left = |b: &Bit| b.left(law.lasts) > 0.;
        if !self.all.iter().all(is_left) {
            // From the oldest on, as they are while there is room.
            self.all.rotate_left(self.oldest);
            self.oldest = 0;
            self.all.retain(is_left);
        }
    }
    /// Whether nothing is left to show.
    pub fn is_empty(&self) -> bool {
        self.all.is_empty()
    }
}
fn blast_wind(blasts: &[BlastWave], at: Location) -> DVec3 {
    blasts.iter().fold(DVec3::ZERO, |sum, b| {
        let above = (at.local[1] - b.at.local[1]).max(0.1);
        sum + b.wind(at, above)
    })
}
/// Length of a leaf or of a tuft of needles, m.
fn leaf_size(tree: &Tree) -> f64 {
    match tree.kind.shape {
        "spruce" => 0.05,
        "pine" => 0.09,
        "oak" => 0.10,
        "hazel" => 0.09,
        _ => 0.055,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::species::*;

    fn bit(kind: Kind) -> Bit {
        Bit {
            kind,
            tree: &BIRCH,
            tone: 0.3,
            of: crate::grove::Name {
                tile: [0; 2],
                place: 0,
            },
            size: 0.05,
            at: dvec3(0., 8., 0.),
            turn: DQuat::IDENTITY,
            speed: dvec3(3., 0., 0.),
            spin: DVec3::X,
            age: 0.,
            lies: None,
        }
    }
    /// Level ground, and how often somebody asked which way is up on it.
    #[derive(Default)]
    struct Flat(f64, std::cell::Cell<usize>);
    impl Under for Flat {
        fn height(&self, _: Location) -> f64 {
            self.0
        }
        fn normal(&self, _: Location) -> DVec3 {
            self.1.set(self.1.get() + 1);
            DVec3::Y
        }
    }
    const ALL: [Kind; 6] = [
        Kind::Chip,
        Kind::Bark,
        Kind::Leaf,
        Kind::Needles,
        Kind::Twig,
        Kind::Crumb,
    ];
    /// Whatever the length of a tick, each comes down after about the same time and place.
    #[test]
    fn they_fall_alike_at_any_step() {
        for kind in ALL {
            let falls = |dt: f64| {
                let mut bits = Bits::default();
                bits.add(bit(kind));
                let mut time = 0.;
                while !bits.all[0].is_at_rest() {
                    bits.step(
                        dt,
                        dvec3(2., 0., 0.),
                        &[],
                        STANDARD_GRAVITY,
                        &Flies::default(),
                        &Flat::default(),
                    );
                    time += dt;
                    assert!(time < 30. && bits.all[0].at.is_finite(), "{kind:?}");
                }
                (time, bits.all[0].at)
            };
            let (fine, at) = falls(1. / 240.);
            for dt in [1. / 60., 1. / 15.] {
                let (time, there) = falls(dt);
                assert!(
                    (time - fine).abs() < 0.12 * fine + 0.15,
                    "{kind:?}: {time} {fine}"
                );
                assert!(there.distance(at) < 1.2, "{kind:?}: {there} {at}");
            }
        }
    }
    /// Only one that comes down needs to know more of the ground than how high it is.
    #[test]
    fn they_ask_which_way_is_up_where_they_land() {
        for hz in [30., 60., 144.] {
            let ground = Flat::default();
            let mut bits = Bits::default();
            ALL.into_iter().for_each(|kind| bits.add(bit(kind)));
            let mut landings = 0;
            while !bits.all.iter().all(Bit::is_at_rest) {
                let lay: Vec<_> = bits.all.iter().map(|b| b.lies).collect();
                let flies = Flies::default();
                bits.step(1. / hz, DVec3::ZERO, &[], STANDARD_GRAVITY, &flies, &ground);
                // One that lands stops there or hops up again.
                let lands = |(b, lay): &(&Bit, Option<f64>)| {
                    lay.is_none() && (b.lies.is_some() || b.at.y == 0.)
                };
                landings += bits.all.iter().zip(lay).filter(lands).count();
            }
            assert!(landings >= ALL.len());
            assert_eq!(ground.1.get(), landings, "{hz} Hz");
        }
    }
    #[test]
    fn they_lie_for_a_while_and_never_grow_too_many() {
        let mut bits = Bits::default();
        for _ in 0..2 * Bits::MOST {
            bits.add(bit(Kind::Crumb));
        }
        assert_eq!(bits.all.len(), Bits::MOST);
        let room = bits.all.capacity();
        bits.all.truncate(5);
        let law = Flies {
            lasts: 5.,
            ..Flies::default()
        };
        for _ in 0..60 * 5 {
            bits.step(
                1. / 60.,
                DVec3::ZERO,
                &[],
                STANDARD_GRAVITY,
                &law,
                &Flat::default(),
            );
        }
        assert_eq!(bits.all.len(), 5);
        for _ in 0..60 * 4 {
            bits.step(
                1. / 60.,
                DVec3::ZERO,
                &[],
                STANDARD_GRAVITY,
                &law,
                &Flat::default(),
            );
        }
        assert!(bits.is_empty() && bits.all.capacity() == room);
        // So do as many as there may be, of which some took the place of others.
        for _ in 0..Bits::MOST + 7 {
            bits.add(bit(Kind::Crumb));
        }
        for _ in 0..60 * 9 {
            bits.step(
                1. / 60.,
                DVec3::ZERO,
                &[],
                STANDARD_GRAVITY,
                &law,
                &Flat::default(),
            );
        }
        assert!(bits.is_empty(), "{} are left", bits.all.len());
        bits.add(bit(Kind::Crumb));
        assert_eq!((bits.all.len(), bits.oldest), (1, 0));
    }
    /// The ground may be dug away below one that lies.
    #[test]
    fn they_fall_into_a_new_hole() {
        let mut bits = Bits::default();
        bits.add(bit(Kind::Chip));
        let law = Flies::default();
        (0..600).for_each(|_| {
            bits.step(
                1. / 60.,
                DVec3::ZERO,
                &[],
                STANDARD_GRAVITY,
                &law,
                &Flat::default(),
            )
        });
        let deep = Flat(-1., Default::default());
        (0..120).for_each(|_| bits.step(1. / 60., DVec3::ZERO, &[], STANDARD_GRAVITY, &law, &deep));
        assert!((bits.all[0].at.y + 1.).abs() < 0.02, "{}", bits.all[0].at);
    }
}
