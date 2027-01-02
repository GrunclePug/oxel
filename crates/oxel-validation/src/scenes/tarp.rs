//! A tarpaulin over a load, tied down by its eyelets, in a rising wind.
use crate::scenes::{
    Lengths,
    pace::cut,
    scene::{self, Graph, Meadow, Scene, Stand, View},
    skin, tick, ticks,
};
use glam::{DQuat, DVec3, Vec3A};
use oxel_bodies::bolts::mesh;
use oxel_bodies::cloth::{Cloth, Clothes, Fabric, Form, Net, Sheet, To, Weave, cord};
use oxel_bodies::{Bodies, Pose, Shape, Solid};
use oxel_ground::{Column, Domain, Location, Wind, systems::Slot};
use std::{collections::BTreeSet, sync::Arc};

/// Assumed strength of the worn eyelets in the storm regression rig, N.
pub const EYELET: f32 = 120.;
/// Monarflex IcoScaff Clear, reinforced eyelet pull-out resistance in N.
/// Only the eyelet rating is used. The sheet is our heavy canvas.
const RATED: f32 = 300.;
/// Peak wind at 10 m in the hall, m/s. Its magnitude is in the range
/// of category 2 hurricane winds. The ramp is a load case.
const PEAK: f64 = 46.;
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
    /// Those that have torn, in that order.
    tore: Vec<usize>,
    /// When the last of them tore.
    pub gone: Option<f64>,
    kept: Kept,
}
impl Tarp {
    /// Three crates under canvas. The eyelets are tied to pegs once it hangs, and
    /// one of them is left open if somebody was careless.
    pub fn new(open: bool, towards: f64) -> (Domain, Self) {
        Self::with_strength(open, towards, EYELET)
    }
    fn with_strength(open: bool, towards: f64, strength: f32) -> (Domain, Self) {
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
        let kept = Kept {
            canvas: None,
            hem: hem(&net.sides),
            crates: crates.iter().map(|(_, half)| wood(*half)).collect(),
            pegs: vec![],
            knot: ball(1.5 * cord::ROPE, ROPE),
            scrap: ball(0.01, CANVAS),
            ropes: Lengths::new(|half| rope(cord::ROPE, half, ROPE)),
        };
        let mut tarp = Self {
            bodies,
            clothes,
            crates: crates.into(),
            sheet,
            net,
            towards,
            cords: vec![],
            tore: vec![],
            gone: None,
            kept,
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
                .tie(&mut world, sheet, k, To::Place(at), long as f32, strength);
            let steel = tarp.bodies.solid(&world, peg.0).expect("a new peg");
            tarp.kept.pegs.push(stake(&steel));
            tarp.cords.push((peg, vec![]));
        }
        (world, tarp)
    }
    /// A tick in this wind. Whatever tears in it leaves its cord at the peg. The world cuts
    /// a long tick as well, but a cord that tears early in it has to fall from then on.
    pub fn go(&mut self, world: &mut Domain, dt: f64, wind: f64) {
        let (parts, part) = cut(dt, 1. / 60.);
        (0..parts).for_each(|_| self.part(world, part, wind));
    }
    fn part(&mut self, world: &mut Domain, dt: f64, wind: f64) {
        go(world, dt, wind, self.towards);
        let torn: Vec<bool> = self.see(world, |c| c.pins.iter().map(|p| p.torn).collect());
        for (pin, (peg, links)) in self.cords.iter_mut().enumerate() {
            if torn[pin] && links.is_empty() {
                *links = self.clothes.hang(world, &self.bodies, self.sheet, pin, peg);
                if !links.is_empty() {
                    self.tore.push(pin);
                }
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
    /// m/s of the storm in the worn-eyelet rig, `t` seconds after it began.
    pub fn storm(&mut self, world: &Domain, t: f64) -> f64 {
        self.wind(world, t, 35.)
    }
    fn wind(&mut self, world: &Domain, t: f64, peak: f64) -> f64 {
        if self.gone.is_none() && self.torn(world) == self.cords.len() {
            self.gone = Some(t);
        }
        let passes = self
            .gone
            .map_or(f64::INFINITY, |gone| 10. * (gone + LEFT - t));
        (3. + (peak - 3.) * t / 16.)
            .min(peak)
            .min(peak * (PASSED - t) / 7.)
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
    /// The canvas, the crates, the pegs, what goes up from each peg, and the rest of each
    /// torn cord in the order in which they tore. So a cord that tears moves nothing that
    /// was there before it to another place in the list.
    pub fn show(&mut self, world: &Domain) -> Vec<scene::Body> {
        let rev = self.see(world, Cloth::revision);
        let canvas = match &self.kept.canvas {
            Some((kept_rev, body)) if *kept_rev == rev => body.clone(),
            _ => {
                let (mut places, mut normals) = (vec![], vec![]);
                let at = self
                    .clothes
                    .lay(world, self.sheet, &self.net, &mut places, &mut normals)
                    .expect("nobody takes the sheet away");
                let body = scene::Body {
                    form: faces(&places, &normals, &self.net.sides, &self.kept.hem, CANVAS),
                    at,
                    turn: UPRIGHT,
                };
                self.kept.canvas = Some((rev, body.clone()));
                body
            }
        };
        // Where each cord begins and ends, and how long it is.
        let pins = self.see(world, |c| {
            let pin =
                |p: &oxel_bodies::cloth::Pin| (p.arm.as_dvec3(), c.x[p.point], f64::from(p.cord));
            c.pins.iter().map(pin).collect::<Vec<_>>()
        });
        let (bodies, kept) = (&self.bodies, &mut self.kept);
        let put = |form: &scene::Form, slot: Slot| {
            let Pose { at, turn } = bodies.pose(world, slot).expect("a body that is there");
            let form = form.clone();
            scene::Body { form, at, turn }
        };
        let mut all = vec![canvas];
        let crates = self.crates.iter().zip(&kept.crates);
        all.extend(crates.map(|((slot, _), form)| put(form, *slot)));
        for ((peg, _), form) in self.cords.iter().zip(&kept.pegs) {
            all.push(put(form, peg.0));
            all.push(scene::Body {
                form: kept.knot.clone(),
                at: cord::place(world, bodies, *peg),
                turn: UPRIGHT,
            });
        }
        // Half the length of a link.
        let half = |pin: usize| 0.5 * pins[pin].2 / self.cords[pin].1.len() as f64;
        for (pin, (_, links)) in self.cords.iter().enumerate() {
            let at = |p: DVec3| Location::new(p.x, p.y, p.z);
            all.push(match links.first() {
                Some(link) => put(&kept.ropes.of(half(pin)), *link),
                None => kept.ropes.between(at(pins[pin].0), at(pins[pin].1)),
            });
        }
        for pin in &self.tore {
            let (links, half) = (&self.cords[*pin].1, half(*pin));
            let link = kept.ropes.of(half);
            all.extend(links[1..].iter().map(|slot| put(&link, *slot)));
            // The scrap hangs on the end of the last one.
            let mut scrap = put(&kept.scrap, links[links.len() - 1]);
            let end = DQuat::from_array(scrap.turn) * (DVec3::Y * half);
            scrap.at = scrap.at.translated(end.to_array());
            all.push(scrap);
        }
        all
    }
}
const UPRIGHT: [f64; 4] = [0., 0., 0., 1.];
/// Forms that stay as they are, so that the graphics card keeps them too.
struct Kept {
    /// The sheet, keyed by `Cloth::revision` so sleeping frames keep their triangles.
    canvas: Option<(u64, scene::Body)>,
    hem: Vec<[u32; 2]>,
    crates: Vec<scene::Form>,
    pegs: Vec<scene::Form>,
    /// Where a cord goes around its peg, and what of the sheet an eyelet tore out.
    knot: scene::Form,
    scrap: scene::Form,
    ropes: Lengths,
}
fn wood(half: [f64; 3]) -> scene::Form {
    let mut shape = mesh::Shape::default();
    let look = mesh::look([0.42, 0.25, 0.1], 0.8, 0.);
    shape.block(DVec3::ZERO, DVec3::from_array(half), 0.01, look);
    skin(&shape, 1.)
}
/// The steel of a peg.
fn stake(peg: &Solid) -> scene::Form {
    let Shape::Cylinder { radius, half } = peg.parts[0].shape else {
        unreachable!("a peg is round")
    };
    let mut shape = mesh::Shape::default();
    shape.bar(radius, -half, half, 0.2 * radius, 16, mesh::STEEL);
    skin(&shape, 1.)
}
fn ball(radius: f64, colour: [f32; 3]) -> scene::Form {
    turned(&[[0., -radius], [radius, 0.], [0., radius]], colour)
}
/// Linear.
pub const CANVAS: [f32; 3] = [0.16, 0.26, 0.18];
pub const ROPE: [f32; 3] = [0.6, 0.17, 0.02];
/// Upright, `half` of it on each side of its middle.
pub fn rope(radius: f64, half: f64, colour: [f32; 3]) -> scene::Form {
    let line = [[0., -half], [radius, -half], [radius, half], [0., half]];
    turned(&line, colour)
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
/// The sides that only one triangle has, in the direction in which that goes round.
pub fn hem(sides: &[[u32; 3]]) -> Vec<[u32; 2]> {
    let edges = || sides.iter().flat_map(|&[a, b, c]| [[a, b], [b, c], [c, a]]);
    let all: BTreeSet<[u32; 2]> = edges().collect();
    edges().filter(|&[a, b]| !all.contains(&[b, a])).collect()
}
/// Both sides of a cloth, 2 mm apart, closed along its [`hem`]. Light would leak in there.
pub fn faces(
    places: &[Vec3A],
    normals: &[Vec3A],
    sides: &[[u32; 3]],
    hem: &[[u32; 2]],
    colour: [f32; 3],
) -> scene::Form {
    const HALF: f32 = 0.001;
    let corner = |at: Vec3A, normal: Vec3A| scene::Corner {
        at: at.to_array(),
        normal: normal.to_array(),
        colour,
        rough: 0.9,
        metal: 0.,
    };
    let mut shape = scene::Triangles::default();
    for side in [1f32, -1.] {
        let first = shape.corners.len() as u32;
        let all = places.iter().zip(normals);
        shape
            .corners
            .extend(all.map(|(p, n)| corner(*p + HALF * side * *n, side * *n)));
        let facing = |&[a, b, c]: &[u32; 3]| if side > 0. { [a, b, c] } else { [a, c, b] };
        shape
            .indices
            .extend(sides.iter().flat_map(facing).map(|k| first + k));
    }
    for edge in hem {
        let [(a, up), (b, high)] = edge.map(|k| (places[k as usize], HALF * normals[k as usize]));
        // The cloth lies to the left of the edge, so to its right is outside.
        let out = (b - a).cross(up + high).normalize_or_zero();
        let first = shape.corners.len() as u32;
        let four = [a + up, a - up, b - high, b + high];
        shape.corners.extend(four.map(|at| corner(at, out)));
        shape.indices.extend([0, 1, 2, 0, 2, 3].map(|k| first + k));
    }
    scene::Form::Skin(scene::Skin(Arc::new(shape)))
}
pub fn scene() -> Scene {
    let (world, mut tarp) = Tarp::with_strength(true, TOWARDS, RATED);
    let first = tarp.show(&world);
    let graph = Graph {
        axes: ["seconds", "newtons on peak eyelet"],
        measured: vec![vec![[0., RATED.into()], [PASSED + LEFT, RATED.into()]]],
        ours: vec![],
    };
    let start = world.diagnostics().time;
    let mut scene = Scene::new(
        world,
        "Wind rises to 46 m/s. One corner is untied. The line marks the 300 N rating of each eyelet. Watch the load shift when a tie tears.",
        PASSED + LEFT,
        View {
            middle: Location::new(0., 0.4, 0.),
            range: 6.,
            yaw: 0.9,
            pitch: 0.35,
        },
        graph,
        move |world, seen, dt| {
            let t = seen.time;
            let earlier = tarp.tore.len();
            // Sample the rising load at the same time as its force is applied.
            let (parts, part) = cut(dt, 1. / 60.);
            let mut wind = 0.;
            for _ in 0..parts {
                let middle = world.diagnostics().time - start + 0.5 * part;
                wind = tarp.wind(world, middle, PEAK);
                tarp.part(world, part, wind);
            }
            // A torn pin retains its breaking load but no longer carries
            // the sheet. Show it only in the sample where it let go.
            let broken = &tarp.tore[earlier..];
            let live = tarp.pull(world);
            let peak = tarp.see(world, |c| {
                broken.iter().map(|&i| f64::from(c.pins[i].load.length())).fold(live, f64::max)
            });
            let tore = !broken.is_empty();
            seen.gauges = Some([(wind, "m/s wind"), (tarp.torn(world) as f64, "torn")]);
            seen.bodies = tarp.show(world);
            let over = wind == 0. && tarp.rests(world) || t >= seen.lasts - 1e-6;
            seen.graph.record([t, peak], 0.05, over || tore);
            if over {
                seen.lasts = t;
            }
        },
    )
    .cite("Monarflex IcoScaff Clear (eyelet only)")
    .legend("eyelet limit", "peak load")
    .x_bounds(Some(0.), Some(PASSED + LEFT))
    .y_bounds(Some(0.), Some(390.))
    .meadow(Meadow::around([[-4.5; 2], [4.5; 2]], -0.3));
    scene.play.seen.bodies = first;
    scene
}
