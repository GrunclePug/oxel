//! What comes out of the ground with a tree, and what stays there: the plate of roots and
//! soil, the roots that hold it to the ground until they part, and their ends in the pit.
use super::class::{Class, corners};
use oxel_ground::{Domain, Location};
use oxel_ground_render::crowd::{Coat, Copy, Joint, Level, Woods};
use oxel_plants::{
    forest::{Break, Drawn, Edge, Hinge, Root},
    math::{DQuat, DVec3, Draw, PI},
    shape::{Detail, Part, Plate, Stand, fibre, is_foot, plate, root, sawn, splinters},
    species::Species,
};

/// Light that gravel, sand, dirt and mud send back, dry, and over that when they are wet, as
/// the ground has them.
const SOILS: [[f64; 3]; 4] = [
    [0.183, 0.166, 0.144],
    [0.364, 0.238, 0.123],
    [0.157, 0.086, 0.045],
    [0.088, 0.050, 0.029],
];
const WET: [f64; 3] = [0.41, 0.37, 0.34];
/// Grass, dry grass, moss and litter.
const TURFS: [[f64; 3]; 4] = [
    [0.060, 0.088, 0.027],
    [0.215, 0.165, 0.085],
    [0.050, 0.066, 0.018],
    [0.095, 0.060, 0.034],
];
fn mixed(of: [[f64; 3]; 4], by: [f64; 4]) -> [f64; 3] {
    std::array::from_fn(|k| (0..4).map(|j| of[j][k] * by[j]).sum())
}

/// The ground where a plate came out, as it was before.
#[derive(Clone, Copy, Debug)]
pub struct Place {
    soil: [f64; 3],
    floor: [f64; 3],
    stones: f64,
}
impl Place {
    /// Light that its soil sends back.
    pub fn soil(&self) -> [f64; 3] {
        self.soil
    }
    /// Of a plate that has just begun to rise.
    pub fn of(world: &Domain, piece: &Drawn) -> Option<Self> {
        let [radius, ..] = piece.plate?;
        // At its edge, for the middle may be gone already.
        let edge = |k: usize| {
            let (s, c) = (k as f64 * std::f64::consts::FRAC_PI_2).sin_cos();
            let at = piece.home.unwrap_or_default().to_array();
            let at = piece.origin.translated(at);
            world.sample(at.translated([1.15 * radius * c, 0., 1.15 * radius * s]))
        };
        let around: [_; 4] = std::array::from_fn(edge);
        let mean = |of: &dyn Fn(usize) -> [f64; 4]| -> [f64; 4] {
            std::array::from_fn(|j| (0..4).map(|k| 0.25 * of(k)[j]).sum())
        };
        let minerals = mean(&|k| around[k].material);
        let turf = mean(&|k| around[k].turf);
        let moist = around.iter().map(|s| 0.25 * s.moisture).sum::<f64>();
        // Below the first hand it is never quite dry.
        let wet = (0.12 + moist).clamp(0., 1.);
        let damp =
            |c: [f64; 3], wet: f64| std::array::from_fn(|k| c[k] * (1. + wet * (WET[k] - 1.)));
        let soil = damp(mixed(SOILS, minerals), wet);
        let covered = turf.iter().sum::<f64>().clamp(0., 1.);
        let bare = damp(mixed(SOILS, minerals), (1.1 * moist).min(1.));
        let turf = mixed(TURFS, turf);
        Some(Self {
            soil,
            floor: std::array::from_fn(|k| turf[k] + (1. - covered) * bare[k]),
            stones: minerals[0],
        })
    }
}

