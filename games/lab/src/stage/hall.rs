//! What an experiment shows besides its ground: the bodies that take part, and
//! the lines through what was measured.
use crate::{
    craft::{Shape, Shown},
    drive::Desk,
};
use anyhow::Result;
use glam::DVec3;
use oxel_ground::{Location, systems::params};
use oxel_ground_render::{
    Floor, Gpu, Part, SolidVertex, Solids,
    crowd::{Picture, Pictures},
    crowd_floor::{Cut, Kind as FloorKind, Stands},
};
use oxel_plants::{
    floor::{Kind as PlantKind, Models, SIDE},
    shape::pictures::FLOOR,
};
use oxel_validation_scenes::scene::{Form, Meadow, Seen};
use std::{f64::consts::TAU, sync::Arc};

const STEEL: [f32; 3] = [0.42, 0.44, 0.46];
const PAINT: [f32; 3] = [0.78, 0.76, 0.70];
/// The colour of measurements, here and in the graph.
const AMBER: [f32; 3] = [1., 0.36, 0.04];

params! {
    /// Appearance of the Fixture Hall's experiment bodies and measurement guides.
    #[derive(Clone, Debug, PartialEq)]
    pub struct Look {
        /// Emissive brightness of the amber measurement outlines.
        pub outline_glow: f64 = 1.15, "outline glow" [0.2..=4., "", 0.05];
        /// Radius of measurement outline rods as a share of camera range.
        pub outline_scale: f64 = 0.0022, "outline width" [0.0008..=0.006, "", 0.0002];
        /// Surface roughness of default steel blocks and rods.
        pub steel_rough: f64 = 0.36, "steel roughness" [0.1..=0.9, "", 0.02];
        /// Metallic factor of default steel blocks and rods.
        pub steel_metal: f64 = 0.82, "steel metallic" [0. ..=1., "", 0.05];
        /// Surface roughness of painted balls.
        pub paint_rough: f64 = 0.45, "paint roughness" [0.1..=0.9, "", 0.02];
        /// Share of nearby proving-ground meadow tufts drawn around outdoor exhibits.
        pub meadow_dense: f64 = 0.65, "meadow tufts" [0. ..=1., "", 0.05];
        /// Distance factor for Fixture Hall meadow tufts.
        pub meadow_reach: f64 = 0.55, "meadow reach" [0.2..=1.5, "", 0.05];
    }
}

