//! Read each change once, even if the window asks twice about a paused tick.
use super::{Card, FLEET, Report, SLOTS};
use glam::{DQuat, DVec3};
use oxel_audio::live::{
    Path,
    impacts::{Blow, Contact, Event, Events, Material, Wade},
};
use oxel_bodies::{Bodies, ImpactMaterial};
use oxel_ground::{
    Brush, Diagnostics, Domain, Location, Material as Soil, Tool,
    systems::{Slot, Time},
};
use oxel_machine_sound::{
    Tick,
    tools::{Work, Wrench},
};
use oxel_walker::{Person, Sole, footing::AREA};

fn material(m: Soil) -> Material {
    match m {
        Soil::Asphalt => Material::Stone,
        Soil::Gravel => Material::Gravel,
        Soil::Sand => Material::Sand,
        Soil::Dirt => Material::Earth,
        Soil::Mud => Material::Mud,
        Soil::Snow => Material::Snow,
    }
}

fn floor(world: &Domain, at: Location) -> Material {
    let ground = world.sample(at);
    if ground.height + ground.water > at.local[1] && ground.water > 0. {
        Material::Water
    } else {
        material(ground.dominant())
    }
}

#[derive(Default)]
pub(super) struct Contacts {
    pub events: Events,
    pub screens: [oxel_audio::occlusion::Screen; FLEET.len()],
    pub surroundings: super::air::Surroundings,
    pub animals: super::animals::Animals,
    pub drips: [super::runoff::Drips; FLEET.len()],
    previous: Option<Time>,
    steps: Option<(u64, [Sole; 2])>,
    entered: [bool; 2],
    // The outboards share one lever at the helm.
    gears: [Option<i32>; FLEET.len() + 1],
    ratchets: [Option<Wrench>; FLEET.len()],
    nozzles: [Option<DVec3>; 3],
    debris: Option<Diagnostics>,
    pub brush: Option<(Location, Brush)>,
    pub saw: Option<(Location, f64)>,
    stroke: Option<(Tool, f64)>,
    cracks: [Option<Slot>; 16],
}

impl Contacts {
    pub fn reset(&mut self) {
        let mut events = self.events;
        events.reset();
        *self = Self {
            events,
            ..Self::default()
        };
    }

    pub fn boots(&mut self, world: &Domain, who: &Person, path: impl Fn(Location, bool) -> Path) {
        let steps = who.books().steps;
        let feet = who.soles();
        let Some((was, old)) = self.steps.replace((steps, feet)) else {
            return;
        };
        if steps < was || who.swims() || who.lies() {
            self.entered = [false; 2];
            return;
        }
        let velocity = DVec3::from(who.velocity());
        for (i, (foot, last)) in feet.into_iter().zip(old).enumerate() {
            let lifting = last.down && !foot.down;
            let planted = foot.down && !last.down && steps > was;
            // A boot can break the surface long before it reaches the bed.
            // The solver reports the jet over several substeps of that entry.
            if lifting {
                self.entered[i] = false;
            }
            let entering = !lifting
                && !foot.down
                && !self.entered[i]
                && foot.spray > 0.
                && foot.at.relative_to(last.at)[1] < 0.;
            if !planted && !lifting && !entering {
                continue;
            }

            let at = if lifting { last.at } else { foot.at };
            let ground = world.sample(at);
            let level = ground.height + ground.water;
            // A deck can support the foot above the local bed, even over a lake.
            let depth = (level - at.local[1]).clamp(0., ground.water.max(0.));
            // A small jet below the surface just after toe-off is part of
            // the lift. Only a crossing from above can start a new entry.
            if entering && last.at.local[1] < level {
                continue;
            }
            let load = DVec3::from(foot.push).length();
            let speed = velocity.length();
            if depth > 0. && (lifting || !self.entered[i]) {
                let surface = at.translated([0., level - at.local[1], 0.]);
                let [x, z] = ground.flow;
                let normal = if lifting {
                    velocity.y.max(0.)
                } else if foot.entry_speed > 0. {
                    foot.entry_speed
                } else {
                    // A slow foot may not throw a jet. Use the heel speed
                    // estimate of the dry contact, or the fall on a landing.
                    (0.22 * speed + 0.012 * load / who.mass()).max(-velocity.y)
                };
                self.events.record(
                    path(surface, false),
                    Event::Wade(Wade {
                        depth: if entering { ground.water } else { depth } as f32,
                        speed: DVec3::new(velocity.x - x, 0., velocity.z - z).length() as f32,
                        normal: normal as f32,
                        area: if foot.area > 0. { foot.area } else { 2. * AREA } as f32,
                        spray: foot.spray as f32,
                        gravity: who.gravity as f32,
                        lifting,
                    }),
                );
                self.entered[i] = !lifting;
            }
            if planted {
                self.entered[i] = false;
                // A thin film still transmits the heel strike. As water
                // deepens keep a low, muffled trace of the material below.
                // Halve its mean square pressure over the first 6 mm.
                let pressure = (1. + depth / 0.006).sqrt().recip() as f32;
                let dt = self.previous.map_or(0., |t| {
                    Time(world.graph().now().0.saturating_sub(t.0)).seconds()
                });
                let hit = Event::Step {
                    surface: material(ground.dominant()),
                    mass: who.mass(),
                    speed,
                    load,
                    impulse: load * dt,
                    slip: foot.slip,
                    sunk: foot.sunk,
                    wetness: ground.moisture,
                };
                self.events
                    .record(path(at, depth > 0.).emitted(pressure, false), hit);
            }
        }
    }

