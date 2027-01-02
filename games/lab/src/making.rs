//! What takes longer than a frame is made beside the frames, so that the window always
//! answers: the first world with the picture of it, and each world after that.
mod land;
use crate::{
    craft::{Card, ship::Aloft},
    drive::{Desk, chase},
    field::{Command, Field, stays},
    maps::{Map, Site},
    stage,
};
use anyhow::{Result, ensure};
pub use land::{Job, Land};
use oxel_ground::systems::{
    clock::{Live, Simulation},
    cores,
    params::{Configuration, Order},
};
use oxel_scene_render::plants::{Ahead, Nursery};
use std::{
    sync::{
        Arc,
        atomic::{AtomicU8, AtomicU32, AtomicU64, Ordering},
        mpsc::{Receiver, Sender, TryRecvError, channel},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

/// Something that a thread makes. Whoever drops this does not want it any more.
pub struct Making<T>(JoinHandle<T>);
impl<T: Send + 'static> Making<T> {
    pub fn start(name: &str, make: impl FnOnce() -> T + Send + 'static) -> Self {
        // As much room as the main thread has, which did this before.
        let thread = thread::Builder::new().name(name.into()).stack_size(8 << 20);
        Self(thread.spawn(make).expect("the system refused a thread"))
    }
    pub fn is_there(&self) -> bool {
        self.0.is_finished()
    }
    /// Waits for it if it is not there yet. An error is the panic that ended the thread.
    pub fn take(self) -> thread::Result<T> {
        self.0.join()
    }
}

/// What has to be there before the first picture, in the order in which a player reads of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Ground,
    Light,
    Crafts,
    Picture,
}
impl Step {
    const ALL: [Self; 4] = [Self::Ground, Self::Light, Self::Crafts, Self::Picture];
    /// Of the whole start, each.
    pub const SHARE: f32 = 1. / Self::ALL.len() as f32;
}
/// Which of them are done, and when they were, in milliseconds from the start.
pub struct Steps {
    pub land: Land,
    done: AtomicU8,
    at: [AtomicU32; Step::ALL.len()],
    start: Instant,
}
impl Default for Steps {
    fn default() -> Self {
        Self {
            land: Land::default(),
            done: AtomicU8::new(0),
            at: Default::default(),
            start: Instant::now(),
        }
    }
}
impl Steps {
    const SLOT: u8 = 1 << 6;
    const OVER: u8 = 1 << 7;
    /// Opening the save and closing the window can race. Exactly one goes
    /// first, on the same atomic. No other data crosses here.
    pub fn claim_slot(&self) -> bool {
        self.done.fetch_or(Self::SLOT, Ordering::Relaxed) & Self::OVER == 0
    }
    /// Nobody waits for the rest any more. If the world got the slot first,
    /// the window must still join it and its writers.
    pub fn give_up(&self) -> bool {
        self.done.fetch_or(Self::OVER, Ordering::Relaxed) & Self::SLOT != 0
    }
    pub fn are_over(&self) -> bool {
        self.done.load(Ordering::Relaxed) & Self::OVER != 0
    }
    pub fn done(&self, step: Step) {
        let ms = self.start.elapsed().as_millis() as u32;
        self.at[step as usize].store(ms, Ordering::Relaxed);
        self.done.fetch_or(1 << step as u8, Ordering::Relaxed);
    }
    /// What took how long, now that the window shows the world. More than so many seconds
    /// are an error.
    pub fn within(&self, seconds: f32) -> Result<String> {
        let all = self.start.elapsed().as_secs_f32();
        let [ground, light, crafts, picture] =
            (self.at.each_ref()).map(|ms| ms.load(Ordering::Relaxed) as f32 / 1000.);
        let words = format!(
            "The world shows after {all:.2} s: ground at {ground:.2}, light at {light:.2}, \
             crafts at {crafts:.2}, first picture at {picture:.2}"
        );
        ensure!(
            all <= seconds,
            "{words}. No more than {seconds} s were allowed"
        );
        Ok(words)
    }
    /// The first one that is still open, and the share of all that is done.
    pub fn now(&self) -> (Step, f32) {
        let done = self.done.load(Ordering::Relaxed) & !(Self::SLOT | Self::OVER);
        let open = Step::ALL
            .into_iter()
            .find(|&step| done & 1 << step as u8 == 0);
        (
            open.unwrap_or(Step::Picture),
            done.count_ones() as f32 * Step::SHARE,
        )
    }
}

pub type Place = (&'static Map, &'static Site);