/// Shapes that change with the experiment. They stay on the graphics card and
/// get other triangles.
#[derive(Default)]
pub struct Hall {
    lines: Option<usize>,
    bodies: Vec<usize>,
    /// Number of body slots that currently hold non-empty GPU geometry.
    used: usize,
    /// What they show now.
    shown: Option<Arc<Seen>>,
    blended: Vec<bool>,
    look: Look,
    /// Epoch and meadow specification currently loaded into the shared `Floor` renderer.
    meadow: Option<(u64, Meadow)>,
    /// Whether `Hall` has loaded the embedded `FLOOR` pictures into the shared `Floor` renderer.
    dressed: bool,
}
impl Hall {
    /// Everything but the experiment's own ground.
    pub fn parts(
        &mut self,
        gpu: &Gpu,
        solids: &mut Solids,
        craft: &Shown,
        look: &Look,
    ) -> Vec<Part> {
        if self.look != *look {
            // Every shape is made anew with it.
            self.look.clone_from(look);
            self.shown = None;
        }
        let Some(seen) = &craft.exhibit else {
            return vec![];
        };
        let lines = *self
            .lines
            .get_or_insert_with(|| solids.shape(gpu, &[], &[]));
        while self.bodies.len() < seen.bodies.len() {
            self.bodies.push(solids.shape(gpu, &[], &[]));
        }
        let same = self
            .shown
            .as_ref()
            .is_some_and(|before| Arc::ptr_eq(before, seen));
        let start = middle(seen);
        if !same || craft.exhibit_from.is_some() || self.blended.contains(&true) {
            self.blended.resize(seen.bodies.len(), false);
            let before = self.shown.as_deref();
            for (i, body) in seen.bodies.iter().enumerate() {
                // A sail can bow several times between ticks. Move its actual
                // vertices before either the drawing or the ray geometry is built.
                let pair = craft.exhibit_from.as_ref().and_then(|(first, t)| {
                    let (Form::Skin(a), Form::Skin(b)) = (&first.bodies.get(i)?.form, &body.form)
                    else {
                        return None;
                    };
                    (a != b && a.0.corners.len() == b.0.corners.len() && a.0.indices == b.0.indices)
                        .then_some((&a.0.corners, *t))
                });
                let restore = std::mem::replace(&mut self.blended[i], pair.is_some());
                if restore
                    || pair.is_some()
                    || before
                        .and_then(|b| b.bodies.get(i))
                        .is_none_or(|b| b.form != body.form)
                {
                    let mut shape = form(&body.form, &self.look);
                    if let Some((from, t)) = pair {
                        for (v, old) in shape.corners.iter_mut().zip(from) {
                            let blend =
                                |a: [f32; 3], b: [f32; 3]| glam::Vec3::from(a).lerp(b.into(), t);
                            v.position = blend(old.at, v.position).to_array();
                            v.normal = blend(old.normal, v.normal).normalize_or_zero().to_array();
                        }
                    }
                    solids.reshape(gpu, self.bodies[i], &shape.corners, &shape.indices);
                }
            }
            // Clear GPU buffers left behind by an earlier scene with more bodies.
            if seen.bodies.len() < self.used {
                for slot in &self.bodies[seen.bodies.len()..self.used] {
                    solids.reshape(gpu, *slot, &[], &[]);
                }
            }
            self.used = seen.bodies.len();
            if before.is_none_or(|b| b.outlines != seen.outlines || middle(b) != start) {
                let mut shape = Shape::default();
                let half = self.look.outline_scale * seen.view.range;
                let glow = self.look.outline_glow as f32;
                for line in &seen.outlines {
                    let line: Vec<_> = line
                        .iter()
                        .map(|p| DVec3::from_array(p.relative_to(start)))
                        .collect();
                    line.windows(2)
                        .for_each(|w| rod(&mut shape, w[0], w[1], half, glow));
                }
                solids.reshape(gpu, lines, &shape.corners, &shape.indices);
            }
            self.shown = Some(seen.clone());
        }
        let lines = Part {
            key: 2,
            shape: lines,
            at: start,
            turn: [0., 0., 0., 1.],
        };
        let bodies = craft.parts.iter().enumerate().map(|(pi, p)| Part {
            key: ((craft.placed.wrapping_add(1)) << 32) | (pi as u64 + 3),
            shape: self.bodies[p.shape],
            ..*p
        });
        [lines].into_iter().chain(bodies).collect()
    }
    /// Clear any Fixture Hall meadow tufts before another map's `Carpet` uses `floor`.
    pub fn clear_meadow(&mut self, floor: &mut Floor) {
        if self.meadow.take().is_some() {
            floor.clear();
        }
    }
    /// The floor has gone away with its pictures.
    pub fn forget_meadow(&mut self) {
        self.meadow = None;
        self.dressed = false;
    }
    /// Populate the shared GPU undergrowth `Floor` with nearby grass tufts around an exhibit.
    pub fn meadow(
        &mut self,
        gpu: &Gpu,
        floor: &mut Floor,
        crafts: &[Shown],
        epoch: u64,
        desk: &Desk,
    ) {
        let active = crafts
            .iter()
            .find_map(|c| c.exhibit.as_ref())
            .and_then(|seen| seen.meadow.map(|m| (seen, m)));
        let Some((seen, spec)) = active else {
            self.clear_meadow(floor);
            return;
        };
        let tuned = desk.picture.undergrowth;
        floor.dense = (desk.hall.meadow_dense * tuned.dense) as f32;
        floor.reach = (desk.hall.meadow_reach * tuned.reach) as f32;
        floor.wind = [0.5, 0.25];
        let key = (epoch, spec);
        if self.meadow == Some(key) {
            return;
        }
        floor.clear();
        let models = Models::get();
        floor.side = SIDE;
        floor.shapes(
            gpu,
            models.corners,
            &models.indices,
            &meadow_looks(spec.winter),
        );
        if !self.dressed
            && let Ok(pics) = meadow_pictures(gpu)
        {
            floor.wear(pics);
            self.dressed = true;
        }
        for (tile, plants) in spec.lay_tiles(seen.view.middle) {
            if !floor.lay(gpu, tile, &plants) {
                break;
            }
        }
        self.meadow = Some(key);
    }
}