    /// A cold motor vanishes from the list of jets. Keep its position on the
    /// ship until the last of the roar has had time to reach the listener.
    pub fn nozzle(&mut self, i: usize, ship: &crate::craft::Shown) -> Option<Location> {
        let turn = DQuat::from_array(ship.turn);
        if let Some(jet) = ship.blasts.first() {
            self.nozzles[i] = Some(turn.inverse() * DVec3::from(jet.from.relative_to(ship.at)));
            return Some(jet.from);
        }
        Some(ship.at.translated((turn * self.nozzles[i]?).to_array()))
    }

    pub fn wrench(&mut self, card: &Card, wrench: Wrench, path: Path) {
        if let Some(i) = FLEET.iter().position(|c| c == card)
            && let Some(old) = self.ratchets[i].replace(wrench)
        {
            self.events.push(path, wrench.click(old));
        }
    }

    /// Return the force of entry and drag while water hits the pickup.
    pub fn pickup(&mut self, world: &Domain, path: Path) -> f64 {
        self.record_pickup(world.diagnostics(), path)
    }

    fn record_pickup(&mut self, d: Diagnostics, path: Path) -> f64 {
        let Some(old) = self.debris.replace(d) else {
            return 0.;
        };
        let panels = |d: Diagnostics| d.solid_hits.saturating_sub(d.wheel_hits);
        let count = panels(d).saturating_sub(panels(old));
        if count > 0 {
            let impulse =
                DVec3::from(d.body_solid_impulse_ns) - DVec3::from(old.body_solid_impulse_ns);
            self.events.record(
                path,
                Event::Debris {
                    water: false,
                    count,
                    impulse: impulse.length(),
                },
            );
        }
        // Recoil includes the weight of the film and particles can hit
        // the panels repeatedly long after the wheels leave the water.
        if d.spray_hits > old.spray_hits && d.time > old.time {
            (d.wet_ns - old.wet_ns) / (d.time - old.time)
        } else {
            0.
        }
    }

