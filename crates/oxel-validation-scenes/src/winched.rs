//! A winch pulls a tree over and drags it into a pond. Roots, soil, cable, stem
//! and water each have their part in it.
use crate::rope;
use crate::scene::{Body, Corner, Form, Graph, Meadow, Scene, Skin, Stand, Triangles, View};
use glam::DVec3 as V;
use oxel_ground::{Column, Domain, Location, systems::Slot};
use oxel_plants::{
    forest::{Drawn, End, Forest},
    shape::{Detail, Dress, Part, Plate, Surface, mesh, plate},
    species::{SPRUCE, Tree},
};
use std::{collections::BTreeMap, sync::Arc};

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
/// Linear base colour when a `Material` expects a texture page (since `Form::Skin` draws
/// vertex colour without sampling bark or leaf atlases).
fn surface_base(surface: Surface) -> [f32; 3] {
    match surface {
        Surface::Bark => [0.16, 0.095, 0.058],
        Surface::Leaf => [0.052, 0.115, 0.038],
        Surface::Twig | Surface::Twigs => [0.11, 0.072, 0.044],
        Surface::Snow => [0.85, 0.88, 0.92],
        Surface::Wood | Surface::Rings => [0.48, 0.34, 0.20],
        Surface::Soil => [0.09, 0.065, 0.042],
    }
}

/// The look of a stretch of the tree: triangles by the height at which they hang.
pub fn stretch(parts: &[Part], [low, high]: [f64; 2]) -> Form {
    let mut out = Triangles::default();
    for part in parts {
        let leaf = part.material.surface == Surface::Leaf;
        let base = if part.material.pages.is_some() {
            surface_base(part.material.surface)
        } else {
            [1.; 3]
        };
        for three in part.indices.chunks(3) {
            let hangs = f64::from(part.vertices[three[0] as usize].hangs);
            if hangs < low || hangs >= high {
                continue;
            }
            // A leaf is a sheet with two sides.
            for back in 0..=u8::from(leaf) {
                let from = out.corners.len() as u32;
                for i in three {
                    let v = &part.vertices[*i as usize];
                    let m = &part.material;
                    let share = if leaf {
                        v.uv[0]
                    } else {
                        ((v.position[1] - m.turns[0]) / (m.turns[1] - m.turns[0]).max(1e-3))
                            .clamp(0., 1.)
                    };
                    let deep = if leaf {
                        m.shade + (1. - m.shade) * v.uv[1]
                    } else {
                        1.
                    };
                    let side = if back == 1 { -1. } else { 1. };
                    out.corners.push(Corner {
                        at: v.position,
                        normal: v.normal.map(|n| side * n),
                        colour: std::array::from_fn(|k| {
                            base[k] * deep * (m.low[k] + (m.high[k] - m.low[k]) * share)
                        }),
                        rough: m.roughness,
                        metal: 0.,
                    });
                }
                out.indices
                    .extend(if back == 1 { [0, 2, 1] } else { [0, 1, 2] }.map(|k| from + k));
            }
        }
    }
    Form::Skin(Skin(Arc::new(out)))
}
/// Skins of the stretches that moved as one, made when they are first needed.
pub struct Looks {
    pub tree: Tree,
    pub parts: Vec<Part>,
    pub made: BTreeMap<[u64; 3], Form>,
}
impl Looks {
    pub fn bodies(&mut self, world: &Domain, winch: &Winch) -> Vec<Body> {
        let mut out = vec![];
        let moved = winch.forest.moved(world);
        if moved.is_empty() {
            let whole = self
                .made
                .entry([0; 3])
                .or_insert_with(|| stretch(&self.parts, [0., f64::MAX]));
            out.push(Body {
                form: whole.clone(),
                at: Location::ZERO,
                turn: [0., 0., 0., 1.],
            });
        }
        for d in &moved {
            for (i, link) in d.links.iter().enumerate() {
                let [low, high] = link.span;
                let last = if (high - self.tree.height).abs() < 1e-6 {
                    f64::MAX
                } else {
                    high
                };
                // The mesh hangs from the foot of the tree.
                let foot = link.at - link.turn * (low * V::Y);
                let at = d.origin.translated(foot.to_array());
                let turn = link.turn.to_array();
                let form = self
                    .made
                    .entry([low.to_bits(), high.to_bits(), 1])
                    .or_insert_with(|| stretch(&self.parts, [low, last]));
                out.push(Body {
                    form: form.clone(),
                    at,
                    turn,
                });
                if let (0, Some([radius, depth, share])) = (i, d.plate) {
                    // It gets thinner in steps, as its soil falls off.
                    let keeps = (8. * share).ceil() / 8.;
                    let form = self
                        .made
                        .entry([radius.to_bits(), depth.to_bits(), keeps.to_bits()])
                        .or_insert_with(|| {
                            let depth = depth * keeps.max(0.3);
                            let of = Plate::new(&d.tree, d.looks, radius, depth);
                            let parts = plate(&of, Detail::Middle);
                            stretch(&parts, [f64::MIN, f64::MAX])
                        });
                    out.push(Body {
                        form: form.clone(),
                        at,
                        turn,
                    });
                }
            }
        }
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
}
/// A winch across a pond pulls a spruce over and into it.
pub fn winched_tree() -> Scene {
    let (world, mut winch) = Winch::new(0.3);
    let parts = mesh(
        &winch.tree,
        7,
        Detail::Middle,
        Dress {
            leaves: 1.,
            snow: 0.,
        },
    );
    let mut looks = Looks {
        tree: winch.tree,
        parts,
        made: BTreeMap::new(),
    };
    let first = looks.bodies(&world, &winch);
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
            seen.bodies = looks.bodies(world, &winch);
        },
    )
    .cite("Lundström et al. 2007 (mean ± 11)")
    .x_bounds(Some(0.), Some(30.))
    .y_bounds(Some(0.), Some(30.))
    .meadow(Meadow::around(CORNERS, -2.4));
    scene.play.seen.bodies = first;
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