fn pct(n: u16) -> f32 {
    f32::from(n) / 100.
}

fn meadow_looks(winter: bool) -> Vec<FloorKind> {
    use PlantKind::*;
    let models = Models::get();
    let shows = [f32::from(20_u8), f32::from(45_u8)];
    let whole = [f32::from(16_u8), f32::from(32_u8)];
    PlantKind::ALL
        .iter()
        .copied()
        .map(|kind| {
            let look = models.look(kind);
            let leafy = match kind {
                GrassTall | GrassShort => pct(90),
                GrassDry => pct(60),
                Dandelion => pct(30),
                _ => 0.,
            };
            let stands = oxel_plants_render::floor::stands(kind);
            let (dyes, lush) = match kind {
                GrassTall | GrassShort if winter => (
                    [[pct(150), pct(110), pct(80)], [pct(190), pct(135), 1.]],
                    [pct(90); 3],
                ),
                GrassTall | GrassShort => (
                    [[pct(62), pct(88), pct(90)], [pct(108), pct(112), pct(95)]],
                    [pct(80), 1., pct(85)],
                ),
                GrassDry => (
                    [[pct(80), pct(80), pct(80)], [pct(130), pct(125), pct(120)]],
                    [pct(75); 3],
                ),
                MossA | MossB => (
                    [[pct(60), pct(80), 1.], [pct(115), pct(120), pct(160)]],
                    [pct(75), pct(95), pct(90)],
                ),
                StoneA | StoneB | StoneC => (
                    [[pct(80), pct(80), pct(80)], [pct(150), pct(150), pct(155)]],
                    [pct(70), pct(80), pct(60)],
                ),
                _ => (
                    [[pct(80), pct(85), pct(85)], [pct(120), pct(115), pct(105)]],
                    [pct(85), pct(90), pct(85)],
                ),
            };
            FloorKind {
                radius: look.radius,
                high: look.high,
                stands,
                cuts: look
                    .cuts
                    .iter()
                    .map(|c| Cut {
                        first: c.first,
                        count: c.count,
                        base: c.base,
                        until: c.until,
                    })
                    .collect(),
                shows,
                whole,
                rough: if leafy > 0. { pct(65) } else { pct(92) },
                through: leafy,
                shades: false,
                grows: match stands {
                    Stands::Plant | Stands::Blades | Stands::Cloth => f32::from(3_u8),
                    Stands::Solid | Stands::Stone => 1.,
                },
                dyes: if stands == Stands::Blades {
                    dyes.map(|d| std::array::from_fn(|i| d[i] * look.colour[i]))
                } else {
                    dyes
                },
                lush,
            }
        })
        .collect()
}

