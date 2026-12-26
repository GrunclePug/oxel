//! A 2D game on a slice of the world:
//! `cargo run --release -p oxel-bodies --example flat`.
//!
//! Rapier 2D moves discs and boxes in an upright plane. The plane has no ground
//! of its own. It reads the columns of the 3D world along a line, and what its
//! bodies do to ground and water happens in the 3D world, so whoever stands
//! beside the plane sees the ruts. Its bodies feel the level and the flow of the
//! water and brake it. They do not raise it: `Land::float` is for that. A body has a
//! real thickness across the plane. So its mass is in kg, its forces are in N, and the
//! same laws hold.
//!
//! Copy it into a project and change it. [`Flat`] is all of the coupling.
use oxel_ground::{
    CELL, Contact, Domain, Land, Location,
    systems::{Io, Next, Port, Span, Step, Tape},
};
use rapier2d_f64::prelude as two;

/// Along the plane and up, m.
pub type Two = [f64; 2];

#[derive(Clone, Copy, Debug)]
pub enum Form {
    Disc {
        radius: f64,
    },
    /// Half of its length and of its height.
    Box {
        half: Two,
    },
}
/// Bodies of a 2D engine on a slice of a [`Domain`].
pub struct Flat(Port<Slice>);

struct Slice {
    /// A point of the plane, and its level direction in the world.
    from: Location,
    along: [f64; 3],
    /// Thickness of all bodies, m.
    thick: f64,
    engine: two::PhysicsWorld,
    cast: Vec<Actor>,
    ground: Option<(two::ColliderHandle, Vec<f64>)>,
    /// What ground and water got from the bodies, N s.
    booked: Two,
}
struct Actor {
    handle: two::RigidBodyHandle,
    form: Form,
    /// What turns it, N m.
    drive: f64,
    /// Depth to which it sank in the last tick, m.
    sunk: f64,
    /// Load that the ground has felt of late, N, and how deep it has given way, m.
    bears: f64,
    gave: f64,
}
impl oxel_ground::systems::Keep for Slice {
    fn keep(&mut self, _: &mut Tape) {
        panic!("a slice cannot be saved yet")
    }
}

/// Between two points of the ground, m, and the longest step of the engine, s.
const PITCH: f64 = 0.5 * CELL;
const STEP: f64 = 1. / 240.;
/// The ground feels a blow over this time, s, however short the ticks are.
const FELT: f64 = 1. / 60.;
const WATER: f64 = 1000.;

impl Flat {
    /// A plane through a place, `heading` radians from +Z to +X.
    pub fn join(world: &mut Domain, from: Location, heading: f64, thick: f64) -> Self {
        let mut engine = two::PhysicsWorld::new();
        engine.gravity = two::Vector::ZERO;
        // With more rounds the contacts do not say all that they gave.
        engine.integration_parameters.num_solver_iterations = 1;
        let along = [heading.sin(), 0., heading.cos()];
        let slice = Slice {
            from,
            along,
            thick,
            engine,
            cast: vec![],
            ground: None,
            booked: [0.; 2],
        };
        let (land, gravity) = (world.ground(), world.ports().gravity);
        let graph = world.graph_mut();
        let port = graph.port("slice", "", slice);
        // The step of a tick, right after the pickup and before the water.
        graph.add("slice", Step::new(0), |w| {
            w.rank(Domain::MEET);
            let (slice, land, gravity) = (w.writes(&port), w.writes(&land), w.reads(&gravity));
            move |io: &Io, over: Span| {
                let (mut slice, mut land) = (io.write(&slice), io.write(&land));
                let falls = io.read(&gravity).at(slice.from, 0., over.from)[1];
                slice.step(&mut land, falls, over.dt());
                Next::Again
            }
        });
        Self(port)
    }
    /// Put a body of so many kg/m³ at a place of the plane.
    pub fn add(&self, world: &mut Domain, form: Form, density: f64, at: Two, angle: f64) -> usize {
        let mut slice = world.graph_mut().edit(&self.0);
        let body = two::RigidBodyBuilder::dynamic()
            .translation(two::Vector::from_array(at))
            .rotation(angle);
        let shape = match form {
            Form::Disc { radius } => two::ColliderBuilder::ball(radius),
            Form::Box { half: [x, y] } => two::ColliderBuilder::cuboid(x, y),
        };
        let density = density * slice.thick;
        let (handle, _) = slice
            .engine
            .insert(body, shape.density(density).friction(0.45));
        slice.cast.push(Actor {
            handle,
            form,
            drive: 0.,
            sunk: 0.002,
            bears: 0.,
            gave: 0.,
        });
        slice.cast.len() - 1
    }
    /// Turn a wheel, N m. It lasts until the next call.
    pub fn drive(&self, world: &mut Domain, body: usize, moment: f64) {
        world.graph_mut().edit(&self.0).cast[body].drive = moment;
    }
    /// Where a body is in the plane, and its angle.
    pub fn place(&self, world: &Domain, body: usize) -> (Two, f64) {
        let slice = world.graph().look(&self.0);
        let body = &slice.engine.bodies[slice.cast[body].handle];
        (body.translation().to_array(), body.rotation().angle())
    }
    /// Momentum of all bodies in N s, and what ground and water got from them.
    pub fn books(&self, world: &Domain) -> [Two; 2] {
        let slice = world.graph().look(&self.0);
        let sum = slice.engine.bodies.iter().fold([0.; 2], |[x, y], (_, b)| {
            [x + b.mass() * b.linvel().x, y + b.mass() * b.linvel().y]
        });
        [sum, slice.booked]
    }
    pub fn mass(&self, world: &Domain, body: usize) -> f64 {
        let slice = world.graph().look(&self.0);
        slice.engine.bodies[slice.cast[body].handle].mass()
    }
}

