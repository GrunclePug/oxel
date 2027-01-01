//! The boat together with the water behind its propellers in three dimensions.
use crate::{
    Blades, Boat,
    foil::friction,
    hull::Hull,
    prop::{Inflow, Load, Propeller},
};
use glam::{DVec2, DVec3};
use oxel_ground::{Ground, Guest, Location};
use crate::whitewater::{Bottom, Push, Screw, Section, Solid, Spinner, Stirred, Work, world::RHO};
use std::{f64::consts::PI, sync::Arc};

/// A boat that stirs the water.
pub struct Racing {
    pub boat: Boat,
    pub water: Stirred,
    /// Its hull from below, for the water that it stands in.
    bottom: Arc<Bottom>,
    work: Work,
    washing: bool,
}
impl Racing {
    pub fn new(boat: Boat) -> Self {
        Self {
            bottom: Arc::new(bottom(&boat.vessel.hull)),
            boat,
            work: Work::default(),
            washing: false,
            water: Stirred::new(),
        }
    }
    pub fn place(&mut self, at: Location, heading: f64) {
        self.boat.place(at, heading);
        self.water.clear();
        self.washing = false;
    }
}

/// From midships on the keel, fixed even when a refit shifts the centre of mass.
fn bottom(hull: &Hull) -> Bottom {
    /// Half the width of a cell of the water, m.
    const FINE: f64 = 0.035;
    let ribs = hull.ribs();
    // Where a line up at `x` first meets a closed section.
    let low = |rib: &[DVec3], x: f64| {
        rib.iter()
            .zip(rib.iter().cycle().skip(1))
            .filter(|(a, b)| (a.x - x) * (b.x - x) <= 0. && a.x != b.x)
            .map(|(a, b)| a.y + (b.y - a.y) * (x - a.x) / (b.x - a.x))
            .reduce(f64::min)
    };
    let half = DVec2::new(0.5 * hull.beam(), 0.5 * hull.length());
    Bottom::new([(-half).to_array(), half.to_array()], FINE, |[x, z]| {
        let z = z + half.y;
        let next = ribs.iter().position(|r| r[0].z > z)?.max(1);
        let (a, b) = (&ribs[next - 1], &ribs[next]);
        let t = (z - a[0].z) / (b[0].z - a[0].z);
        let (a, b) = (low(a, x)?, low(b, x)?);
        Some(a + (b - a) * t)
    })
}

/// Kinematic viscosity of water at 16 °C, m²/s.
const NU: f64 = 1.1e-6;

/// A ring of `count` blades that move at `speed` and give the water `load`, N
/// for each metre of one blade. `open` is the share whose back is open to the
/// air.
fn ring(
    [r, dr, chord, thick]: [f64; 4],
    count: f64,
    speed: f64,
    load: [f64; 2],
    open: f64,
) -> Section {
    let drag = 2. * friction((speed * chord / NU).max(1e3)) * (1. + 2. * thick);
    let load = load.map(|l| l * dr * count);
    Section {
        r,
        wide: dr,
        force: load.map(|f| f / RHO),
        lost: 0.5 * speed.powi(3) * chord * dr * drag * count,
        wake: 0.5 * drag * chord,
        // At a small angle a plate whose back is open to the air carries π/4 of
        // its chord times the sine of that angle times the density and the speed
        // squared (Kirchhoff 1869). So the hollow behind it is that wide where
        // the water comes off. How fast air fills it nobody has measured.
        air: open * 4. / PI * load[0].hypot(load[1]) / (RHO * speed.max(1.)),
    }
}
/// A propeller in steady water, for a tank without a boat.
pub fn settled(prop: &Propeller, spin: f64, inflow: &Inflow) -> (Spinner, Load) {
    let (load, wake) = prop.settled(spin, inflow);
    let section = |(s, ring_load): (&crate::prop::Station, &[f64; 2])| {
        ring(
            [s.r, s.dr, s.chord, s.thick],
            prop.blades,
            (spin * s.r).hypot(inflow.along),
            ring_load.map(|l| l / (s.dr * prop.blades)),
            wake.air,
        )
    };
    let sections = prop.stations.iter().zip(&wake.rings).map(section).collect();
    let blades = Spinner {
        axis: [0., 0., 1.],
        up: [0., 1., 0.],
        spin,
        count: prop.blades as usize,
        sections,
        ..Spinner::default()
    };
    (blades, load)
}

/// What a propeller did in a tick of `dt` seconds.
fn screw(b: &Blades, dt: f64) -> Screw {
    let along = b.velocity.dot(b.axis);
    let section = |s: &crate::Section| {
        ring(
            [s.r, s.dr, s.chord, s.thick],
            b.count as f64,
            (b.spin * s.r).hypot(along),
            s.load.map(|l| l / dt),
            b.air,
        )
    };
    Screw {
        hub: b.hub.translated((-b.velocity * dt).to_array()),
        blades: Spinner {
            hub: [0.; 3],
            velocity: b.velocity.to_array(),
            axis: b.axis.to_array(),
            up: b.up.to_array(),
            turn: b.turn - b.spin * dt,
            spin: b.spin,
            count: b.count,
            sections: b.sections.iter().map(section).collect(),
        },
        gas: b.exhaust,
        opening: b.hub_radius,
    }
}
/// Impulse that the blades themselves gave the water, N s.
fn given(b: &Blades) -> DVec3 {
    -b.axis * b.sections.iter().map(|s| s.load[0] * s.dr).sum::<f64>() * b.count as f64
}

impl Guest for Racing {
    fn at(&self) -> Location {
        self.boat.at()
    }
    fn supports(&self, hold: &mut dyn FnMut(Location)) {
        self.boat.supports(hold);
    }
    fn meet(&mut self, ground: &mut dyn Ground, base: Location, dt: f64) {
        self.boat.meet(ground, base, dt);
        if !self.boat.wash() {
            // Leave new impulses to Boat, which returns them to the lake.
            if self.washing {
                self.water.finish(ground, base);
                self.washing = false;
            }
            return;
        }
        self.washing = true;
        let previous = std::mem::replace(&mut self.work.contact, self.boat.shared_contact());
        let taken = self.boat.take_race();
        let work = &mut self.work;
        work.solids.clear();
        work.pushes.clear();
        work.screws.clear();
        if !taken.is_empty() {
            let blades = self.boat.blades();
            work.screws.extend(blades.iter().map(|b| screw(b, dt)));
            // The legs did the rest, between the hub and the surface.
            let each = (1. / blades.len() as f64)
                * (taken.iter().map(|t| t.1).sum::<DVec3>()
                    - blades.iter().map(given).sum::<DVec3>());
            work.pushes.extend(blades.iter().map(|b| {
                let from = b.hub.translated((b.velocity * -dt).to_array());
                let to = from.translated((b.up * 1.5 * b.radius).to_array());
                Push {
                    from,
                    to,
                    velocity: b.velocity.to_array(),
                    impulse: each.to_array(),
                }
            }));
        }
        let pose = self.boat.pose();
        work.solids.push(Solid {
            at: pose.place(DVec3::Z * (self.boat.vessel.hull.length() * 0.5)),
            axes: [DVec3::X, DVec3::Y, DVec3::Z].map(|a| (pose.turn * a).to_array()),
            bottom: self.bottom.clone(),
        });
        let boat = &self.boat;
        self.water.keep(boat.wash_tiles());
        self.water
            .follow(ground, base, dt, &|at| boat.wave(at), work);
        work.contact = previous;
    }
}
