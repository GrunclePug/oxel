//! What there is to film: a small closed box for each effect, and open ground
//! for what the levels of detail do. The clouds are made by hand, so that the
//! number tells about the way they are drawn, whatever tyres throw today.
use crate::maps;
use oxel_ground::{Column, Controls, Domain, Location, Material, Particle};
use std::f32::consts::PI;

/// Which part of a picture is looked at.
#[derive(Clone, Copy)]
pub enum Part {
    /// These particles, by the picture with them less the picture without.
    Particles(fn(&Particle) -> bool),
    /// The ground or the water itself.
    Surface,
}
pub struct Effect {
    pub name: &'static str,
    pub part: Part,
    /// Where the eye is, in metres over the water.
    pub above_water: Option<f64>,
    scene: fn() -> Scene,
}
pub struct Scene {
    pub world: Domain,
    pub centre: Location,
    /// Metres from the camera.
    pub range: f64,
    pub yaw: f64,
    pub pitch: f64,
    pub sun: oxel_ground_render::Sun,
    /// Particles besides those of the world.
    puffs: Vec<Particle>,
}

fn haze(p: &Particle) -> bool {
    p.haze
}
fn dust(p: &Particle) -> bool {
    p.haze && !p.water && p.material != Material::Snow
}
fn mist(p: &Particle) -> bool {
    p.haze && p.water
}
fn powder(p: &Particle) -> bool {
    p.haze && !p.water && p.material == Material::Snow
}
fn drops(p: &Particle) -> bool {
    !p.haze && p.water
}
fn stones(p: &Particle) -> bool {
    !p.haze && !p.water
}

pub const EFFECTS: &[Effect] = &[
    Effect {
        name: "dust",
        part: Part::Particles(haze),
        above_water: None,
        scene: || trail(Material::Dirt),
    },
    Effect {
        name: "mist",
        part: Part::Particles(haze),
        above_water: None,
        scene: || trail(Material::Mud),
    },
    Effect {
        name: "powder",
        part: Part::Particles(haze),
        above_water: None,
        scene: || trail(Material::Snow),
    },
    Effect {
        name: "drops",
        part: Part::Particles(drops),
        above_water: None,
        scene: || curtain(true),
    },
    Effect {
        name: "stones",
        part: Part::Particles(stones),
        above_water: None,
        scene: || curtain(false),
    },
    Effect {
        name: "ground",
        part: Part::Surface,
        above_water: None,
        scene: || open("grounds", "dirt", [40.5, 24.]),
    },
    Effect {
        name: "snow-cover",
        part: Part::Surface,
        above_water: None,
        scene: || open("divide", "route", [4., 2.]),
    },
    Effect {
        name: "water",
        part: Part::Surface,
        above_water: None,
        scene: || open("lake", "beach", [64., 44.]),
    },
    Effect {
        name: "waterline",
        part: Part::Surface,
        above_water: Some(0.),
        scene: harbour,
    },
    Effect {
        name: "under-water",
        part: Part::Surface,
        above_water: Some(-0.8),
        scene: harbour,
    },
];
/// The same parts in whatever a replay has come to.
pub const IN_A_REPLAY: &[(&str, Part)] = &[
    ("dust", Part::Particles(dust)),
    ("mist", Part::Particles(mist)),
    ("powder", Part::Particles(powder)),
    ("drops", Part::Particles(drops)),
    ("stones", Part::Particles(stones)),
    ("surface", Part::Surface),
];

impl Effect {
    pub fn scene(&self) -> Scene {
        (self.scene)()
    }
}
impl Scene {
    pub fn particles(&self) -> Vec<Particle> {
        self.puffs
            .iter()
            .chain(self.world.particles())
            .copied()
            .collect()
    }
    /// Go on by `dt` seconds. The clouds drift and spread as the wind takes them.
    pub fn advance(&mut self, dt: f64) {
        let parked = Controls {
            brake: true,
            ..Controls::default()
        };
        self.world
            .step_among(dt, parked, Some(self.centre), &mut []);
        for p in &mut self.puffs {
            p.position = p.position.translated(p.pace.map(|v| f64::from(v) * dt));
            p.drift = std::array::from_fn(|k| p.drift[k] + p.breeze[k] * dt as f32);
            p.scatter += p.widens * dt as f32;
            if !p.haze {
                p.velocity[1] -= 9.81 * dt;
                p.pace = p.velocity.map(|v| v as f32);
            }
            p.age_s += dt as f32;
        }
    }
}