/// Where somebody goes, and what they take along.
struct Errand {
    land: Arc<Land>,
    place: Place,
    seed: u32,
    /// What they are in, and what they get into there.
    craft: &'static Card,
    enter: Option<&'static Card>,
    /// Metres of land in sight, and its detail.
    sees: (f64, u8),
    measured: bool,
    /// Which one this is. The old world may start over by itself meanwhile, and counts that,
    /// so each world has epochs of its own.
    number: u64,
    /// For the wood, and so many metres of it, unless it is the one that they are in.
    nursery: Option<Nursery>,
    far: f64,
    /// Tells as soon as there is a wood that hands go on with, or that there is none.
    wood: Sender<Option<Ahead>>,
    /// What they have tuned so far, from the old world.
    tuned: Receiver<Configuration>,
    /// The number of the last errand. An older one is not wanted any more.
    last: Arc<AtomicU64>,
}
impl Errand {
    /// The new world with the ground that its first picture shows.
    fn run(self) -> Option<Live<Field>> {
        let (map, site) = self.place;
        let idle = || self.last.load(Ordering::Relaxed) != self.number;
        // An old world that has ended has nothing to say.
        let tuned = self.tuned.recv().unwrap_or_default();
        if idle() {
            return None;
        }
        let mut field = Field::prepare(
            (map, site),
            self.seed,
            stays(self.craft, site),
            tuned,
            crate::field::Start::Local(&self.land),
        );
        field.measured = self.measured;
        (field.sees, field.report.epoch) = (self.sees, self.number << 32);
        if idle() {
            return None;
        }
        if let Some(card) = self.enter {
            field.command(vec![Command::Enter(card)]);
        }
        self.land.begin(Job::Tick);
        // The first tyre contact must wait for Arrive to open the saved ground.
        if idle() {
            return None;
        }
        // The first look at a ship or at the planet reads all of the planet from the disk.
        let report = field.state();
        let here = &report.crafts[report.helm];
        let around = map.place(site);
        let (mut camera, mut aloft) = (chase(here), Aloft::default());
        aloft.follow(&report.crafts, report.helm, &mut camera, around);
        // Whoever begins on another planet sees none.
        let woods = report.woods.as_ref().filter(|_| !aloft.abroad());
        let begin = |nursery| stage::begin((map, woods), camera.eye(), self.far, nursery);
        // Nobody hears it who wants to go elsewhere by now.
        let _ = self.wood.send(self.nursery.as_ref().and_then(begin));
        self.land.begin(Job::Mesh);
        let live = Live::start(field, cores::near_the_cache);
        self.land.begin(Job::Woods);
        Some(live)
    }
}

/// A world that has just been made.
pub struct Arrival {
    pub place: Place,
    pub live: Live<Field>,
    /// What the player did meanwhile that holds there too.
    pub news: Vec<Command>,
}
type World = Making<Option<Live<Field>>>;
struct Journey {
    land: Arc<Land>,
    place: Place,
    enter: Option<&'static Card>,
    /// Not begun while too many others still end.
    world: Option<World>,
    /// Until it has told of its wood.
    wood: Option<Receiver<Option<Ahead>>>,
    /// Since when it is there and waits for that.
    since: Option<Instant>,
    turns: Vec<Order>,
}
/// So long a world whose ground is there waits for its trees. The others come later, from near
/// to far. A machine that has other things to do would keep the player waiting for seconds.
pub const PATIENCE: Duration = Duration::from_millis(500);
/// So many worlds are made at once at most: the one that is wanted, and one that nobody wants
/// any more but that cannot stop, as on the first visit to the planet.
const AT_ONCE: usize = 2;

