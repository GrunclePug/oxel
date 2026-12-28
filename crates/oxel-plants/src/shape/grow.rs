//! How a tree grows its limbs. One rule for all species (after Weber and Penn 1995): a
//! bough leaves its parent at an angle, winds, is drawn up by light and down by its weight,
//! and carries boughs of the next order until only twigs are left. A [`Habit`] holds the
//! numbers of a species, taken from the tree that is asked for, so nothing is stretched
//! afterwards. Thickness follows the pipe model (Shinozaki 1964): the wood of a limb
//! carries that of all twigs beyond it.
use super::stand::{Stand, hash, smooth};
use crate::{
    math::{DQuat, DVec3, Draw, PI, dvec3},
    species::Tree,
};

const UP: DVec3 = DVec3::Y;
/// Golden angle.
const TURN: f64 = 2.399_963;
/// Wood of `n` twigs side by side is as thick as `n` to this power (Leonardo's rule has 0.5).
const PIPE: f64 = 0.45;
/// No drawn wood is thinner, m.
const THIN: f64 = 0.0025;

/// A piece of wood that winds, thinner towards its end.
#[derive(Clone, Debug)]
pub struct Bough {
    /// The one it grows from. The first is the stem, its own parent.
    pub parent: usize,
    /// 0 for the stem, 1 for a limb on it, 2 for a branch on that.
    pub order: u8,
    /// The limb of order 1 that carries it, 0 for the stem.
    pub carrier: usize,
    pub knots: Vec<DVec3>,
    pub radii: Vec<f64>,
    /// Died in the shade of the crown.
    pub dead: bool,
}
/// A twig with its leaves.
#[derive(Clone, Copy, Debug)]
pub struct Sprig {
    pub bough: usize,
    /// Its foot, on the middle of the wood.
    pub foot: DVec3,
    pub out: DVec3,
    /// Where its broad side looks.
    pub face: DVec3,
    pub long: f64,
    /// Share of its length by which its tip hangs down.
    pub sags: f64,
}
/// All that a tree grew, boughs after their parents.
#[derive(Clone, Debug, Default)]
pub struct Growth {
    pub boughs: Vec<Bough>,
    pub sprigs: Vec<Sprig>,
}

/// How the boughs of one order grow.
#[derive(Clone, Copy)]
struct Order {
    /// Metres from one to the next along the parent, and the share of the parent near its
    /// foot that has none.
    every: f64,
    bare: f64,
    /// Angle to the parent, rad.
    angle: f64,
    /// Length over what is left of the parent beyond it.
    long: f64,
    /// Pull of light and weight on the way of its tip: up is positive, near its foot and
    /// near its end.
    pull: [f64; 2],
    /// How far each piece turns out of the way of the last, rad, and its length, m.
    crooked: f64,
    piece: f64,
    /// Whether they leave to the sides only, as on a spruce bough, or all around.
    flat: bool,
}
/// The twigs that end it all.
#[derive(Clone, Copy)]
struct Twigs {
    every: f64,
    bare: f64,
    angle: f64,
    long: f64,
    /// How much they hang, 0 to 1, and how much their tips sag.
    hangs: f64,
    sags: f64,
    flat: bool,
    /// So many more at the end of a bough.
    tuft: usize,
}
struct Habit {
    /// Metres between whorls of limbs on the stem and limbs in each.
    whorls: f64,
    each: f64,
    /// Share of the way to the next whorl by which limbs stray from theirs.
    strays: f64,
    /// Rise of the limbs over the level, rad: at the foot of the crown, in its middle and at
    /// the top.
    lift: [f64; 3],
    limb: Order,
    /// Orders 2 and up.
    side: Vec<Order>,
    twigs: Twigs,
    /// Diameter of a limb over its length.
    stout: f64,
    /// How far the crown reaches at a depth of 0 at its top to 1 at its foot, as a share.
    reach: fn(f64, f64) -> f64,
    /// 0 for a cone to 1 for a round crown, for those that change with age.
    round: f64,
}

/// A cone whose lowest boughs lack light.
fn cone(t: f64, _: f64) -> f64 {
    (0.05 + 0.95 * t.powf(0.70)) * (1. - 0.2 * smooth(0.82, 1., t))
}
/// From the cone of a young pine to the dome of an old one.
fn dome(t: f64, round: f64) -> f64 {
    let old = if t < 0.5 {
        (1. - (1. - t / 0.5).powi(2)).sqrt()
    } else {
        1. - 0.55 * ((t - 0.5) / 0.5).powf(1.4)
    };
    let young = 0.04 + 0.96 * t.powf(0.8);
    young + (old - young) * round
}
/// Widest below its middle, with a loose top.
fn flame(t: f64, _: f64) -> f64 {
    if t < 0.62 {
        0.06 + 0.94 * (0.5 * PI * t / 0.62).sin().powf(0.85)
    } else {
        1. - 0.45 * ((t - 0.62) / 0.38).powi(2)
    }
}
fn ball(t: f64, _: f64) -> f64 {
    if t < 0.55 {
        (1. - (1. - t / 0.55).powf(2.2)).max(0.).sqrt()
    } else {
        1. - 0.35 * ((t - 0.55) / 0.45).powi(2)
    }
}

