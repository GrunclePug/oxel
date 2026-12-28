//! What far land looks like between the vertices of the mesh. Boxes of texels
//! lie around the eye, each with texels twice as wide as those of the one
//! inside. A pixel reads the one whose texels are as wide as itself, blended
//! with the next, so no box has an edge that shows, see `afar.wgsl`.
//!
//! A thread for each box reads the land. While the eye moves it reads only the
//! rows that are new, and only those go to the card. What is late stays coarse
//! for a moment.
use crate::Gpu;
use glam::Vec4;
use oxel_chunks::Loader;
use oxel_ground::{CELL, Location, Mesh, TEXEL, Untouched};
use std::sync::{Arc, Weak};
use wgpu::*;

pub(crate) const LAYERS: usize = 10;
/// Texels along a box.
const WIDE: i128 = 1024;
/// It moves by so many of them at once.
const HOP: i128 = 16;
/// Images that hold one layer, four shares in each.
const PLANES: usize = TEXEL / 4;
/// Rows that go to the card in one piece.
const ROWS: i128 = 64;
/// Bytes that a frame sends of boxes that nobody sees yet.
const BYTES: usize = 8 << 20;
const FORMAT: TextureFormat = TextureFormat::Rgba8Unorm;

type Key = [i128; 2];

/// Texels from `low` up to but without `high`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Area {
    low: Key,
    high: Key,
}

struct Request {
    land: Weak<Untouched>,
    level: u32,
    area: Area,
    /// Nothing of it was there before.
    whole: bool,
    areas: Vec<Area>,
}
/// A piece of a box, where it goes in the images, and its bytes for each.
struct Piece {
    at: [u32; 2],
    size: [u32; 2],
    planes: [Vec<u8>; PLANES],
}
struct Coming {
    area: Area,
    whole: bool,
    pieces: std::vec::IntoIter<Piece>,
}
struct Layer {
    loader: Loader<Request, (), Vec<Piece>>,
    busy: bool,
    coming: Option<Coming>,
    placed: Option<Area>,
}
impl Layer {
    fn settled(&self) -> bool {
        !self.busy && self.coming.is_none()
    }
}

pub(crate) struct Afar {
    // Drop the sole owner before joining any loader. A change of land
    // releases it too, even when the next picture returns to this world.
    land: Option<Arc<Untouched>>,
    images: Texture,
    layers: Vec<Layer>,
}

