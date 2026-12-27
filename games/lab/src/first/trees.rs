//! Two shared silhouettes scaled to the trees that actually stand near the player.
use super::{models::Model, *};
use oxel_ground_render::{Ball, View};
use oxel_plants::grove::{Tile, corner, tile_of};
use std::{collections::BTreeMap, ops::Range};

#[derive(Default)]
pub(super) struct Trees {
    shapes: Option<[Model; 2]>,
    ranges: [Range<u32>; 2],
    tiles: BTreeMap<Tile, TileTrees>,
    epoch: Option<u64>,
}

struct TileTrees {
    change: Option<u64>,
    trees: [Vec<Instance>; 2],
}

// Body of revolution. The rough edges of the rings break up the outline.
fn shape(gpu: &Gpu, fir: bool, cold: bool) -> Model {
    let mut points = Vec::new();
    let mut indices = Vec::new();
    let mut rings = |profile: &[(f32, f32)], colour: Vec3| {
        let start = points.len() as u32;
        for (row, &(h, r)) in profile.iter().enumerate() {
            for i in 0..9 {
                let theta = (i as f32 + row as f32 * 0.31) * std::f32::consts::TAU / 9.;
                let (x, z) = theta.sin_cos();
                let width = r * (0.90 + 0.035 * ((i * 13 + row * 3) % 7) as f32);
                let normal = Vec3::new(x, if row == 0 { -0.4 } else { 0.36 }, z).normalize();
                points.push(Point {
                    at: [x * width, h, z * width],
                    water: 0.,
                    normal: normal.to_array(),
                    colour: (colour * (0.56 + h * 0.54)).to_array(),
                });
                if row > 0 {
                    let a = start + ((row - 1) * 9 + i) as u32;
                    let b = start + ((row - 1) * 9 + (i + 1) % 9) as u32;
                    indices.extend([a, b, b + 9, a, b + 9, a + 9]);
                }
            }
        }
    };
    rings(
        &[(-0.04, 0.066), (0.62, 0.035)],
        Vec3::new(0.20, 0.11, 0.058),
    );
    let leaves = if cold {
        Vec3::new(0.43, 0.55, 0.52)
    } else if fir {
        Vec3::new(0.045, 0.17, 0.087)
    } else {
        Vec3::new(0.21, 0.34, 0.064)
    };
    if fir {
        rings(
            &[
                (0.20, 0.),
                (0.26, 1.),
                (0.48, 0.52),
                (0.44, 0.82),
                (0.71, 0.32),
                (0.65, 0.54),
                (1., 0.),
            ],
            leaves,
        );
    } else {
        rings(
            &[(0.36, 0.), (0.48, 0.87), (0.73, 1.), (0.93, 0.66), (1., 0.)],
            leaves,
        );
    }
    Model::new(gpu, &points, &indices)
}

impl Trees {
    pub(super) fn prepare(
        &mut self,
        gpu: &Gpu,
        picture: &Picture<'_>,
        view: &View,
        instances: &mut Vec<Instance>,
    ) {
        self.ranges = Default::default();
        let Some(woods) = picture.woods else { return };
        if self.epoch != Some(picture.report.epoch) {
            self.tiles.clear();
            self.shapes = None;
            self.epoch = Some(picture.report.epoch);
        }
        self.shapes.get_or_insert_with(|| {
            [true, false].map(|fir| shape(gpu, fir, picture.report.map.temperature < 1.))
        });
        let lens = picture.scene.lens;
        let [cx, cz] = tile_of(lens.anchor.translated(lens.eye.as_dvec3().to_array()));
        self.tiles
            .retain(|[x, z], _| (x - cx).abs() <= 3 && (z - cz).abs() <= 3);
        // Fill in from near to far, sharing the frame with the full renderer's nursery.
        let mut budget = 3;
        for ring in 0i128..=3 {
            for x in -ring..=ring {
                for z in -ring..=ring {
                    if x.abs().max(z.abs()) != ring {
                        continue;
                    }
                    let tile = [cx + x, cz + z];
                    let known = woods.known.get(&tile);
                    let change = known.map(|v| v.0);
                    if self.tiles.get(&tile).is_some_and(|v| v.change == change) {
                        continue;
                    }
                    if budget == 0 && known.is_none() {
                        continue;
                    }
                    let made;
                    let stems = if let Some((_, stems)) = known {
                        stems.as_ref()
                    } else {
                        budget -= 1;
                        made = woods.plan.grove(woods.lush).stand(tile);
                        &made
                    };
                    let mut trees: [Vec<Instance>; 2] = Default::default();
                    let ground = woods.plan.far.unwrap_or(woods.plan.ground);
                    for stem in stems {
                        let mut at = offset(stem.at, corner(tile));
                        at.y = ground(stem.at) as f32;
                        let tree = &stem.tree;
                        let radius = 0.5 * tree.crown_width() as f32;
                        let tint = 0.75 + (stem.seed & 255) as f32 / 512.;
                        let fir = matches!(tree.kind.shape, "spruce" | "pine");
                        trees[usize::from(!fir)].push(Instance {
                            position: at.extend(0.),
                            turn: stem.turn().as_quat(),
                            scale: Vec4::new(radius, tree.height as f32, radius, tint),
                        });
                    }
                    self.tiles.insert(tile, TileTrees { change, trees });
                }
            }
        }
        for (kind, range) in self.ranges.iter_mut().enumerate() {
            let first = instances.len() as u32;
            for (&tile, set) in &self.tiles {
                let base = offset(corner(tile), lens.anchor);
                for tree in &set.trees[kind] {
                    let at = tree.position.truncate() + base;
                    let half = tree.scale.y * 0.5;
                    if view.sees(Ball {
                        centre: at + tree.turn * Vec3::Y * half,
                        radius: half + tree.scale.x,
                    }) {
                        instances.push(Instance {
                            position: at.extend(0.),
                            ..*tree
                        });
                    }
                }
            }
            *range = first..instances.len() as u32;
        }
    }

    pub(super) fn draw(&self, pass: &mut RenderPass<'_>) {
        if let Some(shapes) = &self.shapes {
            for (shape, range) in shapes.iter().zip(&self.ranges) {
                shape.draw(pass, range.clone());
            }
        }
    }
}