fn habit(tree: &Tree, laden: f64) -> Habit {
    let h = tree.grew();
    let grown = smooth(2., 9., h);
    // Twigs of a seedling are as short as it is itself.
    let small = (0.16 * h + 0.1).min(1.);
    let open = tree.open;
    match tree.kind.shape {
        // Whorls each year, the upper rising, the lower hanging with tips that turn up, and
        // short shoots that hang from them like a comb (Colin and Houllier 1991).
        "spruce" => Habit {
            whorls: (0.13 + 0.017 * h).min(0.5),
            each: 5.2,
            // Weaker limbs grow between the whorls and fill the crown.
            strays: 0.32,
            lift: [
                -0.30 - 0.22 * grown * open - 0.30 * laden,
                0.02 - 0.30 * laden,
                0.85 - 0.25 * laden,
            ],
            limb: Order {
                every: 0.,
                bare: 0.,
                angle: 0.,
                long: 1.,
                pull: [-0.45 * grown - 0.25 * laden, 0.85],
                crooked: 0.05,
                piece: 0.38,
                flat: true,
            },
            side: vec![Order {
                every: 0.34,
                bare: 0.22,
                angle: 0.95,
                long: 0.5,
                pull: [-0.75 * grown, 0.2],
                crooked: 0.06,
                piece: 0.35,
                flat: true,
            }],
            twigs: Twigs {
                every: 0.088 * (0.4 + 0.6 * small),
                bare: 0.12 + 0.12 * grown,
                angle: 0.85,
                long: 0.84 * small,
                hangs: 0.42 * grown,
                sags: 0.16,
                flat: true,
                tuft: 1,
            },
            stout: 0.015,
            reach: cone,
            round: 0.,
        },
        // Cones with whorls while young, later a flat dome of few thick, crooked limbs that
        // carry their needles at their ends (Mäkinen and Colin 1998 for the angles).
        "pine" => {
            let old = smooth(8., 17., h);
            let by = |young: f64, late: f64| young + (late - young) * old;
            Habit {
                whorls: by((0.16 + 0.03 * h).min(0.45), 0.55),
                each: by(5., 3.2),
                strays: by(0.1, 0.3),
                lift: [
                    by(0.30, 0.02) - 0.2 * laden,
                    by(0.62, 0.38) - 0.2 * laden,
                    by(1.0, 1.05),
                ],
                limb: Order {
                    every: 0.,
                    bare: 0.,
                    angle: 0.,
                    long: 1.,
                    pull: [by(0.1, -0.25), by(0.75, 0.9)],
                    crooked: by(0.07, 0.34),
                    piece: by(0.35, 0.42),
                    flat: false,
                },
                side: vec![
                    Order {
                        every: by(0.42, 0.40),
                        bare: by(0.3, 0.38),
                        angle: 0.85,
                        long: by(0.5, 0.62),
                        pull: [0.15, 0.8],
                        crooked: by(0.08, 0.30),
                        piece: 0.32,
                        flat: true,
                    },
                    Order {
                        every: 0.34,
                        bare: 0.35,
                        angle: 0.8,
                        long: 0.6,
                        pull: [0.3, 0.8],
                        crooked: 0.22,
                        piece: 0.28,
                        flat: false,
                    },
                ],
                twigs: Twigs {
                    every: 0.10 * (0.5 + 0.5 * small),
                    bare: by(0.25, 0.5),
                    angle: 0.8,
                    long: 0.70 * small,
                    hangs: -0.25,
                    sags: 0.05,
                    flat: false,
                    tuft: 5,
                },
                stout: by(0.016, 0.026),
                reach: dome,
                round: old,
            }
        }
        // Thin limbs that rise steeply, and long twigs that hang from their outer halves.
        "birch" => {
            let weeps = smooth(6., 16., h);
            Habit {
                whorls: (0.10 + 0.012 * h).min(0.36),
                each: 1.15,
                strays: 0.4,
                lift: [0.62, 0.86, 1.18],
                limb: Order {
                    every: 0.,
                    bare: 0.,
                    angle: 0.,
                    long: 1.,
                    pull: [0.25, -0.9 * weeps - 0.1],
                    crooked: 0.10,
                    piece: 0.45,
                    flat: false,
                },
                side: vec![
                    Order {
                        every: 0.29,
                        bare: 0.26,
                        angle: 0.75,
                        long: 0.55,
                        pull: [0.1, -1.5 * weeps - 0.15],
                        crooked: 0.10,
                        piece: 0.32,
                        flat: false,
                    },
                    Order {
                        every: 0.34,
                        bare: 0.3,
                        angle: 0.8,
                        long: 0.75,
                        pull: [-0.6 * weeps, -2.6 * weeps],
                        crooked: 0.08,
                        piece: 0.26,
                        flat: false,
                    },
                ],
                twigs: Twigs {
                    every: 0.115 * (0.45 + 0.55 * small),
                    bare: 0.22,
                    angle: 0.6,
                    long: 0.80 * small,
                    hangs: 0.62 * weeps + 0.05,
                    sags: 0.12,
                    flat: false,
                    tuft: 2,
                },
                stout: 0.014,
                reach: flame,
                round: 0.,
            }
        }
        // Few heavy limbs that turn a corner wherever one leaves them, again and again.
        "oak" => {
            let old = smooth(3., 14., h);
            Habit {
                whorls: 0.12 + 0.024 * h,
                each: 1.35,
                strays: 0.4,
                lift: [0.18, 0.52, 1.15],
                limb: Order {
                    every: 0.,
                    bare: 0.,
                    angle: 0.,
                    long: 1.,
                    pull: [0.1, 0.35],
                    crooked: 0.12 + 0.24 * old,
                    piece: 0.35 + 0.35 * old,
                    flat: false,
                },
                side: vec![
                    Order {
                        every: 0.36 + 0.16 * old,
                        bare: 0.28,
                        angle: 0.85,
                        long: 0.66,
                        pull: [0.15, 0.45],
                        crooked: 0.12 + 0.24 * old,
                        piece: 0.45,
                        flat: false,
                    },
                    Order {
                        every: 0.40,
                        bare: 0.28,
                        angle: 0.85,
                        long: 0.66,
                        pull: [0.15, 0.45],
                        crooked: 0.30,
                        piece: 0.36,
                        flat: false,
                    },
                    Order {
                        every: 0.42,
                        bare: 0.3,
                        angle: 0.8,
                        long: 0.7,
                        pull: [0.2, 0.4],
                        crooked: 0.28,
                        piece: 0.30,
                        flat: false,
                    },
                ],
                twigs: Twigs {
                    every: 0.117 * (0.5 + 0.5 * small),
                    bare: 0.32,
                    angle: 0.85,
                    long: 0.66 * small,
                    hangs: 0.05,
                    sags: 0.10,
                    flat: false,
                    tuft: 4,
                },
                stout: 0.030,
                reach: ball,
                round: 1.,
            }
        }
        // Canes that arch outwards. They leave the ground, not a stem.
        _ => Habit {
            whorls: 1.,
            each: 1.,
            strays: 0.,
            lift: [1.05, 1.2, 1.45],
            limb: Order {
                every: 0.,
                bare: 0.,
                angle: 0.,
                long: 1.,
                pull: [-0.05, -0.75],
                crooked: 0.08,
                piece: 0.45,
                flat: false,
            },
            side: vec![
                Order {
                    every: 0.22,
                    bare: 0.30,
                    angle: 0.75,
                    long: 0.42,
                    pull: [0.1, -0.25],
                    crooked: 0.14,
                    piece: 0.32,
                    flat: true,
                },
                Order {
                    every: 0.28,
                    bare: 0.35,
                    angle: 0.8,
                    long: 0.6,
                    pull: [0., -0.2],
                    crooked: 0.12,
                    piece: 0.28,
                    flat: true,
                },
            ],
            twigs: Twigs {
                every: 0.125,
                bare: 0.2,
                angle: 0.8,
                long: 0.60 * (0.6 + 0.4 * small),
                hangs: 0.18,
                sags: 0.12,
                flat: true,
                tuft: 1,
            },
            stout: 0.012,
            reach: ball,
            round: 1.,
        },
    }
}

