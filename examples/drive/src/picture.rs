//! The window and recorder share one view of the car.
use super::Drive;
use anyhow::Result;
use oxel_ground_render::{Actors, Gpu, Landscape, Solids};
use oxel_scene_render::vehicle::{
    SEDAN,
    rig::Shows,
    truck::{State, Truck},
};
use wgpu::{Texture, TextureFormat};

pub struct Picture {
    pub view: Landscape,
    car: Car,
}

enum Car {
    Pickup(Box<Truck>),
    Sedan(Box<Solids>),
}

impl Car {
    fn actors(&mut self) -> &mut dyn Actors {
        match self {
            Self::Pickup(truck) => truck.as_mut(),
            Self::Sedan(parts) => parts.as_mut(),
        }
    }
}

impl Picture {
    pub fn new(gpu: Gpu, format: TextureFormat, size: [u32; 2], sedan: bool) -> Result<Self> {
        let mut car = if sedan {
            Car::Sedan(Box::new(SEDAN.rig().solids(&gpu)))
        } else {
            Car::Pickup(Box::new(Truck::new(&gpu)?))
        };
        let view = Landscape::new(gpu, size, format, 1200., car.actors())?;
        Ok(Self { view, car })
    }

    pub fn draw(&mut self, drive: &Drive, target: &Texture) {
        let pose = drive.world.pose();
        let car = drive.world.pickup().expect("the pass has a car");
        match &mut self.car {
            Car::Pickup(truck) => truck.update(State {
                pose,
                brake: car.braking > 0.,
                paint: [0.82, 0.16, 0.035],
                laden: 0.,
                whole: true,
            }),
            Car::Sedan(parts) => {
                SEDAN
                    .rig()
                    .show(parts, car, Shows { manned: true }, pose.position)
            }
        }
        self.view
            .draw(&drive.world, &drive.camera, self.car.actors(), target);
    }
}
