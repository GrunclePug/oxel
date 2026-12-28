//! The promises of a world on its own thread, with a real clock.
use oxel_divide::{Scenario, open};
use oxel_ground::{
    Column, Controls, Domain, Location, Mesh, Stream, TruckPose, View,
    systems::{
        TICK,
        clock::{Frame, Live, Mark, Picture, Simulation},
    },
};
use rayon::{ThreadPool, ThreadPoolBuilder};
use std::{
    cell::Cell,
    sync::{
        Arc, Weak,
        atomic::{AtomicBool, Ordering::Relaxed},
        mpsc::{self, RecvTimeoutError},
    },
    thread::{self, sleep},
    time::{Duration, Instant},
};

enum Order {
    Steer(f64),
    Hold(bool),
    Rescue,
    Restart,
    Break,
}

#[derive(Clone)]
struct Seen {
    /// Every steering order so far, in order of arrival.
    orders: Vec<f64>,
    applied: Controls,
    /// Read from the world itself after this tick.
    tick: u64,
    pose: TruckPose,
    spray: f64,
    bed: f64,
}

struct Game {
    world: Domain,
    controls: Controls,
    held: bool,
    orders: Vec<f64>,
    /// Extra time per step.
    toil: Duration,
    alive: Arc<()>,
}
impl Game {
    fn new() -> Self {
        Self {
            world: open(Scenario::ProvingGround, 42),
            controls: Controls {
                throttle: 1.,
                ..Default::default()
            },
            held: false,
            orders: Vec::new(),
            toil: Duration::ZERO,
            alive: Arc::new(()),
        }
    }
}
fn weight(particles: &[oxel_ground::Particle]) -> f64 {
    particles
        .iter()
        .map(|p| p.position.local[1] + f64::from(p.radius))
        .sum()
}
fn under(pose: &TruckPose) -> Location {
    let [x, z] = pose.position.cell;
    Location {
        chart: 0,
        cell: [x, z],
        local: [0.5 * oxel_ground::CELL, 0., 0.5 * oxel_ground::CELL],
    }
}
impl Simulation for Game {
    type Command = Order;
    type State = Seen;
    type Picture = Stream;
    fn command(&mut self, order: Order) {
        match order {
            Order::Steer(x) => {
                self.controls.steer = x;
                self.orders.push(x);
            }
            Order::Hold(held) => self.held = held,
            Order::Rescue => self.world.rescue(),
            Order::Restart => self.world = open(Scenario::ProvingGround, 42),
            Order::Break => panic!("broken on purpose"),
        }
    }
    fn step(&mut self, dt: f64) -> bool {
        sleep(self.toil);
        if !self.held {
            self.world.step(dt, self.controls);
        }
        !self.held
    }
    fn view(&self) -> View<'_> {
        View {
            world: &self.world,
            centre: self.world.pose().position,
            radius_m: 300.,
            detail: 1,
        }
    }
    fn state(&mut self) -> Seen {
        let pose = self.world.pose();
        Seen {
            orders: self.orders.clone(),
            applied: self.controls,
            tick: self.world.diagnostics().tick,
            pose,
            spray: weight(self.world.particles()),
            bed: self.world.sample(under(&pose)).height,
        }
    }
}

