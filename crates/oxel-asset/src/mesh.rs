//! CPU meshes, as built from model descriptions and uploaded by the renderer.

/// Texture layer value meaning "no texture": the vertex colour alone.
pub const NO_TEXTURE: u32 = u32::MAX;

/// Surface flag: transparent texels are cut out.
pub const FLAG_CUTOUT: u32 = 1;
/// Surface flag: lit by nothing, drawn at full brightness.
pub const FLAG_EMISSIVE: u32 = 1 << 1;
/// Surface flag: partly covered through a texel-space dither; the coverage
/// (texels drawn out of 16) sits at [`DITHER_SHIFT`].
pub const FLAG_DITHER: u32 = 1 << 2;
/// Surface flag: the layer indexes the material map array ([`crate::pbr`])
/// instead of the text textures; texel coordinates then count map texels.
pub const FLAG_PBR: u32 = 1 << 3;
/// Surface flag: shaded as skin, with light wrapping past the terminator
/// and a softer specular (SPEC 7.6).
pub const FLAG_SKIN: u32 = 1 << 4;
/// Thin vegetation with wrapped diffuse transmission.
pub const FLAG_FOLIAGE: u32 = 1 << 5;
/// Bit position of the dither coverage in the surface flags.
pub const DITHER_SHIFT: u32 = 8;
/// Bit position of a surface's roughness byte (`roughness * 255`, rounded)
/// in the surface flags; 0 means the default, 0.6. Surfaces with maps take
/// roughness from the map instead.
pub const ROUGHNESS_SHIFT: u32 = 16;
/// Bit position of a surface's metalness byte (`metallic * 255`, rounded).
pub const METALLIC_SHIFT: u32 = 24;

/// The surface flag bits for a roughness and metalness, each 0 to 1 (`None`
/// for the defaults, 0.6 and 0). A roughness that rounds to byte 0 is stored
/// as 1, since 0 means the default.
pub fn surface_bits(roughness: Option<f32>, metallic: Option<f32>) -> u32 {
    // In 0..=255 after the clamp.
    let byte = |v: f32| libm::roundf(v.clamp(0.0, 1.0) * 255.0) as u32;
    let r = roughness.map_or(0, |r| byte(r).max(1));
    let m = metallic.map_or(0, byte);
    (r << ROUGHNESS_SHIFT) | (m << METALLIC_SHIFT)
}

/// One mesh vertex. Positions are model-local metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vertex {
    /// Position.
    pub pos: [f32; 3],
    /// Face normal (flat shading: every vertex of a face has the same one).
    pub normal: [f32; 3],
    /// Linear RGB colour; multiplies the texture.
    pub color: [f32; 3],
    /// Texture coordinates in authored texels (repeating).
    pub uv: [f32; 2],
    /// Model-space metres per texel along u (`dP/du`), for texel snapping.
    pub tangent: [f32; 3],
    /// Model-space metres per texel along v (`dP/dv`).
    pub bitangent: [f32; 3],
    /// Texture array layer, or [`NO_TEXTURE`].
    pub layer: u32,
    /// Surface flags: [`FLAG_CUTOUT`], [`FLAG_EMISSIVE`].
    pub flags: u32,
}

/// How a face is surfaced.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Surface {
    /// Texture array layer, or [`NO_TEXTURE`].
    pub layer: u32,
    /// Texels per metre.
    pub density: f32,
    /// Linear RGB tint.
    pub tint: [f32; 3],
    /// Surface flags: [`FLAG_CUTOUT`], [`FLAG_EMISSIVE`].
    pub flags: u32,
    /// Drawn from both sides: the builder adds a back-facing copy of each face.
    pub double_sided: bool,
}

impl Surface {
    /// An untextured surface in one colour.
    pub fn flat(color: [f32; 3]) -> Self {
        Self {
            layer: NO_TEXTURE,
            density: 16.0,
            tint: color,
            flags: 0,
            double_sided: false,
        }
    }

    /// A textured surface at `density` texels per metre.
    pub fn textured(layer: u32, density: f32) -> Self {
        Self {
            layer,
            density,
            tint: [1.0, 1.0, 1.0],
            flags: 0,
            double_sided: false,
        }
    }
}

