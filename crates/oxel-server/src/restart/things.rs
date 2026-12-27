//! The loose objects live on their own level, unchanging test floor.
use super::store::{Rows, THING};
use crate::rig::DT;
use anyhow::{Result, ensure};
use oxel_bodies::{
    Bodies, Part, Pose, Rod, Section, Shape, Solid, Stuff,
    state::{self, Loose},
};
use oxel_ground::{Column, Domain, Location};

pub struct Things {
    world: Domain,
    bodies: Bodies,
}

impl Things {
    pub fn new() -> Self {
        let mut world = Domain::new_box(|_: [f64; 2]| Column::default(), [[-2.25; 2], [2.25; 2]]);
        let bodies = Bodies::join(&mut world);
        Self { world, bodies }
    }

    pub fn add(&mut self, loose: Loose) -> Result<()> {
        loose.restore(&self.bodies, &mut self.world)?;
        Ok(())
    }

    pub fn awake(&self) -> usize {
        self.bodies.awake(&self.world)
    }

    pub fn step(&mut self) {
        if self.awake() > 0 {
            self.world.step_empty(DT, Location::ZERO);
        }
    }

    pub fn save(&self, rows: &mut Rows, count: usize) -> Result<()> {
        let slots = self.bodies.slots(&self.world);
        ensure!(slots.len() == count, "loose roster changed");
        for (i, slot) in slots.into_iter().enumerate() {
            rows.0
                .insert((THING, i), state::encode(&self.bodies, &self.world, slot)?);
        }
        Ok(())
    }

    pub fn drop_crate(&mut self) {
        self.bodies.add(
            &mut self.world,
            Solid::new(Shape::cuboid([0.4, 0.3, 0.4]), 400.),
            Pose::at(Location::new(1.3, 25., 0.7)),
        );
    }

    pub fn town(count: usize) -> Result<Self> {
        let mut source = Self::new();
        let pose = Pose::at(Location::ZERO);
        let rock = Part::new(
            Shape::Hull {
                points: vec![[0.; 3], [0.3, 0., 0.], [0., 0.4, 0.], [0., 0., 0.3]],
            },
            2700.,
        );
        let mut templates = vec![];
        for solid in [
            Solid::new(Shape::cuboid([0.4, 0.3, 0.4]), 350.),
            Solid::of([rock.clone(), rock.at([0., -0.1, 0.]).ballast()]),
            Solid::new(
                Shape::Cylinder {
                    radius: 0.15,
                    half: 1.3,
                },
                580.,
            ),
        ] {
            let id = source.bodies.lay(&mut source.world, solid, pose, false);
            templates.push(state::encode(&source.bodies, &source.world, id)?);
        }
        let mut piece = Rod::new(Stuff::WOOD, Section::round(0.08), 4.).marked(32);
        piece.span[0] = 1.25;
        piece.torn[0] = true;
        let id = source.bodies.add_rod(&mut source.world, piece, pose);
        templates.push(state::encode(&source.bodies, &source.world, id)?);
        let mut town = Self::new();
        for i in 0..count {
            let mut row = Loose::decode(&templates[i % templates.len()])?;
            // Generate this stock already at rest, including the cut end.
            row.asleep = true;
            row.body.at =
                row.body
                    .at
                    .translated([(i % 100) as f64 * 8., 0., 100. + (i / 100) as f64 * 8.]);
            town.add(row)?;
        }
        ensure!(town.awake() == 0);
        Ok(town)
    }
}