/// Which plates look alike.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Kind {
    class: Class,
    /// Steps of radius and depth, of the colours of soil and forest floor, and of stones.
    size: [i32; 2],
    colours: [[i32; 3]; 2],
    stones: i32,
}
/// How much the logarithm of a size changes from one to the next, and that of a colour.
const SIZE: f64 = 0.12;
const SHADE: f64 = 0.25;
impl Kind {
    pub fn of(piece: &Drawn, place: &Place, class: Class) -> Option<Self> {
        let [radius, depth, _] = piece.plate?;
        let step = |v: f64, by: f64| (v.max(1e-3).ln() / by).round() as i32;
        Some(Self {
            class,
            size: [radius, depth].map(|v| step(v, SIZE)),
            colours: [place.soil, place.floor].map(|c| c.map(|v| step(v, SHADE))),
            stones: (4. * place.stones).round() as i32,
        })
    }
    fn size(&self) -> [f64; 2] {
        self.size.map(|s| (f64::from(s) * SIZE).exp())
    }
    /// On any thread.
    pub fn draw(&self) -> (Vec<Level>, Vec<Coat>) {
        let [radius, depth] = self.size();
        let tree = self.class.tree();
        let [soil, floor] = self
            .colours
            .map(|c| c.map(|v| (f64::from(v) * SHADE).exp() as f32));
        let of = Plate {
            soil,
            floor,
            stones: 0.06 + 0.12 * f64::from(self.stones),
            ..Plate::new(&tree, self.class.looks(), radius, depth)
        };
        let mut coats = vec![];
        let mut level = |detail, until| {
            let (corners, indices) = corners(&plate(&of, detail), &mut coats, None);
            whole(corners, indices, until)
        };
        let levels = vec![
            level(Detail::Near, 0.026),
            level(Detail::Middle, 0.12),
            level(Detail::Far, f32::INFINITY),
        ];
        (levels, coats)
    }
    /// The copy that a piece needs of it, and its joint.
    pub fn copy(&self, piece: &Drawn, shape: usize, sky: f32, woods: &Woods) -> (Copy, Joint) {
        let [radius, depth, kept] = piece.plate.unwrap_or([1.; 3]);
        let own = self.size();
        // Clods go one by one, and what is between the roots gets smaller.
        let kept = (kept * woods.soil).clamp(0., 1.);
        let copy = Copy {
            shape,
            size: [(radius / own[0]) as f32, (depth / own[1]) as f32],
            laden: kept.cbrt() as f32,
            tint: 0.5,
            sky,
            ..Copy::default()
        };
        // It grew level, also under a tree that leans.
        let turn = piece.links[0].body.1 * DQuat::from_rotation_y(piece.yaw);
        let joint = Joint {
            turn: turn.as_quat().to_array(),
            keeps: kept as f32,
            ..Joint::default()
        };
        (copy, joint)
    }
}
pub fn whole(
    corners: Vec<oxel_ground_render::crowd::Corner>,
    indices: Vec<u32>,
    until: f32,
) -> Level {
    Level {
        corners,
        indices,
        until,
        whole: f32::INFINITY,
        least: 1.,
    }
}

/// So many looks of a single root.
pub const LOOKS: usize = 3;
/// A root as a rod of radius 1 and length 1 that ends torn.
pub fn single(look: usize) -> (Vec<Level>, Vec<Coat>) {
    let mut coats = vec![];
    let mut level = |detail, until| {
        let (mut corners, indices) = corners(&root(look as u32, detail), &mut coats, None);
        // Too many and too thin for rays. The maps of crowns have their shadows.
        corners.iter_mut().for_each(|c| c.lies = true);
        whole(corners, indices, until)
    };
    let levels = vec![level(Detail::Near, 0.01), level(Detail::Far, f32::INFINITY)];
    (levels, coats)
}

