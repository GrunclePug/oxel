//! An engine of your own in a world:
//! `cargo run --release -p oxel-bodies --example guest`.
//!
//! This one knows balls and nothing else, in a hundred lines. It stands for
//! whatever a project has already: another solver in Rust, or one behind a C
//! interface. An engine has to do four things to belong to a world:
//!
//! 1. Give each body a slot in `Ports::bodies`, and show there after each step
//!    where it is, how it moves and how it answers a push.
//! 2. Take what others gave from `Ports::pushes`.
//! 3. Press on the ground through [`Domain::ground`] and book there the opposite of
//!    what the ground gives.
//! 4. Step as one system of the graph, at the rank [`Domain::MEET`].
//!
//! Then ropes, the bodies of `oxel-bodies` and everything else that speaks
//! through the ports works with it.
use oxel_ground::{
    CELL, Contact, Domain, Land, Location,
    systems::{Body, Io, Next, Port, Push, Slot, Span, Step, TICK, Tape},
};
use oxel_systems::math::*;

/// The engine: balls, each on its own.
#[derive(Default)]
struct Engine {
    balls: Vec<Ball>,
    /// What the ground got from them, N s.
    booked: Vec3,
}
struct Ball {
    slot: Slot,
    radius: f64,
    mass: f64,
    at: Location,
    turn: Quat,
    velocity: Vec3,
    spin: Vec3,
    /// Shear over pressure that the ground bears under it, what it takes to roll there
    /// over the load, and how far it sank, m.
    grip: f64,
    roll: f64,
    sunk: f64,
    /// Load that the ground has felt of late, N, and how deep it has given way, m.
    bears: f64,
    gave: f64,
}
/// The ground feels a blow over this time, s, however short the ticks are.
const FELT: f64 = 1. / 60.;
impl oxel_ground::systems::Keep for Engine {
    fn keep(&mut self, _: &mut Tape) {
        panic!("these balls cannot be saved yet")
    }
}
impl Ball {
    /// The first of the four.
    fn show(&self) -> Body {
        let ([x, y, z], [a, b, c]) = (self.velocity, self.spin);
        let ease = [
            1. / self.mass,
            2.5 / (self.mass * self.radius * self.radius),
        ];
        let mobility =
            std::array::from_fn(|r| std::array::from_fn(|s| if r == s { ease[r / 3] } else { 0. }));
        Body {
            at: self.at,
            turn: self.turn,
            twist: [x, y, z, a, b, c],
            mobility,
            free: [0.; 6],
        }
    }
    fn give(&mut self, impulse: Vec3, moment: Vec3) {
        self.velocity = add(self.velocity, scale(impulse, 1. / self.mass));
        self.spin = add(
            self.spin,
            scale(moment, 2.5 / (self.mass * self.radius * self.radius)),
        );
    }
    /// Of the square on which it stands, m.
    fn side(&self) -> f64 {
        2. * (2. * self.radius * self.sunk).sqrt().max(0.01)
    }
    /// One step on the ground. The answer is what it bore, N s.
    fn step(&mut self, land: &mut Land, falls: Vec3, h: f64) -> Vec3 {
        // A spring under the width on which it stands, so stiff that it gives far less
        // than the soil, and damping that lets nothing bounce. Whoever has contacts
        // already uses those.
        self.velocity = add(self.velocity, scale(falls, h));
        let normal = land.meet(self.at, |ground, origin| {
            ground
                .sample(
                    self.at.relative_to(origin)[0],
                    self.at.relative_to(origin)[2],
                )
                .normal
        });
        let foot = self.at.translated(scale(normal, -self.radius));
        let gap = land.meet(foot, |ground, origin| {
            let [x, y, z] = foot.relative_to(origin);
            (y - ground.height(x, z)) * normal[1]
        });
        let stiff = 1e8 * self.side().powi(2);
        let damp = 2. * (stiff * self.mass).sqrt();
        // The force at the end of the step, so that no stiffness is too much.
        let speed = dot(self.velocity, normal);
        let push = h * (-stiff * gap - (h * stiff + damp) * speed)
            / (1. + h * (h * stiff + damp) / self.mass);
        let mut sum = [0.; 3];
        if gap < 0. && push > 0. {
            let arm = scale(normal, -self.radius);
            let slip = add(self.velocity, cross(self.spin, arm));
            let slip = sub(slip, scale(normal, dot(slip, normal)));
            // It meets 2/7 of the mass of a ball there.
            let rub = (norm(slip) * self.mass / 3.5).min(self.grip * push);
            sum = sub(scale(normal, push), scale(unit_or(slip, X), rub));
            self.give(sum, cross(arm, sum));
            // Soft ground piles up in front of it.
            let holds = (self.roll * push * self.radius)
                .min(0.4 * self.mass * self.radius.powi(2) * norm(self.spin));
            self.give([0.; 3], scale(unit_or(self.spin, X), -holds));
        }
        self.at = self.at.translated(scale(self.velocity, h));
        self.turn = normalized(compose(increment(self.spin, h), self.turn));
        sum
    }
    /// The third: what the ground bore in a tick goes to the ground, in one load.
    fn press(&mut self, land: &mut Land, sum: Vec3, falls: Vec3, dt: f64) {
        let normal = unit_or(sum, Y);
        self.bears += (dot(sum, normal) / dt - self.bears) * (dt / FELT).min(1.);
        let load = self.bears;
        // It gives way no faster than the ball can follow.
        let most = self.gave + 0.5 * norm(falls) * dt.max(FELT) * dt;
        let foot = self.at.translated(scale(normal, -self.radius));
        land.meet(foot, |ground, origin| {
            let point = foot.relative_to(origin);
            // The width follows from the depth, and the depth from the pressure on it.
            for _ in 0..8 {
                let (side, pressure) = (self.side(), load / self.side().powi(2));
                let bears = ground.strength(point[0], point[2], pressure, side);
                (self.grip, self.roll) =
                    bears.map_or((0.6, 0.), |s| (s.shear_pa / pressure, s.rolling));
                self.sunk =
                    (self.sunk.powi(2) * bears.map_or(1e-4, |s| s.sinkage).clamp(1e-4, 1.)).cbrt();
            }
            self.sunk = self.sunk.min(most);
            let side = self.side();
            // Where it rolls on, the ground has not given way yet.
            self.gave = self.sunk * (1. - norm(self.velocity) * dt / side).max(0.);
            ground.apply(Contact {
                point,
                normal,
                forward: unit_or(cross(X, normal), Z),
                impulse: scale(sum, -1.),
                normal_load: load,
                pressure: load / (side * side),
                sinkage: self.sunk,
                target_sinkage: Some(self.sunk),
                length: side,
                width: side,
                hub_speed: norm(self.velocity),
                dt,
                ..Contact::default()
            });
        });
    }
}

