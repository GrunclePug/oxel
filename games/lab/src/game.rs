//! The player's side of the lab: camera, cursor, settings and what the
//! instruments show. It sends commands to the [`Field`] and never touches the
//! world, except for the events of a replay.
use crate::{
    chase::Chase,
    craft::{Card, Shown, coats::TrunkCoat, ship::Aloft},
    drive::{Desk, NEAREST, chase},
    field::{Command, Field, Files, Footing, Orders, Report, Start},
    lookout::{Lookout, Mount},
    making::{Land, Place},
    maps::Site,
    maps::things,
    moved::MOVED,
    options::{self, Options, WatchInput},
    pilot::{Driver, Flight, Watch},
    sight::{Along, Sight},
    tuning, weather,
};
use anyhow::{Result, bail};
use glam::{DQuat, DVec3};
use oxel_ground::{
    Diagnostics, Falling, Imprints, Location, Mesh, Particle, Tool, TruckPose,
    foam::Shown as Foam,
    sky::{Lately, outlook::Clouds},
    swell::Picture as Swell,
    systems::{
        clock::{Frame, Simulation},
        params::{Fault, Order, Value, moved, unit},
    },
};
use oxel_ground_render::{
    Scene, Settings, Skylight,
    camera::{Lens, Orbit, Subject},
};
use oxel_plants::woods;
use std::{f64::consts::TAU, iter::zip, sync::Arc};

oxel_ground::systems::params! {
    /// Interpolation buffer reserved at driving speeds so a single late step does not
    /// exhaust poses, while adding no control delay when standing or maneuvering slowly.
    #[derive(Clone, Copy, Debug)]
    pub struct Pacing {
        /// Speed below which no extra interpolation buffer is added.
        pub start: f64 = 5., "reserve start speed" [0.0..=20., "m/s", 0.5];
        /// Speed span over which the driving reserve ramps to full strength.
        pub span: f64 = 10., "reserve speed span" [1.0..=30., "m/s", 0.5];
        /// Minimum interpolation room at full driving speed.
        pub floor: f64 = 0.062, "driving reserve floor" [0.0..=0.2, "s", 0.002];
        /// Extra headroom above the measured tick delay at full driving speed.
        pub headroom: f64 = 0.030, "driving reserve headroom" [0.0..=0.1, "s", 0.002];
    }
}

