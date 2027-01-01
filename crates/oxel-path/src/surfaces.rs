//! Compact, mesh-local hit data. The same entry serves every instance of a mesh.
//! Shapes own ranges. The last copy releases its range for a later mesh.
use std::{
    ops::Range,
    sync::{Arc, Mutex},
};
use wgpu::*;

type Free = Arc<Mutex<Vec<Range<u32>>>>;
const CUTOUT: u32 = 1 << 22;
const BOTH: u32 = 1 << 21;
const TILED: u32 = 1;

/// Bits 1..20 address 32-byte blocks. Zero means no material. Bit 0
/// gives solid bark UVs without tagging it as a cutout for solar rays.
#[derive(Debug)]
pub struct Span {
    blocks: Range<u32>,
    tags: u32,
    free: Free,
}
impl Span {
    pub fn key(&self) -> u32 {
        (self.blocks.start << 1) | self.tags
    }
}
impl Drop for Span {
    fn drop(&mut self) {
        let mut free = self.free.lock().expect("material ranges");
        let mut range = self.blocks.clone();
        free.retain(|r| {
            if r.end == range.start {
                range.start = r.start;
                false
            } else if r.start == range.end {
                range.end = r.end;
                false
            } else {
                true
            }
        });
        free.push(range);
    }
}

#[derive(Default)]
struct Ranges {
    free: Free,
    end: u32,
}
impl Ranges {
    fn reserve(&mut self, faces: u32, tags: u32) -> Option<Arc<Span>> {
        let count = faces
            .checked_mul(match tags {
                // As record_words in words.wgsl counts them.
                tags if tags & TILED != 0 => 10,
                tags if tags & CUTOUT != 0 => 5,
                _ => 2,
            })?
            .div_ceil(8)
            .max(1);
        let mut free = self.free.lock().expect("material ranges");
        let first = if let Some(i) = free.iter().position(|r| r.len() >= count as usize) {
            let first = free[i].start;
            free[i].start += count;
            if free[i].is_empty() {
                free.swap_remove(i);
            }
            first
        } else {
            let first = self.end.max(1);
            if count > BOTH / 2 - first {
                return None;
            }
            self.end = first + count;
            first
        };
        Some(Arc::new(Span {
            blocks: first..first + count,
            tags,
            free: self.free.clone(),
        }))
    }
}

/// The GPU side grows at most once per draw. New triangles are written after
/// existing data has been copied, before querying any of the new instances.
pub struct Surfaces {
    ranges: Ranges,
    pub faces: Buffer,
    pub leaves: TextureView,
    coats: Buffer,
    pub layout: BindGroupLayout,
    pub group: BindGroup,
    changed: bool,
}
impl Surfaces {
    fn storage(device: &Device, bytes: u64) -> Buffer {
        device.create_buffer(&BufferDescriptor {
            label: Some("Ray materials"),
            size: bytes,
            usage: BufferUsages::STORAGE | BufferUsages::COPY_SRC | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }
    fn bind(
        device: &Device,
        layout: &BindGroupLayout,
        faces: &Buffer,
        coats: &Buffer,
    ) -> BindGroup {
        device.create_bind_group(&BindGroupDescriptor {
            label: Some("Hit records"),
            layout,
            entries: &[
                BindGroupEntry {
                    binding: 0,
                    resource: faces.as_entire_binding(),
                },
                BindGroupEntry {
                    binding: 1,
                    resource: coats.as_entire_binding(),
                },
            ],
        })
    }
    pub fn new(device: &Device) -> Self {
        let layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("Hit records"),
            entries: &[0, 1].map(|binding| BindGroupLayoutEntry {
                binding,
                visibility: ShaderStages::COMPUTE,
                ty: BindingType::Buffer {
                    ty: BufferBindingType::Storage {
                        read_only: binding == 1,
                    },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }),
        });
        let faces = Self::storage(device, 16);
        let coats = Self::storage(device, 96);
        let leaves = device
            .create_texture(&TextureDescriptor {
                label: Some("No cutouts"),
                size: Extent3d {
                    width: 1,
                    height: 1,
                    depth_or_array_layers: 2,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format: TextureFormat::Rgba8Unorm,
                usage: TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&Default::default());
        let group = Self::bind(device, &layout, &faces, &coats);
        Self {
            ranges: Ranges::default(),
            faces,
            coats,
            leaves,
            layout,
            group,
            changed: false,
        }
    }
    pub fn reserve(&mut self, faces: u32, cutout: bool, both: bool) -> Option<Arc<Span>> {
        self.ranges.reserve(
            faces,
            (u32::from(cutout) * CUTOUT) | (u32::from(both) * BOTH),
        )
    }
    /// Textured solid triangles without duplicate winding.
    pub fn tiled(&mut self, faces: u32) -> Option<Arc<Span>> {
        self.ranges.reserve(faces, TILED)
    }
    pub fn foliage(&mut self, device: &Device, coats: &Buffer, leaves: &TextureView) {
        if self.coats != *coats {
            self.coats = coats.clone();
            self.group = Self::bind(device, &self.layout, &self.faces, coats);
        }
        if self.leaves != *leaves {
            self.leaves = leaves.clone();
            self.changed = true;
        }
    }
    pub fn prepare(&mut self, device: &Device, cmd: &mut CommandEncoder) -> bool {
        let size = (32 * u64::from(self.ranges.end)).next_power_of_two();
        if size > self.faces.size() {
            let faces = Self::storage(device, size);
            cmd.copy_buffer_to_buffer(&self.faces, 0, &faces, 0, self.faces.size());
            self.group = Self::bind(device, &self.layout, &faces, &self.coats);
            self.faces = faces;
            self.changed = true;
        }
        std::mem::take(&mut self.changed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn material_ranges_wait_for_last_copy_and_coalesce() {
        let mut atlas = Ranges::default();
        let a = atlas.reserve(7, CUTOUT).unwrap();
        let a2 = a.clone();
        drop(a);
        let b = atlas.reserve(8, BOTH).unwrap();
        assert_eq!(a2.key(), CUTOUT | 2);
        assert_eq!(b.key(), BOTH | 12);
        drop((a2, b));
        assert_eq!(atlas.reserve(26, 0).unwrap().key(), 2);
        assert_eq!(atlas.reserve(5, TILED).unwrap().key(), TILED | 2);
        assert!(atlas.reserve(u32::MAX, CUTOUT).is_none());
    }
}