fn image(device: &Device, side: u32, layers: u32) -> Texture {
    device.create_texture(&TextureDescriptor {
        label: Some("Looks of far land"),
        size: Extent3d {
            width: side,
            height: side,
            depth_or_array_layers: layers,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format: FORMAT,
        usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
        view_formats: &[],
    })
}
fn view(image: &Texture) -> TextureView {
    image.create_view(&TextureViewDescriptor {
        dimension: Some(TextureViewDimension::D2Array),
        ..Default::default()
    })
}
/// For a picture without any of this.
pub(crate) fn nothing(device: &Device) -> TextureView {
    view(&image(device, 1, 1))
}

impl Afar {
    pub fn new(device: &Device) -> std::io::Result<Self> {
        let layer = |_| {
            Ok(Layer {
                loader: Loader::new(1, 1, || (), |ask: &Request, ()| read(ask))?,
                busy: false,
                coming: None,
                placed: None,
            })
        };
        Ok(Self {
            land: None,
            images: image(device, WIDE as u32, (LAYERS * PLANES) as u32),
            layers: (0..LAYERS).map(layer).collect::<std::io::Result<_>>()?,
        })
    }
    pub fn view(&self) -> TextureView {
        view(&self.images)
    }
    /// Take what is finished and ask for what the eye needs next. Only with `wait` it
    /// stays until all of that is there.
    pub fn update(&mut self, gpu: &Gpu, mesh: Option<&Mesh>, eye: Location, wait: bool) {
        let land = mesh
            .filter(|m| !m.pieces.is_empty())
            .and_then(Mesh::untouched);
        let same = match (&self.land, land) {
            (Some(a), Some(b)) => a.same(b),
            (None, None) => true,
            _ => false,
        };
        if !same {
            self.land = land.cloned().map(Arc::new);
            for layer in &mut self.layers {
                (layer.placed, layer.coming) = (None, None);
            }
        }
        let (Some(land), Some(mesh)) = (&self.land, mesh) else {
            return;
        };
        let [x, z, half] = mesh.covers();
        let centre = mesh.anchor.translated([x.into(), 0., z.into()]).cell;
        let radius = (f64::from(half) / CELL).ceil() as i128;
        loop {
            let mut budget = if wait { usize::MAX } else { BYTES };
            for (l, layer) in self.layers.iter_mut().enumerate() {
                let area = window(eye.cell, l as u32, centre, radius);
                layer.go_on(gpu, &self.images, land, l as u32, area, &mut budget);
            }
            if !wait || self.layers.iter().all(Layer::settled) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }
    /// Two vectors for each box as `afar_box` in the shader has them.
    pub fn describe(&self, anchor: Location) -> [Vec4; 2 * LAYERS] {
        let mut out = [Vec4::ZERO; 2 * LAYERS];
        for (l, layer) in self.layers.iter().enumerate() {
            let Some(Area { low, high }) = layer.placed else {
                continue;
            };
            let texel = CELL * (1_u64 << l) as f64;
            let [x, _, z] = Location::at_cell(low[0] << l, low[1] << l)
                .on(anchor.chart)
                .relative_to(anchor);
            let side = (high[0] - low[0]) as f64;
            let [u, v] = low.map(|k| k.rem_euclid(WIDE) as f32 / WIDE as f32);
            let half = side * texel * 0.5;
            // Stop at the centres of the first and last texels. Beyond
            // them the card would interpolate with an unrelated row.
            out[2 * l] = Vec4::new(
                x as f32,
                z as f32,
                texel as f32,
                (half - 0.5 * texel) as f32,
            );
            out[2 * l + 1] = Vec4::new(u, v, (x + half) as f32, (z + half) as f32);
        }
        out
    }
}

impl Layer {
    fn go_on(
        &mut self,
        gpu: &Gpu,
        images: &Texture,
        land: &Arc<Untouched>,
        level: u32,
        area: Area,
        budget: &mut usize,
    ) {
        if let Some(done) = self.loader.poll() {
            self.busy = false;
            // Another land may have come since.
            if done.request.land.ptr_eq(&Arc::downgrade(land)) {
                self.coming = Some(Coming {
                    area: done.request.area,
                    whole: done.request.whole,
                    pieces: done.result.into_iter(),
                });
            }
        }
        if let Some(coming) = &mut self.coming {
            if coming.whole {
                self.placed = None;
            }
            // Rows that take the place of others have to come in the same frame as the box
            // moves. There are few of them.
            while !coming.whole || *budget > 0 {
                let Some(piece) = coming.pieces.next() else {
                    break;
                };
                *budget = budget.saturating_sub(piece.planes.iter().map(Vec::len).sum());
                piece.send(gpu, images, level);
            }
            if coming.pieces.as_slice().is_empty() {
                self.placed = Some(coming.area);
                self.coming = None;
            }
        }
        if self.busy || self.coming.is_some() || self.placed == Some(area) {
            return;
        }
        let areas = news(self.placed, area);
        let ask = Request {
            land: Arc::downgrade(land),
            level,
            area,
            whole: areas == [area],
            areas,
        };
        if self.loader.try_submit(ask).is_ok() {
            self.busy = true;
        }
    }
}

fn whole(low: Key) -> Area {
    Area {
        low,
        high: low.map(|k| k + WIDE),
    }
}

/// Keep the full box around the eye until the entire mesh fits. Beyond
/// that follow the mesh, with a hop in hand and room for the filter.
/// The last full box would otherwise ask a planet for 74 km of ground.
fn window(eye: Key, level: u32, centre: Key, radius: i128) -> Area {
    let rim = ((radius - 1) >> level) + 1;
    let hop = (rim / 8).clamp(1, HOP);
    let half = rim + hop + 4;
    if half >= WIDE / 2 {
        return whole(eye.map(|c| (c >> level).div_euclid(HOP) * HOP - WIDE / 2));
    }
    let middle = centre.map(|c| (c >> level).div_euclid(hop) * hop);
    Area {
        low: middle.map(|v| v - half),
        high: middle.map(|v| v + half),
    }
}

/// What the next box has that it did not have before.
fn news(before: Option<Area>, all: Area) -> Vec<Area> {
    let Some(before) = before else {
        return vec![all];
    };
    let moved = [0, 1].map(|k| all.low[k] - before.low[k]);
    let side = all.high[0] - all.low[0];
    if side != before.high[0] - before.low[0] || moved.iter().any(|m| m.abs() > side / 4) {
        return vec![all];
    }
    // Full rows first, and then the columns beside those that stay.
    let mut stays = all;
    let mut out = vec![];
    for k in [1, 0] {
        let mut strip = stays;
        if moved[k] > 0 {
            strip.low[k] = stays.high[k] - moved[k];
            stays.high[k] = strip.low[k];
        } else {
            strip.high[k] = stays.low[k] - moved[k];
            stays.low[k] = strip.high[k];
        }
        if moved[k] != 0 {
            out.push(strip);
        }
    }
    out
}

/// Pieces that do not run over an edge of the images.
fn pieces(area: Area) -> Vec<Area> {
    let cuts = |k: usize, most: i128| {
        let mut at = area.low[k];
        std::iter::from_fn(move || {
            let from = at;
            at = area.high[k].min((from.div_euclid(most) + 1) * most);
            (from < area.high[k]).then_some((from, at))
        })
    };
    cuts(1, ROWS)
        .flat_map(|(z0, z1)| {
            cuts(0, WIDE).map(move |(x0, x1)| Area {
                low: [x0, z0],
                high: [x1, z1],
            })
        })
        .collect()
}

fn read(ask: &Request) -> Vec<Piece> {
    // Keep the site, never the renderer's lease on it.
    let Some(land) = ask.land.upgrade().map(|a| a.as_ref().clone()) else {
        return vec![];
    };
    let mut texels = vec![];
    ask.areas
        .iter()
        .flat_map(|&a| pieces(a))
        .map_while(|a| {
            let size = [0, 1].map(|k| (a.high[k] - a.low[k]) as usize);
            texels.clear();
            if !land.read_while(ask.level, a.low, size, &mut texels, || {
                ask.land.strong_count() != 0
            }) {
                return None;
            }
            Some(Piece {
                at: a.low.map(|k| k.rem_euclid(WIDE) as u32),
                size: size.map(|n| n as u32),
                planes: std::array::from_fn(|p| {
                    texels
                        .as_chunks::<TEXEL>()
                        .0
                        .iter()
                        .flat_map(|t| &t[4 * p..4 * p + 4])
                        .copied()
                        .collect()
                }),
            })
        })
        .collect()
}

impl Piece {
    fn send(&self, gpu: &Gpu, images: &Texture, level: u32) {
        let [width, height] = self.size;
        for (p, bytes) in self.planes.iter().enumerate() {
            gpu.queue.write_texture(
                TexelCopyTextureInfo {
                    origin: Origin3d {
                        x: self.at[0],
                        y: self.at[1],
                        z: level * PLANES as u32 + p as u32,
                    },
                    ..images.as_image_copy()
                },
                bytes,
                TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(4 * width),
                    rows_per_image: None,
                },
                Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coarse_reads_end_just_beyond_the_mesh() {
        // High, 1,800 m requested: the last rim is 64 squares of 256 cells.
        let radius = 64 * 256;
        for centre in [[0, 0], [-19, 37], [1 << 64, -(1 << 64)]] {
            let eye = [centre[0] + 17, centre[1] - 131];
            for level in 0..LAYERS as u32 {
                let area = window(eye, level, centre, radius);
                for k in 0..2 {
                    let side = area.high[k] - area.low[k];
                    assert!(side <= WIDE);
                    if level <= 5 {
                        assert_eq!(side, WIDE);
                        assert_eq!(
                            area.low[k],
                            (eye[k] >> level).div_euclid(HOP) * HOP - WIDE / 2
                        );
                    } else {
                        // Include the rim, the bilinear footprint and several more
                        // samples, without asking the generator for another horizon.
                        assert!((area.low[k] + 2) << level <= centre[k] - radius);
                        assert!((area.high[k] - 2) << level >= centre[k] + radius);
                        assert!(
                            side << level <= 3 * radius,
                            "level {level} reads {side} samples"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn all_the_boxes_let_go_when_the_picture_leaves() {
        use oxel_ground::{Column, Domain, Mesh};
        use std::sync::Mutex;

        // On the first column of the first request, leave this world.
        let owner = Arc::new(Mutex::new(None));
        let leave = owner.clone();
        let world = Domain::new_empty(move |_: [f64; 2]| {
            leave.lock().expect("owner").take();
            Column::default()
        });
        let mut mesh = Mesh::default();
        world.look(Location::ZERO, 1., 0, &mut mesh);
        let land = Arc::new(mesh.untouched().expect("open land").clone());
        let ask = Request {
            land: Arc::downgrade(&land),
            level: 9,
            area: whole([0, 0]),
            whole: true,
            areas: vec![Area {
                low: [0, 0],
                high: [32, 4],
            }],
        };
        *owner.lock().expect("owner") = Some(land);
        assert!(read(&ask).is_empty());
        assert!(read(&ask).is_empty());
    }

    /// Whatever way a box moves, each texel it shows is of the place it stands for.
    #[test]
    fn a_box_that_moves_reads_what_is_new_and_nothing_twice() {
        let mut held = std::collections::HashMap::new();
        let mut before = None;
        for area in [
            whole([-512, 40]),
            whole([-496, 40]),
            whole([-480, 8]),
            whole([-512, 72]),
            whole([3000, 72]),
            window([0; 2], 9, [-800, -800], 16384),
            window([0; 2], 9, [800, 800], 16384),
            window([0; 2], 9, [800, 800], 8192),
            window([0; 2], 9, [-4000, 800], 8192),
            whole([0; 2]),
        ] {
            let areas = news(before, area);
            let mut read = std::collections::HashSet::new();
            for a in areas.into_iter().flat_map(pieces) {
                for z in a.low[1]..a.high[1] {
                    for x in a.low[0]..a.high[0] {
                        assert!(read.insert([x, z]), "twice");
                        held.insert([x, z].map(|k| k.rem_euclid(WIDE)), [x, z]);
                    }
                }
            }
            if before == Some(whole([-512, 40])) {
                assert_eq!(read.len() as i128, HOP * WIDE);
            }
            for z in (area.low[1]..area.high[1]).step_by(7) {
                for x in (area.low[0]..area.high[0]).step_by(3) {
                    assert_eq!(held[&[x, z].map(|k| k.rem_euclid(WIDE))], [x, z]);
                }
            }
            before = Some(area);
        }
    }

    #[test]
    fn no_piece_runs_over_an_edge() {
        for a in pieces(whole([-500, 1000])) {
            for k in 0..2 {
                assert!(a.low[k] < a.high[k]);
                assert_eq!(a.low[k].div_euclid(WIDE), (a.high[k] - 1).div_euclid(WIDE));
            }
        }
    }
}
