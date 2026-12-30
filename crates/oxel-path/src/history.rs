use super::View;
use bytemuck::{Pod, Zeroable};
use wgpu::*;

/// Previous unjittered transform in this draw's coordinate system. The
/// velocity field accounts for motion of individual vertices. None on a cut.
pub struct Motion {
    pub previous: Option<[[f32; 4]; 4]>,
    pub jitter: [f32; 2],
    pub render_per_output: [f32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Previous {
    clip: [[f32; 4]; 4],
    sampling: [f32; 4],
    frame: u32,
    valid: u32,
    jitter: [f32; 2],
}

pub(super) struct History {
    pub params: Buffer,
    pub tiles: [Buffer; 2],
    pub world: Option<[Buffer; 2]>,
    frame: u32,
    last: Option<([f32; 2], View)>,
}

fn compatible(a: &View, b: &View) -> bool {
    // Rapid changes in the light must not survive a reset or a time skip.
    let near = |a: f32, b: f32| (a - b).abs() <= 0.1 * a.abs().max(b.abs());
    a.sun
        .into_iter()
        .zip(b.sun)
        .all(|(a, b)| (a - b).abs() < 0.01)
        && a.direct.into_iter().zip(b.direct).all(|(a, b)| near(a, b))
        && a.diffuse
            .into_iter()
            .zip(b.diffuse)
            .all(|(a, b)| near(a, b))
}

impl History {
    pub fn new(device: &Device, size: [u32; 2], stride: u32, filtered: bool) -> Self {
        let [width, height] = size.map(|v| u64::from(v.div_ceil(stride)));
        let make = |size, usage| {
            device.create_buffer(&BufferDescriptor {
                label: Some("Diffuse samples"),
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        let bytes = if filtered { 12 } else { 16 };
        let world = filtered.then(|| {
            // One cache entry per hash slot and a reservoir per 4x4 full-res tile.
            let entries = 131_072 + u64::from(size[0].div_ceil(4)) * u64::from(size[1].div_ceil(4));
            std::array::from_fn(|_| make(entries * 16, BufferUsages::STORAGE))
        });
        Self {
            world,
            params: make(
                size_of::<Previous>() as u64,
                BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            ),
            tiles: std::array::from_fn(|_| make(width * height * bytes, BufferUsages::STORAGE)),
            frame: 0,
            last: None,
        }
    }
    pub fn forget(&mut self) {
        self.last = None;
    }

    fn advance(&mut self, view: &mut View, motion: Motion) -> Previous {
        let valid =
            motion.previous.is_some() && self.last.is_some_and(|(_, last)| compatible(&last, view));
        let [x, y] = self.last.map_or([0.; 2], |(jitter, _)| jitter);
        let [sx, sy] = motion.render_per_output;
        let params = Previous {
            clip: motion.previous.unwrap_or(view.clip),
            sampling: [x - motion.jitter[0], y - motion.jitter[1], sx, sy],
            frame: self.frame,
            valid: u32::from(valid),
            jitter: [x, y],
        };
        self.last = Some((motion.jitter, *view));
        // Keep the reference sequence deterministic and rotate only live samples.
        view.seed = self.frame.wrapping_mul(0x9e3779b9);
        self.frame = self.frame.wrapping_add(1);
        params
    }
    pub fn update(&mut self, queue: &Queue, view: &mut View, motion: Motion) -> usize {
        let params = self.advance(view, motion);
        queue.write_buffer(&self.params, 0, bytemuck::bytes_of(&params));
        (params.frame & 1) as usize
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stale_sunlight_cannot_light_a_dark_room() {
        let dark = View::zeroed();
        let mut light = dark;
        light.direct = [1.; 3];
        assert!(!compatible(&dark, &light));
        assert!(compatible(&light, &light));
        let mut dusk = light;
        dusk.sun[1] = 0.1;
        assert!(!compatible(&dusk, &light));
    }
}
