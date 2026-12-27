//! The clouds of a whole planet, as [`Shrouded`](oxel_ground::sky::shroud::Shrouded) has them
//! from its weather. From high up they lie on the land where the clouds of `deck.rs` end, see
//! `shroud_on` in `deck.wgsl`.
use crate::{frame::Frame, gpu::Gpu};
use glam::{DQuat, DVec3};
use oxel_ground::sky::shroud::Shown;
use std::sync::Arc;
use wgpu::*;

/// Lower edge of the ice shell in `frame.wgsl`, m above sea level.
pub(crate) const ICE_BASE: f32 = 8500.;

/// What a picture has to know of them.
#[derive(Clone, Debug)]
pub struct Shrouding {
    /// Two moments, and how far it is from one to the other.
    pub ends: [Arc<Shown>; 2],
    pub share: f64,
    /// Turns axes of the picture into those of the weather, where y is the north pole.
    pub turn: DQuat,
    /// Of the planet, m.
    pub radius: f64,
}
impl Shrouding {
    /// Share of the sky that they cover some metres along x and z from where +Y is straight up.
    pub(crate) fn cover(&self, [x, z]: [f64; 2]) -> f64 {
        let up = self.turn * DVec3::new(x, self.radius, z).normalize();
        let [a, b] = self.ends.each_ref().map(|end| end.cover(up.to_array()));
        a + (b - a) * self.share
    }
}

pub(crate) struct Shroud {
    texture: Option<Texture>,
    /// What each of its layers holds.
    holds: [Option<Arc<Shown>>; 2],
    /// Of the last picture: how much of the second layer shows.
    share: Option<f64>,
    ice: f32,
    revision: u64,
}
impl Shroud {
    pub fn new() -> Self {
        Self {
            texture: None,
            holds: [None, None],
            share: None,
            ice: 0.,
            revision: 0,
        }
    }
    /// Takes them to the card. Then it may have another texture, which comes back.
    pub fn follow(&mut self, gpu: &Gpu, of: Option<&Shrouding>, ice: f32) -> Option<TextureView> {
        self.clear();
        let of = of?;
        self.ice = ice;
        let side = of.ends[0].wide as u32;
        let new = self.texture.as_ref().is_none_or(|t| t.width() != side);
        if new {
            self.texture = Some(map(&gpu.device, side));
            self.holds = [None, None];
        }
        let texture = self.texture.as_ref()?;
        let is = |has: &Option<Arc<Shown>>, end: &Arc<Shown>| {
            has.as_ref().is_some_and(|has| Arc::ptr_eq(has, end))
        };
        let mut layers = [0; 2];
        for (k, end) in of.ends.iter().enumerate() {
            let other = &of.ends[1 - k];
            let there = self.holds.iter().position(|has| is(has, end));
            layers[k] = there.unwrap_or_else(|| {
                // Where the other one is not.
                let layer = usize::from(is(&self.holds[0], other));
                upload(gpu, texture, layer as u32, end);
                self.holds[layer] = Some(end.clone());
                self.revision = self.revision.wrapping_add(1);
                layer
            });
        }
        self.share = Some(match layers {
            [0, 1] => of.share,
            [1, 0] => 1. - of.share,
            [layer, _] => layer as f64,
        });
        new.then(|| texture.create_view(&view()))
    }
    pub fn describe(&self, frame: &mut Frame) {
        if let Some(share) = self.share {
            (frame.deck[12].z, frame.deck[12].w) = (1., share as f32);
            frame.deck[6].w = self.ice;
        }
    }
    pub fn clear(&mut self) {
        self.share = None;
        self.ice = 0.;
    }
    pub fn ice(&self) -> (f32, u64) {
        (self.ice, self.revision)
    }
}
fn upload(gpu: &Gpu, texture: &Texture, layer: u32, shown: &Shown) {
    let mut to = texture.as_image_copy();
    to.origin.z = layer;
    let [width, height] = [shown.wide as u32, shown.wide as u32 / 2];
    let layout = TexelCopyBufferLayout {
        offset: 0,
        bytes_per_row: Some(4 * width),
        rows_per_image: Some(height),
    };
    let size = Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    };
    gpu.queue
        .write_texture(to, bytemuck::cast_slice(&shown.places), layout, size);
    to.origin.z += 2;
    gpu.queue
        .write_texture(to, bytemuck::cast_slice(&shown.ice), layout, size);
}
fn view() -> TextureViewDescriptor<'static> {
    TextureViewDescriptor {
        dimension: Some(TextureViewDimension::D2Array),
        ..Default::default()
    }
}
fn map(device: &Device, side: u32) -> Texture {
    device.create_texture(&TextureDescriptor {
        label: Some("Clouds of the planet"),
        size: Extent3d {
            width: side,
            height: (side / 2).max(1),
            depth_or_array_layers: 4,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format: TextureFormat::Rgba8Unorm,
        usage: TextureUsages::COPY_DST | TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    })
}
/// One texel for pictures without a planet.
pub(crate) fn nothing(device: &Device) -> TextureView {
    map(device, 1).create_view(&view())
}