pub struct Game {
    pub desk: Desk,
    pub(crate) last_save: crate::field::LastSave,
    pub offline: bool,
    pub notice: Option<&'static str>,
    pub anchor: Location,
    pub probe: Option<Location>,
    pub probes: Vec<Location>,
    pub cursor: Option<Location>,
    scripted: Option<Location>,
    /// It only clicks there, and holds no button.
    clicks: bool,
    /// Who drives and who looks on in a film.
    driver: Option<Driver>,
    flight: Option<Flight>,
    bystander: Option<Watch>,
    /// The shown moment: the pickup in all its parts, and every craft.
    pub pose: TruckPose,
    pub crafts: Vec<Shown>,
    pub helm: usize,
    pub woods: Option<woods::Seen>,
    pub tree_coats: Arc<[TrunkCoat]>,
    pub things: Option<things::Seen>,
    pub footing: Option<Footing>,
    /// The sky over the world, where weather passes.
    sky: Option<weather::Seen>,
    falling: Falling,
    /// As of the newest tick.
    clouds: Clouds,
    show_clouds: bool,
    /// What the player turned about them.
    heaven: weather::Tuning,
    changes: Option<std::sync::Arc<oxel_ground::sky::billows::bricks::Changes>>,
    /// Share of the land around that is white.
    white: f64,
    /// Downward gravity of the place, m/s².
    gravity: f64,
    /// What the weather did to the ground, as of the moment that shows.
    pub lately: Lately,
    /// The planet around a ship.
    pub aloft: Aloft,
    /// Whether the picture may wait for all of the planet that is in it.
    pub patient: bool,
    /// Which craft of which world the camera followed last, and how often that
    /// one had been put somewhere.
    seen: (u64, &'static Card, u64),
    /// Where that was.
    place: &'static Site,
    /// Seconds left of the camera's way from one craft to the next.
    glide: f64,
    chase: Chase,
    sight: Sight,
    /// Latest solid obstacles, craft motion, and step duration for bystander sight checks.
    solid: std::sync::Arc<[crate::sight::Obstacle]>,
    along: Along,
    step_s: f64,
    lookout: Lookout,
    pub diagnostics: Diagnostics,
    time: f64,
    lag_s: f64,
    cut: bool,
}
/// Turns parameters now, those of the window and those of the world.
fn turn(order: Order, desk: &mut Desk, field: &mut Field) -> Vec<Fault> {
    let mut faults = desk.turn(order);
    for order in desk.turns.drain(..) {
        faults.extend(field.tune(&order));
    }
    faults
}
impl Game {
    pub fn new(args: &Options, site: &'static Site, field: &mut Field) -> Self {
        let report = field.state();
        let here = &report.crafts[report.helm];
        let mut game = Self {
            offline: false,
            notice: None,
            last_save: Default::default(),
            desk: Desk::new(args, site, here),
            crafts: Vec::new(),
            helm: 0,
            woods: None,
            tree_coats: Arc::new([]),
            things: None,
            footing: None,
            sky: None,
            falling: Falling::default(),
            clouds: Clouds::default(),
            show_clouds: true,
            heaven: Default::default(),
            changes: None,
            white: 0.,
            gravity: oxel_ground::systems::STANDARD_GRAVITY,
            lately: Lately::default(),
            aloft: Aloft::default(),
            patient: false,
            seen: (report.epoch, here.card, here.placed),
            place: site,
            glide: 0.,
            chase: Chase::default(),
            sight: Sight::default(),
            solid: std::sync::Arc::default(),
            along: Along {
                from: (Location::ZERO, DQuat::IDENTITY),
                to: (Location::ZERO, DQuat::IDENTITY),
            },
            step_s: 0.,
            lookout: Lookout::default(),
            anchor: Location::ZERO,
            probe: None,
            probes: Vec::new(),
            cursor: None,
            scripted: None,
            clicks: false,
            driver: None,
            flight: None,
            bystander: None,
            pose: TruckPose::default(),
            diagnostics: Diagnostics::default(),
            time: 0.,
            lag_s: 0.,
            cut: true,
        };
        game.watch(field, 0.);
        game
    }
    /// The first report already obeys the switches. In particular, disabled
    /// coats must never start packing surfaces while the window opens.
    pub fn start(
        opts: &Options,
        site: &'static Site,
        window: Option<(&tuning::Habits, &Land)>,
    ) -> Result<(Self, Field)> {
        let saved = opts
            .configuration
            .as_deref()
            .map(tuning::named)
            .transpose()?;
        let joining = opts.join.is_some() || opts.together;
        let start = match window {
            Some((_, land)) if joining => Start::Joining(land),
            Some((_, land)) => Start::Local(land),
            None => Start::Replay,
        };
        let settings = saved
            .clone()
            .or_else(|| window.map(|(habits, _)| habits.features()))
            .unwrap_or_default();
        let mut field = Field::prepare((opts.map, site), opts.seed, opts.craft, settings, start);
        if joining {
            let film = if opts.headless {
                opts.players
                    .unwrap_or(if opts.seat.is_some() { 2 } else { 1 })
            } else {
                0
            };
            let map = crate::join::menu::scene(opts.map.key)?.map;
            let kind = crate::join::menu::craft(opts.craft.map_or("pickup", |c| c.key), map)?;
            // Initial map construction can take longer than the idle
            // lifetime of an empty host. Elect it only when ready to dial.
            let at = match opts.join {
                Some(at) => at,
                None => crate::join::menu::start(opts.map.key)?,
            };
            field.join(crate::join::Game::connect(
                at,
                opts.seat,
                film,
                map,
                kind,
                opts.together,
            )?)?;
        }
        // Replays read synchronously. In a window Live captures its
        // opening picture first, then Arrive opens the slot on the tick thread.
        if window.is_none() {
            field.arrive(Files::new(opts, None));
        }
        let mut game = Self::new(opts, site, &mut field);
        if let Some((habits, _)) = window {
            habits.take_up(&mut game.desk, opts);
        }
        if let Some(all) = saved {
            let name = opts.configuration.as_deref().expect("loaded by name");
            for fault in turn(Order::Load(all), &mut game.desk, &mut field) {
                if window.is_none() {
                    bail!("configuration {name:?}: {fault}");
                }
                eprintln!("Configuration {name:?}: {fault}");
            }
        }
        Ok((game, field))
    }
    /// The camera, out of whatever is in its way.
    pub fn view(&self) -> Orbit {
        self.sight.seen(&self.desk.camera)
    }
    /// The craft the player is in.
    pub fn here(&self) -> &Shown {
        &self.crafts[self.helm]
    }
    /// Extra interpolation reserve at driving speeds so a single late step
    /// does not exhaust poses for body, wheels, guests or camera, while adding
    /// no control delay when standing, walking or maneuvering slowly.
    pub fn pacing_reserve(&self) -> (f64, f64) {
        let pacing = Pacing::default();
        let speed = self.crafts.get(self.helm).map_or(0., Shown::speed);
        let t = ((speed - pacing.start) / pacing.span).clamp(0., 1.);
        let share = t * t * (1. + 2. * (1. - t));
        (pacing.floor * share, pacing.headroom * share)
    }
    /// Show the world as it is now, `elapsed` seconds after the last time.
    pub fn watch(&mut self, field: &mut Field, elapsed: f64) {
        let previous = self
            .crafts
            .get(self.helm)
            .map(|c| c.subject().into())
            .unwrap_or_default();
        self.pose = field.world.pose();
        self.diagnostics = field.world.diagnostics();
        (self.time, self.lag_s) = (self.diagnostics.time, 0.);
        self.cut = false;
        self.lately = field.world.lately();
        let report = field.state();
        self.crafts = report.crafts.to_vec();
        self.helm = report.helm;
        self.woods = report.woods.clone();
        self.tree_coats = report.tree_coats.clone();
        self.things = Some(report.things.clone());
        self.follow(&report, previous, elapsed);
    }
    /// Let the camera keep up with the craft the player is in.
    fn follow(&mut self, report: &Report, previous: Subject, elapsed: f64) {
        self.offline = report.offline;
        self.notice = report.says.or(report.notice);
        self.desk.shared = report.remote.is_some() || report.offline;
        self.desk.save_error.clone_from(&report.save_error);
        self.footing = report.footing;
        self.sky.clone_from(&report.sky);
        self.falling = report.falling;
        self.show_clouds = report.features.clouds;
        self.clouds.clone_from(&report.clouds);
        self.heaven = report.heaven;
        self.changes.clone_from(&report.changes);
        self.white = report.white;
        self.gravity = report.gravity;
        if self.falling.roofs[0].is_some() {
            // It is drawn between two ticks.
            self.falling.roofs = self.pose.roofs();
        }
        self.desk.world.clone_from(&report.board);
        self.desk.outside = report.sky.as_ref().map(weather::Seen::outside);
        let epoch = report.epoch;
        let here = &self.crafts[self.helm];
        let d = &mut self.desk;
        self.aloft.follow(
            &self.crafts,
            self.helm,
            &mut d.camera,
            report.map.place(report.site),
        );
        if self.bystander.is_some() {
            // They stand outside, whatever the player asks for.
            d.look_from(None);
        }
        let now = (epoch, here.card, here.placed);
        let last = std::mem::replace(&mut self.seen, now);
        let place = std::mem::replace(&mut self.place, report.site);
        if last.0 == epoch && last.1 != here.card {
            // Keys that are still down were meant for the other craft.
            d.release();
            // Nobody glides into an orbit.
            let [x, y, z] = here.at.relative_to(d.camera.target);
            let near = x.hypot(y).hypot(z) < 100.;
            // Whoever looks out of a head goes on doing so in the next craft. A script may
            // have asked for an eye there already.
            let head = d.in_a_head();
            let asked = d.eye.filter(|e| here.card.eyes.contains(e));
            d.look_from(asked.or(here.card.eyes.last().filter(|_| head)));
            let walks = head && here.card.is_person();
            let look = asked.map_or([0.; 2], |_| self.lookout.look);
            self.lookout.leave(&mut d.camera);
            self.lookout.look = look;
            let near = near && d.eye.is_none() && !walks;
            if !near {
                let yaw = d.camera.yaw;
                d.camera = chase(here);
                (self.chase, self.sight) = Default::default();
                if walks {
                    (d.camera.range, d.camera.yaw, d.camera.pitch) = (NEAREST, yaw, 0.);
                }
            }
            (d.craft, d.camera.following) = (here.card, true);
            self.glide = if near { 0.6 } else { 0. };
            d.camera.align = here.card.camera.behind;
        } else if last != now && here.exhibit.is_some() && place == report.site {
            // The same experiment again, for the same eyes.
            let way = here.subject().position.relative_to(d.camera.target);
            if d.camera.following {
                d.camera.target = d.camera.target.translated(way).translated([0., 0.38, 0.]);
            }
        } else if last != now {
            d.craft = here.card;
            d.camera = chase(here);
            self.glide = 0.;
            (self.chase, self.sight, self.lookout) = Default::default();
        }
        // A script may have asked for one of a craft that nobody could get into.
        d.look_from(d.eye.filter(|e| here.card.eyes.contains(e)));
        if let Some(eye) = d.looks_out() {
            // As it is drawn, and that is how the ground stream has the pickup.
            let moving;
            let (at, turn, eye) = if let Some((at, turn)) = here.rower_eye() {
                moving = crate::craft::Eye {
                    at: [0.; 3],
                    ..*eye
                };
                (at, turn.to_array(), &moving)
            } else if here.card.is_pickup() {
                (self.pose.position, self.pose.orientation, eye)
            } else {
                (here.at, here.turn, eye)
            };
            let turn = DQuat::from_array(turn).normalize();
            let on = Mount {
                at,
                turn,
                speed: DVec3::from_array(here.velocity).dot(turn * DVec3::Z),
            };
            self.glide = 0.;
            let like = &d.comfort.camera;
            self.lookout
                .look_out(&mut d.camera, &on, eye, like, elapsed);
        } else if d.camera.following {
            self.lookout.leave(&mut d.camera);
        } else {
            self.lookout.fly_off(&mut d.camera);
        }
        if d.looks_out().is_some() {
            // It is where it belongs.
        } else if self.glide > 0. && d.camera.following {
            self.glide -= elapsed;
            let share = 1. - (-d.comfort.camera.glides * elapsed).exp();
            let to = chase(here);
            let way = to.target.relative_to(d.camera.target);
            d.camera.target = d.camera.target.translated(way.map(|w| w * share));
            d.camera.range += (to.range - d.camera.range) * share;
            if here.card.is_person() || here.card.bench {
                // Behind a walker, but off to one side of a worker at the bench.
                let yaw = if here.card.bench {
                    d.camera.pitch += (to.pitch - d.camera.pitch) * share;
                    to.yaw
                } else {
                    here.heading()
                };
                let turn = yaw - d.camera.yaw;
                d.camera.yaw += turn.sin().atan2(turn.cos()) * share;
            }
        } else if elapsed > 0. {
            let (subject, like) = (here.subject(), &d.comfort.camera.follow);
            let (align, before) = (d.camera.align, d.camera.target);
            // It only goes along. How it turns is up to `Chase`.
            d.camera.align = false;
            // A ship is too fast for a camera that trails it.
            let ship = here.flight.is_some();
            let from = if self.cut || last != now {
                subject.into()
            } else {
                previous
            };
            d.camera.follow_between(
                from,
                subject.into(),
                if ship { f64::INFINITY } else { elapsed },
            );
            d.camera.align = align;
            if here.card.is_person() && d.camera.following {
                // Heads bob, and a view that does so too makes people sick.
                let gap = chase(here).target.relative_to(before)[1];
                let late = (gap * (-like.steps * elapsed).exp()).clamp(-like.lags, like.lags);
                let went = d.camera.target.relative_to(before)[1];
                d.camera.target = d.camera.target.translated([0., gap - late - went, 0.]);
            }
            self.chase.go(&mut d.camera, subject, like, elapsed);
        }
        // Weather by hand is that of the season of the map.
        let season = 86_400. * d.map.climate.day + self.time;
        let clock = self
            .sky
            .as_ref()
            .map_or((season, None), |sky| (sky.clock().0, Some(sky.clock().1)));
        self.aloft.settle(
            &d.camera,
            elapsed,
            self.show_clouds.then_some(clock),
            self.patient,
        );
        if d.own_eyes()
            && let Some(who) = here.person.as_ref().or_else(|| {
                here.card
                    .bench
                    .then(|| self.crafts.iter().find_map(|c| c.person.as_ref()))
                    .flatten()
            })
        {
            // Rigid, since a view that trails its own head makes people sick.
            d.camera.target = who.eye();
            let way = d.camera.eye().relative_to(d.camera.target);
            d.camera.target = who.eye().translated(way.map(|w| -w));
        }
        let out = d.own_eyes() || d.looks_out().is_some();
        let place = |c: &Shown| (c.at, DQuat::from_array(c.turn));
        let along = Along {
            from: place(&report.crafts[report.helm]),
            to: place(here),
        };
        self.solid.clone_from(&report.obstacles);
        self.along = along;
        self.step_s = elapsed;
        if d.camera.following && !out && self.bystander.is_none() {
            let like = &d.comfort.camera.clear;
            let (solid, gliding) = (&report.obstacles, self.glide > 0.);
            let mut camera = d.camera.clone();
            if gliding {
                // What is in the way on the way there is not in the way there.
                camera.target = chase(here).target;
            }
            self.sight
                .keep(&mut camera, solid, &along, like, elapsed, gliding);
            d.camera.range = camera.range;
        } else if !matches!(self.bystander, Some(Watch::Beside(_))) {
            self.sight = Sight::default();
        }
        d.camera.fov = d.fov();
        let here = &self.crafts[self.helm];
        // Whatever is nearest of those within reach of each other.
        let open = |c: &&Shown| c.card != here.card && !c.rolls;
        let others = self.crafts.iter().filter(open).map(|c| {
            let [x, _, z] = c.at.relative_to(here.at);
            (c.card, x.hypot(z) - c.card.reach - here.card.reach)
        });
        let parked = report
            .remote
            .iter()
            .flat_map(|r| &r.parked)
            .map(|&(card, at)| {
                let [x, _, z] = at.relative_to(here.at);
                (card, x.hypot(z) - card.reach - here.card.reach)
            });
        // A bench is only in reach at arm's length. Give it priority there,
        // or the pickup's wider boarding area can cover the whole bench.
        let working = |card: &Card| here.card.is_person() && card.bench;
        let nearest = others.chain(parked).filter(|o| o.1 < 0.).min_by(|a, b| {
            working(b.0)
                .cmp(&working(a.0))
                .then_with(|| a.1.total_cmp(&b.1))
        });
        d.near = nearest.map(|o| o.0).filter(|_| !here.sealed());
        d.down = d.near.is_some_and(|near| {
            let mut all = self.crafts.iter();
            let there = report.remote.as_ref().is_some_and(|r| r.down);
            all.any(|c| c.card == near && c.down) || there && near.key == "motorcycle"
        });
        d.sealed = here.sealed() || here.rolls;
    }
    /// Show a moment between two ticks, and let the camera keep up with it. That one is in the
    /// hands of the player, so it takes the seconds of the wall, also in slow motion and pause.
    pub fn show(&mut self, frame: &Frame<'_, Field>, seconds: f64) {
        let previous = self
            .crafts
            .get(self.helm)
            .map(|c| c.subject().into())
            .unwrap_or_default();
        self.cut = frame.jumped;
        self.pose = frame.picture.pose(frame.blend);
        self.diagnostics = frame.picture.diagnostics;
        (self.time, self.lag_s) = (frame.time, frame.lag_s);
        self.lately = frame.picture.lately(frame.blend);
        let [before, after] = frame.states;
        self.crafts = if before.epoch == after.epoch && before.crafts.len() == after.crafts.len() {
            zip(&*before.crafts, &*after.crafts)
                .map(|(a, b)| a.towards(b, frame.blend))
                .collect()
        } else {
            after.crafts.to_vec()
        };
        self.woods = match (&before.woods, &after.woods) {
            (Some(a), Some(b)) if before.epoch == after.epoch => Some(a.towards(b, frame.blend)),
            _ => after.woods.clone(),
        };
        self.tree_coats = if before.epoch == after.epoch {
            TrunkCoat::blend(&before.tree_coats, &after.tree_coats, frame.blend)
        } else {
            after.tree_coats.clone()
        };
        self.things = Some(before.things.towards(&after.things, frame.blend));
        self.helm = after.helm;
        self.follow(after, previous, seconds.min(0.1));
        let d = &mut self.desk;
        d.debt = (frame.pace.late_s * frame.pace.ticks) as u32;
        d.ran = frame.pace.ticks;
        d.rate = frame.pace.rate as f32;
        if !frame.passed.is_empty() {
            // The clock itself is slower in slow motion.
            let step_ms = frame.pace.step_ms / d.speed();
            d.sim_ms += (step_ms as f32 - d.sim_ms) * 0.14;
        }
    }
    /// The hands and the weather by hand change over to another place.
    pub fn arrive(&mut self, (map, site): Place) {
        let d = &mut self.desk;
        if d.map != map {
            d.move_to(map);
        }
        d.shared = false;
        d.settle(site);
        (d.map, d.site, d.leaves) = (map, site, None);
        if !d.settings.worlds.is_empty() {
            let _ = d.resolve();
        }
        d.camera.following = true;
        d.release();
    }
    /// What the player asked for since the last call. `height` is the
    /// elevation of the ground under the cursor's ray.
    pub fn commands(&mut self, size: [u32; 2], height: impl Fn(Location) -> f64) -> Vec<Command> {
        let mut out = Vec::new();
        let seen = self.view();
        let stays = self.desk.looks_out().is_some();
        let floor = || if stays { f64::MIN } else { seen.floor(&height) };
        let d = &mut self.desk;
        if d.paused && !d.single_step {
            d.clear_taps();
        }
        if std::mem::take(&mut d.together) {
            out.push(Command::Together);
        }
        if let Some((map, site)) = d.fresh.take() {
            out.push(Command::Fresh(map, site));
        }
        if let Some((map, site)) = d.reset.take() {
            out.push(Command::Reset(map, site));
            self.arrive((map, site));
        }
        let d = &mut self.desk;
        out.extend(d.turns.drain(..).map(Command::Tune));
        if let Some(card) = d.enter.take() {
            out.push(Command::Enter(card));
        }
        if std::mem::take(&mut d.tree) {
            let lens = d
                .pointer
                .map(|px| (px, seen.lens(seen.target, size, floor())));
            out.push(Command::Tree(lens.map(|(px, lens)| {
                let (from, way) = lens.ray(px);
                (from, way.to_array())
            })));
        }
        if std::mem::take(&mut d.rescue) {
            out.push(Command::Rescue);
            d.camera.following = true;
            d.release();
        }
        if std::mem::take(&mut d.released) {
            out.push(Command::Release);
        }
        self.cursor = if d.brush.tool == Tool::Drive {
            None
        } else if let Some(p) = self.scripted {
            Some(p)
        } else if let Some(px) = d.pointer.filter(|_| !self.aloft.away()) {
            seen.lens(seen.target, size, floor()).intersect(px, &height)
        } else {
            None
        };
        let brush = d.brush;
        let single = std::mem::take(&mut d.single_step);
        // Preserve the original location and settings across render-only frames.
        if std::mem::take(&mut d.begin_stroke)
            && (!d.paused || single)
            && let Some(at) = self.cursor
        {
            out.push(Command::Stroke(at, brush));
        }
        if let Some(tapped) = d.take_taps() {
            out.push(Command::Tap(tapped));
        }
        let pressing = d.pressing || self.scripted.is_some() && !self.clicks;
        out.push(Command::Orders(Orders {
            observer: (!d.camera.following && !self.aloft.away()).then_some(d.camera.target),
            rain: d.weather.rain,
            temperature: d.celsius(),
            wind: d.wind(),
            passes: d.passes(),
            tide: d.weather.tide,
            stroke: self.cursor.filter(|_| pressing).map(|at| (at, brush)),
            tool: brush.tool,
            helm: d.helm(),
            paused: d.paused,
            radius_m: d.sees(),
            detail: d.drawing.quality,
            tuning: d.tuning,
        }));
        if single {
            out.push(Command::Step);
        }
        out
    }
    /// Everything that the camera may see. Out in space that is the ship alone.
    pub fn in_sight(&self) -> &[Shown] {
        if self.aloft.away() {
            &self.crafts[self.helm..=self.helm]
        } else {
            &self.crafts
        }
    }
    /// How low the eye may go over ground of this height.
    pub fn floor(&self, camera: &Orbit, height: impl Fn(Location) -> f64) -> f64 {
        // Whoever sits in a craft stays there, beside a wall too.
        if self.aloft.away() || self.desk.looks_out().is_some() {
            f64::MIN
        } else {
            camera.floor(height)
        }
    }
    pub fn scene<'a>(
        &'a self,
        lens: &'a Lens,
        mesh: &'a Mesh,
        particles: &'a [Particle],
        (foam, swell): (&'a [Foam], &'a Swell),
        imprints: &'a Imprints,
    ) -> Scene<'a> {
        let scene = Scene {
            mesh,
            particles,
            imprints: Some(imprints),
            foam,
            swell: Some(swell),
            wakes: &[],
            churns: &[],
            flames: &[],
            globe: None,
            lens,
            settings: self.settings(),
        };
        self.aloft.scene(&self.desk.camera, self.patient, scene)
    }
    /// Its clouds and its light at the camera.
    pub fn light(&self) -> Skylight {
        let eye = (self.view().eye(), self.white);
        let mut light = match &self.sky {
            Some(sky) => sky.light(eye, self.lag_s, &self.heaven, self.show_clouds),
            None => weather::by_hand(
                self.show_clouds
                    .then(|| self.clouds.clone().ago(self.lag_s)),
                &self.desk.map.climate,
                &self.heaven,
                eye,
                self.time,
            ),
        };
        if !self.show_clouds {
            return light;
        }
        if light.look.mode == oxel_ground_render::CloudMode::Store
            && let Some(air) = &self.changes
        {
            air.align(&mut light.clouds);
        }
        match self.aloft.carried() {
            Some((turned, middle)) => {
                light.clouds = light.clouds.carried(turned, middle);
                light.shroud = self.aloft.shrouding(&self.desk.camera);
            }
            // Over another planet.
            None => light.clouds.cover = 0.,
        }
        if light.look.mode == oxel_ground_render::CloudMode::Store {
            light.changes.clone_from(&self.changes);
            return light;
        }
        let blasts = self.crafts.iter().flat_map(|c| &c.blasts);
        light.blows = blasts
            .filter(|b| b.plume.force > 0.)
            .map(|b| weather::exhaust(b).chart(&light.clouds).0)
            .collect();
        light
    }
    pub fn settings(&self) -> Settings {
        let d = &self.desk;
        Settings {
            quality: d.drawing.quality,
            rays: d.drawing.rays,
            view: d.view,
            brush: self.cursor.map(|p| (p, d.brush.radius as f32)),
            // The weather is that of the map, and nothing falls out in space.
            falling: if self.aloft.away() {
                Falling::default()
            } else {
                self.falling
            },
            time: self.time,
            lag_s: self.lag_s,
            cut: self.cut,
            gravity: self.gravity,
            picture: *d.picture,
            ..Settings::default()
        }
    }
    /// Let the driver of a film do their part for the next tick.
    pub fn pilot(&mut self, dt: f64) {
        if let Some(flight) = &mut self.flight
            && !flight.fly(&mut self.desk, dt)
        {
            self.flight = None;
        }
        if let Some(driver) = &mut self.driver {
            driver.steer(&self.crafts[self.helm], &mut self.desk, dt);
        }
    }
    /// Look at it all with the eyes of the bystander, if there is one.
    pub fn bystand(&mut self, world: &oxel_ground::Domain) {
        if let Some(watch) = self.bystander {
            watch.look(&self.crafts[self.helm], &mut self.desk, world);
            if matches!(watch, Watch::Beside(_)) {
                let like = &self.desk.comfort.camera.clear;
                let mut camera = self.desk.camera.clone();
                self.sight.keep(
                    &mut camera,
                    &self.solid,
                    &self.along,
                    like,
                    self.step_s,
                    false,
                );
            }
        }
    }
    /// Apply one line of a replay script.
    pub fn event(&mut self, field: &mut Field, e: &options::Event) -> Result<()> {
        use options::{MEDIA, TOOLS, TYRES, find};
        // Like the first load, a place change can finish a large save and
        // generate an entire map. Complete it between simulation ticks.
        if e.restart || e.place.is_some() {
            if e.restart && field.link.is_some() {
                bail!("a joined world belongs to its server");
            }
            field.flush_ground()?;
            let (map, site) = match &e.place {
                Some(place) => place.find()?,
                None => (self.desk.map, self.desk.site),
            };
            field.command(vec![Command::Reset(map, site)]);
            self.arrive((map, site));
            // The first frame of the replacement world can use the same shot.
            self.watch(field, 0.);
        }
        if let Some(origin) = &e.anchor {
            self.anchor = options::chart(origin)?;
        }
        let anchor = self.anchor;
        let at = |p| anchor.translated(p);
        let base = |cell: &Option<[String; 2]>| cell.as_ref().map_or(Ok(anchor), options::chart);
        let d = &mut self.desk;
        if let Some(p) = e.relocate {
            field
                .world
                .relocate(base(&e.relocate_cell)?.translated(p), 0.);
        }
        let helm = &field.report.crafts[field.report.helm];
        if e.rescue == Some(true) && (field.report.site.show.is_some() || !helm.card.is_pickup()) {
            field.command(vec![Command::Rescue]);
        } else if e.rescue == Some(true) {
            field.world.rescue();
        }
        if e.relocate.is_some() || e.rescue == Some(true) {
            // Now, so that the rest of this line can turn the camera.
            let report = field.state();
            let here = &report.crafts[report.helm];
            d.camera = chase(here);
            self.lookout = Lookout::default();
            self.seen.2 = here.placed;
        }
        if let Some(name) = &e.configuration
            && let Some(fault) =
                turn(Order::Load(tuning::named(name)?), &mut self.desk, field).first()
        {
            bail!("configuration {name:?}: {fault}");
        }
        for (path, value) in e.set.iter().flatten() {
            let Some((path, times)) = moved(path, MOVED) else {
                tuning::lost("The replay", path);
                continue;
            };
            let order = match value {
                Some(value) => Order::Set(path, value.clone().times(times)),
                None => Order::Reset(path),
            };
            let faults = turn(order, &mut self.desk, field);
            if let Some(fault) = faults.into_iter().next() {
                return Err(fault.into());
            }
        }
        let d = &mut self.desk;
        for lay in e.lay.iter().flatten() {
            let [x, z] = lay.at;
            field.command(vec![Command::Lay {
                card: options::craft(&lay.craft)?,
                at: at([x, 0., z]),
                heading: lay.heading,
                tilt: lay.tilt,
                above: lay.above,
                bars: lay.bars,
            }]);
        }
        if let Some(key) = &e.craft {
            field.command(vec![Command::Enter(options::craft(key)?)]);
        }
        if let Some(aim) = &e.tree {
            field.command(vec![Command::Tree(aim.map(|[from, to]| {
                let way = glam::DVec3::from_array(to) - glam::DVec3::from_array(from);
                (at(from), way.normalize().to_array())
            }))]);
        }
        if let Some(keys) = &e.keys {
            d.hold(
                keys.iter()
                    .map(|name| options::key(name))
                    .collect::<Result<Vec<_>>>()?,
            );
        }
        for name in e.press.iter().flatten() {
            d.key(options::key(name)?, false);
        }
        if let Some(way) = &e.drive {
            self.driver = way.as_ref().map(|w| Driver {
                way: w.places().map(|([x, z], v)| (at([x, 0., z]), v)).collect(),
                held: 0.,
                begun: false,
            });
            if self.driver.is_none() {
                (d.control.throttle, d.control.steer, d.control.brake) = (0., 0., false);
            }
        }
        if let Some(watch) = &e.watch {
            self.bystander = watch.as_ref().map(|w| match *w {
                WatchInput::From {
                    from: [x, z],
                    height,
                } => Watch::At(at([x, 0., z]), height),
                WatchInput::Beside { beside } => Watch::Beside(beside),
            });
        }
        if e.target.is_some() || e.follow.is_some() || e.place.is_some() || e.restart {
            self.flight = None;
        }
        if let Some(p) = e.target {
            d.camera.target = base(&e.target_cell)?.translated(p);
            d.camera.following = false;
        }
        if let Some(f) = e.follow {
            d.camera.following = f;
            if f {
                let report = field.state();
                d.camera.target = chase(&report.crafts[report.helm]).target;
            }
        }
        if let Some(fly) = &e.fly {
            self.flight = Some(Flight {
                from: d.camera.target,
                to: at(fly.to),
                seconds: fly.seconds,
                elapsed: 0.,
            });
        }
        if let Some(name) = &e.camera {
            // One that they get into in this line is not there yet.
            let craft = e.craft.as_deref().map_or(Ok(d.craft), options::craft)?;
            d.view_from(craft, name)?;
            if self.bystander.take().is_some() {
                // How far away the bystander stood is nothing to go back to.
                let report = field.state();
                let align = d.camera.align;
                d.camera = chase(&report.crafts[report.helm]);
                d.camera.align = align;
                self.sight = Sight::default();
            }
        }
        let out = d.looks_out().is_some();
        if let Some(y) = e.yaw {
            // Out of a craft it counts from ahead.
            let yaw = if out {
                &mut self.lookout.look[0]
            } else {
                &mut d.camera.yaw
            };
            *yaw = y;
            d.camera.align = false;
        }
        if let Some(x) = e.pitch {
            let pitch = if out {
                &mut self.lookout.look[1]
            } else {
                &mut d.camera.pitch
            };
            *pitch = x;
        }
        if let Some(x) = e.range {
            d.camera.range = x;
        }
        if let Some(level) = e.above_water {
            d.above_water = level;
        }
        if let Some(x) = e.view {
            d.view = x;
        }
        if let Some(x) = e.pause {
            d.paused = x;
        }
        if let Some(x) = e.temperature {
            d.wait_with("air temperature", Value::Number(unit::celsius(x)));
        }
        if let Some(x) = e.wind {
            d.wait_with("wind speed", Value::Number(x));
        }
        if let Some(x) = e.wind_towards {
            // Any number of turns, but no parameter goes round for ever.
            d.wait_with("wind direction", Value::Number(x % TAU));
        }
        if let Some(x) = e.rain {
            d.wait_with("rain", Value::Number(x / 3_600_000.));
        }
        if let Some(fires) = &e.fires {
            field.fires.clear();
            field.fires.extend(
                fires
                    .iter()
                    .map(|f| weather::Source::fire(at(f.at), f.radius, f.heat, f.smoke)),
            );
        }
        if let Some(sky) = &e.sky {
            if let Some(s) = sky {
                let day = s.day.unwrap_or(d.map.climate.day);
                d.set("weather/day of the year", Value::Number(day));
                d.set(
                    "weather/time of day",
                    Value::Number(s.hour * tuning::HOUR.one),
                );
                d.set("weather/speed of time", Value::Number(s.pace));
            }
            d.set("weather/passes", Value::Switch(sky.is_some()));
        }
        if let Some(pace) = e.sky_pace.filter(|_| d.weather.passes) {
            d.set("weather/speed of time", Value::Number(pace));
        }
        if let Some(x) = e.tide {
            d.set("weather/tide", Value::Switch(x));
        }
        if let Some(x) = e.throttle {
            d.control.throttle = x;
        }
        if let Some(x) = e.brake {
            d.control.brake = x;
        }
        if let Some(x) = e.steer {
            d.control.steer = x;
        }
        if let Some(x) = e.low_gear {
            d.control.low_gear = x;
        }
        if let Some(x) = e.diff_lock {
            d.control.diff_lock = x;
        }
        if let Some(x) = e.four_wheel_drive {
            d.control.four_wheel_drive = x;
        }
        if let Some(x) = &e.tyre {
            d.control.tyre = find(TYRES, x)?;
        }
        if let Some(c) = &e.column {
            field
                .world
                .release_column(at(c.point), c.radius, c.height, find(MEDIA, &c.material)?);
        }
        if let Some(probe) = &e.probe {
            self.probe = probe.as_ref().map(|p| at(p.point));
        }
        if let Some(points) = &e.probes {
            self.probes = points.iter().copied().map(at).collect();
        }
        if let Some(brush) = &e.brush {
            self.scripted = brush.as_ref().map(|b| at(b.point));
            d.brush.tool = Tool::Drive;
            self.clicks = false;
            if let Some(b) = brush {
                (self.clicks, d.begin_stroke) = (b.click, b.click);
                d.brush.tool = find(TOOLS, &b.tool)?;
                if let Some(k) = &b.material {
                    d.brush.material = find(MEDIA, k)?;
                }
                if let Some(r) = b.radius {
                    d.brush.radius = r;
                }
                if let Some(s) = b.strength {
                    d.brush.strength = s;
                }
                if let Some(w) = b.moisture {
                    d.brush.moisture = w;
                }
            }
        }
        Ok(())
    }
}