fn meadow_pictures(gpu: &Gpu) -> Result<Pictures> {
    let read = |bytes| image::load_from_memory(bytes).map(|i| i.into_rgb8());
    let pages = FLOOR
        .iter()
        .map(|(page, _)| {
            Ok(Picture {
                colour: read(page.colour)?,
                relief: read(page.relief)?,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    Pictures::new(&gpu.device, &gpu.queue, &[], &pages)
}
/// Lines are kept relative to a place near them.
fn middle(seen: &Seen) -> Location {
    seen.outlines
        .first()
        .and_then(|line| line.first())
        .copied()
        .unwrap_or(Location::ZERO)
}

fn form(form: &Form, look: &Look) -> Shape {
    let mut shape = Shape::default();
    let rough = look.steel_rough as f32;
    let metal = look.steel_metal as f32;
    match *form {
        Form::Block { half } => {
            shape.block(DVec3::ZERO, DVec3::from_array(half), STEEL, rough);
            for corner in &mut shape.corners {
                corner.metal = metal;
            }
        }
        Form::Ball { radius } => turned(&mut shape, PAINT, look.paint_rough as f32, 0., 24, |a| {
            let (s, c) = (0.5 * TAU * a).sin_cos();
            [radius * s, -radius * c, s, -c]
        }),
        Form::Rod { radius, half } => {
            turned(&mut shape, STEEL, rough, metal, 1, |a| {
                [radius, half * (2. * a - 1.), 1., 0.]
            });
            cap(&mut shape, radius, half, STEEL, rough, metal);
            cap(&mut shape, radius, -half, STEEL, rough, metal);
        }
        Form::Skin(ref skin) => {
            shape.indices.clone_from(&skin.0.indices);
            shape.corners = (skin.0.corners.iter())
                .map(|c| SolidVertex {
                    position: c.at,
                    normal: c.normal,
                    colour: c.colour,
                    rough: c.rough,
                    metal: c.metal,
                    ..Default::default()
                })
                .collect();
        }
    }
    shape
}
/// A flat disk closing one end of a `Rod` at height `y`.
fn cap(shape: &mut Shape, radius: f64, y: f64, colour: [f32; 3], rough: f32, metal: f32) {
    const ROUND: u32 = 48;
    let up = if y >= 0. { 1. } else { -1. };
    let center = shape.corners.len() as u32;
    let normal = [0., up, 0.];
    shape.corners.push(SolidVertex {
        position: [0., y as f32, 0.],
        normal,
        colour,
        rough,
        metal,
        ..Default::default()
    });
    for i in 0..=ROUND {
        let (s, c) = (TAU * f64::from(i) / f64::from(ROUND)).sin_cos();
        shape.corners.push(SolidVertex {
            position: [(radius * s) as f32, y as f32, (radius * c) as f32],
            normal,
            colour,
            rough,
            metal,
            ..Default::default()
        });
    }
    for i in 0..ROUND {
        let (a, b) = (center + 1 + i, center + 2 + i);
        let tri = if up > 0. {
            [center, a, b]
        } else {
            [center, b, a]
        };
        shape.indices.extend(tri);
    }
}
/// A surface of revolution about Y. `profile` gives radius, height and the
/// normal's part outwards and up, from 0 at the bottom to 1 at the top.
fn turned(
    shape: &mut Shape,
    colour: [f32; 3],
    rough: f32,
    metal: f32,
    rows: u32,
    profile: impl Fn(f64) -> [f64; 4],
) {
    const ROUND: u32 = 48;
    for j in 0..=rows {
        let [r, y, out, up] = profile(f64::from(j) / f64::from(rows));
        for i in 0..=ROUND {
            let (s, c) = (TAU * f64::from(i) / f64::from(ROUND)).sin_cos();
            // One stripe shows that it turns.
            let dark = if i % 24 < 2 && rows > 1 { 0.25 } else { 1. };
            shape.corners.push(SolidVertex {
                position: [r * s, y, r * c].map(|v| v as f32),
                normal: [out * s, up, out * c].map(|v| v as f32),
                colour: colour.map(|v| v * dark),
                rough,
                metal,
                ..Default::default()
            });
        }
    }
    for j in 0..rows {
        for i in 0..ROUND {
            let a = j * (ROUND + 1) + i;
            let b = a + ROUND + 1;
            shape.indices.extend([a, b, a + 1, a + 1, b, b + 1]);
        }
    }
}
/// A glowing square rod between two places.
fn rod(shape: &mut Shape, a: DVec3, b: DVec3, half: f64, glow: f32) {
    let Some(way) = (b - a).try_normalize() else {
        return;
    };
    let side = way.any_orthonormal_vector();
    let up = way.cross(side);
    let [a, b] = [a - way * half, b + way * half];
    for normal in [side, up, -side, -up] {
        let first = shape.corners.len() as u32;
        let across = way.cross(normal);
        for corner in [
            a - across * half,
            b - across * half,
            b + across * half,
            a + across * half,
        ] {
            shape.corners.push(SolidVertex {
                position: (corner + normal * half).as_vec3().to_array(),
                normal: normal.as_vec3().to_array(),
                colour: AMBER,
                rough: 1.,
                glow,
                ..Default::default()
            });
        }
        shape.indices.extend([0, 1, 2, 0, 2, 3].map(|i| first + i));
    }
}
