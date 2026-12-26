//! What an experiment shows besides its ground: the bodies that take part, and
//! the lines through what was measured.
use crate::craft::{Shape, Shown};
use glam::DVec3;
use oxel_ground::Location;
use oxel_ground_render::{Gpu, Part, SolidVertex, Solids};
use oxel_validation_scenes::scene::{Form, Seen};
use std::{f64::consts::TAU, sync::Arc};

const STEEL: [f32; 3] = [0.42, 0.44, 0.46];
const PAINT: [f32; 3] = [0.78, 0.76, 0.70];
/// The colour of measurements, here and in the graph.
const AMBER: [f32; 3] = [1., 0.36, 0.04];

/// Shapes that change with the experiment. They stay on the graphics card and
/// get other triangles.
#[derive(Default)]
pub struct Hall {
    lines: Option<usize>,
    bodies: Vec<usize>,
    /// What they show now.
    shown: Option<Arc<Seen>>,
}
impl Hall {
    /// Everything but the experiment's own ground.
    pub fn parts(&mut self, gpu: &Gpu, solids: &mut Solids, craft: &Shown) -> Vec<Part> {
        let Some(seen) = &craft.exhibit else {
            return vec![];
        };
        let lines = *self
            .lines
            .get_or_insert_with(|| solids.shape(gpu, &[], &[]));
        while self.bodies.len() < seen.bodies.len() {
            self.bodies.push(solids.shape(gpu, &[], &[]));
        }
        let before = self.shown.as_deref();
        for (i, body) in seen.bodies.iter().enumerate() {
            if before
                .and_then(|b| b.bodies.get(i))
                .is_none_or(|b| b.form != body.form)
            {
                let shape = form(&body.form);
                solids.reshape(gpu, self.bodies[i], &shape.corners, &shape.indices);
            }
        }
        let start = middle(seen);
        if before.is_none_or(|b| b.outlines != seen.outlines || middle(b) != start) {
            let mut shape = Shape::default();
            for line in &seen.outlines {
                let line: Vec<_> = line
                    .iter()
                    .map(|p| DVec3::from_array(p.relative_to(start)))
                    .collect();
                line.windows(2)
                    .for_each(|w| rod(&mut shape, w[0], w[1], 0.0022 * seen.view.range));
            }
            solids.reshape(gpu, lines, &shape.corners, &shape.indices);
        }
        self.shown = Some(seen.clone());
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
}
/// Lines are kept relative to a place near them.
fn middle(seen: &Seen) -> Location {
    seen.outlines
        .first()
        .and_then(|line| line.first())
        .copied()
        .unwrap_or(Location::ZERO)
}

fn form(form: &Form) -> Shape {
    let mut shape = Shape::default();
    match *form {
        Form::Block { half } => shape.block(DVec3::ZERO, DVec3::from_array(half), STEEL, 0.4),
        Form::Ball { radius } => turned(&mut shape, PAINT, 24, |a| {
            let (s, c) = (0.5 * TAU * a).sin_cos();
            [radius * s, -radius * c, s, -c]
        }),
        Form::Rod { radius, half } => turned(&mut shape, STEEL, 1, |a| {
            [radius, half * (2. * a - 1.), 1., 0.]
        }),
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
/// A surface of revolution about Y. `profile` gives radius, height and the
/// normal's part outwards and up, from 0 at the bottom to 1 at the top.
fn turned(shape: &mut Shape, colour: [f32; 3], rows: u32, profile: impl Fn(f64) -> [f64; 4]) {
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
                rough: 0.45,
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
fn rod(shape: &mut Shape, a: DVec3, b: DVec3, half: f64) {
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
                glow: 3.,
                ..Default::default()
            });
        }
        shape.indices.extend([0, 1, 2, 0, 2, 3].map(|i| first + i));
    }
}