/// An even number from -1 to 1.
fn sway(draw: &mut Draw) -> f64 {
    2. * draw.next() - 1.
}
fn about(way: DVec3, by: f64) -> DVec3 {
    let mut level = way.cross(UP);
    if level.length_squared() < 1e-4 {
        level = DVec3::X;
    }
    DQuat::from_axis_angle(way, by) * level.normalize()
}

struct Growing<'a> {
    stand: &'a Stand,
    habit: Habit,
    all: Growth,
    /// Height of the crown's foot and its length, m, as it was when the tree was whole.
    base: f64,
    long: f64,
    /// The bough that is its second leader.
    second: Option<usize>,
}
impl Growing<'_> {
    /// The middle of the stem, or of the second one.
    fn axis(&self, on: usize, y: f64) -> DVec3 {
        DVec3::from_array(if Some(on) == self.second {
            self.stand.second(y)
        } else {
            self.stand.stem(y)
        })
    }
    /// How far wood reaches from the stem at a height, a little less than the crown.
    fn reach(&self, y: f64) -> f64 {
        let depth = (self.base + self.long - y) / self.long;
        if depth <= 0. {
            return 0.;
        }
        let full = self.stand.radius * (self.habit.reach)(depth.min(1.), self.habit.round);
        // Twigs that hang do not reach farther out than their bough.
        let twig = self.habit.twigs.long * 0.8 * (1. - 0.6 * self.habit.twigs.hangs.max(0.));
        // Boughs may hang a little below the foot of the crown.
        let below = (1. - (depth - 1.).max(0.) * 4.).max(0.);
        (full - twig).max(0.3 * full) * below
    }
    /// How far it is on a straight way until that ends, m.
    fn room(&self, from: DVec3, way: DVec3) -> f64 {
        let from_axis = |on: usize, p: DVec3| {
            let axis = self.axis(on, p.y);
            (p.x - axis.x).hypot(p.z - axis.z)
        };
        let out = |p: DVec3| {
            let near = self
                .second
                .map_or(f64::INFINITY, |second| from_axis(second, p));
            near.min(from_axis(0, p)) - self.reach(p.y)
        };
        let mut far = 0.;
        while far < 2.5 * self.long && out(from + (far + 0.1) * way) < 0. {
            far += 0.1;
        }
        far
    }
    /// How far a place is from the nearer stem, over the radius of the crown.
    fn out(&self, p: DVec3) -> f64 {
        let [x, z] = self.stand.aside(p.to_array());
        x.hypot(z) / self.stand.radius
    }
    /// The knots of a bough. It ends where its way leads out of the crown.
    fn run(
        &self,
        draw: &mut Draw,
        from: DVec3,
        way: DVec3,
        long: f64,
        order: &Order,
    ) -> Vec<DVec3> {
        let pieces = (long / order.piece).round().clamp(2., 14.) as usize;
        let step = long / pieces as f64;
        let (mut at, mut way) = (from, way);
        let mut knots = vec![at];
        for i in 0..pieces {
            let s = (i as f64 + 0.5) / pieces as f64;
            let pull = order.pull[0] + (order.pull[1] - order.pull[0]) * s;
            let turn = dvec3(sway(draw), sway(draw), sway(draw)) * order.crooked;
            // The pull acts over the whole length, however many pieces that has.
            let level = (1. - way.y * way.y).max(0.).sqrt();
            way = (way + turn + UP * pull * (0.35 + level) / pieces as f64).normalize();
            at += step * way;
            knots.push(at);
            if self.out(at) > 0.9 {
                break;
            }
        }
        knots
    }
    /// Shortens twigs whose tips would reach out of the crown.
    fn trim(&mut self) {
        let mut sprigs = std::mem::take(&mut self.all.sprigs);
        for s in &mut sprigs {
            let over = self.out(s.foot + s.long * s.out);
            if over > 1.05 {
                let from = self.out(s.foot);
                let left = (1.05 - from) / (over - from).max(1e-6);
                s.long *= left.clamp(0.4, 1.);
            }
        }
        self.all.sprigs = sprigs;
    }
    fn add(&mut self, bough: Bough) -> usize {
        self.all.boughs.push(bough);
        self.all.boughs.len() - 1
    }
    fn seed(&self) -> Draw {
        Draw(hash(self.stand.seed ^ 0x6b43, self.all.boughs.len() as u32))
    }
    /// What grows on a bough: branches of the next order or twigs.
    fn dress(&mut self, on: usize, level: usize) {
        let mut draw = self.seed();
        let Bough {
            knots,
            order,
            carrier,
            ..
        } = self.all.boughs[on].clone();
        let long: f64 = knots.windows(2).map(|w| w[0].distance(w[1])).sum();
        let at = |s: f64| {
            let k = s.clamp(0., 1.) * (knots.len() - 1) as f64;
            let i = (k as usize).min(knots.len() - 2);
            let way = knots[i + 1] - knots[i];
            (knots[i] + (k - i as f64) * way, way.normalize_or(UP))
        };
        let first = 2. * PI * draw.next();
        let side = self.habit.side.get(level).copied();
        let twigs = self.habit.twigs;
        // Too short for branches: twigs come at once.
        let side = side.filter(|o| long * o.long * (1. - o.bare) > 1.1 * twigs.long);
        let mut from = twigs.bare;
        if let Some(o) = side {
            let count = (long * (1. - o.bare) / o.every).round() as usize;
            for i in 0..count {
                let s = o.bare + (1. - o.bare) * (i as f64 + 0.7 * draw.next()) / count as f64;
                let (foot, way) = at(s);
                let turn = if o.flat {
                    PI * (i % 2) as f64 + 0.45 * sway(&mut draw)
                } else {
                    first + TURN * i as f64 + 0.5 * sway(&mut draw)
                };
                let angle = o.angle * (0.8 + 0.4 * draw.next());
                let out = angle.cos() * way + angle.sin() * about(way, turn);
                let left = (o.long * long * (1.06 - s)).min(self.room(foot, out));
                let left = left * (0.72 + 0.4 * draw.next());
                if left < 0.45 * twigs.long {
                    continue;
                }
                let knots = self.run(&mut draw, foot, out, left, &o);
                let next = self.add(Bough {
                    parent: on,
                    order: order + 1,
                    carrier,
                    radii: vec![],
                    knots,
                    dead: false,
                });
                self.dress(next, level + 1);
            }
            from = 0.72;
        }
        // Twigs along the rest of it, and some at its end.
        let along = long * (1. - from);
        let count = (along / twigs.every).round() as usize;
        for i in 0..count + twigs.tuft {
            let last = i >= count;
            let s = if last {
                1.
            } else {
                from + (1. - from) * (i as f64 + draw.next()) / count as f64
            };
            let (foot, way) = at(s);
            let turn = if twigs.flat && !last {
                PI * (i % 2) as f64 + 0.5 * sway(&mut draw)
            } else {
                first + TURN * i as f64
            };
            let angle = match (last, i - count.min(i)) {
                (true, 0) => 0.12,
                (true, _) => 0.75 * twigs.angle,
                _ => twigs.angle * (0.75 + 0.5 * draw.next()),
            };
            let mut out = angle.cos() * way + angle.sin() * about(way, turn);
            out -= UP * twigs.hangs * (1. + 0.4 * sway(&mut draw)) * if last { 0.6 } else { 1.6 };
            let out = out.normalize_or(UP);
            // Those near the tip of a bough are younger and shorter.
            let young = if twigs.flat { 1.12 - 0.42 * s } else { 1. };
            let [x, _, z] = self.stand.stem(foot.y);
            let away = dvec3(foot.x - x, 0., foot.z - z).normalize_or(DVec3::X);
            let tilt = dvec3(sway(&mut draw), 0.6 * sway(&mut draw), sway(&mut draw));
            let face = UP * (1. - out.y.abs()) + 1.2 * away * out.y.abs() + 0.45 * tilt;
            self.all.sprigs.push(Sprig {
                bough: on,
                foot,
                out,
                face,
                long: twigs.long * young * (0.78 + 0.44 * draw.next()),
                sags: twigs.sags,
            });
        }
    }
    fn limb(&mut self, on: usize, y: f64, around: f64, draw: &mut Draw) {
        let foot = self.axis(on, y);
        // 0 at the foot of the crown, 1 at its top.
        let up = ((y - self.base) / self.long).clamp(0., 1.);
        let [low, middle, high] = self.habit.lift;
        let lift = if up < 0.5 {
            low + (middle - low) * 2. * up
        } else {
            middle + (high - middle) * (2. * up - 1.)
        };
        let lift = lift + 0.16 * sway(draw);
        let way = dvec3(
            lift.cos() * around.cos(),
            lift.sin(),
            lift.cos() * around.sin(),
        );
        let order = self.habit.limb;
        let room = self.room(foot, way);
        // Weight bends the way, so the room at its end is another. No crown is even.
        let long = room.max(0.6 * self.reach(y)) * (0.74 + 0.34 * draw.next());
        // Near the top this year's shoots are only as long as twigs.
        let twigs = self.habit.twigs;
        if long < 0.6 * twigs.long {
            // In a fan, as the side shoots of a short bough spread.
            for (off, share) in [(0., 1.), (0.6, 0.75), (-0.6, 0.75)] {
                let y = foot.y - 0.25 * self.habit.whorls * draw.next();
                self.all.sprigs.push(Sprig {
                    bough: on,
                    foot: self.axis(on, y),
                    out: DQuat::from_rotation_y(off + 0.2 * sway(draw)) * way,
                    face: UP + 0.5 * dvec3(sway(draw), 0., sway(draw)),
                    long: share * (long + 0.6 * twigs.long).min(twigs.long),
                    sags: 0.3 * twigs.sags,
                });
            }
            return;
        }
        let knots = self.run(draw, foot, way, long, &order);
        let next = self.all.boughs.len();
        self.add(Bough {
            parent: on,
            order: 1,
            carrier: next,
            radii: vec![],
            knots,
            dead: false,
        });
        self.dress(next, 0);
    }
    /// The second leader, which carries limbs as the first one does.
    fn fork(&mut self) {
        const PIECES: u32 = 12;
        let Some([from, to]) = self.stand.forks() else {
            return;
        };
        let at = |k| from + (to - from) * f64::from(k) / f64::from(PIECES);
        let knots = (0..=PIECES).map(|k| DVec3::from_array(self.stand.second(at(k))));
        let knots = knots.collect();
        self.second = Some(self.add(Bough {
            parent: 0,
            order: 0,
            carrier: 0,
            knots,
            radii: vec![],
            dead: false,
        }));
    }
    /// Limbs along the stem, in whorls or one by one.
    fn crown(&mut self) {
        let mut draw = Draw(hash(self.stand.seed, 77));
        let top = self.base + self.long;
        let mut y = top - 0.5 * self.habit.whorls;
        let mut around = 2. * PI * draw.next();
        let mut owed = 0.;
        while y > self.base {
            // Fewer and shorter years near the top of an old tree.
            owed += self.habit.each * (0.75 + 0.5 * draw.next());
            let each = owed.floor();
            owed -= each;
            for i in 0..each as usize {
                let share = 2. * PI * i as f64 / each;
                let off = 0.35 * sway(&mut draw);
                let near = self.habit.strays * self.habit.whorls * sway(&mut draw);
                let y = (y + near).clamp(self.base, top);
                // Two leaders share the light between them.
                let second = self.second.zip(self.stand.forks());
                let on = match second {
                    Some((second, [from, to])) if (from..to).contains(&y) && draw.next() < 0.5 => {
                        second
                    }
                    _ => 0,
                };
                self.limb(on, y, around + share + off, &mut draw);
            }
            around += TURN;
            // The last years were short ones.
            let deep = smooth(0., 0.35, (top - y) / self.long);
            y -= self.habit.whorls * (0.65 + 0.35 * deep) * (0.75 + 0.5 * draw.next());
        }
    }
    /// Branches that died below the crown of a tree in a stand, and the stubs of others.
    fn skirt(&mut self) {
        let tree = &self.stand.tree;
        let mut draw = Draw(hash(self.stand.seed, 78));
        // Years for which they stay: spruce sheds late, oak and birch soon.
        let (each, keeps, long) = match tree.kind.shape {
            "spruce" => (3.4, 0.75, 0.62),
            "pine" => (1.8, 0.75, 0.34),
            "oak" => (0.5, 0.35, 0.30),
            "birch" => (0.5, 0.30, 0.25),
            _ => return,
        };
        let step = self.habit.whorls.max(0.3);
        let mut y = self.base - 0.3 * step;
        let mut around = 2. * PI * draw.next();
        while y > 1.1_f64.min(0.3 * self.base) {
            // How far below the crown, 0 to 1.
            let deep = (self.base - y) / self.base;
            let left = 1. - smooth(keeps * 0.35, keeps * 1.25, deep);
            let count = (each * left * (0.5 + draw.next()) + 0.3).floor() as usize;
            for i in 0..count {
                let around = around + 2. * PI * i as f64 / count as f64 + 0.6 * sway(&mut draw);
                let lift = -0.22 + 0.3 * sway(&mut draw);
                let way = dvec3(
                    lift.cos() * around.cos(),
                    lift.sin(),
                    lift.cos() * around.sin(),
                );
                let whole = long * self.stand.radius * (1. - 0.55 * deep);
                // Most have broken somewhere.
                let is = whole * draw.next().powf(0.7) + 0.05;
                let foot = DVec3::from_array(self.stand.stem(y + 0.1 * sway(&mut draw)));
                let on = stem_at(self.stand, foot.y);
                let order = Order {
                    pull: [-0.35, 0.1],
                    crooked: 0.13,
                    piece: 0.3,
                    ..self.habit.limb
                };
                let knots = self.run(&mut draw, foot, way, is + on, &order);
                let thick = 0.5 * self.habit.stout * whole.max(0.4) * (0.7 + 0.5 * draw.next());
                let pieces = knots.len() - 1;
                let radii = (0..=pieces)
                    .map(|k| (thick * (1. - 0.6 * k as f64 / pieces as f64)).max(THIN))
                    .collect();
                let carrier = self.all.boughs.len();
                self.add(Bough {
                    parent: 0,
                    order: 1,
                    carrier,
                    knots,
                    radii,
                    dead: true,
                });
            }
            around += TURN;
            y -= step * (0.8 + 0.4 * draw.next());
        }
    }
    /// What is left of the limbs of a stem whose top broke off.
    fn stubs(&mut self) {
        let mut draw = Draw(hash(self.stand.seed, 82));
        let high = self.stand.tree.height;
        let count = 4 + (6. * draw.next()) as usize;
        for i in 0..count {
            // Most are near the end.
            let y = high * (0.94 - 0.55 * draw.next().powf(1.5));
            let around = TURN * i as f64 + draw.next();
            let lift = 0.15 + 0.6 * draw.next();
            let way = dvec3(
                lift.cos() * around.cos(),
                lift.sin(),
                lift.cos() * around.sin(),
            );
            let stem = stem_at(self.stand, y);
            let thick = stem * (0.18 + 0.3 * draw.next());
            let long = stem + thick * (3. + 16. * draw.next().powi(2));
            let foot = DVec3::from_array(self.stand.stem(y));
            let knots = (0..=3).map(|k| {
                let t = f64::from(k) / 3.;
                foot + long * t * (way + 0.25 * t * UP)
            });
            let carrier = self.all.boughs.len();
            self.add(Bough {
                parent: 0,
                order: 1,
                carrier,
                knots: knots.collect(),
                radii: [1., 0.85, 0.75, 0.6].map(|r| r * thick).to_vec(),
                dead: true,
            });
        }
    }
    /// Canes from one stool. The first one is the stem.
    fn stool(&mut self) {
        let mut draw = Draw(hash(self.stand.seed, 79));
        let h = self.stand.tree.height;
        self.dress(0, 0);
        for i in 1..self.stand.canes {
            let around = TURN * i as f64 + 0.5 * sway(&mut draw);
            let out = ((i as f64 + 0.5) / self.stand.canes as f64).sqrt();
            let ring = (0.05 + 0.9 * self.stand.tree.dbh) * out;
            let foot = dvec3(ring * around.cos(), 0., ring * around.sin());
            // The outer ones lean the farthest.
            let lift = 1.42 - 0.50 * out + 0.12 * sway(&mut draw);
            let way = dvec3(
                lift.cos() * around.cos(),
                lift.sin(),
                lift.cos() * around.sin(),
            );
            let long = h * (1.06 - 0.3 * out) * (0.62 + 0.42 * draw.next());
            // It arches, so it goes farther out than its first way says.
            let long = long.min(0.95 * self.stand.radius / (1.2 * lift.cos()).max(0.1));
            let order = Order {
                pull: [-0.05, -0.55 - 0.7 * out],
                ..self.habit.limb
            };
            let knots = self.run(&mut draw, foot, way, long, &order);
            let next = self.all.boughs.len();
            self.add(Bough {
                parent: 0,
                order: 1,
                carrier: next,
                radii: vec![],
                knots,
                dead: false,
            });
            self.dress(next, 0);
        }
    }
    /// Fronds of a palm from its bud, the youngest first and upright.
    fn fronds(&mut self) {
        let mut draw = Draw(hash(self.stand.seed, 80));
        let bud = DVec3::from_array(self.stand.stem(self.stand.top()));
        let fronds = self.stand.tree.fronds();
        let count = fronds.count;
        let collar = (0.28 * bud.y).min(0.55);
        let dry = (bud.y - 5.).clamp(0., 3.) as usize;
        for i in 0..count {
            let age = (i as f64 + 0.5) / count as f64;
            let around = TURN * i as f64 + 0.25 * sway(&mut draw);
            let level = dvec3(around.cos(), 0., around.sin());
            let foot = bud + 0.10 * level - collar * age * UP;
            let tip = 1.48 - 2.05 * age.powf(1.2) + 0.09 * sway(&mut draw);
            let face = UP + 0.35 * dvec3(sway(&mut draw), 0., sway(&mut draw));
            let long = fronds.length * (0.86 + 0.16 * draw.next()) * (0.8 + 1.5 * age).min(1.);
            // The lowest fronds of a rosette arch down to the ground. Older
            // palms have room for yellow and finally hanging, dry fronds.
            let low = 0.73 - 1.10 * (foot.y / long).min(1.1);
            let lift = if i + dry >= count {
                -1.15
            } else {
                tip.max(low + 0.12 * draw.next()).min(1.54)
            };
            self.all.sprigs.push(Sprig {
                bough: 0,
                foot,
                out: lift.cos() * level + lift.sin() * UP,
                face,
                long,
                sags: 0.5,
            });
        }
    }

    /// Thickness by the twigs that hang beyond, so that limbs of this species are as stout
    /// as they are and none is thicker than the stem that bears it.
    fn thicken(&mut self) {
        let boughs = &mut self.all.boughs;
        // Twigs of each bough by the share of its length at which they leave.
        let mut loads: Vec<Vec<(f64, f64)>> = vec![vec![]; boughs.len()];
        let share = |b: &Bough, p: DVec3| {
            let near = |k: &usize| b.knots[*k].distance_squared(p);
            let ends = 0..b.knots.len();
            let k = ends.min_by(|a, b| near(a).total_cmp(&near(b))).unwrap_or(0);
            k as f64
        };
        for s in &self.all.sprigs {
            let at = share(&boughs[s.bough], s.foot);
            loads[s.bough].push((at, s.long));
        }
        for i in (1..boughs.len()).rev() {
            if boughs[i].dead {
                continue;
            }
            let all: f64 = loads[i].iter().map(|l| l.1).sum();
            let up = boughs[i].parent;
            let at = share(&boughs[up], boughs[i].knots[0]);
            loads[up].push((at, all));
        }
        let length = |b: &Bough| -> f64 { b.knots.windows(2).map(|w| w[0].distance(w[1])).sum() };
        let pipe = |load: f64| load.max(0.05).powf(PIPE);
        let shrub = self.stand.shrub();
        // Canes come out of the ground, the branches of the first one do not.
        let cane = |b: &Bough| b.order == 1 && b.knots[0].y < 0.01;
        let (mut long, mut wood) = (0., 0.);
        for (b, l) in boughs.iter().zip(&loads).skip(1) {
            if b.order == 1 && !b.dead && (!shrub || cane(b)) {
                long += length(b);
                wood += pipe(l.iter().map(|l| l.1).sum());
            }
        }
        let unit = 0.5 * self.habit.stout * long / f64::max(wood, 1e-6);
        for i in 0..boughs.len() {
            if i > 0 && boughs[i].dead {
                continue;
            }
            if Some(i) == self.second {
                let thick = |p: &DVec3| self.stand.second_radius(p.y);
                boughs[i].radii = boughs[i].knots.iter().map(thick).collect();
                continue;
            }
            let b = &boughs[i];
            if i == 0 || (shrub && cane(b)) {
                // Stems as thick as the tree says.
                let high = b.knots[b.knots.len() - 1].y.max(0.1);
                let own = if i == 0 {
                    1.
                } else {
                    0.7 + 0.5 * (high / self.stand.tree.height)
                };
                let count = (b.knots.len() - 1) as f64;
                let stem = |k: usize| {
                    let along = k as f64 / count * self.stand.top();
                    own * stem_at(self.stand, along)
                };
                boughs[i].radii = (0..b.knots.len()).map(stem).collect();
                continue;
            }
            let up = &boughs[b.parent];
            let at = share(up, b.knots[0]) as usize;
            let most = if b.parent == 0 {
                0.62 * stem_at(self.stand, b.knots[0].y)
            } else {
                0.85 * up.radii[at]
            };
            let beyond = |k: usize| -> f64 {
                let far = loads[i].iter().filter(|l| l.0 >= k as f64);
                far.map(|l| l.1).sum()
            };
            let count = b.knots.len();
            let foot = unit * pipe(beyond(0));
            let less = (most / foot).min(1.);
            boughs[i].radii = (0..count)
                .map(|k| {
                    // Wood goes on tapering where nothing leaves it.
                    let taper = 1. - 0.45 * k as f64 / (count - 1) as f64;
                    (less * taper * unit * pipe(beyond(k))).max(THIN)
                })
                .collect();
        }
    }
    /// What time takes from a dead tree: twigs, then thin limbs, then the ends of thick ones.
    fn rot(&mut self) {
        let tree = &self.stand.tree;
        let (seed, years) = (self.stand.seed, tree.dead);
        let dice = |i: usize, k: u32| super::stand::dice(seed ^ 0x7a11, 4 * i as u32 + k);
        let thick = 0.10 * tree.dbh;
        let mut gone = vec![false; self.all.boughs.len()];
        for i in 1..self.all.boughs.len() {
            let b = &self.all.boughs[i];
            let stout = (b.radii[0] / thick).min(1.);
            let lasts = 5. + 22. * stout + if b.order > 1 { 0. } else { 6. };
            gone[i] = gone[b.parent] || dice(i, 0) > 0.5f64.powf((years / lasts).powf(1.4));
            // Broken off somewhere.
            let left = 1. - smooth(3., 16., years) * dice(i, 1);
            let b = &mut self.all.boughs[i];
            let keep = ((b.knots.len() as f64 * left).ceil() as usize).max(2);
            b.knots.truncate(keep);
            b.radii.truncate(keep);
        }
        let ends: Vec<_> = self
            .all
            .boughs
            .iter()
            .map(|b| b.knots[b.knots.len() - 1])
            .collect();
        // The branches on a piece that broke off went with it.
        for i in 1..gone.len() {
            let b = &self.all.boughs[i];
            let on = &self.all.boughs[b.parent];
            let from = on.knots[0].distance(b.knots[0]);
            gone[i] |=
                gone[b.parent] || b.parent > 0 && from > on.knots[0].distance(ends[b.parent]);
        }
        let holds = 0.8 * 0.5f64.powf(years / 3.);
        let boughs = &self.all.boughs;
        let mut i = 0;
        self.all.sprigs.retain(|s| {
            i += 1;
            let b = &boughs[s.bough];
            let far = b.knots[0].distance(s.foot) <= b.knots[0].distance(ends[s.bough]) + 0.01;
            !gone[s.bough] && far && dice(i, 2) < holds
        });
        self.keep(|i, _| !gone[i]);
    }
    /// Drops boughs and what they carry.
    fn keep(&mut self, stays: impl Fn(usize, &Bough) -> bool) {
        let mut now = vec![usize::MAX; self.all.boughs.len()];
        let mut left: Vec<Bough> = vec![];
        for (i, mut b) in std::mem::take(&mut self.all.boughs).into_iter().enumerate() {
            let held = i == 0 || now[b.parent] != usize::MAX;
            if held && (i == 0 || stays(i, &b)) {
                now[i] = left.len();
                b.parent = now[b.parent];
                b.carrier = now[b.carrier];
                left.push(b);
            }
        }
        self.all.boughs = left;
        self.all.sprigs.retain_mut(|s| {
            s.bough = now[s.bough];
            s.bough != usize::MAX
        });
    }
}
fn stem_at(stand: &Stand, y: f64) -> f64 {
    super::stand::stem_radius(stand, y)
}

