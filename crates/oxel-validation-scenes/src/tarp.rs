//! A tarpaulin over a load, tied down by its eyelets, in a rising wind.
use crate::{
    scene::{self, Graph, Scene, Stand, View},
    tick, ticks,
};
use glam::{DQuat, DVec3, Vec3A};
use oxel_bodies::{Bodies, Part, Pose, Shape, Solid};
use oxel_cloth::{Cloth, Clothes, Fabric, Form, Net, Sheet, To, Weave, cord};
use oxel_ground::{Column, Domain, Location, Wind, systems::Slot};
use std::sync::Arc;

/// N at which an eyelet tears out. Set, not measured: no test of one was found.
/// These are worn, so that a storm shows what happens.
pub const EYELET: f32 = 120.;
/// Points of the sheet, 10 cm apart, and every how many of them has an eyelet.
pub const SIZE: [usize; 2] = [33, 25];
pub const EVERY: usize = 8;
/// Seconds until the storm has passed, or until then once the whole sheet has gone, and
/// after which the experiment ends even if something still moves. The rig says so then.
pub const PASSED: f64 = 25.;
pub const LEFT: f64 = 4.;
pub const LIMIT: f64 = 90.;
/// Which way the wind blows. The rig takes a storm from each side, as one may tear its
/// first eyelet after 8 s and the next after 16.
pub const TOWARDS: f64 = 0.8;
/// `wind` is that of the weather, 10 m above the ground.
pub fn go(world: &mut Domain, dt: f64, wind: f64, towards: f64) {
    world.set_wind(Wind {
        speed: wind,
        towards,
        roughness: 0.005,
    });
    world.step_empty(dt, Location::ZERO);
}
pub struct Tarp {
    pub bodies: Bodies,
    pub clothes: Clothes,
    pub crates: Vec<(Slot, [f64; 3])>,
    pub sheet: Slot,
    pub net: Net,
    /// Where the wind blows to.
    pub towards: f64,
    /// What each pin is tied to, and the links of its cord once it has torn.
    pub cords: Vec<(cord::Hold, Vec<Slot>)>,
    /// When the last of them tore.
    pub gone: Option<f64>,
}
impl Tarp {
    /// Three crates under canvas. The eyelets are tied to pegs once it hangs, and
    /// one of them is left open if somebody was careless.
    pub fn new(open: bool, towards: f64) -> (Domain, Self) {
        let corners = [[-4.5; 2], [4.5; 2]];
        let ground = |_: [f64; 2]| Column {
            hardness: 1.,
            joints: 0.,
            ..Column::default()
        };
        let mut world = Domain::new_box(Stand::new(ground, corners, -0.3), corners);
        let (bodies, clothes) = (Bodies::join(&mut world), Clothes::join(&mut world));
        let crates = [
            ([-0.42, 0.31, 0.05], [0.4, 0.3, 0.5]),
            ([0.45, 0.26, -0.1], [0.4, 0.25, 0.45]),
            ([-0.3, 0.77, 0.], [0.3, 0.15, 0.3]),
        ];
        let crates = crates.map(|(at, half)| {
            let wood = Solid::new(Shape::cuboid(half), 300.);
            let body = bodies.add(
                &mut world,
                wood,
                Pose::at(Location::new(at[0], at[1], at[2])),
            );
            clothes.lie_on(&mut world, &bodies, body);
            (body, half)
        });
        let canvas = Fabric::canvas();
        let cut = Weave::new(Sheet::rectangle(SIZE, 0.1, &canvas), canvas);
        let cloth = Cloth::new(cut, |p| DVec3::new(p.x, 0.95, p.y));
        let net = Net::new(&cloth, 3);
        let sheet = clothes.add(&mut world, cloth, Location::ZERO);
        let mut tarp = Self {
            bodies,
            clothes,
            crates: crates.into(),
            sheet,
            net,
            towards,
            cords: vec![],
            gone: None,
        };
        for _ in 0..ticks(2.5) {
            go(&mut world, tick(), 0., towards);
        }
        let [u, v] = SIZE.map(|n| n - 1);
        let points = (0..=u).flat_map(|i| (0..=v).map(move |j| [i, j]));
        let edge =
            points.filter(|[i, j]| (i % u == 0 || j % v == 0) && i % EVERY == 0 && j % EVERY == 0);
        for [i, j] in edge.skip(usize::from(open)) {
            let (k, x) = tarp.see(&world, |c| (c.weave.at(i, j), c.x[c.weave.at(i, j)]));
            let out = |k: usize, n: usize| {
                if k == 0 {
                    -0.15
                } else if k == n {
                    0.15
                } else {
                    0.
                }
            };
            let foot = Location::new(x.x + out(i, u), 0., x.z + out(j, v));
            let at = foot.translated([0., cord::TIED, 0.]);
            let long = DVec3::from_array(at.relative_to(Location::new(x.x, x.y, x.z))).length();
            let peg = cord::peg(&mut world, &tarp.bodies, foot, long);
            tarp.clothes
                .tie(&mut world, sheet, k, To::Place(at), long as f32, EYELET);
            tarp.cords.push((peg, vec![]));
        }
        (world, tarp)
    }
    /// A tick in this wind. Whatever tears in it leaves its cord at the peg.
    pub fn go(&mut self, world: &mut Domain, dt: f64, wind: f64) {
        go(world, dt, wind, self.towards);
        let torn: Vec<bool> = self.see(world, |c| c.pins.iter().map(|p| p.torn).collect());
        for (pin, (peg, links)) in self.cords.iter_mut().enumerate() {
            if torn[pin] && links.is_empty() {
                *links = self.clothes.hang(world, &self.bodies, self.sheet, pin, peg);
            }
        }
    }
    pub fn see<R>(&self, world: &Domain, with: impl FnOnce(&Cloth) -> R) -> R {
        self.clothes
            .see(world, self.sheet, |c, _| with(c))
            .expect("nobody takes the sheet away")
    }
    pub fn torn(&self, world: &Domain) -> usize {
        self.see(world, |c| c.pins.iter().filter(|p| p.torn).count())
    }
    /// m/s of the storm in the hall, `t` seconds after it began.
    pub fn storm(&mut self, world: &Domain, t: f64) -> f64 {
        if self.gone.is_none() && self.torn(world) == self.cords.len() {
            self.gone = Some(t);
        }
        let passes = self
            .gone
            .map_or(f64::INFINITY, |gone| 10. * (gone + LEFT - t));
        (3. + 2. * t)
            .min(35.)
            .min(5. * (PASSED - t))
            .min(passes)
            .max(0.)
    }
    /// N at the eyelet that holds most.
    pub fn pull(&self, world: &Domain) -> f64 {
        self.see(world, |c| {
            c.pins
                .iter()
                .filter(|p| !p.torn)
                .map(|p| p.load.length())
                .fold(0., f32::max)
        })
        .into()
    }
    /// How deep the crates are in the sheet as it is drawn, m.
    pub fn deep(&self, world: &Domain) -> f64 {
        let (mut places, mut normals) = (vec![], vec![]);
        let at = self
            .clothes
            .lay(world, self.sheet, &self.net, &mut places, &mut normals)
            .expect("nobody takes the sheet away");
        let most = |(slot, half): &(Slot, [f64; 3])| {
            let pose = self
                .bodies
                .pose(world, *slot)
                .expect("nobody takes the crates away");
            let back = DQuat::from_array(pose.turn).inverse();
            let (off, turn) = (
                (back * DVec3::from_array(at.relative_to(pose.at))).as_vec3a(),
                back.as_quat(),
            );
            let wood = Form::Box(DVec3::from_array(*half).as_vec3a());
            let own: Vec<Vec3A> = places.iter().map(|p| off + turn * *p).collect();
            let deep = self
                .net
                .sides
                .iter()
                .map(|t| wood.shows(t.map(|k| own[k as usize])));
            deep.fold(f32::NEG_INFINITY, f32::max)
        };
        self.crates.iter().map(most).fold(0., f32::max).into()
    }
    /// Whether the sheet, the crates and what tore off all lie still.
    pub fn rests(&self, world: &Domain) -> bool {
        let mut solids = self
            .crates
            .iter()
            .map(|c| c.0)
            .chain(self.cords.iter().flat_map(|c| c.1.iter().copied()));
        self.see(world, Cloth::rests) && solids.all(|slot| self.bodies.rests(world, slot))
    }
    pub fn show(&self, world: &Domain, seen: &mut scene::Seen) {
        let cords = self
            .cords
            .iter()
            .flat_map(|(peg, links)| [peg.0].into_iter().chain(links.iter().copied()));
        let solids = self.crates.iter().map(|c| c.0).chain(cords);
        let (mut places, mut normals) = (vec![], vec![]);
        let at = self
            .clothes
            .lay(world, self.sheet, &self.net, &mut places, &mut normals)
            .expect("nobody takes the sheet away");
        let canvas = scene::Body {
            form: faces(&places, &normals, &self.net.sides),
            at,
            turn: [0., 0., 0., 1.],
        };
        let tight = self.see(world, |c| {
            let cord = |p: &oxel_cloth::Pin| {
                let (a, b) = (c.x[p.point], p.arm.as_dvec3());
                let (mid, turn) = (
                    0.5 * (a + b),
                    DQuat::from_rotation_arc(DVec3::Y, (a - b).normalize_or(DVec3::Y)),
                );
                scene::Body {
                    form: rope(cord::ROPE, 0.5 * a.distance(b)),
                    at: Location::new(mid.x, mid.y, mid.z),
                    turn: turn.to_array(),
                }
            };
            c.pins
                .iter()
                .filter(|p| !p.torn)
                .map(cord)
                .collect::<Vec<_>>()
        });
        let solids = solids.flat_map(|slot| solid(world, &self.bodies, slot));
        seen.bodies = [canvas].into_iter().chain(tight).chain(solids).collect();
    }
}
/// All forms of a body.
pub fn solid(world: &Domain, bodies: &Bodies, slot: Slot) -> Vec<scene::Body> {
    let (pose, solid) = (
        bodies.pose(world, slot).expect("a body that is there"),
        bodies.solid(world, slot).expect("a body that is there"),
    );
    let turn = DQuat::from_array(pose.turn);
    let part = |p: &Part| {
        let form = match p.shape {
            Shape::Cuboid { half } => scene::Form::Block { half },
            // The scrap that hangs on a torn cord.
            Shape::Ball { radius } => turned(&[[0., -radius], [radius, 0.], [0., radius]], CANVAS),
            Shape::Capsule { radius, half } => rope(radius, half + radius),
            Shape::Cylinder { radius, half } => scene::Form::Rod { radius, half },
            Shape::Hull { .. } => unreachable!("nothing here is a hull"),
        };
        let at = pose
            .at
            .translated((turn * DVec3::from_array(p.at)).to_array());
        scene::Body {
            form,
            at,
            turn: (turn * DQuat::from_array(p.turn)).to_array(),
        }
    };
    solid.parts.iter().map(part).collect()
}
/// Linear.
pub const CANVAS: [f32; 3] = [0.16, 0.26, 0.18];
pub const ROPE: [f32; 3] = [0.6, 0.17, 0.02];
/// Upright, `half` of it on each side of its middle.
pub fn rope(radius: f64, half: f64) -> scene::Form {
    turned(
        &[[0., -half], [radius, -half], [radius, half], [0., half]],
        ROPE,
    )
}
/// A line of points at some distance and height, once around the vertical.
pub fn turned(line: &[[f64; 2]], colour: [f32; 3]) -> scene::Form {
    const AROUND: usize = 10;
    let mut shape = scene::Triangles::default();
    for two in line.windows(2) {
        let first = shape.corners.len() as u32;
        let (wide, up) = (two[1][0] - two[0][0], two[1][1] - two[0][1]);
        for k in 0..=AROUND {
            let (sin, cos) = (std::f64::consts::TAU * k as f64 / AROUND as f64).sin_cos();
            let normal = (DVec3::new(up * cos, -wide, up * sin) / wide.hypot(up))
                .as_vec3()
                .to_array();
            let at =
                |[far, high]: [f64; 2]| DVec3::new(far * cos, high, far * sin).as_vec3().to_array();
            shape
                .corners
                .extend([two[0], two[1]].map(|p| scene::Corner {
                    at: at(p),
                    normal,
                    colour,
                    rough: 0.8,
                    metal: 0.,
                }));
        }
        let quads = (0..AROUND as u32).map(|k| first + 2 * k);
        shape
            .indices
            .extend(quads.flat_map(|k| [k, k + 1, k + 2, k + 2, k + 1, k + 3]));
    }
    scene::Form::Skin(scene::Skin(Arc::new(shape)))
}
/// Both sides of a cloth, 2 mm apart.
pub fn faces(places: &[Vec3A], normals: &[Vec3A], sides: &[[u32; 3]]) -> scene::Form {
    let mut shape = scene::Triangles::default();
    for side in [1f32, -1.] {
        let first = shape.corners.len() as u32;
        shape
            .corners
            .extend(places.iter().zip(normals).map(|(p, n)| scene::Corner {
                at: (*p + 0.001 * side * *n).to_array(),
                normal: (side * *n).to_array(),
                colour: CANVAS,
                rough: 0.9,
                metal: 0.,
            }));
        let facing = |&[a, b, c]: &[u32; 3]| if side > 0. { [a, b, c] } else { [a, c, b] };
        shape
            .indices
            .extend(sides.iter().flat_map(facing).map(|k| first + k));
    }
    scene::Form::Skin(scene::Skin(Arc::new(shape)))
}
pub fn scene() -> Scene {
    let (world, mut tarp) = Tarp::new(true, TOWARDS);
    let graph = Graph {
        axes: [
            "metres per second of wind",
            "newtons at the eyelet that holds most",
        ],
        measured: vec![vec![[3., EYELET.into()], [35., EYELET.into()]]],
        ours: vec![],
    };
    let mut scene = Scene::new(
        world,
        "A tarpaulin over crates in a wind that rises to a storm and passes. One eyelet was left open. At the line an eyelet tears out, and its neighbours have to hold its load as well.",
        f64::INFINITY,
        View {
            middle: Location::new(0., 0.4, 0.),
            range: 6.,
            yaw: 0.9,
            pitch: 0.35,
        },
        graph,
        move |world, seen, dt| {
            let wind = tarp.storm(world, seen.time);
            tarp.go(world, dt, wind);
            tarp.show(world, seen);
            seen.graph.ours.push([wind, tarp.pull(world)]);
            if wind == 0. && tarp.rests(world) || seen.time >= LIMIT {
                seen.lasts = seen.time;
            }
        },
    );
    scene.play.step(&mut scene.world, tick());
    scene
}
