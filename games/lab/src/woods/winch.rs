//! A cable from a craft to a tree, and what gave way at its end.
use oxel_ground::{
    Domain, Location, Material,
    systems::{Slot, params, params::unit},
};
use oxel_plants::{
    Tree,
    forest::{Drawn, End, Forest, Found, Which},
    grove::Name,
    math::{DQuat, DVec3, dvec3},
};
use std::f64::consts::FRAC_1_SQRT_2;

params! {
    /// A winch for a pickup, and its cable.
    #[derive(Clone, Copy, Debug)]
    pub struct Tuning {
        /// It stops when something holds the cable harder.
        pub pulls: f64 = 50e3, "strongest pull" [1e3..=2e6, unit::KILONEWTON, 5e3];
        /// How fast it takes the cable in or lets it out.
        pub winds: f64 = 0.3, "speed" [0.02..=5., "m/s", 0.05];
        /// So far away a tree may stand when you tie the cable to it.
        pub reach: f64 = 45., "length of the cable" [5.0..=200., "m", 5.];
    }
}
/// Seven degrees, as wide as a fist at the end of an arm.
const MISSES: f64 = 0.12;
/// How high one ties the cable without pointing, m.
const HAND: f64 = 1.3;

/// What a frame shows of it.
#[derive(Clone, Debug)]
pub struct Line {
    pub ends: [Location; 2],
    /// N, now and at most since it was tied.
    pub pull: f64,
    pub most: f64,
    /// The tree and the soil at its foot.
    pub tree: String,
    pub soil: String,
    pub height: f64,
    /// What has become of the tree.
    pub state: String,
}
pub struct Winch {
    pub(super) body: Slot,
    rope: Slot,
    name: Name,
    tree: Tree,
    height: f64,
    soil: String,
}

/// The soil at a place in a few words.
pub fn soil(world: &Domain, at: Location) -> String {
    let s = world.sample(at);
    let deep = s.overburden;
    if deep < 0.03 {
        return "bare rock".into();
    }
    let part = |m: Material| match m {
        Material::Gravel => (s.soil[0], "gravel"),
        Material::Sand => (s.soil[1], "sand"),
        Material::Dirt => (s.soil[2], "loam"),
        _ => (s.soil[3], "clay"),
    };
    let all = [
        Material::Gravel,
        Material::Sand,
        Material::Dirt,
        Material::Mud,
    ]
    .map(part);
    let main = all
        .iter()
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .expect("four of them")
        .1;
    let wet = match s.moisture {
        m if m < 0.15 => "dry ",
        m if m > 0.55 => "wet ",
        _ => "",
    };
    if deep < 0.45 {
        format!("{:.0} cm of {wet}{main} on rock", 100. * deep)
    } else {
        format!("{wet}{main}")
    }
}

