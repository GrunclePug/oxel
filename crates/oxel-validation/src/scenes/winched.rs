//! A winch pulls a tree over and drags it into a pond. Roots, soil, cable, stem
//! and water each have their part in it.
use crate::scenes::rope;
use crate::scenes::scene::{Body, Form, Graph, Meadow, Scene, Stand, Trees, View};
use glam::DVec3 as V;
use oxel_ground::{Column, Domain, Location, systems::Slot};
use oxel_plants::{
    forest::{Drawn, End, Forest},
    species::{SPRUCE, Tree},
    woods::{Plan, Woods},
};
use std::sync::Arc;

pub const G: f64 = 9.81;
pub const CORNERS: [[f64; 2]; 2] = [[-3.5, -2.8], [25.2, 2.8]];
/// Level of the pond under the ground on which the tree stands, and its bed.
pub const POND: f64 = -0.3;
pub const BED: f64 = -1.6;
pub const HIGH: f64 = 12.;
/// Where the cable holds the tree, and the post that it runs to.
pub const HOLDS: f64 = 4.;
pub const POST: [f64; 3] = [24.3, 0.6, 0.];
pub fn bank(moisture: f64) -> Domain {
    let ground = move |[x, _]: [f64; 2]| {
        let height = (-(x - 5.) / 2.).clamp(BED, 0.);
        Column {
            height,
            soil: [0.12, 0.42, 0.66, 0.],
            moisture,
            water_level: (height < POND).then_some(POND),
            ..Column::default()
        }
    };
    Domain::new_box(
        Stand::new(ground, CORNERS, -2.4).rims(0.05, [[true; 2]; 2]),
        CORNERS,
    )
}
/// The tree, its cable, and what the winch does.
pub struct Winch {
    pub forest: Forest,
    pub tree: Tree,
    pub cable: Slot,
    pub phase: usize,
    /// The largest moment so far.
    pub most: f64,
}
/// How it stands at a moment.
#[derive(Clone, Copy, Default)]
pub struct Now {
    /// Part of the force in the cable along X, N.
    pub along: f64,
    /// Moment about the foot, with the weight that leans over it, N m.
    pub moment: f64,
    /// Radians from upright, and the foot along X.
    pub leans: f64,
    pub foot: f64,
}
impl Winch {
    pub fn new(moisture: f64) -> (Domain, Self) {
        let mut world = bank(moisture);
        let forest = Forest::join(&mut world);
        let tree = Tree::new(&SPRUCE, 0.2, HIGH);
        let name = forest.plant(&mut world, tree, Location::ZERO, 0.);
        let [x, y, z] = POST;
        let cable = forest.tie(&mut world, name, HOLDS, End::Place(Location::new(x, y, z)));
        forest.wind(&mut world, cable, 0.1, 1e5);
        (
            world,
            Self {
                forest,
                tree,
                cable,
                phase: 0,
                most: 0.,
            },
        )
    }
    pub fn now(&self, world: &Domain) -> Now {
        let Some(([pull, _], [on, post])) = self.forest.cable(world, self.cable) else {
            return Now::default();
        };
        let force = V::from_array(post.relative_to(on)).normalize_or_zero() * pull;
        let moved = self.forest.moved(world);
        let Some((foot, top)) = moved.first().map(ends) else {
            return Now {
                along: force.x,
                ..Now::default()
            };
        };
        let way = top - foot;
        let arm = V::from_array(on.relative_to(Location::ZERO)) - foot;
        // Two fifths up is the middle of a spruce with its crown.
        let moment = -arm.cross(force).z + 0.4 * way.x * self.tree.mass() * G;
        Now {
            along: force.x,
            moment,
            leans: way.angle_between(V::Y),
            foot: foot.x,
        }
    }
    /// Slowly until its roots have given way, then faster, and off once its foot is
    /// in the pond.
    pub fn step(&mut self, world: &mut Domain, dt: f64) -> Now {
        world.step_empty(dt, Location::ZERO);
        let now = self.now(world);
        self.most = self.most.max(if self.phase == 0 { now.moment } else { 0. });
        match self.phase {
            0 if now.leans > 0.1 && now.moment < 0.8 * self.most => {
                self.forest.wind(world, self.cable, 1.5, 1e5);
                self.phase = 1;
            }
            1 if now.foot > 9.5 => {
                self.forest.untie(world, self.cable);
                self.phase = 2;
            }
            _ => (),
        }
        now
    }
}
/// Its foot and its top.
pub fn ends(d: &Drawn) -> (V, V) {
    let at = V::from_array(d.origin.relative_to(Location::ZERO));
    let (a, b) = (&d.links[0], d.links.last().expect("a tree has links"));
    (a.put(a.span[0] * V::Y) + at, b.put(b.span[1] * V::Y) + at)
}
fn bodies(world: &Domain, winch: &Winch) -> Vec<Body> {
    let mut out = vec![];
    let cable = match winch.forest.cable(world, winch.cable) {
        Some((_, [a, b])) => Some(rope(a, b, 0.028)),
        None if winch.phase == 0 => Some(rope(
            Location::new(0., HOLDS, 0.),
            Location::new(POST[0], POST[1], POST[2]),
            0.028,
        )),
        None => None,
    };
    if let Some(mut body) = cable {
        // Quantise length to 1 cm so tiny sway does not rebuild the rod mesh.
        if let Form::Rod { half, .. } = &mut body.form {
            *half = (*half * 100.).round() / 100.;
        }
        out.push(body);
    }
    let [x, y, z] = POST;
    out.push(Body {
        form: Form::Rod {
            radius: 0.09,
            half: 0.5 * (y + 0.1 - BED),
        },
        at: Location::new(x + 0.09, 0.5 * (y + 0.1 + BED), z),
        turn: [0., 0., 0., 1.],
    });
    out
}
/// A winch across a pond pulls a spruce over and into it.
pub fn winched_tree() -> Scene {
    let (world, mut winch) = Winch::new(0.3);
    static BANK: Plan = Plan {
        cover: None,
        holds: None,
        single: None,
        ground: |_| 0.,
        far: None,
        site: |at| Meadow::around(CORNERS, -2.4).site(at),
    };
    let mut woods = Woods::with_forest(winch.forest.clone(), &BANK);
    let trees = Trees(Arc::new(woods.see(&world, false)));
    let first = bodies(&world, &winch);
    let size = winch.tree.dbh * winch.tree.dbh * HIGH;
    let graph = Graph {
        axes: ["degrees that it leans", "kN m that the roots hold"],
        measured: vec![
            vec![[0., (43.7 - 11.) * size], [30., (43.7 - 11.) * size]],
            vec![[0., 43.7 * size], [30., 43.7 * size]],
            vec![[0., (43.7 + 11.) * size], [30., (43.7 + 11.) * size]],
        ],
        ours: vec![],
    };
    let mut scene = Scene::new(
        world,
        "A winch across the pond pulls a spruce over. The roots hold within the band if they are as strong as real ones, tear out a plate of soil, and the stem ends in the water.",
        26.,
        View {
            middle: Location::new(6.2, 2.8, 0.),
            range: 19.5,
            yaw: 0.40,
            pitch: 0.24,
        },
        graph,
        move |world, seen, dt| {
            let now = winch.step(world, dt);
            if winch.phase == 0 {
                seen.graph
                    .record([now.leans.to_degrees(), 1e-3 * now.moment], 0.1, false);
            }
            seen.bodies = bodies(world, &winch);
            seen.trees = Some(Trees(Arc::new(woods.see(world, false))));
        },
    )
    .cite("Lundström et al. 2007 (mean ± 11)")
    .x_bounds(Some(0.), Some(30.))
    .y_bounds(Some(0.), Some(30.))
    .meadow(Meadow::around(CORNERS, -2.4));
    scene.play.seen.bodies = first;
    scene.play.seen.trees = Some(trees);
    // Vertical plumb and 15 deg lean guide at the trunk foot connecting the tree to the graph's lean axis.
    let tip_angle = 15_f64.to_radians();
    let guide_h = 4.6;
    let plumb = vec![
        Location::new(0., 0.05, -0.6),
        Location::new(0., guide_h, -0.6),
    ];
    let tipped = vec![
        Location::new(0., 0.05, -0.6),
        Location::new(guide_h * tip_angle.sin(), guide_h * tip_angle.cos(), -0.6),
    ];
    scene.play.seen.outlines = vec![plumb, tipped];
    scene
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_winch_displays_a_live_spruce_without_solid_leaf_sheets() {
        let Scene {
            mut world,
            mut play,
        } = winched_tree();
        for _ in 0..3 {
            // The only solid props are the post and cable. The same spruce that
            // supplies the graph must supply the moving canopy and uprooted soil.
            assert!(
                play.seen
                    .bodies
                    .iter()
                    .all(|b| matches!(b.form, Form::Rod { .. }))
            );
            let seen = &play.seen.trees.as_ref().unwrap().0;
            let standing = seen
                .known
                .values()
                .map(|(_, trees)| trees.len())
                .sum::<usize>();
            assert_eq!(standing + seen.pieces.len(), 1);
            play.step(&mut world, 1. / 60.);
        }
    }
}