/// A triangle mesh.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MeshData {
    /// Vertices.
    pub vertices: Vec<Vertex>,
    /// Triangle list, counter-clockwise front faces.
    pub indices: Vec<u32>,
}

impl MeshData {
    /// An axis-aligned box of `size` metres, centred on the origin, in one colour.
    pub fn cuboid(size: [f32; 3], color: [f32; 3]) -> Self {
        Self::cuboid_surfaced(size, Surface::flat(color))
    }

    /// An axis-aligned box of `size` metres, centred on the origin.
    ///
    /// Each face has its own four vertices, so normals are flat. Texture
    /// coordinates are the face position in metres times the texel density,
    /// with v pointing down the face, so texels are the same size everywhere.
    pub fn cuboid_surfaced(size: [f32; 3], surface: Surface) -> Self {
        let h = [size[0] / 2.0, size[1] / 2.0, size[2] / 2.0];
        // (normal, two in-face axes) per face; corners are n + s*u + t*v.
        let faces: [([f32; 3], [f32; 3], [f32; 3]); 6] = [
            ([1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0]),
            ([-1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0]),
            ([0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]),
            ([0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
            ([0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
            ([0.0, 0.0, -1.0], [-1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
        ];
        let mut mesh = Self::default();
        for (n, u, v) in faces {
            let base = u32::try_from(mesh.vertices.len()).expect("24 vertices fit in u32");
            let d = surface.density;
            for (s, t) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                let pos: [f32; 3] = std::array::from_fn(|i| (n[i] + s * u[i] + t * v[i]) * h[i]);
                let along = |axis: [f32; 3]| (0..3).map(|i| pos[i] * axis[i]).sum::<f32>();
                mesh.vertices.push(Vertex {
                    pos,
                    normal: n,
                    color: surface.tint,
                    uv: [along(u) * d, -along(v) * d],
                    tangent: u.map(|c| c / d),
                    bitangent: v.map(|c| -c / d),
                    layer: surface.layer,
                    flags: surface.flags,
                });
            }
            mesh.indices
                .extend([base, base + 1, base + 2, base, base + 2, base + 3]);
        }
        mesh
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
        [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
    }

    fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    }

    #[test]
    fn cuboid_uvs_follow_texel_density() {
        let mesh = MeshData::cuboid_surfaced([2.0, 1.0, 1.0], Surface::textured(3, 16.0));
        for tri in mesh.indices.as_chunks::<3>().0 {
            let [a, b, _] = tri.map(|i| mesh.vertices[i as usize]);
            // Moving by du texels along the tangent moves the position to match.
            let du = [b.uv[0] - a.uv[0], b.uv[1] - a.uv[1]];
            for i in 0..3 {
                let predicted = a.pos[i] + a.tangent[i] * du[0] + a.bitangent[i] * du[1];
                assert!((predicted - b.pos[i]).abs() < 1e-5, "{a:?} -> {b:?}");
            }
            assert_eq!(a.layer, 3);
        }
        // The 2 m edge spans 32 texels.
        let us: Vec<f32> = mesh.vertices[16..20].iter().map(|v| v.uv[0]).collect();
        assert_eq!(us, [-16.0, 16.0, 16.0, -16.0]);
    }

    #[test]
    fn cuboid_faces_wind_outward() {
        let mesh = MeshData::cuboid([2.0, 4.0, 6.0], [1.0, 1.0, 1.0]);
        assert_eq!(mesh.vertices.len(), 24);
        assert_eq!(mesh.indices.len(), 36);
        for tri in mesh.indices.as_chunks::<3>().0 {
            let [a, b, c] = tri.map(|i| mesh.vertices[i as usize]);
            let n = cross(sub(b.pos, a.pos), sub(c.pos, a.pos));
            let dot: f32 = (0..3).map(|i| n[i] * a.normal[i]).sum();
            assert!(dot > 0.0, "triangle {tri:?} winds inward");
        }
        for v in &mesh.vertices {
            for (p, extent) in v.pos.iter().zip([1.0, 2.0, 3.0]) {
                assert_eq!(p.abs(), extent);
            }
        }
    }
}
