//! Small worlds in which published experiments run again. `oxel-validation` measures
//! them, and the hall of the lab shows those of [`SHOWS`].
//!
//! Each file sets up one experiment, or in [`cases`] one case of several, and says how
//! it looks. What it has to come to stands with its rig.
use glam::{DQuat, DVec3};
use oxel_bodies::bolts::mesh::Shape;
use oxel_ground::Location;
use std::{collections::BTreeMap, sync::Arc};

pub mod beach;
pub mod bike;
pub mod cargo;
pub mod cases;
pub mod dam;
pub mod flange;
pub mod hand;
pub mod joint;
pub mod pace;
pub mod plate;
pub mod prints;
pub mod sail;
pub mod scene;
pub mod shore;
pub mod soil_bin;
pub mod splash;
pub mod tarp;
pub mod thaw;
pub mod wheel;
pub mod winched;
pub use pace::{scaled, tick, ticks};
use scene::{Body, Corner, Form, Skin, Triangles};
pub use scene::{Scene, Show};

/// Whatever the hall shows, in its order.
pub const SHOWS: &[Show] = &[
    Show::new(
        "bodies/floating-sphere",
        "Ball into water",
        cases::ball_into_water,
    ),
    Show::new(
        "bodies/drop-into-sand",
        "Ball into sand",
        cases::ball_into_sand,
    ),
    Show::new("bolts/pipe-flange", "Pipe flange", flange::pipe_flange),
    Show::new(
        "cloth/tarpaulin-in-a-storm",
        "Tarpaulin in a storm",
        tarp::scene,
    ),
    Show::new("dust/puff-in-wind", "Puff in wind", cases::puff_in_wind),
    Show::new(
        "fleet/motorcycle-lean-and-balance",
        "Motorcycle lean",
        bike::lean_and_balance,
    ),
    Show::new(
        "prints/ridges-under-snowfall",
        "Print under new snow",
        cases::print_under_snow,
    ),
    Show::new(
        "ruts/rut-in-loose-sand",
        "Wheel in sand",
        cases::wheel_in_sand,
    ),
    Show::new("sand/column-collapse", "Column of sand", cases::sand_column),
    Show::new("sea/waves-on-a-beach", "Waves on a beach", beach::surf),
    Show::new("snow/ruts-of-trucks", "Wheel in snow", cases::wheel_in_snow),
    Show::new(
        "soil/plate-on-tilled-loam",
        "Plate on loam",
        cases::plate_on_loam,
    ),
    Show::new("together/bolted-joint", "Bolted joints", joint::two_joints),
    Show::new(
        "together/strapped-crate",
        "Strapped crate",
        cargo::hard_brakes,
    ),
    Show::new("together/breached-dam", "Dam runs over", dam::overtopped),
    Show::new("together/run-ashore", "Boat runs ashore", shore::landing),
    Show::new(
        "together/into-shallow-water",
        "Stone into a pond",
        splash::two_splashes,
    ),
    Show::new(
        "together/winched-into-a-pond",
        "Winched tree",
        winched::winched_tree,
    ),
    Show::new(
        "together/raft-under-sail",
        "Raft under sail",
        sail::across_the_pond,
    ),
    Show::new(
        "together/days-of-thaw",
        "Snow, slush, mud",
        thaw::from_snow_to_mud,
    ),
    Show::new(
        "tyre/pull-and-tow-on-clay",
        "Wheel in mud",
        cases::wheel_in_mud,
    ),
    Show::new(
        "water/dam-break-profile",
        "Dam break in a flume",
        cases::dam_break_flume,
    )
    .slowed(0.25),
    Show::new(
        "water/dam-break-box",
        "Dam break on a box",
        cases::dam_break_box,
    )
    .slowed(0.25),
];

/// A shape for a scene, so many times larger.
pub fn skin(shape: &Shape, larger: f64) -> Form {
    let corners = shape.corners.iter().map(|c| Corner {
        at: c.at.map(|x| larger as f32 * x),
        normal: c.normal,
        colour: c.look.colour,
        rough: c.look.rough,
        metal: c.look.metal,
    });
    Form::Skin(Skin(Arc::new(Triangles {
        corners: corners.collect(),
        indices: shape.indices.clone(),
    })))
}
/// A line drawn tight between two places.
pub fn rope(a: Location, b: Location, radius: f64) -> Body {
    let way = DVec3::from_array(b.relative_to(a));
    let turn = DQuat::from_rotation_arc(DVec3::Y, way.normalize_or(DVec3::Y)).to_array();
    Body {
        form: Form::Rod {
            radius,
            half: 0.5 * way.length(),
        },
        at: a.translated((0.5 * way).to_array()),
        turn,
    }
}
/// Forms that differ only in how long they are, in steps of 2 mm for each half. What
/// hardly gets longer keeps its form, and the graphics card its triangles.
pub struct Lengths {
    form: fn(f64) -> Form,
    made: BTreeMap<u32, Form>,
}
impl Lengths {
    /// `form` makes one with so many metres on each side of its middle.
    pub fn new(form: fn(f64) -> Form) -> Self {
        let made = BTreeMap::new();
        Self { form, made }
    }
    pub fn of(&mut self, half: f64) -> Form {
        const STEP: f64 = 0.002;
        let (form, steps) = (self.form, (half / STEP).round().max(1.));
        let made = self.made.entry(steps as u32);
        made.or_insert_with(|| form(steps * STEP)).clone()
    }
    /// An upright one, turned so that it goes from one place to another.
    pub fn between(&mut self, a: Location, b: Location) -> Body {
        let way = DVec3::from_array(b.relative_to(a));
        let turn = DQuat::from_rotation_arc(DVec3::Y, way.normalize_or(DVec3::Y));
        Body {
            form: self.of(0.5 * way.length()),
            at: a.translated((0.5 * way).to_array()),
            turn: turn.to_array(),
        }
    }
}
/// Dam breaks as others measured them: the water in front of a box (Kleefsman 2005), and
/// the front in a flume (Jánosi 2004).
pub const ON_A_BOX: &str = include_str!("../data/scenes/kleefsman-2005.csv");
pub const IN_A_FLUME: &str = include_str!("../data/scenes/janosi-2004.csv");
/// The rows of a file with one line of names.
pub fn table(csv: &str) -> Vec<Vec<f64>> {
    csv.lines()
        .skip(1)
        .map(|l| {
            l.split(',')
                .map(|v| v.parse().expect("a number in every field"))
                .collect()
        })
        .collect()
}
