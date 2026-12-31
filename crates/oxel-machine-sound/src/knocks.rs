//! Route measured contacts to short voices. Keep the tools and gear lever
//! independent so a shower of stones cannot swallow a shift or a footfall.
use crate::{
    contacts::{Contact, Impact, Material},
    passage::{Boots, Earth, Passage},
};
use oxel_audio::live::{
    Voice,
    impacts::{Cursor, Event, Events, Impacts, Material as Surface},
};

fn material(surface: Surface) -> Material {
    match surface {
        Surface::Steel => Material::Metal,
        Surface::Panel => Material::Car,
        Surface::Wood => Material::Wood,
        Surface::Stone => Material::Rock,
        Surface::Rubber => Material::Rubber,
        Surface::Gravel => Material::Gravel,
        Surface::Sand => Material::Sand,
        Surface::Earth => Material::Dirt,
        Surface::Mud => Material::Mud,
        Surface::Snow => Material::Snow,
        Surface::Water => Material::Water,
    }
}

fn measured(event: Event) -> Option<Contact> {
    match event {
        Event::Blow(_) | Event::Wade(_) | Event::Mud(_) => None,
        Event::Contact(hit) => {
            if hit.speed < 0.18 || hit.impulse < 0.002 {
                return None;
            }
            let materials = std::array::from_fn(|i| match hit.material[i] {
                // Wide wooden bodies in the lab are hollow crates.
                Surface::Wood if hit.size[i] >= 0.32 => Material::Crate,
                Surface::Panel if hit.material.contains(&Surface::Water) => Material::Hull,
                Surface::Stone if hit.mass[i].is_none() => Material::Asphalt,
                other => material(other),
            });
            let inverse: f64 = hit
                .mass
                .into_iter()
                .flatten()
                .filter(|m| *m > 0.)
                .map(f64::recip)
                .sum();
            let curvature: f64 = hit
                .radius
                .into_iter()
                .flatten()
                .filter(|r| *r > 0.)
                .map(f64::recip)
                .sum();
            Some(Contact {
                materials,
                radius: if curvature > 0. {
                    curvature.recip() as f32
                } else {
                    0.
                },
                mass: if inverse > 0. {
                    inverse.recip() as f32
                } else {
                    0.
                },
                impulse: hit.impulse as f32,
                speed: hit.speed as f32,
                wetness: hit.wetness as f32,
                ..Contact::default()
            })
        }
        Event::Step {
            surface,
            mass,
            speed,
            load,
            slip,
            sunk,
            wetness,
            ..
        } => {
            if speed < 0.08 && load < 1000. {
                return None;
            }
            // Estimate heel impulse from the effective leg mass and descent.
            // The solver's first-tick impulse changes with the tick length.
            let down = (0.22 * speed + 0.012 * load / mass.max(1.)).clamp(0.24, 3.);
            let ground = if surface == Surface::Stone {
                Material::Asphalt
            } else {
                material(surface)
            };
            Some(Contact {
                materials: [Material::Boot, ground],
                impulse: (0.09 * mass * down) as f32,
                mass: (0.09 * mass) as f32,
                speed: down as f32,
                tangent: (slip.abs() + 4. * sunk.max(0.)) as f32,
                wetness: wetness as f32,
                ..Contact::default()
            })
        }
        Event::Debris {
            water,
            count,
            impulse,
        } => {
            if count == 0 || impulse < 0.0001 {
                return None;
            }
            // Group reports have no velocity. Use representative ejection
            // speeds and infer a single stone's mass from the mean impulse.
            let speed = if water { 4. } else { 12. };
            let mass = impulse / (count as f64 * speed);
            Some(Contact {
                materials: [
                    Material::Floor,
                    if water {
                        Material::Water
                    } else {
                        Material::Gravel
                    },
                ],
                speed: speed as f32,
                mass: mass as f32,
                impulse: impulse as f32,
                wetness: if water { 1. } else { 0. },
                grain_m: if water {
                    0.
                } else {
                    libm::cbrt(6. * mass / (2650. * std::f64::consts::PI)) as f32
                },
                ..Contact::default()
            })
        }
    }
}

const LIMIT: usize = 120_000;

#[expect(
    clippy::large_enum_variant,
    reason = "The audio callback cannot box a new impact"
)]
enum Hit {
    Contact(Impact),
    Recorded(Passage),
}

impl Hit {
    fn sample(&mut self) -> f32 {
        match self {
            Self::Contact(hit) => hit.sample(),
            Self::Recorded(wave) => wave.sample(),
        }
    }

