//! Mild air and some sun take the snow off a field, the water goes into the soil,
//! and a wheel that had rolled over the snow gets stuck in the mud. Heat, water
//! and strength each have to arrive in the next part.
use crate::{
    scene::{Body, Form, Graph, Meadow, Scene, Stand, View},
    soil_bin::{Bed, SoilBin},
};
use oxel_ground::{CELL, Column, Controls, Geology, Location};
use oxel_hydro::{Forcing, advance_column};
use oxel_vehicle::rigid::{Carriage, RADIUS};
use std::f64::consts::FRAC_1_SQRT_2;

pub const HOUR: f64 = 3600.;
/// A field in April: 20 cm of old snow on loam that is a little moist.
pub const DEPTH: f64 = 0.2;
pub const DENSITY: f64 = 400.;
pub const COLD: f64 = -4.;
pub const LOAM: [f64; 4] = [0., 0.05, 0.2, 0.05];
pub const MOIST: f64 = 0.25;
/// Air at 5 °C with a wind of 4 m/s, which hands over 7.8 W/m²K with a transfer
/// coefficient of 0.0015, and 60 W/m² of sun that the snow keeps on average.
pub const AIR: Forcing = Forcing {
    air_temp_c: 5.,
    rain_mps: 0.,
    snowfall_mps: 0.,
    solar_wm2: 60.,
    heat_transfer_wm2k: 7.8,
    wind_mps: 4.,
    time_s: 0.,
};
/// The field and what it got since the first mild hour.
#[derive(Clone, Copy)]
pub struct Field {
    pub column: oxel_hydro::Column,
    pub seconds: f64,
    pub heat: f64,
    pub melt: f64,
}
impl Default for Field {
    fn default() -> Self {
        Self::new()
    }
}
impl Field {
    pub fn new() -> Self {
        let column = oxel_hydro::Column {
            soil: LOAM,
            damp: MOIST,
            snow_depth: DEPTH,
            snow_swe: 1e-3 * DEPTH * DENSITY,
            snow_temp_c: COLD,
            snow_bond: 0.7,
            snow_grain_m: 1e-3,
            ..Default::default()
        };
        Self {
            column,
            seconds: 0.,
            heat: 0.,
            melt: 0.,
        }
    }
    pub fn wait(mut self, hours: f64, step: f64) -> Self {
        for _ in 0..(hours * HOUR / step).round() as usize {
            self.seconds += step;
            let got = advance_column(
                &mut self.column,
                Forcing {
                    time_s: self.seconds,
                    ..AIR
                },
                step,
            );
            self.heat += got.heat_j_m2 - got.unused_heat_j_m2;
            self.melt += got.melt_m - got.refreeze_m;
        }
        self
    }
    /// All water that is not clinging to grains since before, m.
    pub fn water(&self) -> f64 {
        let c = &self.column;
        c.snow_swe + c.snow_liquid + c.water.depth + c.pore_water
    }
    /// The same field as ground of a world.
    pub fn ground(&self) -> Column {
        let c = &self.column;
        let ice = c.snow_swe.max(1e-9);
        Column {
            soil: LOAM,
            moisture: MOIST + (1. - MOIST) * (c.pore_water / c.pore_capacity()).min(1.),
            snow_depth: if c.snow_swe > 1e-4 { c.snow_depth } else { 0. },
            snow_density: 1e3 * ice / c.snow_depth.max(1e-9),
            snow_bond: c.snow_bond,
            snow_grain_mm: 1e3 * c.snow_grain_m,
            snow_water: c.snow_liquid / c.snow_depth.max(1e-9),
            ..Column::default()
        }
    }
}
pub const LOAD: f64 = 4000.;
pub const SLIP: f64 = 0.2;
/// Pull of a wheel that slips by a fifth over its load, and how deep it runs.
pub fn rolls(ground: Column, air: f64) -> [f64; 2] {
    let mut bin = SoilBin::new(Bed(ground, air), [-0.98..0.98, -1.0..4.0], LOAD);
    bin.drive(Carriage::slipping(LOAD, 1. / (1. - SLIP), SLIP));
    bin.run(1.);
    let [pull, _] = bin.run(1.5);
    [pull / LOAD, bin.sinkage()]
}
/// Three strips of one field: before the thaw, a day and a half later, and after it.
pub struct Strips(pub [Column; 3]);
pub const EDGES: [f64; 2] = [1.4, 3.5];
impl Geology for Strips {
    fn column(&self, [_, z]: [i128; 2]) -> Column {
        let z = (z as f64 + 0.5) * CELL;
        self.0[EDGES.iter().filter(|e| z > **e).count()]
    }
    fn temperature(&self) -> f64 {
        0.
    }
}
/// The wheel rolls from the snow through the slush into the mud.
pub fn from_snow_to_mud() -> Scene {
    const RUN: f64 = 5.6;
    let start = Field::new();
    let day = start.wait(36., HOUR);
    let field = Strips([start.ground(), day.ground(), day.wait(96., HOUR).ground()]);
    let corners = [[-0.98, -1.], [0.98, 6.6]];
    let mut world = SoilBin::world_only(
        Stand::new(field, corners, -0.4),
        [-0.98..0.98, -1.0..6.6],
        LOAD,
    );
    world.set_imprints_enabled(true);
    *world.carriage_mut().expect("a wheel") = Carriage::slipping(LOAD, 1. / (1. - SLIP), SLIP);
    let dividers = EDGES
        .map(|z| {
            let y = world.sample(Location::new(0., 0., z)).height + 0.02;
            vec![Location::new(-0.95, y, z), Location::new(0.95, y, z)]
        })
        .to_vec();
    let axle = |hub: Location| {
        let turn = [0., 0., FRAC_1_SQRT_2, FRAC_1_SQRT_2];
        vec![Body {
            form: Form::Rod {
                radius: 0.035,
                half: 0.45,
            },
            at: hub,
            turn,
        }]
    };
    let hub = world.pose().wheels[0].position;
    let graph = Graph {
        axes: ["metres along the field", "pull of the wheel over its load"],
        measured: vec![
            vec![[0., 0.2], [EDGES[0], 0.2]],
            vec![[0., 0.33], [EDGES[0], 0.33]],
        ],
        ours: vec![],
    };
    let mut smooth = 0.;
    let mut scene = Scene::new(
        world,
        "One April field across snow, slush, and mud. The orange band is measured snow traction, floor bars mark the zone borders, and mud stays firmer than expected.",
        RUN,
        View {
            middle: hub,
            range: 3.8,
            yaw: -0.8,
            pitch: 0.42,
        },
        graph,
        move |world, seen, dt| {
            world.step(dt, Controls::default());
            let hub = world.pose().wheels[0].position;
            seen.view.middle = hub;
            seen.bodies = axle(hub);
            let pull = world.carriage().expect("a wheel").pull / LOAD;
            smooth += (pull - smooth) * (1. - (-dt / 0.15).exp());
            let place = (hub.relative_to(Location::ZERO)[2] - 0.2 * RADIUS).max(0.);
            seen.graph
                .record([place, smooth], 0.02, seen.time >= RUN - 1e-6);
        },
    )
    .cite("VTI 911A / WSDOT (snow strip)")
    .legend("measured (snow)", "wheel pull")
    .x_bounds(Some(0.), Some(RUN))
    .y_bounds(Some(0.), Some(0.6))
    .meadow(Meadow::around(corners, -0.4).winter());
    scene.play.seen.bodies = axle(hub);
    scene.play.seen.outlines = dividers;
    scene
}