/// The engine as a part of one [`Domain`].
pub struct Balls(Port<Engine>);
impl Balls {
    pub fn join(world: &mut Domain) -> Self {
        let (ports, land) = (world.ports(), world.ground());
        let graph = world.graph_mut();
        let port = graph.port("balls", "", Engine::default());
        // The fourth.
        graph.add("balls", Step::new(0), |w| {
            w.rank(Domain::MEET);
            let (engine, land, gravity) =
                (w.writes(&port), w.writes(&land), w.reads(&ports.gravity));
            let (look, pushes) = (w.writes(&ports.bodies), w.takes(&ports.pushes));
            move |io: &Io, over: Span| {
                let (mut engine, mut land) = (io.write(&engine), io.write(&land));
                let (mut look, mut pushes) = (io.write(&look), io.take(&pushes));
                let (dt, mut booked) = (over.dt(), engine.booked);
                // Its longest step is 1/240 s.
                let parts = (dt * 240. - 1e-9).ceil().max(1.);
                for ball in &mut engine.balls {
                    // The second.
                    let mut given = Push::default().six;
                    pushes.take(ball.slot, over, |_, more| {
                        (0..6).for_each(|k| given[k] += more.six[k])
                    });
                    let [x, y, z, a, b, c] = given;
                    ball.give([x, y, z], [a, b, c]);
                    let falls = io.read(&gravity).at(ball.at, 0., over.from);
                    let sum = (0..parts as usize).fold([0.; 3], |sum, _| {
                        add(sum, ball.step(&mut land, falls, dt / parts))
                    });
                    booked = sub(booked, sum);
                    if sum != [0.; 3] {
                        ball.press(&mut land, sum, falls, dt);
                    }
                    if let Some((_, now)) = look.step(ball.slot, over) {
                        now[0] = ball.show();
                    }
                }
                engine.booked = booked;
                Next::Again
            }
        });
        Self(port)
    }
    pub fn add(
        &self,
        world: &mut Domain,
        radius: f64,
        mass: f64,
        at: Location,
        velocity: Vec3,
    ) -> Slot {
        let ports = world.ports();
        let graph = world.graph_mut();
        let slot = graph.edit(&ports.bodies).enter(vec![Body::default()]);
        let ball = Ball {
            slot,
            radius,
            mass,
            at,
            turn: IDENTITY,
            velocity,
            spin: [0.; 3],
            grip: 0.6,
            roll: 0.,
            sunk: 0.002,
            bears: 0.,
            gave: 0.,
        };
        graph.edit(&ports.bodies).set(slot, vec![ball.show()]);
        graph.edit(&self.0).balls.push(ball);
        slot
    }
    /// What the ground got from all of them, N s.
    pub fn booked(&self, world: &Domain) -> Vec3 {
        world.graph().look(&self.0).booked
    }
}

fn main() {
    use oxel_bodies::{Bodies, Pose, Shape, Solid};
    use oxel_ground::Column;
    let dirt = |_: [f64; 2]| Column {
        soil: [0., 0., 0.4, 0.],
        ..Column::default()
    };
    let mut world = Domain::new_box(dirt, [[-8. * CELL; 2], [24. * CELL; 2]]);
    let (balls, bodies) = (Balls::join(&mut world), Bodies::join(&mut world));
    let ball = balls.add(
        &mut world,
        0.3,
        200.,
        Location::new(0., 0.32, 0.),
        [4., 0., 0.],
    );
    // Now Rapier's crates know the ball, and it gets what they give.
    let pieces = world.ports().pieces;
    world
        .graph_mut()
        .edit(&pieces)
        .set(ball, Solid::new(Shape::ball(0.3), 1.).pieces());
    let wood = Solid::new(Shape::cuboid([0.3; 3]), 400.);
    let one = bodies.add(&mut world, wood, Pose::at(Location::new(2.5, 0.301, 0.05)));
    for tenth in 0..20 {
        let seen = world
            .graph()
            .look(&world.ports().bodies)
            .last(ball)
            .expect("the ball is there")[0];
        let [x, y, _] = seen.at.relative_to(Location::ZERO);
        let crate_ = bodies
            .pose(&world, one)
            .expect("the crate is there")
            .at
            .relative_to(Location::ZERO);
        println!(
            "{:.1} s  ball at {x:.2} m, {y:.3} m up, {:.2} m/s  crate at {:.2} m",
            0.1 * f64::from(tenth),
            seen.twist[0],
            crate_[0]
        );
        (0..6).for_each(|_| world.step_empty(TICK, Location::ZERO));
    }
}