    fn ended(&self, heard: usize, quiet: usize) -> bool {
        match self {
            Self::Contact(hit) => quiet >= 2400 || (!hit.is_active() && quiet >= 96),
            // The drops may not have landed yet. Measure at the ear, so
            // distance never shortens the gap between the two sounds.
            Self::Recorded(wave) => heard >= wave.length && quiet >= 96,
        }
    }
}

#[derive(Default)]
struct Slot {
    path: Voice,
    hit: Option<Hit>,
    left: usize,
    flight: usize,
    ramp: [f32; 2],
    quiet: usize,
}

#[derive(Default)]
pub(super) struct Knocks {
    tools: Impacts,
    boots: Boots,
    mud: Earth,
    blows: Events,
    cursor: Cursor,
    slots: [Slot; 24],
}

impl Knocks {
    pub fn tune(&mut self, events: &Events) -> bool {
        let (reset, arrivals) = events.read(&mut self.cursor);
        if reset {
            for slot in &mut self.slots {
                slot.hit = None;
                slot.path.reset();
            }
            self.blows.reset();
            self.boots = Boots::default();
            self.mud = Earth::default();
        }
        for (serial, path, event) in arrivals {
            if let Event::Blow(blow) = event {
                self.blows.push(path, blow);
                continue;
            }
            // Reserve the first eight places for steps and body collisions.
            let pool = match event {
                Event::Debris { .. } => &mut self.slots[8..],
                Event::Contact(_) => &mut self.slots[4..],
                _ => &mut self.slots[..],
            };
            let Some(slot) = pool.iter_mut().find(|s| s.hit.is_none()) else {
                continue;
            };
            let recorded = match event {
                Event::Wade(w) => self.boots.cross(w, serial),
                Event::Mud(m) => self.mud.sound(m, serial),
                _ => None,
            };
            let hit = if let Some(passage) = recorded {
                // The recordings have a lead-in of their own.
                slot.ramp = [1.; 2];
                Hit::Recorded(passage)
            } else {
                let Some(contact) = measured(event) else {
                    continue;
                };
                let mut voice = Impact::new(serial as u32);
                voice.strike(contact);
                if !voice.is_active() {
                    continue;
                }
                slot.ramp = [0.; 2];
                Hit::Contact(voice)
            };
            slot.quiet = 0;
            slot.left = LIMIT;
            // Leave time for the first wave to reach the listener.
            // Two seconds exceeds the longest route within REACH.
            slot.flight = 96_000;
            slot.path.reset();
            slot.path.aim(path);
            slot.hit = Some(hit);
        }
        self.tools.tune(&self.blows);
        reset
    }