impl Winch {
    /// Tie it where the player points, or else to the nearest stem in reach.
    pub fn tie(
        world: &mut Domain,
        forest: &Forest,
        (body, hooks): (Slot, &[[f64; 3]]),
        aim: Option<(Location, [f64; 3])>,
        reach: f64,
    ) -> Option<Self> {
        let craft = world.graph().look(&world.ports().bodies).last(body)?[0];
        let middle = craft.at;
        let found = aim
            // Who misses a stem by a little means the tree beside the line and not another one.
            .and_then(|(from, way)| {
                pointed(world, forest, from, way, 0.)
                    .or_else(|| pointed(world, forest, from, way, MISSES))
            })
            .map(|p| p.1)
            .or_else(|| {
                // Look around in rings two metres apart, at breast height.
                (1..12).find_map(|ring| {
                    let round = 6 * ring;
                    let at = |k: i32| {
                        let (s, c) =
                            (f64::from(k) * std::f64::consts::TAU / f64::from(round)).sin_cos();
                        let mut at = middle.translated([
                            2. * f64::from(ring) * s,
                            0.,
                            2. * f64::from(ring) * c,
                        ]);
                        at.local[1] = world.sample(at).height + HAND;
                        at
                    };
                    (0..round)
                        .filter_map(|k| forest.find(world, at(k), 1.45))
                        .min_by(|a, b| a.gap.total_cmp(&b.gap))
                })
            })?;
        let Found {
            which,
            tree,
            height,
            ..
        } = found;
        let pieces = forest.moved(world);
        let name = match which {
            Which::Stem(name) => name,
            Which::Piece(slot) => pieces.iter().find(|p| p.slot == slot)?.name,
        };
        let height = height.clamp(0.2, 0.8 * tree.height);
        let at = place(world, forest, name, which, height)?;
        let far = DVec3::from_array(at.relative_to(middle));
        if far.length() > reach {
            return None;
        }
        // From the hook that is nearest.
        let turn = DQuat::from_array(craft.turn);
        let off = |hook: &[f64; 3]| (turn * DVec3::from_array(*hook)).distance(far);
        let hook = *hooks.iter().min_by(|a, b| off(a).total_cmp(&off(b)))?;
        let rope = forest.tie(world, which, height, End::Body(body, hook));
        let foot = place(world, forest, name, which, 0.).unwrap_or(at);
        Some(Self {
            body,
            rope,
            name,
            tree,
            height,
            soil: soil(world, foot),
        })
    }
    /// Wind it in or let it out, with 1 or -1, or hold it.
    pub fn wind(&self, world: &mut Domain, forest: &Forest, way: f64, tuning: &Tuning) {
        forest.wind(world, self.rope, way * tuning.winds, tuning.pulls);
    }
    pub fn is_too_far(&self, world: &Domain, forest: &Forest, reach: f64) -> bool {
        // Not a number before the woods have looked at the foot of the tree.
        forest
            .cable(world, self.rope)
            .is_some_and(|(_, [a, b])| DVec3::from_array(a.relative_to(b)).length() > 2. * reach)
    }
    pub fn untie(self, world: &mut Domain, forest: &Forest) {
        forest.untie(world, self.rope);
    }
    /// None once it has nothing to hold on to.
    pub fn see(&self, world: &Domain, forest: &Forest, pieces: &[Drawn]) -> Option<Line> {
        let ([pull, most], ends) = forest.cable(world, self.rope)?;
        Some(Line {
            ends,
            pull,
            most,
            tree: format!(
                "{}, {:.0} cm thick, {:.0} m",
                self.tree.kind.name,
                100. * self.tree.dbh,
                self.tree.height
            ),
            soil: self.soil.clone(),
            height: self.height,
            state: state(pieces, self.name),
        })
    }
}
/// What has become of a tree.
fn state(pieces: &[Drawn], name: Name) -> String {
    let own = || pieces.iter().filter(|p| p.name == name);
    let broken = own()
        .filter_map(|p| p.links.first())
        .map(|l| l.span[0])
        .filter(|z| *z > 0.02)
        .reduce(f64::min);
    if let Some(z) = broken {
        return format!("The stem broke {z:.1} m up");
    }
    let Some(tree) = own().next() else {
        return "Stands".into();
    };
    let lean = tree.links.first().map_or(0., |l| {
        (l.turn * DVec3::Y).y.clamp(-1., 1.).acos().to_degrees()
    });
    let [slid, broke] = tree.gave.map(|v| 100. * v);
    let roots = format!("roots slid out {slid:.0} %, broke {broke:.0} %");
    match () {
        () if !tree.rooted => format!("Torn out: {roots}"),
        () if lean > 3. => format!("Tips by {lean:.0}\u{b0}: {roots}"),
        () if tree.strain > 0.15 => format!("Bends, {:.0} % of what breaks it", 100. * tree.strain),
        () => "Holds".into(),
    }
}
/// A height on a tree, in the world.
fn place(
    world: &Domain,
    forest: &Forest,
    name: Name,
    which: Which,
    height: f64,
) -> Option<Location> {
    match which {
        Which::Stem(_) => {
            let mut at = forest
                .standing(world, name.tile)
                .into_iter()
                .find(|s| s.name == name)?
                .at;
            at.local[1] = world.sample(at).height + height;
            Some(at)
        }
        Which::Piece(slot) => {
            let piece = forest.moved(world).into_iter().find(|p| p.slot == slot)?;
            let link = piece
                .links
                .iter()
                .find(|l| height <= l.span[1])
                .or(piece.links.last())?;
            Some(
                piece
                    .origin
                    .translated(link.put(dvec3(0., height, 0.)).to_array()),
            )
        }
    }
}
/// The first bark along a line of sight, and where that is. With a `cone` it may be so far
/// beside the line, for each metre from the eye.
pub fn pointed(
    world: &Domain,
    forest: &Forest,
    from: Location,
    way: [f64; 3],
    cone: f64,
) -> Option<(Location, Found)> {
    const AROUND: f64 = 0.45;
    const FAR: f64 = 100.;
    let mut far = 0.;
    while far < FAR {
        let around = AROUND.max(cone * far);
        // Steps as long as the reach around each covers without a gap.
        far += 2. * around * FRAC_1_SQRT_2;
        let at = from.translated(way.map(|v| v * far));
        if let Some(found) = forest.find(world, at, around) {
            return Some((at, found));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxel_ground::Column;
    use oxel_plants::species::BIRCH;

    /// Who points a metre beside a birch 20 m away gets that one, and not the one that
    /// stands right behind the truck.
    #[test]
    fn a_cable_goes_to_the_tree_that_one_points_at() {
        let mut world = Domain::new_with_pickup(|_: [f64; 2]| Column {
            soil: [0., 0.3, 0.7, 0.],
            ..Column::default()
        });
        let forest = Forest::join(&mut world);
        let at = |x, z| Location::new(x, 0., z);
        world.relocate(at(0., 0.), 0.);
        let birch = Tree::new(&BIRCH, 0.2, 14.);
        let far = forest.plant(&mut world, birch, at(1.2, 20.), 0.);
        let near = forest.plant(&mut world, birch, at(0., -5.), 0.);
        let eye = at(0., 0.).translated([0., 1.5, 0.]);
        let hooks = [[0., 0., -2.], [0., 0., 2.]];
        let mut tie = |aim| {
            let winch = Winch::tie(&mut world, &forest, (Domain::PICKUP, &hooks), aim, 45.);
            let winch = winch.expect("a tree in reach");
            let name = winch.name;
            winch.untie(&mut world, &forest);
            name
        };
        assert_eq!(tie(Some((eye, [0., 0., 1.]))), far);
        assert_eq!(tie(None), near);
        // Into the sky, away from both.
        assert_eq!(tie(Some((eye, [0., 1., 0.]))), near);
    }
}