/// All wood and twigs of a tree. `laden` is how much snow weighs its boughs down, 0 to 1.
pub fn grow(stand: &Stand, laden: f64) -> Growth {
    let tree = &stand.tree;
    let (base, top) = (tree.crown_base(), tree.grew());
    let shrub = stand.shrub();
    // The stem as the drawn one has it.
    let knots = (0..=12).map(|k| DVec3::from_array(stand.stem(top * f64::from(k) / 12.)));
    let stem = Bough {
        parent: 0,
        order: 0,
        carrier: 0,
        knots: knots.collect(),
        radii: vec![],
        dead: false,
    };
    let mut growing = Growing {
        stand,
        habit: habit(tree, laden),
        all: Growth {
            boughs: vec![stem],
            sprigs: vec![],
        },
        base: if shrub { 0. } else { base },
        long: if shrub { top } else { top - base },
        second: None,
    };
    match tree.kind.shape {
        "palm" => growing.fronds(),
        _ if shrub => growing.stool(),
        _ => {
            growing.fork();
            growing.crown();
            // The leader ends in twigs too.
            growing.leader();
            growing.skirt();
            if tree.is_broken() {
                growing.stubs();
            }
        }
    }
    if tree.kind.palm == 0. {
        growing.trim();
    }
    growing.thicken();
    if tree.dead > 0. {
        growing.rot();
    }
    if tree.is_broken() {
        let below = |b: &Bough| b.knots[0].y < tree.height - 0.05;
        growing.keep(|_, b| below(b));
        growing
            .all
            .sprigs
            .retain(|s| s.bough > 0 || s.foot.y < tree.height);
    }
    growing.all
}
impl Growing<'_> {
    fn leader(&mut self) {
        let mut draw = Draw(hash(self.stand.seed, 81));
        let twigs = self.habit.twigs;
        let second = self.second.zip(self.stand.forks());
        let ends = [
            Some((0, self.base + self.long)),
            second.map(|(on, y)| (on, y[1])),
        ];
        for (i, (on, top)) in (0..5).flat_map(|i| ends.into_iter().flatten().map(move |e| (i, e))) {
            let down = twigs.long * (0.6 + 0.3 * i as f64);
            let foot = self.axis(on, top - down);
            let around = TURN * i as f64 + draw.next();
            let level = dvec3(around.cos(), 0., around.sin());
            let out = (UP + if i == 0 { 0.05 } else { 0.8 } * level).normalize();
            self.all.sprigs.push(Sprig {
                bough: on,
                foot,
                out,
                face: level + 0.2 * UP,
                long: twigs.long * 0.8,
                sags: 0.,
            });
        }
    }
}