    pub fn sample(&mut self) -> [f32; 2] {
        let mut frame = self.tools.sample();
        for slot in &mut self.slots {
            let Some(hit) = slot.hit.as_mut() else {
                continue;
            };
            let mut arrived = [0.; 2];
            slot.path.mix(&mut arrived, || hit.sample());
            if slot.flight > 0 && arrived == [0.; 2] {
                slot.flight -= 1;
                if slot.flight == 0 {
                    slot.hit = None;
                }
                continue;
            }
            slot.flight = 0;
            slot.left -= 1;
            let fade = (slot.left as f32 / 480.).min(1.);
            // Voice fades in a continuous source after its travel time.
            // Cancel only that gain ramp, per ear, so the first pressure
            // pulse survives. Keep distance, air absorption and ear lag.
            for ((ear, sample), ramp) in frame.iter_mut().zip(arrived).zip(&mut slot.ramp) {
                if *ramp > 0. || sample != 0. {
                    *ramp += 0.004 * (1. - *ramp);
                    *ear += fade * sample / *ramp;
                }
            }
            // Retire on the received tail. The source can finish while
            // the distant listener is still waiting for the first sample.
            if arrived.iter().all(|v| v.abs() < 1e-5) {
                slot.quiet += 1;
            } else {
                slot.quiet = 0;
            }
            if slot.left == 0 || hit.ended(LIMIT - slot.left, slot.quiet) {
                slot.hit = None;
            }
        }
        frame
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::DVec3;
    use oxel_audio::{Listener, live::Path};

    #[test]
    fn the_drops_arrive_after_a_quiet_gap_even_at_a_distance() {
        let mut knocks = Knocks::default();
        let mut events = Events::default();
        let path = Path::new(&Listener::default(), DVec3::Z * 171.5, DVec3::ZERO, false);
        let w = oxel_audio::live::impacts::Wade {
            depth: 0.01,
            speed: 2.,
            normal: 2.,
            area: 0.03,
            spray: 3.1,
            gravity: 9.81,
            ..Default::default()
        };
        events.record(path, Event::Wade(w));
        let stats = allocation_counter::measure(|| {
            knocks.tune(&events);
            knocks.tune(&events);
            assert_eq!(knocks.slots.iter().filter(|s| s.hit.is_some()).count(), 1);
            let mut early = 0.;
            let mut late = 0.;
            for frame in 0..96_000 {
                let p = knocks.sample()[0].abs();
                match frame {
                    0..24_000 => assert_eq!(p, 0.),
                    24_000..48_000 => early += p,
                    51_500..53_000 => assert!(p < 1e-6),
                    54_400.. => late += p,
                    _ => (),
                }
            }
            assert!(early > 0.001 && late > 0.001);
            assert!(knocks.slots.iter().all(|s| s.hit.is_none()));
            events.record(path, Event::Wade(w));
            knocks.tune(&events);
            events.reset();
            assert!(knocks.tune(&events));
            assert!(knocks.slots.iter().all(|s| s.hit.is_none()));
        });
        assert_eq!(stats.count_total, 0);
    }

    #[test]
    fn the_first_millisecond_of_a_hit_survives_the_mixer() {
        let mut knocks = Knocks::default();
        let mut events = Events::default();
        let path = Path::new(&Listener::default(), DVec3::ZERO, DVec3::ZERO, false);
        let event = Event::Contact(oxel_audio::live::impacts::Contact {
            material: [Surface::Steel; 2],
            size: [0.1; 2],
            mass: [Some(2.); 2],
            radius: [Some(0.06); 2],
            speed: 3.,
            impulse: 3.,
            wetness: 0.,
        });
        events.record(path, event);
        knocks.tune(&events);
        let mut raw = Impact::new(0);
        raw.strike(measured(event).unwrap());
        let source: f32 = (0..48).map(|_| raw.sample().abs()).sum();
        let mixed: f32 = (0..48).map(|_| knocks.sample()[0].abs()).sum();
        assert!(
            mixed > 0.40 * source && mixed < source,
            "{mixed} of {source}"
        );
    }

    #[test]
    fn the_last_rustle_releases_the_slot() {
        let mut knocks = Knocks::default();
        let mut events = Events::default();
        let path = Path::new(&Listener::default(), DVec3::Z * 3., DVec3::ZERO, false);
        events.record(
            path,
            Event::Contact(oxel_audio::live::impacts::Contact {
                material: [Surface::Stone, Surface::Earth],
                size: [0.06; 2],
                mass: [Some(1.), None],
                radius: [None; 2],
                impulse: 1.,
                speed: 1.,
                wetness: 0.,
            }),
        );
        knocks.tune(&events);
        assert!(knocks.slots.iter().any(|s| s.hit.is_some()));
        for _ in 0..48_000 {
            knocks.sample();
        }
        assert!(knocks.slots.iter().all(|s| s.hit.is_none()));
    }

    #[test]
    fn distant_debris_arrives_after_its_local_ring_has_ended() {
        let mut knocks = Knocks::default();
        let mut events = Events::default();
        let path = Path::new(&Listener::default(), DVec3::Z * 171.5, DVec3::ZERO, false);
        events.record(
            path,
            Event::Debris {
                water: false,
                count: 1,
                impulse: 0.1,
            },
        );
        knocks.tune(&events);
        for _ in 0..24_000 {
            assert_eq!(knocks.sample(), [0.; 2]);
        }
        assert!((0..500).any(|_| knocks.sample() != [0.; 2]));
    }

    #[test]
    fn a_burst_of_debris_leaves_space_for_a_step() {
        let mut knocks = Knocks::default();
        let path = Path::new(&Listener::default(), DVec3::X * 34.3, DVec3::ZERO, false);
        let mut events = Events::default();
        for _ in 0..16 {
            events.record(
                path,
                Event::Debris {
                    water: false,
                    count: 3,
                    impulse: 0.1,
                },
            );
        }
        knocks.tune(&events);
        events.record(
            path,
            Event::Step {
                surface: Surface::Gravel,
                mass: 76.,
                speed: 1.6,
                load: 780.,
                impulse: 6.,
                slip: 0.1,
                sunk: 0.005,
                wetness: 0.1,
            },
        );
        let stats = allocation_counter::measure(|| {
            knocks.tune(&events);
            knocks.tune(&events);
            assert_eq!(knocks.slots.iter().filter(|s| s.hit.is_some()).count(), 17);
            for _ in 0..4800 {
                assert_eq!(knocks.sample(), [0.; 2]);
            }
            assert!((0..96).any(|_| knocks.sample()[1] != 0.));
            events.reset();
            assert!(knocks.tune(&events));
            assert_eq!(knocks.sample(), [0.; 2]);
        });
        assert_eq!(stats.count_total, 0);
    }
}