/// Makes the place that the player has asked for last, while the old one goes on.
pub struct Travels {
    seed: u32,
    measured: bool,
    nursery: Nursery,
    last: Arc<AtomicU64>,
    journey: Option<Journey>,
    unwanted: Vec<World>,
}
impl Travels {
    pub fn new(seed: u32, measured: bool, nursery: Nursery) -> Self {
        Self {
            seed,
            measured,
            nursery,
            last: Arc::default(),
            journey: None,
            unwanted: vec![],
        }
    }
    /// Sets out for the place that the desk asks for, if it asks for one. `old` is the way to
    /// the world that the player is still in.
    pub fn set_out(&mut self, desk: &mut Desk, old: &Sender<Vec<Command>>) {
        if let Some(place) = desk.reset.take() {
            // Whoever chose a craft of another map gets into it there.
            let enter = desk.enter.take();
            // Somebody who presses the key again does not have to wait from the start again.
            let same = |j: &Journey| j.place == place && (enter.is_none() || j.enter == enter);
            if !self.journey.as_ref().is_some_and(same) {
                let land = desk.leave(place);
                self.last.fetch_add(1, Ordering::Relaxed);
                let journey = Journey {
                    land,
                    place,
                    enter,
                    world: None,
                    wood: None,
                    since: None,
                    turns: vec![],
                };
                let before = self.journey.replace(journey);
                self.unwanted.extend(before.and_then(|j| j.world));
            }
        }
        self.unwanted.retain(|w| !w.is_there());
        if let Some(j) = &mut self.journey
            && j.world.is_none()
            && self.unwanted.len() < AT_ONCE
        {
            let (tell, tuned) = channel();
            let (grows, wood) = channel();
            j.wood = Some(wood);
            // A simulation that has ended reports why in the next frame.
            let _ = old.send(vec![Command::Pack(tell)]);
            // It tells all of them.
            j.turns.clear();
            let errand = Errand {
                land: j.land.clone(),
                place: j.place,
                seed: self.seed,
                craft: desk.craft,
                enter: j.enter,
                sees: (desk.sees(), desk.drawing.quality),
                measured: self.measured,
                number: self.last.load(Ordering::Relaxed),
                far: desk.picture.woods.far,
                nursery: (j.place.0 != desk.map).then(|| self.nursery.clone()),
                wood: grows,
                tuned,
                last: self.last.clone(),
            };
            j.world = Some(Making::start("lab-world", move || errand.run()));
        }
    }
    /// The new world has to hear what the old one is told about parameters, and which craft
    /// the player got into last.
    pub fn note(&mut self, commands: &[Command]) {
        let Some(journey) = &mut self.journey else {
            return;
        };
        for command in commands {
            match command {
                Command::Tune(order) => journey.turns.push(order.clone()),
                Command::Enter(card) => journey.enter = Some(card),
                _ => {}
            }
        }
    }
    /// The wood of the new world or that it has none, once, before that world arrives.
    pub fn wood(&mut self) -> Option<Option<Ahead>> {
        let journey = self.journey.as_mut()?;
        let told = match journey.wood.as_ref()?.try_recv() {
            Err(TryRecvError::Empty) => return None,
            told => told.ok().flatten(),
        };
        journey.wood = None;
        Some(told)
    }
    /// The new world, once it is there and its wood `stands`, or has kept it for too long.
    pub fn arrive(&mut self, desk: &mut Desk, stands: bool) -> Option<Arrival> {
        let there = |j: &mut Journey| {
            let there = j.wood.is_none() && j.world.as_ref().is_some_and(Making::is_there);
            there && (stands || j.since.get_or_insert_with(Instant::now).elapsed() > PATIENCE)
        };
        let journey = self.journey.take_if(there)?;
        let Ok(live) = journey.world?.take() else {
            // The thread has said why. Nobody loses the world that they are in to that.
            eprintln!("{} could not be made", journey.place.0.label);
            desk.leaves = None;
            return None;
        };
        let turns = journey.turns.into_iter().map(Command::Tune);
        Some(Arrival {
            place: journey.place,
            // Only one that is not wanted any more stops on the way.
            live: live?,
            news: turns.chain(journey.enter.map(Command::Enter)).collect(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{game::Game, maps, options::Options};
    use clap::Parser;
    use oxel_ground::systems::params::Value;

    #[test]
    fn a_start_that_takes_too_long_is_an_error_that_says_what_took_so_long() {
        let steps = Steps::default();
        for step in Step::ALL {
            steps.done(step);
        }
        assert!(steps.within(60.).unwrap().contains("ground at 0.0"));
        thread::sleep(Duration::from_millis(5));
        let late = steps.within(0.001).unwrap_err().to_string();
        assert!(late.contains("light at"), "{late}");
        assert!(late.contains("No more than 0.001 s"), "{late}");
    }

    const POWER: &str = "boat/engine/total power";
    fn place(map: &str, site: &str) -> Place {
        let map = maps::find(map).unwrap();
        (map, map.site(Some(site)).unwrap())
    }
    /// A player in the pickup, and the world they are in.
    fn start() -> (Game, Field) {
        let opts = Options::parse_from(["test", "--map", "grounds"]);
        let site = opts.site().unwrap();
        let mut field = Field::new(opts.map, site, opts.seed, None);
        (Game::new(&opts, site, &mut field), field)
    }
    fn travels() -> Travels {
        let nursery = Nursery::default();
        nursery.opens(false);
        Travels::new(42, false, nursery)
    }
    #[test]
    fn a_world_does_not_wait_for_its_wood_for_ever() {
        let (mut game, mut field) = start();
        let (old, heard) = channel();
        let (mut travels, desk) = (travels(), &mut game.desk);
        for stands in [true, false] {
            desk.reset = Some(place("grounds", "sand"));
            travels.set_out(desk, &old);
            heard.try_iter().for_each(|all| field.command(all));
            let there = |t: &Travels| {
                let world = t.journey.as_ref().and_then(|j| j.world.as_ref());
                world.is_some_and(Making::is_there)
            };
            while !there(&travels) {
                thread::sleep(Duration::from_millis(5));
            }
            // It says first that nothing grows there.
            assert!(travels.arrive(desk, stands).is_none() && travels.wood().is_some());
            let there = Instant::now();
            let first = travels.arrive(desk, stands).is_some();
            assert_eq!(first, stands);
            while !first && travels.arrive(desk, false).is_none() {
                thread::sleep(Duration::from_millis(5));
            }
            assert!(stands || there.elapsed() >= PATIENCE);
        }
    }
    fn wait(travels: &mut Travels, desk: &mut Desk) -> Arrival {
        loop {
            travels.wood();
            if let Some(new) = travels.arrive(desk, true) {
                return new;
            }
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn the_starting_wheel_loads_before_the_first_contact() {
        use crate::field::Files;
        use oxel_ground::{Brush, Tool};

        let dir = tempfile::tempdir().unwrap();
        let files = |previous| Files::at(dir.path(), previous);
        let (mut game, mut field) = start();
        let home = (game.desk.map, game.desk.site);
        field.arrive(files(None));
        assert!(field.world.store_enabled());
        let wheel = field.world.pose().wheels[0].position;
        let before = field.world.sample(wheel).height;
        let brush = Brush {
            tool: Tool::Excavate,
            ..Brush::default()
        };
        field.world.brush(wheel, brush, 0.25);
        let dug = field.world.sample(wheel).height;
        assert!(dug < before - 0.01);

        // Leave the map and come back through the desktop's real background builder.
        let away = place("hall", "dam-break-box");
        field.command(vec![Command::Reset(away.0, away.1)]);
        game.arrive(away);
        let (old, heard) = channel();
        let mut travels = travels();
        game.desk.reset = Some(home);
        travels.set_out(&mut game.desk, &old);
        field.command(heard.recv().unwrap());
        let mut new = wait(&mut travels, &mut game.desk);
        assert_eq!(new.live.frame().picture.diagnostics.time, 0.);
        let farewell = Making::start("test-farewell", move || drop(field));
        new.news.push(Command::Arrive(files(Some(farewell))));
        let (sent, ready) = channel();
        new.news.push(Command::Pack(sent));
        new.live.send(new.news);

        // Frames release the simulation thread when it gets ahead of the window.
        let end = Instant::now() + Duration::from_secs(30);
        let tuned = loop {
            new.live.frame();
            match ready.recv_timeout(Duration::from_millis(16)) {
                Ok(config) => break config,
                Err(e) => assert!(
                    e == std::sync::mpsc::RecvTimeoutError::Timeout && Instant::now() < end,
                    "{e}"
                ),
            }
        };
        drop(new.live);
        let mut reopened = Field::pending(home.0, home.1, 42, None, tuned);
        reopened.command(vec![Command::Arrive(files(None))]);
        assert!(reopened.world.store_enabled());
        let saved = reopened.world.sample(wheel).height;
        assert!(
            saved < (before + dug) * 0.5,
            "{before} to {dug}, reopened at {saved}"
        );
    }

    #[test]
    fn closing_either_prevents_the_first_save_or_waits_for_it() {
        let first = Steps::default();
        assert!(!first.give_up());
        assert!(!first.claim_slot());
        let second = Steps::default();
        assert!(second.claim_slot());
        assert!(second.give_up());
        for start in [first, second] {
            assert!(start.are_over());
            assert_eq!(start.now(), (Step::Ground, 0.));
        }
    }
    #[test]
    fn steps_count_up_to_the_first_picture_also_when_nobody_waits() {
        let steps = Steps::default();
        steps.done(Step::Light);
        assert_eq!(steps.now(), (Step::Ground, 0.25));
        steps.done(Step::Ground);
        assert_eq!(steps.now(), (Step::Crafts, 0.5));
        assert!(!steps.are_over());
        steps.give_up();
        assert!(steps.are_over());
    }
    #[test]
    fn whoever_asks_twice_comes_to_the_last_place() {
        let (mut game, mut field) = start();
        let (old, heard) = channel();
        let desk = &mut game.desk;
        let mut travels = travels();
        let tune = |power| Command::Tune(Order::Set(POWER.into(), Value::Number(power)));
        field.command(vec![tune(3e5)]);
        for to in [place("snow", "start"), place("hall", "wheel")] {
            desk.reset = Some(to);
            travels.set_out(desk, &old);
            // The old world goes on, and what one turns there holds in the new one.
            travels.note(&[tune(4e5)]);
            assert!(desk.map.key == "grounds" && desk.bound() == to);
        }
        // Not before the old world has said what was tuned.
        assert!(travels.arrive(desk, true).is_none());
        heard.try_iter().for_each(|all| field.command(all));
        let new = wait(&mut travels, desk);
        assert_eq!(new.place, place("hall", "wheel"));
        assert_eq!(new.news.len(), 1);
        let mut live = new.live;
        let report = live.frame().states[1].clone();
        assert_eq!((report.map, report.epoch), (new.place.0, 2 << 32));
        // Nobody parks a pickup in that place, so they have the wheel at hand.
        assert_eq!(report.crafts[report.helm].card.key, "wheel");
        assert!(travels.arrive(desk, true).is_none() && travels.journey.is_none());
    }
    /// It would never end for somebody who holds the key down.
    #[test]
    fn the_same_place_asked_for_again_does_not_begin_again() {
        let (mut game, _) = start();
        let (old, heard) = channel();
        let mut travels = travels();
        for _ in 0..3 {
            game.desk.reset = Some(place("grounds", "sand"));
            travels.set_out(&mut game.desk, &old);
        }
        assert_eq!(travels.last.load(Ordering::Relaxed), 1);
        assert_eq!(heard.try_iter().count(), 1);
    }
    #[test]
    fn a_craft_of_another_map_waits_there() {
        let (mut game, mut field) = start();
        let (old, heard) = channel();
        let mut travels = travels();
        game.desk.reset = Some(place("lake", "slip"));
        game.desk.enter = Card::find("lander");
        travels.set_out(&mut game.desk, &old);
        assert!(game.desk.enter.is_none());
        heard.try_iter().for_each(|all| field.command(all));
        // Its trees are begun long before it is there.
        let wood = loop {
            if let Some(wood) = travels.wood() {
                break wood;
            }
            thread::sleep(Duration::from_millis(5));
        };
        assert!(wood.is_some() && travels.wood().is_none());
        let mut live = wait(&mut travels, &mut game.desk).live;
        let report = live.frame().states[1].clone();
        assert_eq!(report.crafts[report.helm].card.key, "lander");
    }
    /// Each click made a whole world, and the one that was wanted came last of all.
    #[test]
    fn many_places_in_a_row_make_few_worlds() {
        let (mut game, _) = start();
        let (old, heard) = channel();
        let desk = &mut game.desk;
        let mut travels = travels();
        for site in ["dirt", "gravel", "sand", "mud", "wet-sand", "flooded"] {
            desk.reset = Some(place("grounds", site));
            travels.set_out(desk, &old);
            assert!(travels.unwanted.len() <= AT_ONCE);
        }
        // Nobody has answered them so far.
        let asked: Vec<_> = heard.try_iter().collect();
        assert_eq!(asked.len(), AT_ONCE);
        drop(asked);
        let new = loop {
            travels.set_out(desk, &old);
            heard.try_iter().for_each(drop);
            travels.wood();
            if let Some(new) = travels.arrive(desk, true) {
                break new;
            }
            thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(new.place, place("grounds", "flooded"));
    }
    /// The world that comes had them in the craft of before.
    #[test]
    fn who_changes_craft_on_the_way_is_in_that_one_there() {
        let (mut game, _) = start();
        let (old, heard) = channel();
        let mut travels = travels();
        game.desk.reset = Some(place("grounds", "sand"));
        travels.set_out(&mut game.desk, &old);
        let boat = Card::find("boat").unwrap();
        travels.note(&[Command::Enter(boat)]);
        drop(heard);
        let new = wait(&mut travels, &mut game.desk);
        assert!(matches!(new.news[..], [Command::Enter(card)] if card == boat));
    }
    #[test]
    fn two_steps_in_the_hall_lead_two_experiments_on() {
        let (mut game, _) = start();
        let desk = &mut game.desk;
        let hall = maps::find("hall").unwrap();
        (desk.map, desk.site) = (hall, &hall.sites[0]);
        for next in &hall.sites[1..3] {
            desk.step_aside(1);
            let to = desk.reset.take().unwrap();
            assert_eq!(to.1, next);
            desk.leave(to);
        }
    }
}
