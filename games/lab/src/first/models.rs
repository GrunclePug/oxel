use super::*;
use crate::{craft::Shape, truck};
use oxel_walker::{draw, skeleton::Pose};
use std::collections::BTreeMap;

pub(super) struct Model {
    points: Buffer,
    indices: Buffer,
    count: u32,
}

impl Model {
    pub(super) fn new(gpu: &Gpu, points: &[Point], indices: &[u32]) -> Self {
        Self {
            points: buffer(gpu, points, BufferUsages::VERTEX),
            indices: buffer(gpu, indices, BufferUsages::INDEX),
            count: indices.len() as u32,
        }
    }
    pub(super) fn draw(&self, pass: &mut RenderPass<'_>, instances: std::ops::Range<u32>) {
        if self.count == 0 || instances.is_empty() {
            return;
        }
        pass.set_vertex_buffer(0, self.points.slice(..));
        pass.set_index_buffer(self.indices.slice(..), IndexFormat::Uint32);
        pass.draw_indexed(0..self.count, 0, instances);
    }
    fn shape(gpu: &Gpu, shape: &Shape) -> Self {
        let points: Vec<_> = shape
            .corners
            .iter()
            .map(|v| Point {
                at: v.position,
                water: 0.,
                normal: v.normal,
                colour: v.colour,
            })
            .collect();
        Self::new(gpu, &points, &shape.indices)
    }
}

#[derive(Default)]
pub(super) struct Models {
    models: Vec<Model>,
    fleet: BTreeMap<&'static str, Fitted>,
    pickup: Option<usize>,
    person: Option<usize>,
    draws: Vec<(usize, u32)>,
    epoch: Option<u64>,
}

struct Fitted {
    stamp: Option<u64>,
    ids: Vec<Option<usize>>,
}

impl Models {
    fn pickup(&mut self, gpu: &Gpu, paint: [f32; 3]) -> Result<usize> {
        if let Some(first) = self.pickup {
            return Ok(first);
        }
        let first = self.models.len();
        let (mut body, windows) = truck::body()?;
        body.indices.truncate(windows * 3);
        for v in &mut body.corners {
            let [x, y, z] = v.position;
            v.colour = if y < -0.09 || (y > 0.38 && x.abs() < 0.78 && z.abs() < 0.83) {
                [0.053, 0.061, 0.069]
            } else if z.abs() > 2.23 && y < 0.32 {
                [0.39, 0.415, 0.43]
            } else {
                paint
            };
        }
        self.models.push(Model::shape(gpu, &body));
        let mut wheel = truck::wheel()?;
        for v in &mut wheel.corners {
            let [_, y, z] = v.position;
            v.colour = if y * y + z * z < 0.048 {
                [0.33, 0.35, 0.37]
            } else {
                [0.028, 0.029, 0.032]
            };
        }
        self.models.push(Model::shape(gpu, &wheel));
        self.pickup = Some(first);
        Ok(first)
    }

    fn person(
        &mut self,
        gpu: &Gpu,
        pose: &Pose,
        picture: &Picture<'_>,
        instances: &mut Vec<Instance>,
    ) -> Result<()> {
        let first = if let Some(first) = self.person {
            first
        } else {
            let first = self.models.len();
            for (i, seg) in draw::segments()?.iter().enumerate() {
                let colour = match i {
                    0..=1 => [0.09, 0.046, 0.025],
                    2..=6 => [0.052, 0.094, 0.14],
                    7..=11 => [0.55, 0.14, 0.045],
                    _ => [0.53, 0.30, 0.18],
                };
                let points: Vec<_> = seg
                    .corners
                    .iter()
                    .zip(&seg.normals)
                    .map(|(&at, &normal)| Point {
                        at,
                        water: 0.,
                        normal,
                        colour,
                    })
                    .collect();
                self.models
                    .push(Model::new(gpu, &points, seg.triangles.as_flattened()));
            }
            self.person = Some(first);
            first
        };
        let lens = picture.scene.lens;
        for (i, joint) in draw::SEGMENTS.iter().enumerate() {
            let placed = pose.joints[*joint as usize];
            let at = pose.place.translated(placed.at);
            if i == 14 && offset(at, lens.anchor).distance(lens.eye) < 0.33 {
                continue;
            }
            self.draws.push((first + i, instances.len() as u32));
            instances.push(Instance::placed(lens.anchor, at, placed.turn));
        }
        Ok(())
    }

    pub(super) fn prepare(
        &mut self,
        gpu: &Gpu,
        picture: &Picture<'_>,
        instances: &mut Vec<Instance>,
    ) -> Result<()> {
        if self.epoch != Some(picture.report.epoch) {
            *self = Self {
                epoch: Some(picture.report.epoch),
                ..Default::default()
            };
        }
        self.draws.clear();
        let anchor = picture.scene.lens.anchor;
        let visitors = picture.report.remote.iter().flat_map(|r| &r.guests);
        for craft in picture.crafts.iter().chain(visitors) {
            if let Some(person) = &craft.person {
                self.person(gpu, &person.pose(), picture, instances)?;
            }
            for pose in &craft.seated {
                self.person(gpu, pose, picture, instances)?;
            }
            if craft.card.is_pickup() {
                let first = self.pickup(gpu, picture.report.map.paint)?;
                if picture.report.pickup {
                    self.draws.push((first, instances.len() as u32));
                    instances.push(Instance::placed(anchor, craft.at, craft.turn));
                }
                for &(at, turn) in &craft.hubs {
                    self.draws.push((first + 1, instances.len() as u32));
                    instances.push(Instance::placed(anchor, at, turn));
                }
            }
            if craft.parts.is_empty() {
                continue;
            }
            let stamp = craft.fitted.as_ref().map(|(stamp, _)| *stamp);
            let key = craft.card.key;
            if self.fleet.get(key).is_none_or(|old| old.stamp != stamp) {
                let base;
                let shapes = if let Some((_, own)) = &craft.fitted {
                    own.as_slice()
                } else {
                    base = (craft.card.shapes)();
                    &base
                };
                let previous = self.fleet.get(key);
                let ids = shapes
                    .iter()
                    .enumerate()
                    .map(|(i, shape)| {
                        if shape.lid || shape.glass || shape.indices.is_empty() {
                            return None;
                        }
                        if let Some(&Some(id)) = previous.and_then(|old| old.ids.get(i)) {
                            self.models[id] = Model::shape(gpu, shape);
                            return Some(id);
                        }
                        let id = self.models.len();
                        self.models.push(Model::shape(gpu, shape));
                        Some(id)
                    })
                    .collect();
                self.fleet.insert(key, Fitted { stamp, ids });
            }
            let ids = &self.fleet[key].ids;
            for part in &craft.parts {
                if let Some(&Some(id)) = ids.get(part.shape) {
                    self.draws.push((id, instances.len() as u32));
                    instances.push(Instance::placed(anchor, part.at, part.turn));
                }
            }
        }
        Ok(())
    }

    pub(super) fn draw(&self, pass: &mut RenderPass<'_>) {
        for &(id, i) in &self.draws {
            self.models[id].draw(pass, i..i + 1);
        }
    }
}