impl Slice {
    /// A place of the plane in the world.
    fn place(&self, [a, up]: Two) -> Location {
        self.from
            .translated([a * self.along[0], up, a * self.along[2]])
    }
    fn step(&mut self, land: &mut Land, falls: f64, dt: f64) {
        self.lay(land);
        let parts = (dt / STEP - 1e-9).ceil().max(1.);
        let h = dt / parts;
        self.engine.integration_parameters.dt = h;
        // What each body did to the ground: impulse, place and reach.
        let mut loads: Vec<Load> = self.cast.iter().map(|_| Load::default()).collect();
        for _ in 0..parts as usize {
            for i in 0..self.cast.len() {
                let (force, moment) = self.swim(land, i, h);
                let Actor { handle, drive, .. } = self.cast[i];
                let body = &mut self.engine.bodies[handle];
                body.reset_forces(false);
                body.reset_torques(false);
                body.add_force(
                    two::Vector::new(force[0], force[1] + falls * body.mass()),
                    true,
                );
                body.add_torque(moment + drive, true);
            }
            self.engine.step();
            self.feel(&mut loads);
        }
        for (i, load) in loads.into_iter().enumerate() {
            self.press(land, i, load, falls.abs(), dt);
        }
    }
    /// The ground under all bodies as a line, if it has changed.
    fn lay(&mut self, land: &mut Land) {
        let places = self.engine.bodies.iter().map(|(_, b)| b.translation().x);
        let (low, high) = places.fold((0_f64, 0_f64), |(a, b), x| (a.min(x), b.max(x)));
        let (first, last) = (
            (low / PITCH).floor() as i64 - 16,
            (high / PITCH).ceil() as i64 + 16,
        );
        // Whole blocks, so that the line does not change with every step.
        let (first, last) = (first.div_euclid(16) * 16, last.div_euclid(16) * 16 + 16);
        let heights: Vec<f64> = (first..=last)
            .map(|i| {
                let at = self.place([i as f64 * PITCH, 0.]);
                land.meet(at, |ground, origin| {
                    let [x, y, z] = at.relative_to(origin);
                    ground.height(x, z) - y
                })
            })
            .collect();
        if self.ground.as_ref().is_some_and(|g| g.1 == heights) {
            return;
        }
        if let Some((old, _)) = self.ground.take() {
            self.engine.remove_collider(old);
        }
        let long = (last - first) as f64 * PITCH;
        let line = two::ColliderBuilder::heightfield(heights.clone(), two::Vector::new(long, 1.))
            .translation(two::Vector::new(first as f64 * PITCH + 0.5 * long, 0.))
            .friction(1.)
            .friction_combine_rule(two::CoefficientCombineRule::Min);
        self.ground = Some((self.engine.insert_collider(line, None), heights));
    }
    /// What the water does to a body, N and N m, column by column.
    fn swim(&mut self, land: &mut Land, i: usize, h: f64) -> (Two, f64) {
        const COLUMNS: usize = 24;
        let body = &self.engine.bodies[self.cast[i].handle];
        let (at, turn, form) = (body.translation(), *body.rotation(), self.cast[i].form);
        let (speed, spin, mass) = (body.linvel(), body.angvel(), body.mass());
        let half = match form {
            Form::Disc { radius } => radius,
            Form::Box { half: [x, y] } => x * turn.re.abs() + y * turn.im.abs(),
        };
        let wide = 2. * half / COLUMNS as f64;
        let mut sum = ([0.; 2], 0.);
        let mut stirs = vec![];
        for k in 0..COLUMNS {
            let arm = -half + (k as f64 + 0.5) * wide;
            let Some([low, high]) = rows(form, turn, arm) else {
                continue;
            };
            let place = self.place([at.x + arm, 0.]);
            let Some(pool) = land.pool(place.cell).filter(|p| p.depth > 0.) else {
                continue;
            };
            let level = pool.bed + pool.depth + pool.others - self.from.local[1];
            let wet = (level - at.y).min(high) - low;
            if wet <= 0. {
                continue;
            }
            let middle = low + 0.5 * wet;
            // The drag of a plate, 1.1 of the pressure of the flow, on its own
            // share of the side and of the bottom, as at the end of the step.
            let flow = pool.flow[0] * self.along[0] + pool.flow[1] * self.along[2];
            let past = [speed.x - spin * middle - flow, speed.y + spin * arm];
            let sides = [wet / COLUMNS as f64, wide].map(|s| 0.55 * WATER * s * self.thick);
            let drag = [0, 1].map(|j| {
                let k = sides[j] * past[j].abs();
                -k * past[j] / (1. + h * k * COLUMNS as f64 / mass)
            });
            let push = [drag[0], drag[1] - WATER * -9.81 * wide * wet * self.thick];
            sum.0 = [sum.0[0] + push[0], sum.0[1] + push[1]];
            sum.1 += arm * push[1] - middle * push[0];
            stirs.push((place.cell, -h * drag[0]));
            self.booked = [self.booked[0] - h * push[0], self.booked[1] - h * push[1]];
        }
        for (cell, j) in stirs {
            land.stir(cell, [j * self.along[0], j * self.along[2]]);
        }
        sum
    }
    /// What the ground bore in the last step of the engine.
    fn feel(&self, loads: &mut [Load]) {
        let Some((line, _)) = self.ground else { return };
        for pair in self.engine.contact_pairs_with(line) {
            let first = pair.collider1 != line;
            let other = if first {
                pair.collider1
            } else {
                pair.collider2
            };
            let Some(body) = self.engine.colliders[other].parent() else {
                continue;
            };
            let Some(i) = self.cast.iter().position(|a| a.handle == body) else {
                continue;
            };
            let sign = if first { -1. } else { 1. };
            for m in pair.solver_manifolds() {
                let normal = m.data.normal * sign;
                let tangent = two::Vector::new(m.data.normal.y, -m.data.normal.x);
                for c in &m.data.solver_contacts {
                    let data = &m.points[c.contact_indices()[0] as usize].data;
                    let arm = if first {
                        data.solver_dp1
                    } else {
                        data.solver_dp2
                    };
                    let rub = tangent * (-sign * data.tangent_impulse[0]);
                    let at = self.engine.bodies[body].translation() + arm;
                    loads[i].points.push((
                        at.to_array(),
                        (normal * data.impulse + rub).to_array(),
                        data.impulse,
                    ));
                    loads[i].normal += normal * data.impulse;
                }
            }
        }
    }
    /// Book the opposite as one load, and let the ground give way.
    fn press(&mut self, land: &mut Land, i: usize, load: Load, falls: f64, dt: f64) {
        let sum = load
            .points
            .iter()
            .fold([0.; 2], |[x, y], p| [x + p.1[0], y + p.1[1]]);
        self.booked = [self.booked[0] - sum[0], self.booked[1] - sum[1]];
        let push: f64 = load.points.iter().map(|p| p.2).sum();
        if push <= 0. {
            return;
        }
        let normal = load.normal.normalize();
        let ahead = two::Vector::new(normal.y, -normal.x);
        let mean = [0, 1].map(|k| load.points.iter().map(|p| p.0[k] * p.2).sum::<f64>() / push);
        let reach = load
            .points
            .iter()
            .map(|p| (two::Vector::from_array(p.0) - two::Vector::from_array(mean)).dot(ahead));
        let [low, high] = reach.fold([0_f64; 2], |[a, b], r| [a.min(r), b.max(r)]);
        // What is round stands on the width that it has at the depth it sank to.
        let round = if let Form::Disc { radius } = self.cast[i].form {
            2. * (2. * radius * self.cast[i].sunk).sqrt()
        } else {
            0.
        };
        // The load in the middle third of what bears.
        let (low, high) = (
            low.max(-2. * high.max(0.005)),
            high.min(-2. * low.min(-0.005)),
        );
        let length = (high - low).max(round).max(0.01);
        let middle = two::Vector::from_array(mean) + ahead * (0.5 * (low + high));
        let world = |v: two::Vector| [v.x * self.along[0], v.y, v.x * self.along[2]];
        let (place, thick) = (self.place(middle.to_array()), self.thick);
        let speed = self.engine.bodies[self.cast[i].handle].linvel().dot(ahead);
        let actor = &mut self.cast[i];
        actor.bears += (push / dt - actor.bears) * (dt / FELT).min(1.);
        let felt = actor.bears;
        // It gives way no faster than the body can follow.
        let most = actor.gave + 0.5 * falls * dt.max(FELT) * dt;
        let contact = Contact {
            normal: world(normal),
            forward: world(ahead),
            impulse: world(two::Vector::new(-sum[0], -sum[1])),
            normal_load: felt,
            pressure: felt / (length * thick),
            slip_speed: speed,
            hub_speed: speed.abs(),
            length,
            width: thick,
            dt,
            ..Contact::default()
        };
        let (sunk, grip) = land.meet(place, |ground, origin| {
            let point = place.relative_to(origin);
            let bears = ground.strength(point[0], point[2], contact.pressure, length.min(thick));
            let sinkage = bears.map_or(0., |s| s.sinkage).min(most);
            ground.apply(Contact {
                point,
                sinkage,
                target_sinkage: Some(sinkage),
                ..contact
            });
            (
                sinkage,
                bears.map_or(0.6, |s| s.shear_pa / contact.pressure),
            )
        });
        let actor = &mut self.cast[i];
        // What slides on comes to ground that has not given way yet.
        actor.gave = sunk * (1. - speed.abs() * dt / length).max(0.);
        actor.sunk = (actor.sunk.powi(2) * sunk.clamp(1e-4, 1.)).cbrt();
        let collider = self.engine.bodies[actor.handle].colliders()[0];
        self.engine.colliders[collider].set_friction(grip);
    }
}
#[derive(Default)]
struct Load {
    /// Place, impulse on the body in N s, and its part along the normal.
    points: Vec<(Two, Two, f64)>,
    normal: two::Vector,
}
/// Lower and upper end of a form at `arm` metres beside its middle.
fn rows(form: Form, turn: two::Rotation, arm: f64) -> Option<Two> {
    match form {
        Form::Disc { radius } => {
            let half = (radius * radius - arm * arm).max(0.).sqrt();
            Some([-half, half])
        }
        Form::Box { half: [x, y] } => {
            // Where an upright line is between both pairs of sides.
            let (c, s) = (turn.re, turn.im);
            let mut ends = [f64::NEG_INFINITY, f64::INFINITY];
            for (half, off, rise) in [(x, c * arm, s), (y, -s * arm, c)] {
                if rise.abs() < 1e-9 {
                    if off.abs() > half {
                        return None;
                    }
                    continue;
                }
                let [a, b] = [(-half - off) / rise, (half - off) / rise];
                ends = [ends[0].max(a.min(b)), ends[1].min(a.max(b))];
            }
            (ends[0] < ends[1]).then_some(ends)
        }
    }
}