/// Farther from the eye nobody sees single roots, m.
const SIGHT: f64 = 45.;
const PARTS: usize = 4;
/// The roots around a plate, as copies of `shapes` from `foot` on.
pub fn strands(
    piece: &Drawn,
    shapes: [usize; LOOKS],
    foot: DVec3,
    eye: Location,
    woods: &Woods,
    out: &mut (Vec<Copy>, Vec<Joint>),
) {
    let (Some(home), Some([radius, ..])) = (piece.home, piece.plate) else {
        return;
    };
    // Where the foot is, and the way that it has turned since it grew.
    let (foot_at, turn) = piece.links[0].body;
    let from =
        |at: DVec3| DVec3::from_array(piece.origin.translated(at.to_array()).relative_to(eye));
    let sight = SIGHT * woods.fine;
    let [near, pit] = [foot_at, home].map(|at| from(at).length() < sight + radius);
    if !near && !pit {
        return;
    }
    let count = (4. * woods.roots).round() as usize;
    for (i, strand) in piece.roots.iter().enumerate() {
        let mut draw = Draw(u64::from(piece.looks) << 20 ^ (i as u64) << 4 ^ 0x57a7);
        for k in 0..4 {
            let one = One::new(strand, k, &mut draw);
            // Every other strand shows its two thickest alone.
            if k >= count || (i % 2 == 1 && k > 1) {
                continue;
            }
            one.show(home, (foot_at, turn), [near, pit], &mut |path, r| {
                string(path, r, shapes[(i + k) % LOOKS], foot, out)
            });
        }
    }
}
/// One of the roots that a strand stands for.
struct One {
    at: DVec3,
    way: DVec3,
    thick: f64,
    /// It slides out of the soil in its whole length, m, instead of breaking.
    slides: Option<f64>,
    /// Whether it has parted, and how far its ends stand out of the soil.
    parted: bool,
    ends: [f64; 2],
}
impl One {
    fn new(of: &Root, k: usize, draw: &mut Draw) -> Self {
        let mut stray = || draw.next() - 0.5;
        let any = DVec3::new(stray(), stray(), stray());
        let more = DVec3::new(stray(), 0.6 * stray(), stray());
        // From one of half the section to threads, which let go last.
        let [share, holds] = [[0.62, 0.3], [0.40, 0.55], [0.2, 0.78], [0.13, 0.9]][k % 4];
        let thick = 0.5 * of.thick * share * (1. + 0.6 * stray());
        let out = of.out.normalize_or(-DVec3::Y);
        let slides = 0.5 + stray() < of.slides;
        Self {
            at: of.at + 0.22 * any,
            way: (out + 0.7 * more).normalize_or(out),
            thick: thick.max(0.0015),
            // Few come out in a great length.
            slides: slides.then(|| 0.12 + 1.1 * (0.5 + stray()).powi(3)),
            parted: of.torn > holds + 0.2 * stray(),
            ends: [0.06 + 0.26 * (0.5 + stray()), 0.05 + 0.30 * (0.5 + stray())],
        }
    }
    fn show(
        &self,
        home: DVec3,
        (at, turn): (DVec3, DQuat),
        [near, pit]: [bool; 2],
        draw: &mut impl FnMut(&[DVec3; PARTS + 1], f64),
    ) {
        /// So deep it is shown in the soil on both sides, m.
        const IN: f64 = 0.12;
        let (here, there) = (at + turn * self.at, home + self.at);
        let on = turn * self.way;
        let gap = here.distance(there);
        let r = self.thick;
        // From the plate to where it lies in the ground.
        let spans = |end: DVec3| {
            let hold = 0.45 * gap;
            curve([
                here - IN * on,
                here + hold * on,
                end - hold * self.way,
                end + IN * self.way,
            ])
        };
        match self.slides {
            Some(long) if gap < long => draw(&spans(there), r),
            // It has come out, falls and hangs.
            Some(long) => {
                if near {
                    let loose = ((gap / long - 1.) / 0.3).clamp(0., 1.);
                    let hangs = hangs(here - IN * on, on, long + IN);
                    let way = (there - here) / gap.max(1e-6);
                    let pulled = curve([
                        here - IN * on,
                        here + 0.4 * long * on,
                        here + 0.7 * long * way,
                        here + long * way,
                    ]);
                    draw(&std::array::from_fn(|i| pulled[i].lerp(hangs[i], loose)), r);
                }
            }
            None if !self.parted => draw(&spans(there), r),
            None => {
                if near {
                    draw(&hangs(here - IN * on, on, self.ends[0] + IN), r);
                }
                if pit {
                    let from = there + 2. * IN * self.way;
                    draw(&hangs(from, -self.way, self.ends[1] + 2. * IN), r);
                }
            }
        }
    }
}
/// Places along a cubic curve (Bézier).
fn curve([a, b, c, d]: [DVec3; 4]) -> [DVec3; PARTS + 1] {
    std::array::from_fn(|i| {
        let t = i as f64 / PARTS as f64;
        let s = 1. - t;
        s * s * s * a + 3. * s * s * t * b + 3. * s * t * t * c + t * t * t * d
    })
}
/// A root that is held at one end and bends down under its weight, the more the longer it is.
fn hangs(from: DVec3, way: DVec3, long: f64) -> [DVec3; PARTS + 1] {
    let mut at = from;
    let step = long / PARTS as f64;
    std::array::from_fn(|i| {
        let here = at;
        let sag = 4. * (i as f64 + 0.5) * step;
        at += step * (way - sag * DVec3::Y).normalize_or(-DVec3::Y);
        here
    })
}
/// A copy along a path, bent by joints.
fn string(
    path: &[DVec3; PARTS + 1],
    thick: f64,
    shape: usize,
    foot: DVec3,
    (copies, joints): &mut (Vec<Copy>, Vec<Joint>),
) {
    let long: f64 = path.windows(2).map(|w| w[0].distance(w[1])).sum();
    if long < 1e-3 {
        return;
    }
    let start = joints.len() as u32;
    let (mut turn, mut was, mut along) = (DQuat::IDENTITY, DVec3::Y, 0.);
    for w in path.windows(2) {
        let step = w[0].distance(w[1]);
        let way = (w[1] - w[0]).normalize_or(was);
        // No more twist than the bend asks for.
        turn = (DQuat::from_rotation_arc(was, way) * turn).normalize();
        was = way;
        joints.push(Joint {
            span: [along as f32, (along + step) as f32],
            at: (w[0] - path[0]).as_vec3().to_array(),
            turn: turn.as_quat().to_array(),
            ..Joint::default()
        });
        along += step;
    }
    copies.push(Copy {
        shape,
        at: (path[0] - foot).as_vec3().to_array(),
        size: [thick as f32, long as f32],
        laden: 1.,
        joints: start..start + PARTS as u32,
        ..Copy::default()
    });
}

