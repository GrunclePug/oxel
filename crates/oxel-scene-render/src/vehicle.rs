//! The fleet's models and their moving parts. A game owns its controls, vehicle
//! simulation and camera. One rig describes every instance of the same build.
pub mod coats;
mod model;
pub mod rig;
pub use oxel_walker::seat;
pub mod truck;

use glam::DVec3;
use oxel_ground_render::{Gpu, SolidVertex, Solids};
use oxel_vehicle::{Build, fleet};
use rig::{Rig, Sits};
use std::sync::{Arc, LazyLock};

pub const CREDIT: &str = include_str!("../assets/vehicle/fleet/ATTRIBUTION.md");

/// A model and the build whose joints it follows. The pickup has its own
/// renderer in [truck] for tyre deformation and mapped materials.
pub struct Kind {
    pub key: &'static str,
    pub sits: Sits,
    build: fn() -> Arc<Build>,
    rig: &'static LazyLock<Rig>,
}
impl Kind {
    pub fn build(&self) -> Arc<Build> {
        (self.build)()
    }
    pub fn rig(&self) -> &Rig {
        self.rig
    }
}

macro_rules! fleet_models {
    ($($name:ident, $key:ident, $middle:ident, $seat:ident;)*) => {
        $(
            pub static $name: Kind = Kind {
                key: stringify!($key),
                sits: Sits::$seat,
                build: fleet::$key,
                rig: {
                    static RIG: LazyLock<Rig> = LazyLock::new(|| Rig::new(
                        &fleet::$key(), fleet::$middle,
                        Some(include_bytes!(concat!("../assets/vehicle/fleet/", stringify!($key), ".glb"))),
                    ));
                    &RIG
                },
            };
        )*
        pub fn kinds() -> impl Iterator<Item = &'static Kind> {
            [$(&$name),*].into_iter()
        }
    };
}

fleet_models! {
    MOTORCYCLE, motorcycle, MOTORCYCLE_MIDDLE, Astride;
    BUGGY, buggy, BUGGY_MIDDLE, Inside;
    SIXWHEELER, sixwheeler, SIXWHEELER_MIDDLE, Inside;
    RALLY, rally, RALLY_MIDDLE, Inside;
    SEDAN, sedan, SEDAN_MIDDLE, Inside;
}

/// Triangles in the model's own axes: +Z ahead, +X to the left, +Y up.
#[derive(Clone, Debug, Default)]
pub struct Shape {
    pub corners: Vec<SolidVertex>,
    pub indices: Vec<u32>,
    /// Unseen, but the water behind it is not drawn. For an open hull.
    pub lid: bool,
    /// Panes. The mean of their colour is the share of light that they let through.
    pub glass: bool,
    /// A wheel with its tyre.
    pub rubber: bool,
}
impl Shape {
    /// Upload once, keeping clear panes and water masks in their own passes.
    pub fn upload(&self, gpu: &Gpu, solids: &mut Solids) -> usize {
        if self.lid {
            solids.lid(gpu, &self.corners, &self.indices)
        } else if self.glass {
            solids.glass(gpu, &self.corners, &self.indices)
        } else if self.rubber {
            solids.shell(gpu, &self.corners, &self.indices)
        } else {
            solids.shape(gpu, &self.corners, &self.indices)
        }
    }

    /// Adds a box, given by its middle and half its size.
    pub fn block(&mut self, middle: DVec3, half: DVec3, colour: [f32; 3], rough: f32) {
        for axis in 0..3 {
            for side in [-1., 1.] {
                let mut normal = DVec3::ZERO;
                normal[axis] = side;
                let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
                let first = self.corners.len() as u32;
                for (a, b) in [(-1., -1.), (side, -side), (1., 1.), (-side, side)] {
                    let mut corner = normal;
                    (corner[u], corner[v]) = (a, b);
                    self.corners.push(SolidVertex {
                        position: (middle + corner * half).as_vec3().to_array(),
                        normal: normal.as_vec3().to_array(),
                        colour,
                        rough,
                        ..Default::default()
                    });
                }
                self.indices.extend([0, 1, 2, 0, 2, 3].map(|i| first + i));
            }
        }
    }
}

#[cfg(test)]
mod panels_tests;