#[allow(dead_code)]
fn main() {
    use oxel_ground::{Column, systems::TICK};
    // A bank of dirt that goes down into a pond.
    let ground = |[_, z]: [f64; 2]| Column {
        height: -0.15 * (z - 3.).clamp(0., 12.),
        soil: [0., 0., 0.5, 0.],
        water_level: Some(-0.6),
        ..Column::default()
    };
    let mut world = Domain::new_box(ground, [[-2., -6.], [2., 24.]]);
    let flat = Flat::join(&mut world, Location::new(0.1, 0., 0.), 0., 0.6);
    let wheel = flat.add(
        &mut world,
        Form::Disc { radius: 0.4 },
        500.,
        [-3., 0.42],
        0.,
    );
    let raft = flat.add(
        &mut world,
        Form::Box { half: [0.8, 0.2] },
        300.,
        [16., -0.6],
        0.1,
    );
    flat.drive(&mut world, wheel, -60.);
    for second in 0..12 {
        let ((at, _), (floats, tilt)) = (flat.place(&world, wheel), flat.place(&world, raft));
        let rut = -world.sample(Location::new(0.1, 0., -2.)).height;
        println!(
            "{second:>2} s  wheel at {:.2} m, {:.2} m up  raft at {:.3} m, {tilt:.3} rad  rut {:.1} mm",
            at[0],
            at[1],
            floats[1],
            1e3 * rut
        );
        (0..60).for_each(|_| world.step_empty(TICK, Location::ZERO));
    }
}
