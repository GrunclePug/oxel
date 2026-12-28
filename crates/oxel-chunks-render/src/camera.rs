//! Generate rays at pixel centres. Keep one 16-byte texel per result on
//! the device and unpack only the final image for headless diagnostics.
use super::*;
use oxel_chunks::{
    horizon::HORIZON_WGSL,
    orbit::{ORBIT_WGSL, Orbit},
};

/// Eye and far limit in metres. Direction spans one `cone` per pixel on
/// the plane through `forward`, along the right and down basis vectors.
pub struct Camera {
    pub eye: [f32; 3],
    pub forward: [f32; 3],
    pub right: [f32; 3],
    pub down: [f32; 3],
    pub cone: f32,
    pub far: f32,
}

impl Camera {
    /// Reference ray at a row-major pixel, for page demand and parity.
    pub fn ray(&self, i: usize, w: usize, h: usize) -> [f32; 8] {
        let u = ((i % w) as f32 + 0.5 - w as f32 * 0.5) * self.cone;
        let v = ((i / w) as f32 + 0.5 - h as f32 * 0.5) * self.cone;
        let d = [0, 1, 2].map(|k| self.forward[k] + v * self.down[k] + u * self.right[k]);
        let [x, y, z] = self.eye;
        [x, y, z, self.cone, d[0], d[1], d[2], self.far]
    }
}

impl SurfaceBuffer {
    pub fn camera(&self, camera: &Camera, w: usize, h: usize, repeats: u32) -> io::Result<Run> {
        // A 128 MiB storage binding holds at most 2^22 32-byte nodes.
        if self.ids > 0x7f_ffff {
            return Err(io::Error::other("camera image needs 23-bit terrain ids"));
        }
        let frame = Frame {
            camera,
            w,
            h,
            orbit: false,
        };
        execute(
            HORIZON_WGSL,
            &[],
            &[],
            Input::Camera(frame),
            repeats,
            Some(self),
        )
    }
}

pub fn orbit(view: &Orbit, camera: &Camera, w: usize, h: usize, repeats: u32) -> io::Result<Run> {
    let frame = Frame {
        camera,
        w,
        h,
        orbit: true,
    };
    execute(
        ORBIT_WGSL,
        view.nodes(),
        view.words(),
        Input::Camera(frame),
        repeats,
        None,
    )
}

pub(super) struct Frame<'a> {
    camera: &'a Camera,
    w: usize,
    h: usize,
    orbit: bool,
}

impl Frame<'_> {
    pub(super) fn prepare(
        self,
        device: &Device,
        source: &str,
        times_size: u64,
    ) -> io::Result<(ComputePipeline, Buffer, Output, [u32; 2])> {
        let limits = device.limits();
        let max = limits.max_texture_dimension_2d as usize;
        if [self.w, self.h].iter().any(|&n| n == 0 || n > max) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid camera image dimensions",
            ));
        }
        let width = self.w as u32;
        let height = self.h as u32;
        let pitch = (width * 16).next_multiple_of(COPY_BYTES_PER_ROW_ALIGNMENT);
        let hits_size = u64::from(pitch) * u64::from(height);
        if hits_size + times_size > limits.max_buffer_size {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "first hit readback exceeds buffer limit",
            ));
        }
        let pack = if self.orbit {
            // Orbit addresses up to 14 bits on each axis.
            "fn pack_hit(r:Result)->vec2u {
                return vec2u(r.hit.x | (r.level << 23u), r.hit.y | (r.hit.z << 16u));
            }"
        } else {
            // Four bits per local coordinate leave 23 for the requested
            // tile and one for feedback about a coarse page.
            "fn pack_hit(r:Result)->vec2u {
                return vec2u(r.hit.x | (firstTrailingBit(max(1u, r.stride)) << 23u),
                    r.want | (r.hit.y << 23u) | (r.hit.z << 27u));
            }"
        };
        let shader = [source, pack, include_str!("camera.wgsl")].join("\n");
        let pipeline = pipeline(device, &shader, "render")?;
        let four = |[x, y, z]: [f32; 3], w| [x, y, z, w];
        let c = self.camera;
        let uniform = [
            four(c.eye, c.cone),
            four(c.forward, c.far),
            four(c.right, 0.),
            four(c.down, 0.),
        ];
        let input = device.create_buffer_init(&util::BufferInitDescriptor {
            label: Some("Camera"),
            contents: bytemuck::bytes_of(&uniform),
            usage: BufferUsages::UNIFORM,
        });
        let texture = device.create_texture(&TextureDescriptor {
            label: Some("First hit image"),
            size: Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: TextureFormat::Rgba32Uint,
            usage: TextureUsages::STORAGE_BINDING | TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let image = Image {
            texture,
            pitch,
            orbit: self.orbit,
        };
        Ok((
            pipeline,
            input,
            Output::Image(image),
            [width.div_ceil(8), height.div_ceil(8)],
        ))
    }
}

pub(super) struct Image {
    pub(super) texture: Texture,
    pitch: u32,
    orbit: bool,
}

impl Image {
    pub(super) fn size(&self) -> u64 {
        u64::from(self.pitch) * u64::from(self.texture.height())
    }

    pub(super) fn copy(&self, cmd: &mut CommandEncoder, read: &Buffer) {
        cmd.copy_texture_to_buffer(
            self.texture.as_image_copy(),
            TexelCopyBufferInfo {
                buffer: read,
                layout: TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(self.pitch),
                    rows_per_image: None,
                },
            },
            self.texture.size(),
        );
    }

    pub(super) fn decode(&self, data: &[u8]) -> Vec<[u32; 8]> {
        let w = self.texture.width() as usize;
        let mut results = Vec::with_capacity(w * self.texture.height() as usize);
        for row in data.chunks_exact(self.pitch as usize) {
            for &[meta, xy, distance, steps] in bytemuck::cast_slice::<_, [u32; 4]>(&row[..w * 16])
            {
                let id = meta & 0x7f_ffff;
                let level = (meta >> 23) & 31;
                let material = if id == 0 {
                    0
                } else if meta >> 31 != 0 {
                    255
                } else {
                    1
                };
                let (x, y, stride, want) = if self.orbit {
                    (xy & 65535, xy >> 16, level, 0)
                } else {
                    (
                        (xy >> 23) & 15,
                        (xy >> 27) & 15,
                        u32::from(id != 0) << level,
                        xy & 0x807f_ffff,
                    )
                };
                results.push([id, x, y, material, distance, stride, want, steps]);
            }
        }
        results
    }
}