/// Ask for frames at about `hz` until `done` says so.
fn play(
    live: &mut Live<Game>,
    hz: f64,
    mut done: impl FnMut(&Live<Game>, usize) -> bool,
    mut look: impl FnMut(&Frame<'_, Game>),
) {
    let begin = Instant::now();
    for i in 0.. {
        assert!(begin.elapsed().as_secs() < 60, "the world stands still");
        look(&live.frame());
        if done(live, i) {
            return;
        }
        sleep(Duration::from_secs_f64(1. / hz));
    }
}
fn apart(a: Location, b: Location) -> f64 {
    a.relative_to(b).iter().map(|v| v * v).sum::<f64>().sqrt()
}

#[test]
fn every_command_arrives_once_and_in_order_and_the_drive_is_the_same() {
    let mut live = Live::start(Game::new(), || {});
    let mut applied = Vec::new();
    let mut last = None;
    // Far more frames than ticks, several commands in some and none in others.
    let sent = |i: usize| (0..i % 4).map(move |k| ((i * 5 + k) % 21) as f64 / 10. - 1.);
    let mut orders = Vec::new();
    play(
        &mut live,
        700.,
        |live, i| {
            if i < 900 {
                for x in sent(i) {
                    live.send(Order::Steer(x));
                    orders.push(x);
                }
            }
            i >= 1100
        },
        |frame| {
            applied.extend(frame.passed.iter().map(|s| s.applied));
            last = Some(frame.states[1].clone());
        },
    );
    let last = last.unwrap();
    assert_eq!(last.orders, orders);
    assert_eq!(
        applied.len() as u64,
        last.tick,
        "a tick was skipped or shown twice"
    );
    let mut direct = Game::new();
    for controls in applied {
        direct.world.step(TICK, controls);
    }
    let (a, b) = (direct.world.pose(), last.pose);
    assert_eq!(
        (a.position, a.orientation, a.velocity),
        (b.position, b.orientation, b.velocity)
    );
}

#[test]
fn a_frame_never_mixes_two_ticks_and_moves_smoothly_between_them() {
    let mut live = Live::start(Game::new(), || {});
    let mut before: Option<(f64, TruckPose)> = None;
    let mut inside = 0;
    let mut dust = 0;
    play(
        &mut live,
        500.,
        |_, i| i > 1200,
        |f| {
            let [a, b] = f.states;
            assert_eq!(f.picture.diagnostics.tick, b.tick);
            assert_eq!(weight(&f.picture.particles), b.spray);
            dust += f.picture.particles.len();
            let drawn = f.picture.mesh.height_at(under(&b.pose)).unwrap();
            assert!(
                (drawn - b.bed).abs() < 1e-4,
                "ground of another tick, {drawn} for {}",
                b.bed
            );
            assert!(b.tick - a.tick <= 1);
            assert!((0. ..=TICK).contains(&f.lag_s));
            // The pose lies on the way from one tick to the other.
            let whole = apart(a.pose.position, b.pose.position);
            let pose = f.picture.pose(f.blend);
            let part = apart(a.pose.position, pose.position);
            assert!((part - f.blend * whole).abs() < 1e-9);
            inside += usize::from(f.blend > 0.05 && f.blend < 0.95 && whole > 0.01);
            if let Some((time, last)) = before {
                assert!(f.time >= time, "time went back");
                let speed = pose.velocity.iter().map(|v| v * v).sum::<f64>().sqrt();
                let moved = apart(last.position, pose.position);
                assert!(
                    moved <= (speed + 1.) * (f.time - time) + 0.002,
                    "jumped {moved} m"
                );
            }
            before = Some((f.time, pose));
        },
    );
    assert!(inside > 300, "only {inside} frames between ticks");
    assert!(dust > 0, "nothing flew");
}

#[test]
fn a_slow_tick_does_not_delay_a_frame_and_slow_motion_is_reported() {
    let mut live = Live::start(
        Game {
            toil: Duration::from_millis(60),
            ..Game::new()
        },
        || {},
    );
    let mut longest = Duration::ZERO;
    let mut rate = 1.;
    for _ in 0..400 {
        let begin = Instant::now();
        rate = live.frame().pace.rate;
        longest = longest.max(begin.elapsed());
        sleep(Duration::from_millis(4));
    }
    assert!(
        longest < Duration::from_millis(30),
        "a frame waited {longest:?}"
    );
    assert!(rate < 0.4, "rate {rate} with ticks of 60 ms");
}

#[test]
fn nothing_moves_in_a_pause_but_commands_still_count() {
    let mut live = Live::start(Game::new(), || {});
    play(&mut live, 240., |_, i| i > 120, |_| {});
    live.send(Order::Hold(true));
    let mut frames = Vec::new();
    play(
        &mut live,
        240.,
        |_, i| i > 120,
        |f| frames.push((f.time, f.picture.pose(f.blend).position, f.lag_s, f.elapsed)),
    );
    let still = &frames[80..];
    assert!(
        still
            .iter()
            .all(|f| (f.0, f.1) == (still[0].0, still[0].1) && f.2 == 0. && f.3 == 0.)
    );
    live.send(Order::Steer(0.5));
    let mut heard = false;
    play(
        &mut live,
        240.,
        |_, i| i > 40,
        |f| heard |= f.states[1].orders == [0.5],
    );
    assert!(heard);
    live.send(Order::Hold(false));
    let mut end = 0.;
    play(&mut live, 240., |_, i| i > 60, |f| end = f.time);
    assert!(
        end > still[0].0 && end < still[0].0 + 1.,
        "the pause was caught up"
    );
}

#[test]
fn a_rescue_and_a_new_world_are_shown_as_jumps() {
    let mut live = Live::start(Game::new(), || {});
    play(&mut live, 240., |_, i| i > 200, |f| assert!(!f.jumped));
    let mut owner = live.frame().picture.mesh.owner();
    for order in [Order::Rescue, Order::Restart] {
        let new_world = matches!(order, Order::Restart);
        live.send(order);
        // A busy machine takes its time to make a world, so the frames count from the jump.
        let (jumps, mut after) = (Cell::new(0), 0);
        play(
            &mut live,
            240.,
            |_, _| {
                after += jumps.get().min(1);
                after > 200
            },
            |f| {
                if f.jumped {
                    jumps.set(jumps.get() + 1);
                    assert_eq!(f.picture.pose(f.blend).position, f.states[1].pose.position);
                    assert_eq!(f.picture.mesh.owner() != owner, new_world);
                    owner = f.picture.mesh.owner();
                    assert_eq!(f.elapsed, 0.);
                }
                for (mine, tick) in f.picture.treads.iter().zip(0..) {
                    assert!(
                        mine.sector_revision.iter().all(|&r| r <= mine.revision),
                        "wheel {tick}"
                    );
                }
            },
        );
        assert_eq!(jumps.get(), 1);
    }
}

#[test]
fn the_world_waits_while_nobody_looks_and_the_thread_ends_with_its_owner() {
    let game = Game::new();
    let alive: Weak<()> = Arc::downgrade(&game.alive);
    let mut live = Live::start(game, || {});
    sleep(Duration::from_millis(500));
    let mut newest = 0;
    play(
        &mut live,
        240.,
        |_, i| i > 10,
        |f| newest = f.picture.diagnostics.tick,
    );
    assert!(newest < 15, "{newest} ticks ran unseen");
    sleep(Duration::from_millis(300));
    // The thread now waits for room, the hardest moment to stop it.
    let begin = Instant::now();
    drop(live);
    assert!(begin.elapsed() < Duration::from_millis(500));
    assert!(
        alive.upgrade().is_none(),
        "the simulation outlived its owner"
    );
}

#[test]
fn a_look_away_leaves_no_delay_behind() {
    let mut live = Live::start(Game::new(), || {});
    play(&mut live, 240., |_, i| i > 100, |_| {});
    sleep(Duration::from_secs(1));
    // What was ready before the look away is shown first.
    play(&mut live, 240., |_, i| i > 60, |_| {});
    let mut answers: Vec<_> = (1..=5)
        .map(|k| {
            let turn = 0.1 * f64::from(k);
            live.send(Order::Steer(turn));
            let begin = Instant::now();
            loop {
                let frame = live.frame();
                assert!(frame.pace.late_s < 0.5, "{} s late", frame.pace.late_s);
                if frame.states[1].applied.steer == turn {
                    break begin.elapsed();
                }
                assert!(begin.elapsed().as_secs() < 20, "no answer to an order");
                sleep(Duration::from_millis(4));
            }
        })
        .collect();
    answers.sort_unstable();
    assert!(
        answers[2] < Duration::from_millis(150),
        "orders take {answers:?} to show"
    );
}

/// Ground that only the mesh reaches, far from the pickup, gives way.
#[test]
#[should_panic(expected = "no map data here")]
fn a_panic_while_the_ground_is_drawn_reaches_the_owner() {
    static ENDED: AtomicBool = AtomicBool::new(false);
    let ground = |[x, z]: [f64; 2]| {
        assert!(
            !(ENDED.load(Relaxed) && x.hypot(z) > 150.),
            "no map data here"
        );
        Column {
            soil: [0., 0.6, 0., 0.],
            ..Default::default()
        }
    };
    let world = Domain::new_with_pickup(ground);
    let mut live = Live::start(
        Game {
            world,
            ..Game::new()
        },
        || {},
    );
    play(&mut live, 240., |_, i| i > 20, |_| {});
    ENDED.store(true, Relaxed);
    play(&mut live, 240., |_, _| false, |_| {});
}

#[test]
#[should_panic(expected = "broken on purpose")]
fn a_panic_of_the_simulation_reaches_the_owner() {
    let mut live = Live::start(Game::new(), || {});
    live.send(Order::Break);
    play(&mut live, 240., |_, _| false, |_| {});
}

/// The game keeps one pool of rayon for all it does.
struct Pooled(Game, &'static ThreadPool, Mesh);
/// The picture of its world, finished on that pool too.
struct PooledStream(Stream);
impl Picture for PooledStream {
    type View<'a> = (View<'a>, &'static ThreadPool);
    type Patch = (Option<&'static ThreadPool>, <Stream as Picture>::Patch);
    type Sent = <Stream as Picture>::Sent;
    type Draft = <Stream as Picture>::Draft;
    fn take(
        sent: &mut Self::Sent,
        draft: &mut Self::Draft,
        view: Self::View<'_>,
        patch: &mut Self::Patch,
    ) -> Mark {
        patch.0 = Some(view.1);
        Stream::take(sent, draft, view.0, &mut patch.1)
    }
    fn finish(draft: &mut Self::Draft, (pool, patch): &mut Self::Patch) {
        pool.expect("taken before it is finished")
            .install(|| Stream::finish(draft, patch));
    }
    fn new(first: Self::Patch) -> Self {
        Self(Stream::new(first.1))
    }
    fn apply(&mut self, due: &mut [Self::Patch], jumped: bool) {
        for (_, patch) in due {
            self.0.apply(std::slice::from_mut(patch), jumped);
        }
    }
}
impl Simulation for Pooled {
    type Command = Order;
    type State = u64;
    type Picture = PooledStream;
    fn command(&mut self, order: Order) {
        self.0.command(order);
    }
    fn step(&mut self, dt: f64) -> bool {
        self.1.install(|| {
            // One of its own as well, say for a map in the corner.
            let at = self.0.world.pose().position;
            self.0.world.look(at, 60., 0, &mut self.2);
            self.0.step(dt)
        })
    }
    fn state(&mut self) -> u64 {
        self.0.world.diagnostics().tick
    }
    fn view(&self) -> (View<'_>, &'static ThreadPool) {
        // As far as someone sees who zooms out, so that a tick begins
        // while most of the pool is still busy with the mesh.
        let view = View {
            radius_m: 2000.,
            detail: 3,
            ..self.0.view()
        };
        (view, self.1)
    }
}

/// A worker that waits for a part of the mesh may pick up the tick, and the
/// reverse. Neither may then wait for what it has left half done.
#[test]
fn ticks_and_pictures_can_share_the_pool_of_the_game() {
    let games = [2, 3, 8].map(|workers| {
        let pool = ThreadPoolBuilder::new().num_threads(workers).build();
        let pool: &'static ThreadPool = Box::leak(Box::new(pool.unwrap()));
        let (tell, ticks) = mpsc::channel();
        let game = thread::spawn(move || {
            let mut live = Live::start(Pooled(Game::new(), pool, Mesh::default()), || {});
            let mut last = 0;
            while last < 300 {
                let frame = live.frame();
                let tick = *frame.states[1];
                assert_eq!(frame.picture.0.diagnostics.tick, tick);
                if tick > last {
                    last = tick;
                    let _ = tell.send(tick);
                }
                sleep(Duration::from_millis(2));
            }
        });
        (workers, ticks, game)
    });
    for (workers, ticks, game) in games {
        let mut last = 0;
        while last < 300 {
            // Seconds in which this process ran: a machine that measures something else
            // may stop it for minutes.
            let mut next = (0..60).map(|_| ticks.recv_timeout(Duration::from_secs(1)));
            match next.find(|next| *next != Err(RecvTimeoutError::Timeout)) {
                Some(Ok(tick)) => last = tick,
                Some(Err(_)) => break,
                None => panic!("a pool of {workers} hangs at {last}"),
            }
        }
        game.join().unwrap();
    }
}
