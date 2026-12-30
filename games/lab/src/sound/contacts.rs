//! Read each change once, even if the window asks twice about a paused tick.
use super::{Card, FLEET, Report, SLOTS};
use glam::{DQuat, DVec3};
use oxel_audio::live::{
    Path,
    impacts::{Blow, Contact, Event, Events, Material},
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
use oxel_walker::Person;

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
    steps: Option<(u64, [bool; 2])>,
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
        let old = self.steps.replace((steps, feet.map(|f| f.down)));
        let Some((was, down)) = old else { return };
        if steps <= was || who.swims() || who.lies() {
            return;
        }
        let speed = DVec3::from(who.velocity()).length();
        for (foot, planted) in feet.iter().zip(down) {
            if foot.down && !planted {
                let surface = floor(world, foot.at);
                let load = DVec3::from(foot.push).length();
                let dt = self.previous.map_or(0., |t| {
                    Time(world.graph().now().0.saturating_sub(t.0)).seconds()
                });
                let hit = Event::Step {
                    surface,
                    mass: who.mass(),
                    speed,
                    load,
                    impulse: load * dt,
                    slip: foot.slip,
                    sunk: foot.sunk,
                    wetness: if surface == Material::Water {
                        1.
                    } else {
                        world.sample(foot.at).moisture
                    },
                };
                // The splash comes from the surface, even with the sole submerged.
                self.events.record(path(foot.at, false), hit);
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
        let d = world.diagnostics();
        let Some(old) = self.debris.replace(d) else {
            return 0.;
        };
        let panels = |d: Diagnostics| d.solid_hits.saturating_sub(d.wheel_hits);
        let count = panels(d).saturating_sub(panels(old));
        if count > 0 {
            let impulse = DVec3::from(d.solid_impulse_ns) - DVec3::from(old.solid_impulse_ns);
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