    pub fn collect(
        &mut self,
        world: &Domain,
        bodies: Option<&Bodies>,
        report: &Report,
        tick: &Tick<SLOTS>,
        path: impl Fn(Location, bool) -> Path,
    ) {
        for (old, machine) in self.gears.iter_mut().zip(&tick.machines) {
            if !machine.path.audible() {
                *old = None;
            } else if old
                .replace(machine.drive.gear)
                .is_some_and(|g| g != machine.drive.gear)
            {
                self.events.push(machine.path, Blow::lever());
            }
        }
        let now = world.graph().now();
        let Some(last) = self.previous.replace(now) else {
            return;
        };
        if now <= last {
            return;
        }
        let dt = Time(now.0 - last.0).seconds();
        if let Some(bodies) = bodies {
            let hits = bodies.impacts(world);
            for (hit, at) in hits
                .iter()
                .filter_map(|hit| {
                    let at = path(hit.at, hit.material[1] == ImpactMaterial::Water);
                    at.audible().then_some((hit, at))
                })
                .take(4)
            {
                let ground = world.sample(hit.at);
                let material = hit.material.map(|what| match what {
                    ImpactMaterial::Ground => material(ground.dominant()),
                    ImpactMaterial::Water => Material::Water,
                    ImpactMaterial::Solid { density } => Material::solid(density),
                    ImpactMaterial::Guest { gives } => Material::skin(gives.stiff),
                });
                let wetness = if material.contains(&Material::Water)
                    || (ground.water > 0. && hit.at.local[1] <= ground.height + ground.water)
                {
                    1.
                } else if hit.material.contains(&ImpactMaterial::Ground) {
                    ground.moisture
                } else {
                    0.
                };
                self.events.record(
                    at,
                    Event::Contact(Contact {
                        material,
                        mass: hit.mass,
                        radius: hit.radius,
                        size: hit.size,
                        impulse: hit.impulse,
                        speed: hit.speed,
                        wetness,
                    }),
                );
            }
        }
        if let Some(woods) = &report.woods {
            for tree in woods.pieces.iter() {
                // Only the new upper piece speaks. The stump has the same break.
                if let Some(split) = tree.breaks[0]
                    && split.age <= 2. * dt
                    && !self.cracks.contains(&Some(tree.slot))
                    && let Some(first) = tree.links.first()
                {
                    self.cracks.rotate_right(1);
                    self.cracks[0] = Some(tree.slot);
                    let at = tree.origin.translated(first.at.to_array());
                    self.events.push(
                        path(at, false),
                        Blow::fracture(tree.tree.dbh, split.energy, false),
                    );
                }
            }
        }
        if let Some((at, diameter)) = self.saw.take() {
            self.events.push(path(at, false), Blow::saw(diameter));
        }
        let last = self.stroke.take();
        if let Some((at, brush)) = self.brush.take() {
            let work = match brush.tool {
                Tool::Excavate => Work::Dig,
                Tool::PourSoil => Work::Tip,
                Tool::PourWater => Work::Pour,
                Tool::Blast => Work::Blast,
                Tool::Grade => Work::Grade,
                Tool::Drive => return,
            };
            let ground = if brush.tool == Tool::PourSoil {
                material(brush.material)
            } else {
                floor(world, at)
            };
            let mut until = last
                .filter(|(tool, _)| *tool == brush.tool)
                .map_or(0., |(_, t)| t);
            self.events.push(
                path(at, false),
                work.stroke(ground, brush.radius, brush.strength, &mut until, dt),
            );
            self.stroke = Some((brush.tool, until));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxel_audio::{
        Listener,
        live::{Mix, Playback, impacts::Cursor},
    };
    use oxel_machine_sound::{Sound, Traffic};

    fn render_panel_knock(d: Diagnostics) -> (Option<(u64, f64)>, Vec<f32>) {
        let path = Path::new(&Listener::default(), DVec3::Z * 2., DVec3::ZERO, false);
        let mut contacts = Contacts::default();
        contacts.record_pickup(Diagnostics::default(), path);
        contacts.record_pickup(d, path);

        let mut cursor = Cursor::default();
        let (_, mut arrivals) = contacts.events.read(&mut cursor);
        let debris = arrivals.find_map(|(_, _, event)| match event {
            Event::Debris {
                water: false,
                count,
                impulse,
            } => Some((count, impulse)),
            _ => None,
        });

        let (mut tx, mut play) = Playback::new(Traffic::<1>::default());
        let tick = Tick::<1> {
            events: contacts.events,
            sound: Sound {
                engine: 0.,
                tyres: 0.,
                water: 0.,
                fire: 0.,
                weather: 0.,
                animals: 0.,
                knocks: 1.,
                ..Sound::default()
            },
            ..Tick::default()
        };
        tx.write((
            tick,
            Mix {
                volume: 1.,
                speed: 1.,
                ..Mix::default()
            },
        ));
        let mut pcm = vec![0_f32; 4800];
        play.fill(&mut pcm);
        (debris, pcm)
    }

    #[test]
    fn wheel_impulses_do_not_change_panel_knocks_or_stone_mass() {
        let body = [0., 0., 0.02];
        let base_diag = Diagnostics {
            solid_hits: 1,
            wheel_hits: 0,
            solid_impulse_ns: body,
            body_solid_impulse_ns: body,
            ..Diagnostics::default()
        };
        let (base_debris, base_pcm) = render_panel_knock(base_diag);
        let (base_count, base_impulse) = base_debris.expect("body hit must trigger a panel knock");
        assert_eq!(base_count, 1);
        assert!((base_impulse - 0.02).abs() < 1e-12);
        assert!(
            base_pcm.iter().any(|s| s.abs() > 1e-4),
            "body hit produced silent panel knock"
        );

        let directions = [
            [0.10, 0., 0.],
            [-0.10, 0., 0.],
            [0., 0.10, 0.],
            [0., -0.10, 0.],
            [0., 0., 0.10],
            [0., 0., -0.10],
            [0., 0., -0.02],
        ];
        for wheel in directions {
            let total = [body[0] + wheel[0], body[1] + wheel[1], body[2] + wheel[2]];
            let diag = Diagnostics {
                solid_hits: 2,
                wheel_hits: 1,
                solid_impulse_ns: total,
                body_solid_impulse_ns: body,
                ..Diagnostics::default()
            };
            let (debris, pcm) = render_panel_knock(diag);
            let (count, impulse) = debris.expect("body + wheel hit must still trigger panel knock");
            assert_eq!(count, base_count, "wheel={wheel:?}");
            // Inferred stone mass is impulse / (count * 12.0).
            assert!(
                (impulse - base_impulse).abs() < 1e-12,
                "wheel={wheel:?} distorted panel impulse: {impulse} vs {base_impulse}"
            );
            assert_eq!(
                pcm, base_pcm,
                "wheel={wheel:?} changed rendered panel knock waveform"
            );
        }

        // Wheel hits alone trigger no panel knock and stay silent.
        let wheel_only = Diagnostics {
            solid_hits: 2,
            wheel_hits: 2,
            solid_impulse_ns: [0., 0., 0.10],
            body_solid_impulse_ns: [0.; 3],
            ..Diagnostics::default()
        };
        let (debris, pcm) = render_panel_knock(wheel_only);
        assert!(debris.is_none(), "wheel hits alone triggered panel debris");
        assert!(
            pcm.iter().all(|&s| s == 0.),
            "wheel hits alone rendered nonzero panel sound"
        );
    }
}
