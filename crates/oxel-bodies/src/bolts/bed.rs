//! What lies between the two faces of a flange: a sheet that is soft at first and
//! grows stiff. Fibre, cork and wood never come all the way back.
use crate::bolts::flex::{Flex, dot};
use crate::bolts::law::Two;
use crate::bolts::part::{Mat6, Six, carried, last, moved, six, speed_at};
use glam::DVec3 as V;
use oxel_soil::matter::{Ahead, Memory, Room, Soft};
use std::f64::consts::TAU;

/// A flat piece of something soft.
#[derive(Clone, Copy, Debug)]
pub struct Sheet {
    /// Thickness when new, m.
    pub thick: f64,
    pub soft: Soft,
}
impl Sheet {
    /// Compressed fibre sheet as Takaki and Fukuoka 2003 had it.
    pub const FIBRE: Self = Self {
        thick: 3e-3,
        soft: Soft::FIBRE,
    };
}

/// A piece of the gasket.
#[derive(Clone, Debug)]
pub struct Piece {
    /// In the axes of the plate, on its lower face.
    pub at: V,
    /// How far each amplitude of the plate lifts it.
    lifts: Vec<Six>,
    /// Share by which it was pressed at most, and is now.
    pub most: f64,
    pub pressed: f64,
    /// Pa.
    pub stress: f64,
    /// How long it has been pressed, and what this step makes of that.
    memory: Memory,
    ahead: Ahead,
    /// For the step: how the height follows the plate.
    row: Six,
}
/// A ring of gasket. The plate is `on`, the face it lies on belongs to `from`,
/// has its middle at `at` and looks along Y.
pub struct Bed {
    pub sheet: Sheet,
    /// How freely it can bulge.
    pub room: Room,
    pub at: V,
    pub pieces: Vec<Piece>,
    /// Of one piece.
    pub area: f64,
    /// Radius of its middle.
    pub radius: f64,
    /// Friction that holds the plate from the side and against turning, in the
    /// axes of `from`, after the last step.
    pub held: V,
    pub load: f64,
    /// Stiffness of that hold, N/m.
    side: f64,
    up: V,
    middle: V,
    grip: V,
    /// How the forces on the plate follow the bending, and on the bending itself.
    pub(crate) cross: Vec<Mat6>,
    pub(crate) own: Vec<Mat6>,
    pub(crate) bends: Vec<Six>,
}
impl Bed {
    pub fn new(
        sheet: Sheet,
        at: V,
        inner: f64,
        outer: f64,
        pieces: usize,
        flex: Option<&Flex>,
    ) -> Self {
        let radius = 0.5 * (inner + outer);
        let ring = (0..pieces).map(|i| {
            let angle = TAU * (i as f64 + 0.5) / pieces as f64;
            Piece {
                at: V::new(angle.sin(), 0., angle.cos()) * radius,
                lifts: flex.map_or(vec![], |f| f.lifts(angle, radius)),
                most: 0.,
                pressed: 0.,
                stress: 0.,
                memory: Memory::default(),
                ahead: Ahead::default(),
                row: [0.; 6],
            }
        });
        let rows = flex.map_or(0, Flex::rows);
        Self {
            sheet,
            room: Room::ring(inner, outer, sheet.thick),
            at,
            pieces: ring.collect(),
            area: 0.5 * TAU * (outer * outer - inner * inner) / pieces as f64,
            radius,
            held: V::ZERO,
            load: 0.,
            side: 0.,
            up: V::Y,
            middle: V::ZERO,
            grip: V::ZERO,
            cross: vec![[[0.; 6]; 6]; rows],
            own: vec![[[0.; 6]; 6]; rows * rows],
            bends: vec![[0.; 6]; rows],
        }
    }
    pub(crate) fn find(&mut self, two: &Two) {
        self.up = two.from.turn * V::Y;
        self.middle = two.from.place(self.at);
        self.grip = two.from.turn * self.held;
        for p in &mut self.pieces {
            let at = two.on.place(p.at);
            let high = self.up.dot(at - self.middle) + dot(&p.lifts, two.bends);
            p.pressed = 1. - high / self.sheet.thick;
            p.ahead = p.memory.ahead(self.sheet.soft.eases, two.h);
            p.row = six(self.up, at.cross(self.up));
        }
    }
    /// Force on the plate about the fixed point and its stiffness. The parts of
    /// both that belong to the bending stay here.
    pub(crate) fn pull<const SLOPES: bool>(
        &mut self,
        twist: &Six,
        bends: &[Six],
        h: f64,
    ) -> (Six, Mat6) {
        let (mut force, mut slope) = ([0.; 6], [[0.; 6]; 6]);
        self.bends.iter_mut().for_each(|b| *b = [0.; 6]);
        if SLOPES {
            self.cross.iter_mut().for_each(|b| *b = [[0.; 6]; 6]);
            self.own.iter_mut().for_each(|b| *b = [[0.; 6]; 6]);
        }
        let rows = self.bends.len();
        for p in &mut self.pieces {
            let rate = dot(&[p.row], &[*twist]) + dot(&p.lifts, bends);
            let e = p.pressed - h * rate / self.sheet.thick;
            let [stress, more] = p.ahead.of(self.sheet.soft.press(e, p.most, self.room));
            p.stress = stress;
            if stress <= 0. {
                continue;
            }
            let (f, k) = (stress * self.area, more * self.area / self.sheet.thick);
            (0..6).for_each(|i| force[i] += p.row[i] * f);
            for (sum, l) in self.bends.iter_mut().zip(&p.lifts) {
                (0..6).for_each(|i| sum[i] += l[i] * f);
            }
            if !SLOPES {
                continue;
            }
            let rise = p.row.map(|x| x * k);
            add(&mut slope, &rise, &p.row);
            for (a, l) in p.lifts.iter().enumerate() {
                add(&mut self.cross[a], &rise, l);
                let rise = l.map(|x| x * k);
                for b in a..rows {
                    add(&mut self.own[a * rows + b], &rise, &p.lifts[b]);
                }
            }
        }
        if SLOPES {
            for a in 0..rows {
                for b in a + 1..rows {
                    let upper = self.own[a * rows + b];
                    self.own[b * rows + a] =
                        std::array::from_fn(|r| std::array::from_fn(|s| upper[s][r]));
                }
            }
        }
        // Friction of the whole ring at once: along the face, and about its
        // middle. It bears what the load after the last step allows.
        let (side, most) = (self.side, self.grips());
        let (up, r) = (self.up, self.radius);
        let v = speed_at(twist, self.middle);
        let mut pull = self.grip - h * side * (v - up * v.dot(up));
        // Its own part along `up` is the torque over the radius.
        let around = up.dot(self.grip) - h * side * r * up.dot(last(twist));
        pull += up * (around - up.dot(pull));
        let long = pull.length();
        let share = if long > most { most / long } else { 1. };
        let pull = pull * share;
        self.held = pull;
        let turn = up * pull.dot(up) * r;
        let along = pull - up * pull.dot(up);
        let more = moved(&six(along, turn), self.middle);
        (0..6).for_each(|i| force[i] += more[i]);
        if SLOPES {
            let k = side * share;
            let mut local = [[0.; 6]; 6];
            for a in 0..3 {
                for b in 0..3 {
                    let along = up[a] * up[b];
                    local[a][b] = k * (f64::from(u8::from(a == b)) - along);
                    local[a + 3][b + 3] = k * r * r * along;
                }
            }
            let local = carried(&local, self.middle);
            for a in 0..6 {
                (0..6).for_each(|b| slope[a][b] += local[a][b]);
            }
        }
        (force, slope)
    }
    pub(crate) fn finish(&mut self, two: &Two) {
        self.held = two.from.turn.conjugate() * self.held;
        self.find(two);
        (self.load, self.side) = (0., 0.);
        for p in &mut self.pieces {
            p.most = p.most.max(p.pressed);
            let soft = &self.sheet.soft;
            let fresh = soft.press(p.pressed, p.most, self.room);
            p.memory.pass(fresh[0], soft.eases, two.h);
            let [stress, slope] = p.memory.ahead(soft.eases, 0.).of(fresh);
            p.stress = stress;
            self.load += stress * self.area;
            self.side += soft.shears(slope) * self.area / self.sheet.thick;
        }
    }
    /// The most that it holds from the side under the load of the last step, N.
    pub fn grips(&self) -> f64 {
        let area = self.area * self.pieces.len() as f64;
        self.sheet.soft.grip.under(self.load / area) * self.load
    }
    /// The smallest pressure on it, Pa. A gasket seals while this is more than
    /// a few times the pressure inside.
    pub fn weakest(&self) -> f64 {
        self.pieces
            .iter()
            .map(|p| p.stress)
            .fold(f64::MAX, f64::min)
    }
}
fn add(to: &mut Mat6, a: &Six, b: &Six) {
    for r in 0..6 {
        (0..6).for_each(|s| to[r][s] += a[r] * b[s]);
    }
}
