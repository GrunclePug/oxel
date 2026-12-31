//! Connect the ears of the current window to the ticking world. Replays and
//! background worlds have no connection and never open an audio device.
mod air;
mod animals;
mod banks;
mod contacts;
mod runoff;
#[cfg(test)]
mod tests;
mod water;

use crate::{
    craft::{Card, Craft, FLEET},
    field::{Command, Report},
    game::Game,
};
use contacts::Contacts;
use glam::DVec3;
use oxel_audio::{
    Listener,
    device::Device,
    live::{Mix, Path, Sender},
    weather::Weather,
};
use oxel_boat::Boat;
use oxel_bodies::Bodies;
use oxel_ground::{Domain, Location};
use oxel_ground_render::camera::Lens;
use oxel_machine_sound::{Drive, Engine, Machine, Sound, Tick, Traffic, Water};
use oxel_vehicle::Vehicle;
use std::{
    cell::Cell,
    sync::{Arc, OnceLock},
};

// A card keeps its own slot when the player gets out or fetches another craft.
// The outboards have an extra row of their own.
const SLOTS: usize = FLEET.len() + oxel_boat::tuning::MOST;
pub type Feed = Sender<Tick<SLOTS>>;

pub enum Source<'a> {
    Road(&'a Vehicle),
    Water(&'a Boat),
    Boots(&'a oxel_walker::Person),
    Bench(oxel_machine_sound::tools::Wrench),
}

pub struct Output {
    recordings: Arc<OnceLock<()>>,
    device: Option<Device>,
    tried: bool,
}

impl Output {
    pub fn start() -> Self {
        Self::loading(oxel_machine_sound::prepare_recordings)
    }

    fn loading(prepare: impl FnOnce() + Send + 'static) -> Self {
        let recordings = Arc::<OnceLock<()>>::default();
        let ready = recordings.clone();
        drop(crate::making::Making::start("lab-recordings", move || {
            ready.get_or_init(prepare);
        }));
        Self {
            recordings,
            device: None,
            tried: false,
        }
    }

    pub fn travel(&mut self) {
        // The device belongs to the departing world. Its replacement uses
        // the same recordings, including any load still in progress.
        self.device = None;
        self.tried = false;
    }

    fn mixer(&mut self) -> Option<Traffic<SLOTS>> {
        // A late load means a quiet start. Neither the simulation nor the
        // device ever needs to wait for a page of the executable.
        if self.tried || self.recordings.get().is_none() {
            return None;
        }
        self.tried = true;
        Some(Traffic::default())
    }

    pub fn listen(&mut self, game: &Game, lens: &Lens, orders: &mut Vec<Command>) {
        let enabled = game.desk.comfort.sound.enabled;
        let error = self.device.as_mut().and_then(Device::error);
        if !enabled || error.is_some() {
            if let Some(error) = error {
                eprintln!("Sound stopped. {error}");
            }
            if self.device.take().is_some() {
                orders.push(Command::Sound(None));
            }
            self.tried = enabled;
            return;
        }
        if let Some(mixer) = self.mixer() {
            match Device::play(mixer) {
                Ok((device, send)) => {
                    self.device = Some(device);
                    orders.push(Command::Sound(Some(send)));
                }
                Err(e) => eprintln!("No sound. {e:#}"),
            }
        }
        if self.device.is_some() {
            orders.push(Command::Listen(Ears::new(game, lens)));
        }
    }
}

#[derive(Clone, Copy)]
pub struct Ears {
    at: Location,
    follows: Option<(&'static Card, [f64; 3])>,
    listener: Listener,
    mix: Mix,
    velocity_scale: f64,
    sound: Sound,
}

impl Ears {
    fn new(game: &Game, lens: &Lens) -> Self {
        let d = &game.desk;
        let sound = d.comfort.sound;
        let at = lens.anchor.translated(lens.eye.as_dvec3().to_array());
        let here = game.here();
        let follows = (d.camera.following && at.chart == here.at.chart)
            .then(|| (here.card, at.relative_to(here.at)));
        Self {
            at,
            follows,
            listener: Listener {
                pos: DVec3::ZERO,
                forward: (lens.focus - lens.eye).as_dvec3().normalize_or_zero(),
                right: lens.view_proj_f64.row(0).truncate().normalize_or_zero(),
            },
            velocity_scale: if sound.deepen { 1. } else { d.speed() },
            mix: Mix {
                volume: sound.volume as f32,
                muted: sound.mute,
                paused: d.paused,
                speed: if sound.deepen { d.speed() as f32 } else { 1. },
                level: sound.level,
                cab: d
                    .looks_out()
                    .is_some_and(|e| matches!(e.name, "Cab" | "Helm")),
                underwater: false,
            },
            sound,
        }
    }

    fn hear(
        &self,
        world: &Domain,
        crafts: &[(&'static Card, Box<dyn Craft>)],
        report: &Report,
        bodies: Option<&Bodies>,
        contacts: &mut Contacts,
    ) -> (Tick<SLOTS>, Mix) {
        let mut tick = Tick {
            sound: self.sound,
            enclosed: self.mix.cab,
            ..Default::default()
        };
        let mut mix = self.mix;
        let here = &report.crafts[report.helm];
        let airless = |shown: &crate::craft::Shown| {
            shown.away()
                || shown
                    .flight
                    .as_ref()
                    .is_some_and(|f| f.home.sky.planet(f.i.about).air.is_none())
        };
        if airless(here) || self.at.chart != here.at.chart {
            tick.events = contacts.events;
            return (tick, mix);
        }
        // Between pictures the chase camera travels with its subject. Using
        // yesterday's camera against today's vehicle produces spurious Doppler.
        let (at, velocity) = match self.follows {
            Some((card, by)) if card == here.card => {
                (here.at.translated(by), DVec3::from(here.velocity))
            }
            _ => (self.at, DVec3::ZERO),
        };
        let below = world.sample(at);
        let above = at.local[1] - below.height - below.water;
        mix.underwater = below.water > 0. && above < 0.;
        tick.weather = contacts.surroundings.weather(
            world,
            report,
            &self.listener,
            at,
            self.follows
                .filter(|(card, _)| *card == here.card)
                .map(|_| velocity),
            mix,
        );
        let probe = |source: Location, emitter| {
            let offset = DVec3::from(source.relative_to(at));
            if !(1. ..oxel_audio::live::REACH).contains(&offset.length()) {
                return 0.;
            }
            oxel_audio::occlusion::obstruction(&self.listener, offset, |_, end| {
                air::blocked_over(
                    report,
                    emitter,
                    source,
                    at.translated(end.to_array()),
                    |p| world.sample(p).height,
                )
            })
        };
        let now = world.graph().now().seconds();
        tick.calls = contacts.animals.hear(
            &contacts.surroundings.banks,
            animals::View {
                world,
                report,
                eye: at,
                listener: &self.listener,
                velocity: velocity * self.velocity_scale,
                underwater: mix.underwater,
            },
        );
        let mut nearest_wake = f64::INFINITY;
        for ((card, craft), shown) in crafts.iter().zip(report.crafts.iter()) {
            if shown.at.chart != at.chart || airless(shown) {
                continue;
            }
            // With normal pitch in slow motion the delay line runs in wall time.
            let relative = (DVec3::from(shown.velocity) - velocity) * self.velocity_scale;
            // Keep the three engine outlets and wheels behind the same
            // screen. A gear change or a new contact cannot move it.
            let slot = FLEET.iter().position(|c| c == *card);
            // A sight line asks for the ground at hundreds of places. Nobody needs one to a
            // craft that makes no sound, so look only once somebody asks for its path.
            let screen = Cell::new(slot.map(|i| contacts.screens[i]).unwrap_or_default());
            let path = |source: Location, wet| {
                let mut seen = screen.get();
                let cover =
                    slot.map_or(0., |_| seen.update(now, || probe(shown.at, shown.obstacle)));
                screen.set(seen);
                Path::new(&self.listener, source.relative_to(at).into(), relative, wet)
                    .occluded(cover)
            };
            // What it last heard dies away behind the screen of then.
            let unseen = |source: Location| {
                Path::new(
                    &self.listener,
                    source.relative_to(at).into(),
                    relative,
                    false,
                )
                .occluded(screen.get().share())
            };
            let turn = glam::DQuat::from_array(shown.turn);
            let radiate = |machine: &mut Machine, outlets: [(Location, bool); 3]| {
                if mix.cab && *card == here.card {
                    machine.engine_paths = Some(outlets.map(|(p, wet)| path(p, wet)));
                } else {
                    let local = |p: Location| turn.inverse() * DVec3::from(p.relative_to(shown.at));
                    machine.radiate(local(outlets[0].0), local(at), outlets.map(|(_, wet)| wet));
                }
            };
            if let Some(i) = [
                crate::craft::ship::LANDER,
                crate::craft::ship::ROCKET,
                crate::craft::ship::ORBITER,
            ]
            .iter()
            .position(|ship| ship == *card)
                && let Some(nozzle) = contacts.nozzle(i, shown)
            {
                let fire = &mut tick.fire[i];
                fire.path = path(nozzle, submerged(world, nozzle));
                for jet in &shown.blasts {
                    fire.add(&jet.plume);
                }
            }
            if let Some(i) = slot {
                let spray = if card.is_pickup() {
                    contacts.pickup(world, || path(shown.at, false))
                } else {
                    0.
                };
                contacts.drips[i].hear(
                    now,
                    i,
                    shown,
                    spray,
                    |p| path(p, submerged(world, p)),
                    &mut tick.runoff,
                );
            }
            match craft.source(world) {
                Some(Source::Boots(who)) => contacts.boots(world, who, path),
                Some(Source::Bench(wrench)) => {
                    contacts.wrench(card, wrench, || path(shown.at, false))
                }
                Some(Source::Road(v)) => {
                    if let Some(i) = slot {
                        let mut machine = Machine::vehicle(unseen(shown.at), v);
                        // The gears of the craft with the player click with the engine off, too.
                        if !machine.is_silent() || *card == here.card {
                            machine.path = path(shown.at, false);
                        }
                        let route = machine.path;
                        let outlets = Machine::engine_offsets(v).map(|offset| {
                            let p = shown.at.translated((turn * offset).to_array());
                            (p, submerged(world, p))
                        });
                        radiate(&mut machine, outlets);
                        if route.audible() {
                            water::patches(world, shown.at, v, &mut machine);
                        }
                        tick.machines[i] = machine;
                    }
                }
                Some(Source::Water(boat)) => {
                    let pose = boat.pose();
                    // One wake voice follows the nearer boat. Keep the skiff's
                    // motor in its own card slot even when both are running.
                    let still = boat.rests()
                        && *card != here.card
                        && boat.vessel.drives.iter().all(|d| d.crank == 0.);
                    let path = |source, wet| {
                        if still {
                            unseen(source)
                        } else {
                            path(source, wet)
                        }
                    };
                    let distance = DVec3::from(pose.at.relative_to(at)).length_squared();
                    if distance < nearest_wake {
                        let wake = water::water(boat, world, path(pose.at, false));
                        if has_wake(wake) {
                            nearest_wake = distance;
                            tick.water = wake;
                        }
                    }
                    let start = if boat.skiff().is_some() {
                        FLEET
                            .iter()
                            .position(|c| c == *card)
                            .expect("registered skiff")
                    } else {
                        FLEET.len()
                    };
                    for (slot, d) in tick.machines[start..].iter_mut().zip(&boat.vessel.drives) {
                        let leg = d.hub - d.pivot;
                        let hub = pose.place(d.pivot + d.lean(boat.vessel.wheel) * leg);
                        let depth = immersion(world, hub);
                        let wet = depth > 0.;
                        let up = -(d.lean(boat.vessel.wheel) * leg).normalize_or_zero();
                        let mouth = pose.place(d.pivot + up * 0.42);
                        let head = pose.place(d.pivot + up * 0.22);
                        slot.path = path(shown.at, false);
                        radiate(
                            slot,
                            [
                                (hub, wet),
                                (mouth, submerged(world, mouth)),
                                (head, submerged(world, head)),
                            ],
                        );
                        slot.drive = Drive::piston(
                            Engine::Outboard,
                            &d.make,
                            &d.motor,
                            d.crank,
                            d.gear as i32,
                            leg.length(),
                            wet,
                        );
                        if wet {
                            let pull = report.gravity;
                            slot.drive
                                .discharge(d.exhaust(0., pull), d.exhaust(depth, pull));
                        }
                    }
                }
                None => {}
            }
            if let Some(i) = slot {
                contacts.screens[i] = screen.get();
            }
        }
        contacts.collect(world, bodies, report, &tick, |point, surface| {
            if point.chart != at.chart {
                return Path::default();
            }
            Path::new(
                &self.listener,
                point.relative_to(at).into(),
                DVec3::ZERO,
                !surface && submerged(world, point),
            )
            .occluded(probe(point, None))
        });
        tick.events = contacts.events;
        (tick, mix)
    }
}

fn has_wake(w: Water) -> bool {
    w.speed > 0. || w.bow > 0. || w.spray > 0. || w.wash > 0.
}

fn submerged(world: &Domain, point: Location) -> bool {
    immersion(world, point) > 0.
}

fn immersion(world: &Domain, point: Location) -> f64 {
    let ground = world.sample(point);
    if ground.water > 0. {
        (ground.height + ground.water - point.local[1]).max(0.)
    } else {
        0.
    }
}

#[derive(Default)]
pub struct Link {
    contacts: Contacts,
    pub feed: Option<Feed>,
    pub ears: Option<Ears>,
}

impl Link {
    pub fn change(&mut self, world: &mut Domain, bodies: Option<&Bodies>) {
        self.contacts.reset();
        if let Some(bodies) = bodies {
            bodies.report_impacts(world, self.feed.as_ref().map(|_| 0.25));
        }
    }
    /// Which cards had a sight line to the ears since the last call.
    #[cfg(test)]
    pub fn looked_at(&mut self) -> [bool; FLEET.len()] {
        self.contacts
            .screens
            .each_mut()
            .map(|s| std::mem::take(s) != Default::default())
    }
    pub fn stroke(&mut self, at: Location, brush: oxel_ground::Brush) {
        if self.feed.is_some() {
            self.contacts.brush = Some((at, brush));
        }
    }
    pub fn saw(&mut self, saw: Option<(Location, f64)>) {
        if self.feed.is_some() && saw.is_some() {
            self.contacts.saw = saw;
        }
    }
    pub fn publish(
        &mut self,
        world: &Domain,
        crafts: &[(&'static Card, Box<dyn Craft>)],
        report: &Report,
        bodies: Option<&Bodies>,
    ) {
        if let (Some(tx), Some(ears)) = (&mut self.feed, self.ears) {
            tx.write(ears.hear(world, crafts, report, bodies, &mut self.contacts));
        }
    }
}

#[cfg(test)]
mod connection {
    use super::*;
    use crate::{field::Field, options::Options};
    use clap::Parser;
    use oxel_ground::systems::clock::Simulation;

    #[test]
    fn a_quiet_hull_leaves_the_wake_voice_for_the_other_boat() {
        assert!(!has_wake(Water::default()));
        assert!(has_wake(Water {
            speed: 1.,
            ..Water::default()
        }));
        assert!(has_wake(Water {
            wash: 500.,
            ..Water::default()
        }));
    }

    #[test]
    fn a_late_recording_leaves_the_first_step_disconnected() {
        let options = Options::parse_from(["lab", "--map", "grounds"]);
        let site = options.site().unwrap();
        let mut field = Field::new(options.map, site, 42, None);
        let (done, wait) = std::sync::mpsc::channel();
        let (started, loading) = std::sync::mpsc::channel();
        let mut output = Output::loading(move || {
            started.send(()).unwrap();
            wait.recv_timeout(std::time::Duration::from_secs(5))
                .unwrap();
        });
        loading.recv().unwrap();
        assert!(output.mixer().is_none());
        field.state();
        output.travel();
        assert!(output.mixer().is_none());
        done.send(()).unwrap();
        output.recordings.wait();
        assert!(output.mixer().is_some());
    }

    /// Each parked craft, and the crate on the Divide, took five rays ten times a second, and
    /// each ray asked for the ground of up to eighty places.
    #[test]
    fn nobody_looks_for_a_craft_that_makes_no_sound() {
        let options = Options::parse_from(["lab", "--map", "grounds"]);
        let site = options.site().unwrap();
        let mut field = Field::new(options.map, site, 42, None);
        let game = Game::new(&options, site, &mut field);
        let camera = game.view();
        let ears = Ears::new(&game, &camera.lens(camera.target, [800, 600], f64::MIN));
        let (tx, _play) = oxel_audio::live::Playback::new(Traffic::<SLOTS>::default());
        field.command(vec![
            crate::field::tests::orders(false),
            Command::Sound(Some(tx)),
            Command::Listen(ears),
        ]);
        let at = game.pose.position.translated([12., 0., 20.]);
        field.park(Card::find("sedan").unwrap(), at);
        // It parks with the engine at idle, stops it in the first step and comes to rest.
        for _ in 0..60 {
            field.step(1. / 30.);
        }
        field.state();
        field.looked_at();
        for hz in [30., 60., 144.] {
            let (mut heard, mut silent) = (0, 0);
            for _ in 0..5 {
                field.step(1. / hz);
                field.state();
                let looked = field.looked_at();
                for (card, sounds) in field.road_sounds() {
                    let slot = FLEET.iter().position(|c| c == card).unwrap();
                    assert_eq!(looked[slot], sounds, "{} at {hz} Hz", card.key);
                    if sounds { heard += 1 } else { silent += 1 }
                }
            }
            assert!(heard > 0 && silent > 0, "{heard} heard, {silent} silent");
        }
    }

    #[test]
    fn a_live_pickup_reaches_only_the_connected_ears_after_travel() {
        let mut output = Output::start();
        output.recordings.wait();
        assert!(output.mixer().is_some());
        output.travel();
        let mixer = output
            .mixer()
            .expect("the new world can start its own mixer");
        let options = Options::parse_from(["lab", "--map", "grounds"]);
        let site = options.site().unwrap();
        let mut field = Field::new(options.map, site, 42, None);
        let game = Game::new(&options, site, &mut field);
        let camera = game.view();
        let lens = camera.lens(camera.target, [800, 600], f64::MIN);
        let ears = Ears::new(&game, &lens);
        let (tx, mut play) = oxel_audio::live::Playback::new(mixer);
        field.command(vec![Command::Sound(Some(tx)), Command::Listen(ears)]);
        field.state();
        let mut out = vec![0.; 24_000];
        play.fill(&mut out);
        assert!(out.iter().any(|s| s.abs() > 0.005));
        let mut quiet = ears;
        quiet.mix.muted = true;
        field.command(vec![Command::Listen(quiet)]);
        field.state();
        play.fill(&mut out);
        assert!(out[1920..].iter().all(|&s| s == 0.));
        field.command(vec![Command::Sound(None), Command::Listen(ears)]);
        field.state();
        play.fill(&mut out);
        assert!(out.iter().all(|&s| s == 0.));
    }
}