/// Which ends of stems look alike.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum End {
    Sawn,
    /// The shape of its species, whether it was dead, whether it has the bark of the foot, and
    /// one of [`LOOKS`].
    Torn(&'static str, bool, bool, usize),
    /// Fibres of a stem that has broken and still hangs together.
    Fibres(usize),
}
impl End {
    pub fn draw(self, kind: &Species) -> (Vec<Level>, Vec<Coat>) {
        let mut coats = vec![];
        let mut level = |parts: Vec<Part>, until| {
            let (corners, indices) = corners(&parts, &mut coats, None);
            whole(corners, indices, until)
        };
        let levels = match self {
            Self::Sawn => vec![level(vec![sawn(1.)], f32::INFINITY)],
            // Of a stem a metre thick: 0.02 is half a centimetre on one of a foot.
            Self::Torn(_, dead, foot, look) => {
                let of = |detail| splinters(kind, dead, foot, look as u32, detail);
                vec![
                    level(of(Detail::Near), 0.025),
                    level(of(Detail::Middle), 0.1),
                    level(of(Detail::Far), f32::INFINITY),
                ]
            }
            Self::Fibres(look) => vec![level(vec![fibre(look as u32)], f32::INFINITY)],
        };
        (levels, coats)
    }
}
/// How far wood is split along the stem while its fibres still hold, over its thickness.
const SPLITS: f64 = 1.5;
/// The ends of a piece and its hinges. `shape` says which shape an end has.
pub fn ends(
    piece: &Drawn,
    class: &Class,
    foot: DVec3,
    sky: f32,
    woods: &Woods,
    mut shape: impl FnMut(End) -> usize,
    out: &mut (Vec<Copy>, Vec<Joint>),
) {
    let hinges = piece.links.iter().any(|l| l.hinge.is_some());
    if piece.ends == [Edge::Grown; 2] && !hinges {
        return;
    }
    let own = class.tree();
    let [across, up] = class.stretch(&piece.tree).map(f64::from);
    // Where the drawn stem is at a height, and how thick. The same of its second leader.
    let stand = Stand::new(&own, class.looks());
    let drawn = |second: bool, z: f64| {
        let ([x, _, z_], r) = stand.leader_at(second, z / up);
        (DVec3::new(across * x, z, across * z_), 2. * across * r)
    };
    let leaders = |z: f64| {
        let both = stand.is_forked_at(z / up);
        [false, true].into_iter().take(1 + usize::from(both))
    };
    let dead = piece.tree.dead > 0.;
    // The law follows the split that held the stem back. The longest splinters are longer, as
    // photographs of snapped trees have them.
    let least = match piece.tree.kind.shape {
        _ if dead => 0.15,
        "spruce" | "pine" => 1.4,
        "birch" => 1.,
        "oak" => 0.6,
        _ => 0.8,
    };
    let torn = |z: f64, i: usize| {
        let look = (piece.looks as usize + i) % LOOKS;
        End::Torn(piece.tree.kind.shape, dead, is_foot(&own, z / up), look)
    };
    let add = |out: &mut (Vec<Copy>, Vec<Joint>), shape, at: DVec3, turn: DQuat, size: [f64; 2]| {
        let start = out.1.len() as u32;
        out.1.push(Joint {
            turn: turn.as_quat().to_array(),
            ..Joint::default()
        });
        out.0.push(Copy {
            shape,
            at: (at - foot).as_vec3().to_array(),
            size: size.map(|v| v as f32),
            laden: 1.,
            sky,
            joints: start..start + 1,
            ..Copy::default()
        });
    };
    let over = DQuat::from_rotation_x(PI);
    let last = piece.links.len() - 1;
    let edges = piece.ends.into_iter().enumerate();
    let edges = edges.flat_map(|(i, edge)| {
        let link = &piece.links[[0, last][i]];
        leaders(link.span[i]).map(move |second| (i, edge, link, second))
    });
    for (i, edge, link, second) in edges {
        let (middle, thick) = drawn(second, link.span[i]);
        let (at, turn) = (link.put(middle), link.turn * [over, DQuat::IDENTITY][i]);
        match edge {
            Edge::Grown => {}
            Edge::Sawn => add(out, shape(End::Sawn), at, turn, [thick; 2]),
            Edge::Torn => {
                let long = piece.breaks[i].map_or(thick, |b: Break| {
                    // They open as the last fibres let go.
                    let held = (-b.age / 0.1).exp();
                    b.long + (SPLITS * thick - b.long) * held
                });
                let long = long.clamp(least * thick, 3. * thick) * woods.splinters;
                add(
                    out,
                    shape(torn(link.span[i], i)),
                    at,
                    turn,
                    [thick, long.max(0.02 * thick)],
                );
            }
        }
    }
    let folds = piece.links.windows(2).enumerate();
    let folds = folds.flat_map(|(i, w)| {
        let folds = w[1].hinge.map(|hinge| (i, w, hinge));
        folds
            .into_iter()
            .flat_map(|f| leaders(f.1[1].span[0]).map(move |second| (f, second)))
    });
    for ((i, w, Hinge { open, parts, .. }), second) in folds {
        let (middle, thick) = drawn(second, w[1].span[0]);
        // Splinters stand up out of the fold, more the farther it is open.
        let gapes = (open / 0.5).clamp(0., 1.);
        let long = (SPLITS * thick * woods.splinters * gapes).max(0.02 * thick);
        let at = [w[0].put(middle), w[1].put(middle)];
        if gapes < 0.02 {
            continue;
        }
        let wide = thick * (1. + 0.10 * gapes);
        add(
            out,
            shape(torn(w[1].span[0], i)),
            at[0],
            w[0].turn,
            [wide, long],
        );
        add(
            out,
            shape(torn(w[1].span[0], i + 1)),
            at[1],
            w[1].turn * over,
            [wide, long],
        );
        // Fibres go across it on the side that opened, and part one by one.
        let [low, high] = [w[0].turn, w[1].turn].map(|t| t * DVec3::Y);
        let outside = (high.dot(low) * low - high).normalize_or(low.any_orthonormal_vector());
        let along = low.cross(outside);
        let spent = open / parts.max(1e-3);
        const COUNT: usize = 9;
        for k in 0..COUNT {
            let holds = 0.35 + 0.65 * (k as f64 + 0.5) / COUNT as f64;
            if spent > holds {
                continue;
            }
            // Those in the middle of the outside are drawn most and go first.
            let side = if k % 2 == 0 { 1. } else { -1. };
            let a = side * 1.35 * holds;
            let on = 0.52 * thick * (a.cos() * outside + a.sin() * along);
            let reach = thick * (0.5 + 0.12 * (k % 4) as f64);
            let [from, to] = [at[0] - reach * low + on, at[1] + reach * high + on];
            // Drawn tight over the fold.
            let path = std::array::from_fn(|p| from.lerp(to, p as f64 / PARTS as f64));
            string(
                &path,
                0.035 * thick,
                shape(End::Fibres(k % LOOKS)),
                foot,
                out,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strand(torn: f64, slides: f64) -> Root {
        Root {
            at: DVec3::new(1., -0.1, 0.),
            out: DVec3::X,
            thick: 0.03,
            taps: false,
            stretch: 0.02,
            torn,
            slides,
        }
    }
    /// The four roots of a strand as they are drawn with their plate lifted by `gap`.
    fn drawn(torn: f64, slides: f64, seed: u64, gap: f64) -> Vec<Vec<[DVec3; PARTS + 1]>> {
        let mut draw = Draw(seed);
        let of = strand(torn, slides);
        (0..4)
            .map(|k| {
                let mut paths = vec![];
                let at = (gap * DVec3::Y, DQuat::IDENTITY);
                One::new(&of, k, &mut draw)
                    .show(DVec3::ZERO, at, [true; 2], &mut |p, _| paths.push(*p));
                paths
            })
            .collect()
    }
    /// A root that has parted is two, and the thick ones part first.
    #[test]
    fn roots_part_one_after_another() {
        let mut lasted = [0.; 4];
        for seed in 0..50 {
            let mut whole = 4;
            for step in 0..=20 {
                let torn = f64::from(step) / 20.;
                let roots = drawn(torn, 0., seed, 0.1);
                let now = roots.iter().filter(|r| r.len() == 1).count();
                assert!(now <= whole, "a root has grown together");
                whole = now;
                for (lasted, root) in lasted.iter_mut().zip(&roots) {
                    *lasted += if root.len() == 1 { 1. } else { 0. };
                }
            }
            assert_eq!(whole, 0);
        }
        assert!(lasted.is_sorted(), "{lasted:?}");
    }
    /// One that slides out goes along with its plate, and no picture shows it leap.
    #[test]
    fn roots_slide_out_without_a_leap() {
        for seed in 0..50 {
            let mut was: Option<Vec<Vec<[DVec3; PARTS + 1]>>> = None;
            for step in 0..250 {
                let now = drawn(0.9, 1., seed, 0.01 * f64::from(step));
                assert!(now.iter().all(|r| r.len() == 1));
                if let Some(was) = &was {
                    let ends = was.iter().flatten().zip(now.iter().flatten());
                    let far = ends
                        .flat_map(|(a, b)| a.iter().zip(b).map(|(a, b)| a.distance(*b)))
                        .fold(0., f64::max);
                    assert!(far < 0.45, "{far} m at a lift of {step} cm");
                }
                was = Some(now);
            }
        }
    }
    #[test]
    fn a_root_on_joints_hangs_together() {
        let mut out = (vec![], vec![]);
        let path = hangs(DVec3::new(1., 2., 3.), DVec3::X, 0.8);
        string(&path, 0.01, 0, DVec3::ZERO, &mut out);
        let joints = &out.1;
        for (i, pair) in joints.windows(2).enumerate() {
            let turn = DQuat::from_array(pair[0].turn.map(f64::from));
            let long = f64::from(pair[0].span[1] - pair[0].span[0]);
            let end = DVec3::from_array(pair[0].at.map(f64::from)) + turn * (long * DVec3::Y);
            let next = DVec3::from_array(pair[1].at.map(f64::from));
            assert!(end.distance(next) < 1e-4, "joint {i}");
        }
    }
}