/// Two trails as rear tyres leave them, 14 m long, seen from the side.
fn trail(from: Material) -> Scene {
    let ground = move |[x, z]: [f64; 2]| Column {
        height: 0.05 * (0.7 * x).sin() * (0.9 * z).cos(),
        soil: if from == Material::Snow {
            [0.; 4]
        } else {
            [0.1, 0.1, 0.4, 0.]
        },
        snow_depth: if from == Material::Snow { 0.2 } else { 0. },
        water_level: (from == Material::Mud).then_some(0.12),
        ..Column::default()
    };
    let world = Domain::new_box(ground, [[-9., -5.], [9., 5.]]);
    let mut puffs = Vec::new();
    for i in 0..56_u32 {
        // An even scramble, the same in every run.
        let noise = |k: u32| (f64::from((i * 0x9e37 + k * 0x79b9) % 997) / 498.5 - 1.) as f32;
        let age = 0.06 * i as f32;
        let scatter = 0.16 + 0.34 * age.sqrt() + 0.05 * noise(1);
        let side = if i % 2 == 0 { -0.8 } else { 0.8 };
        // So much that a line through the middle of a puff loses a third.
        let (depth, diameter) = (
            0.42 / (1. + 0.8 * age),
            if from == Material::Mud { 6e-5 } else { 1.2e-5 },
        );
        let area = depth * 2. * PI * scatter * scatter;
        let wind = [0.9, 0.05, 0.2];
        puffs.push(Particle {
            haze: true,
            water: from == Material::Mud,
            material: from,
            mineral_area: if from == Material::Dirt {
                [0., 0.2, 0.8, 0.]
            } else {
                [0.; 4]
            },
            position: Location::new(
                f64::from(-6.5 + 0.25 * i as f32),
                f64::from(0.25 + 0.42 * age.sqrt() + 0.12 * noise(2)),
                f64::from(side + 0.25 * noise(3)),
            ),
            pace: wind,
            velocity: wind.map(f64::from),
            breeze: wind,
            drift: wind.map(|v| v * age),
            scatter,
            widens: 0.17 / age.sqrt().max(0.3),
            radius: (area * diameter / 1.5 * 0.75 / PI).cbrt(),
            drop_diameter: diameter,
            orientation: [0., 0., 0., 1.],
            id: i + 1,
            age_s: age,
            ..Particle::default()
        });
    }
    let sun = oxel_ground_render::Sun {
        azimuth: 116.,
        elevation: 28.,
    };
    Scene {
        world,
        centre: Location::new(0., 0.8, 0.),
        range: 8.,
        yaw: 0.35,
        pitch: 0.16,
        sun,
        puffs,
    }
}

/// A thin curtain of drops or stones in the air, coarse ones low and fine ones
/// high. Thin, so that each pixel of it is at one known distance.
fn curtain(water: bool) -> Scene {
    let ground = move |_: [f64; 2]| Column {
        soil: [0.3, 0., 0., 0.],
        water_level: water.then_some(0.1),
        ..Column::default()
    };
    let world = Domain::new_box(ground, [[-6., -6.], [6., 6.]]);
    let puffs = (0..240_u32)
        .map(|i| {
            let noise = |k: u32| (f64::from((i * 0x9e37 + k * 0x79b9) % 997) / 498.5 - 1.) as f32;
            let (age, lift) = (0.1 + 0.002 * i as f32, 0.5 + 0.5 * noise(1));
            let speed = [2.5 * noise(2), 2.5 - 9.81 * age, 0.3 * noise(3)];
            let at = [2.4 * noise(4), 0.3 + 1.4 * lift, 0.06 * noise(3)];
            // A thousand drops or eight stones each.
            let (diameter, count) = if water {
                (0.004 - 0.0032 * lift, 1000_f32)
            } else {
                (0.03 - 0.024 * lift, 8.)
            };
            Particle {
                water,
                moisture: 1.,
                material: if water {
                    Material::default()
                } else {
                    Material::Gravel
                },
                mineral_area: if water { [0.; 4] } else { [1., 0., 0., 0.] },
                position: Location::ZERO.translated(at.map(f64::from)),
                velocity: speed.map(f64::from),
                pace: speed,
                drop_diameter: if water { diameter } else { 0. },
                solid_radius: if water { 0. } else { 0.5 * diameter },
                solid_count: if water { 0. } else { count },
                radius: 0.5 * diameter * count.cbrt(),
                strip: [0.18, 0., 0.],
                arc: speed.map(|v| 0.02 * v),
                fan: [0.1, 0.12, 0.],
                scatter: 0.02 + 0.03 * age,
                orientation: [0., 0., 0., 1.],
                id: i + 1,
                age_s: age,
                ..Particle::default()
            }
        })
        .collect();
    let sun = oxel_ground_render::Sun {
        azimuth: 116.,
        elevation: 28.,
    };
    Scene {
        world,
        centre: Location::new(0., 0.9, 0.),
        range: 6.,
        yaw: 0.2,
        pitch: 0.1,
        sun,
        puffs,
    }
}

/// The quay and the slip from the water, for eyes at its surface and below.
fn harbour() -> Scene {
    Scene {
        yaw: -2.7,
        pitch: 0.02,
        range: 12.,
        ..open("lake", "slip", [3., 12.])
    }
}

/// A place on one of the maps, with nothing in the air.
fn open(map: &str, site: &str, [x, z]: [f64; 2]) -> Scene {
    let map = maps::find(map).expect("a map of the lab");
    let mut world = map.world(map.site(Some(site)).expect("a site of the map"), 42);
    // The pickup would only stand in the way.
    world.relocate(Location::new(x - 60., 0., z - 60.), 0.);
    let mut centre = Location::new(x, 0., z);
    world.set_observer(centre);
    let here = world.sample(centre);
    centre.local[1] = here.height + here.water.max(0.) + 0.4;
    Scene {
        world,
        centre,
        range: 8.4,
        yaw: 0.35,
        pitch: 0.26,
        sun: map.sun,
        puffs: vec![],
    }
}
