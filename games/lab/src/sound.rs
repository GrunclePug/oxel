//! Connect the ears of the current window to the ticking world. Replays and
//! background worlds have no connection and never open an audio device.
use crate::{
    craft::{Card, Craft, FLEET},
    field::{Command, Report},
    game::Game,
};
use glam::DVec3;
use oxel_audio::{
    Listener,
    device::Device,
    live::{Mix, Path, Playback, Sender},
    weather::Weather,
};
use oxel_boat::Boat;
use oxel_ground::{Domain, Location};
use oxel_ground_render::camera::Lens;
use oxel_machine_sound::{Drive, Machine, Sound, Tick, Traffic};
use oxel_vehicle::Vehicle;

// A card keeps its own slot when the player gets out or fetches another craft.
// The outboards have an extra row of their own.
const SLOTS: usize = FLEET.len() + oxel_boat::tuning::MOST;
pub type Feed = Sender<Tick<SLOTS>>;

pub enum Motors<'a> {
    Road(&'a Vehicle),
    Water(&'a Boat),
}

#[derive(Default)]
pub struct Output {
    device: Option<Device>,
    tried: bool,
}

impl Output {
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
        if !self.tried {
            self.tried = true;
            let (send, mut play) = Playback::new(Traffic::<SLOTS>::default());
            match Device::open(move |out| play.fill(out)) {
                Ok(device) => {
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
    ) -> (Tick<SLOTS>, Mix) {
        let mut tick = Tick {
            sound: self.sound,
            ..Default::default()
        };
        let mut mix = self.mix;
        let here = &report.crafts[report.helm];
        if here.away() || self.at.chart != here.at.chart {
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
        let wind = DVec3::from(world.wind_at(at, above.max(0.))) - velocity;
        tick.weather = Weather {
            wind: if mix.underwater || mix.cab {
                0.
            } else {
                wind.length() as f32
            },
            rain: report.falling.rain as f32,
            roof: mix.cab || report.falling.misses(at),
            water: below.water > 0.,
        };
        for ((card, craft), shown) in crafts.iter().zip(report.crafts.iter()) {
            if shown.at.chart != at.chart {
                continue;
            }
            // With normal pitch in slow motion the delay line runs in wall time.
            let relative = (DVec3::from(shown.velocity) - velocity) * self.velocity_scale;
            let path = |source: Location, wet| {
                Path::new(&self.listener, source.relative_to(at).into(), relative, wet)
            };
            match craft.motors(world) {
                Some(Motors::Road(v)) => {
                    if let Some(i) = FLEET.iter().position(|c| c == *card) {
                        tick.machines[i] = Machine::vehicle(path(shown.at, false), v);
                    }
                }
                Some(Motors::Water(boat)) => {
                    let pose = boat.pose();
                    for (slot, d) in tick.machines[FLEET.len()..]
                        .iter_mut()
                        .zip(&boat.vessel.drives)
                    {
                        let leg = d.hub - d.pivot;
                        let hub = pose.place(d.pivot + d.lean(boat.vessel.wheel) * leg);
                        let bed = world.sample(hub);
                        let wet = bed.water > 0. && bed.height + bed.water > hub.local[1];
                        slot.path = path(pose.place(d.pivot), wet);
                        slot.drive = Drive::piston(
                            &d.make,
                            &d.motor,
                            d.crank,
                            d.gear as i32,
                            leg.length(),
                            wet,
                        );
                    }
                }
                None => {}
            }
        }
        (tick, mix)
    }
}

#[derive(Default)]
pub struct Link {
    pub feed: Option<Feed>,
    pub ears: Option<Ears>,
}

impl Link {
    pub fn publish(
        &mut self,
        world: &Domain,
        crafts: &[(&'static Card, Box<dyn Craft>)],
        report: &Report,
    ) {
        if let (Some(tx), Some(ears)) = (&mut self.feed, self.ears) {
            tx.write(ears.hear(world, crafts, report));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{field::Field, options::Options};
    use clap::Parser;
    use oxel_ground::systems::clock::Simulation;

    #[test]
    fn a_live_pickup_reaches_only_the_connected_ears() {
        let options = Options::parse_from(["lab", "--map", "grounds"]);
        let site = options.site().unwrap();
        let mut field = Field::new(options.map, site, 42, None);
        let game = Game::new(&options, site, &mut field);
        let camera = game.view();
        let lens = camera.lens(camera.target, [800, 600], f64::MIN);
        let ears = Ears::new(&game, &lens);
        let (tx, mut play) = Playback::new(Traffic::<SLOTS>::default());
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
