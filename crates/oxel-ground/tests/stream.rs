//! The promises of a world on its own thread, with a real clock.
use oxel_ground::divide::{Scenario, open};
use oxel_ground::{
    Column, Controls, Domain, Mesh, Stream, TruckPose, View,
    systems::{
        TICK,
        clock::{Frame, Live, Mark, Picture, Simulation},
    },
};
use rayon::{ThreadPool, ThreadPoolBuilder};
use std::{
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
}

struct Game {
    world: Domain,
    controls: Controls,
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
            orders: Vec::new(),
            toil: Duration::ZERO,
            alive: Arc::new(()),
        }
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
            Order::Break => panic!("broken on purpose"),
        }
    }
    fn step(&mut self, dt: f64) -> bool {
        sleep(self.toil);
        self.world.step(dt, self.controls);
        true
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
