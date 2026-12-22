//! Physically based material maps and the two texture arrays the look
//! prototype's renderer uploads (docs/rendering.md).
//!
//! A material is a square tile of albedo, normal, roughness, metallic and
//! ambient-occlusion maps. Like the palette textures (`texture.rs`), each is
//! stored in an array layer of [`MATERIAL_SIZE`] texels, tiled to fill it,
//! so sampling the layer at `uv / MATERIAL_SIZE` (with `uv` in texels)
//! shows exactly the material and layer mip `k` is the material's own mip
//! `k`. Unlike them, mips are plain box filters in linear light: no palette.
//! Normals are averaged as vectors, and the length the average loses (how
//! much the texels below disagree) widens the roughness, so a distant
//! bumpy surface turns rough instead of sparkling. Each material also fills
//! a height array, one byte per texel, whose mips are plain averages: the
//! parallax march reads it at the same level as the shading.

/// Edge length of a material array layer, in texels.
pub const MATERIAL_SIZE: u32 = 512;
/// Mip levels per layer: 512 down to 1.
pub const MATERIAL_MIPS: u32 = 10;
/// Texels per metre the prototype's materials are made at. At 384x216 with
/// a 60 degree field of view, one metre at one metre's distance spans about
/// 187 canvas pixels, so mip 0 is only used closer than about 1.4 m and 512
/// texels per metre would only show closer than 0.37 m, at four times the
/// memory.
pub const MATERIAL_DENSITY: f32 = 256.0;

/// The deepest a height map may reach below its surface, in metres. Deeper
/// relief needs real geometry, not a march inside the surface.
pub const MAX_DEPTH: f32 = 0.1;

/// One material's maps, rows top to bottom, `size * size` texels each.
#[derive(Clone, Debug, PartialEq)]
pub struct MaterialMaps {
    /// First material using this shared layer, for errors. This is not a
    /// material-name lookup key; other materials may share the same maps.
    pub name: String,
    /// Edge length: a power of two from 1 to [`MATERIAL_SIZE`].
    pub size: u32,
    /// Base colour, sRGB.
    pub albedo: Vec<[u8; 3]>,
    /// Tangent-space normal, OpenGL convention (+y is up the image), each
    /// component `n * 127.5 + 127.5`.
    pub normal: Vec<[u8; 3]>,
    /// Perceptual roughness, 0 to 255.
    pub roughness: Vec<u8>,
    /// Metalness, 0 to 255.
    pub metallic: Vec<u8>,
    /// Ambient occlusion, 0 (fully occluded) to 255.
    pub ao: Vec<u8>,
    /// Height, 0 (deepest) to 255 (the surface itself); all 255 without a
    /// height map.
    pub height: Vec<u8>,
    /// How far below the surface height 0 lies, in metres; 0 without a
    /// height map (no parallax).
    pub depth: f32,
}

/// Errors from building material arrays.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum MaterialError {
    /// The size isn't a power of two up to [`MATERIAL_SIZE`].
    #[error("material {0:?}: size {1} must be a power of two from 1 to {MATERIAL_SIZE}")]
    Size(String, u32),
    /// A map has the wrong number of texels.
    #[error("material {name:?}: the {map} map has {got} texels, want {want}")]
    Texels {
        /// The material.
        name: String,
        /// Which map.
        map: &'static str,
        /// Texels given.
        got: usize,
        /// `size * size`.
        want: usize,
    },
}

impl MaterialMaps {
    /// One flat material: every texel the same, the normal straight out.
    pub fn flat(name: &str, albedo: [u8; 3], roughness: u8, metallic: u8) -> Self {
        Self {
            name: name.into(),
            size: 1,
            albedo: vec![albedo],
            normal: vec![[128, 128, 255]],
            roughness: vec![roughness],
            metallic: vec![metallic],
            ao: vec![255],
            height: vec![255],
            depth: 0.0,
        }
    }

    /// A [`MATERIAL_SIZE`] material, every texel like [`MaterialMaps::flat`]'s,
    /// for filling in texel by texel.
    pub fn filled(name: &str, albedo: [u8; 3], roughness: u8, metallic: u8) -> Self {
        let n = (MATERIAL_SIZE * MATERIAL_SIZE) as usize;
        Self {
            name: name.into(),
            size: MATERIAL_SIZE,
            albedo: vec![albedo; n],
            normal: vec![[128, 128, 255]; n],
            roughness: vec![roughness; n],
            metallic: vec![metallic; n],
            ao: vec![255; n],
            height: vec![255; n],
            depth: 0.0,
        }
    }

    /// Reads a map set from its two committed PNGs: `base` holds
    /// sRGB albedo with ambient occlusion in alpha, `surface` the normal's x
    /// and y, roughness and metalness. Both are 8-bit RGBA, square, the same
    /// size, and a power of two from 1 to [`MATERIAL_SIZE`].
    ///
    /// # Errors
    ///
    /// Returns a message naming the map (`"base"` or `"surface"`) and what's wrong.
    #[cfg(feature = "pipeline")]
    pub fn from_png(
        name: &str,
        base: &[u8],
        surface: &[u8],
    ) -> Result<Self, (&'static str, String)> {
        let (bw, bh, b) = decode_rgba(base).map_err(|e| ("base", e))?;
        let (sw, sh, s) = decode_rgba(surface).map_err(|e| ("surface", e))?;
        for (map, w, h) in [("base", bw, bh), ("surface", sw, sh)] {
            if w != h || !w.is_power_of_two() || w > MATERIAL_SIZE {
                return Err((
                    map,
                    format!(
                        "{w}x{h}: maps must be square, a power of two from 1 to {MATERIAL_SIZE}"
                    ),
                ));
            }
        }
        if (bw, bh) != (sw, sh) {
            return Err((
                "surface",
                format!("{sw}x{sh}: the base map is {bw}x{bh}; both must be the same size"),
            ));
        }
        let mut m = Self {
            name: name.into(),
            size: bw,
            albedo: Vec::new(),
            normal: Vec::new(),
            roughness: Vec::new(),
            metallic: Vec::new(),
            ao: Vec::new(),
            height: vec![255; idx(bw) * idx(bh)],
            depth: 0.0,
        };
        for (b, s) in b.as_chunks::<4>().0.iter().zip(s.as_chunks::<4>().0) {
            m.albedo.push([b[0], b[1], b[2]]);
            m.ao.push(b[3]);
            let x = f64::from(s[0]) / 127.5 - 1.0;
            let y = f64::from(s[1]) / 127.5 - 1.0;
            let z = libm::sqrt((1.0 - x * x - y * y).max(0.0));
            m.normal.push([s[0], s[1], byte(z * 0.5 + 0.5)]);
            m.roughness.push(s[2]);
            m.metallic.push(s[3]);
        }
        Ok(m)
    }

    /// Adds a height map: an 8-bit greyscale PNG the size of the other maps,
    /// white at the surface, black `depth` metres below it.
    ///
    /// # Errors
    ///
    /// Returns a message for a PNG that isn't 8-bit greyscale or is another
    /// size, or a depth outside 0 to [`MAX_DEPTH`].
    #[cfg(feature = "pipeline")]
    pub fn with_height(mut self, png: &[u8], depth: f32) -> Result<Self, String> {
        if !(depth.is_finite() && depth > 0.0 && depth <= MAX_DEPTH) {
            return Err(format!(
                "depth {depth} must be above 0 and at most {MAX_DEPTH} m"
            ));
        }
        let (w, h, grey) = decode_grey(png)?;
        if (w, h) != (self.size, self.size) {
            return Err(format!(
                "{w}x{h}: the base map is {0}x{0}; all maps must be the same size",
                self.size
            ));
        }
        self.height = grey;
        self.depth = depth;
        Ok(self)
    }

    /// The mean albedo in linear light, for surfaces that show the material
    /// as one colour (skinned bodies).
    pub fn mean_linear(&self) -> [f32; 3] {
        let mut sum = [0.0f64; 3];
        for a in &self.albedo {
            for (s, &c) in sum.iter_mut().zip(a) {
                *s += crate::texture::srgb_to_linear(c);
            }
        }
        let n = self.albedo.len().max(1) as f64;
        // Narrowing to the vertex colour's precision.
        sum.map(|s| (s / n) as f32)
    }

    /// Checks the size and every map's texel count.
    ///
    /// # Errors
    ///
    /// Returns [`MaterialError`] for a bad size or a map of the wrong length.
    pub fn validate(&self) -> Result<(), MaterialError> {
        if !self.size.is_power_of_two() || self.size > MATERIAL_SIZE {
            return Err(MaterialError::Size(self.name.clone(), self.size));
        }
        let want = idx(self.size) * idx(self.size);
        let lens = [
            ("albedo", self.albedo.len()),
            ("normal", self.normal.len()),
            ("roughness", self.roughness.len()),
            ("metallic", self.metallic.len()),
            ("ao", self.ao.len()),
            ("height", self.height.len()),
        ];
        for (map, got) in lens {
            if got != want {
                return Err(MaterialError::Texels {
                    name: self.name.clone(),
                    map,
                    got,
                    want,
                });
            }
        }
        Ok(())
    }
}

/// Decodes an 8-bit RGBA PNG to its width, height and bytes.
#[cfg(feature = "pipeline")]
fn decode_rgba(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    let decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    let mut reader = decoder.read_info().map_err(|e| format!("not a PNG: {e}"))?;
    let size = reader
        .output_buffer_size()
        .ok_or("the image is too large")?;
    let mut buf = vec![0; size];
    let info = reader
        .next_frame(&mut buf)
        .map_err(|e| format!("not a PNG: {e}"))?;
    if info.color_type != png::ColorType::Rgba || info.bit_depth != png::BitDepth::Eight {
        return Err(format!(
            "want 8-bit RGBA, found {:?} {:?}",
            info.color_type, info.bit_depth
        ));
    }
    buf.truncate(info.buffer_size());
    Ok((info.width, info.height, buf))
}

/// Encodes `size * size` bytes as an 8-bit greyscale PNG: the height map
/// format [`MaterialMaps::with_height`] reads.
///
/// # Panics
///
/// If `grey` isn't `size * size` bytes.
#[cfg(feature = "pipeline")]
pub fn encode_grey(size: u32, grey: &[u8]) -> Vec<u8> {
    assert_eq!(grey.len(), idx(size) * idx(size), "a square map");
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, size, size);
    encoder.set_color(png::ColorType::Grayscale);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder
        .write_header()
        .expect("writing to memory can't fail");
    writer
        .write_image_data(grey)
        .expect("the length matches the header");
    writer.finish().expect("writing to memory can't fail");
    out
}

/// Decodes an 8-bit greyscale PNG to its width, height and bytes.
#[cfg(feature = "pipeline")]
fn decode_grey(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    let decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    let mut reader = decoder.read_info().map_err(|e| format!("not a PNG: {e}"))?;
    let size = reader
        .output_buffer_size()
        .ok_or("the image is too large")?;
    let mut buf = vec![0; size];
    let info = reader
        .next_frame(&mut buf)
        .map_err(|e| format!("not a PNG: {e}"))?;
    if info.color_type != png::ColorType::Grayscale || info.bit_depth != png::BitDepth::Eight {
        return Err(format!(
            "want 8-bit greyscale, found {:?} {:?}",
            info.color_type, info.bit_depth
        ));
    }
    buf.truncate(info.buffer_size());
    Ok((info.width, info.height, buf))
}

/// All materials as arrays, per layer and mip level.
#[derive(Clone, Debug, PartialEq)]
pub struct MaterialArray {
    /// `base[layer][mip]`: albedo (sRGB) in rgb, ambient occlusion in a;
    /// `(MATERIAL_SIZE >> mip)^2 * 4` bytes.
    pub base: Vec<Vec<Vec<u8>>>,
    /// `surface[layer][mip]`: the normal's x and y (`n * 127.5 + 127.5`;
    /// z is positive and follows from them), roughness, metallic.
    pub surface: Vec<Vec<Vec<u8>>>,
    /// `height[layer][mip]`: one byte per texel, 255 at the surface;
    /// `(MATERIAL_SIZE >> mip)^2` bytes.
    pub height: Vec<Vec<Vec<u8>>>,
    /// Per layer, how far below the surface height 0 lies, in metres.
    pub depth: Vec<f32>,
}

impl MaterialArray {
    /// Builds the arrays, one layer per material, in order.
    ///
    /// # Errors
    ///
    /// Returns the first material's validation error.
    pub fn build(materials: &[MaterialMaps]) -> Result<Self, MaterialError> {
        let mut base = Vec::with_capacity(materials.len());
        let mut surface = Vec::with_capacity(materials.len());
        let mut height = Vec::with_capacity(materials.len());
        for m in materials {
            m.validate()?;
            let (b, s, h) = layer_mips(m);
            base.push(b);
            surface.push(s);
            height.push(h);
        }
        Ok(Self {
            base,
            surface,
            height,
            depth: materials.iter().map(|m| m.depth).collect(),
        })
    }
}

/// A texel in linear terms, for filtering.
#[derive(Clone, Copy, Debug, Default)]
struct Texel {
    albedo: [f64; 3],
    ao: f64,
    /// The mean normal: shorter than 1 where the texels it covers disagree.
    normal: [f64; 3],
    /// GGX alpha squared (roughness to the fourth).
    alpha2: f64,
    metallic: f64,
    /// Height, 0 (deepest) to 1 (the surface).
    height: f64,
}

/// One layer's levels, largest first.
type Mips = Vec<Vec<u8>>;

fn layer_mips(m: &MaterialMaps) -> (Mips, Mips, Mips) {
    let mut level: Vec<Texel> = (0..MATERIAL_SIZE * MATERIAL_SIZE)
        .map(|i| {
            let (x, y) = (i % MATERIAL_SIZE, i / MATERIAL_SIZE);
            let j = idx(y % m.size) * idx(m.size) + idx(x % m.size);
            let n = m.normal[j].map(|c| (f64::from(c) - 127.5) / 127.5);
            let len = libm::sqrt(n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).max(1e-6);
            let r = unit(m.roughness[j]);
            Texel {
                albedo: m.albedo[j].map(crate::texture::srgb_to_linear),
                ao: unit(m.ao[j]),
                normal: n.map(|c| c / len),
                alpha2: r * r * r * r,
                metallic: unit(m.metallic[j]),
                height: unit(m.height[j]),
            }
        })
        .collect();
    let mut base = Vec::new();
    let mut surface = Vec::new();
    let mut height = Vec::new();
    let mut size = MATERIAL_SIZE;
    for mip in 0..MATERIAL_MIPS {
        if mip > 0 {
            level = downsample(&level, size);
            size /= 2;
        }
        base.push(level.iter().flat_map(encode_base).collect());
        surface.push(level.iter().flat_map(encode_surface).collect());
        height.push(level.iter().map(|t| byte(t.height)).collect());
    }
    (base, surface, height)
}

/// Halves a level with a 2x2 box filter.
fn downsample(src: &[Texel], size: u32) -> Vec<Texel> {
    let half = size / 2;
    let mut out = Vec::with_capacity(idx(half) * idx(half));
    for y in 0..half {
        for x in 0..half {
            let mut t = Texel::default();
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let p = src[idx(2 * y + dy) * idx(size) + idx(2 * x + dx)];
                for c in 0..3 {
                    t.albedo[c] += p.albedo[c] / 4.0;
                    t.normal[c] += p.normal[c] / 4.0;
                }
                t.ao += p.ao / 4.0;
                t.alpha2 += p.alpha2 / 4.0;
                t.metallic += p.metallic / 4.0;
                t.height += p.height / 4.0;
            }
            out.push(t);
        }
    }
    out
}

/// GGX alpha squared widened by how much the mean normal's length `len`
/// says the normals below it spread: a von Mises-Fisher lobe of
/// concentration `kappa` adds about `2 / kappa` (Han et al. 2007).
pub fn widened_alpha2(alpha2: f64, len: f64) -> f64 {
    let len = len.clamp(0.0, 1.0);
    if len >= 0.9999 {
        return alpha2;
    }
    let kappa = (3.0 * len - len * len * len) / (1.0 - len * len);
    (alpha2 + 2.0 / kappa.max(1e-6)).min(1.0)
}

fn encode_base(t: &Texel) -> [u8; 4] {
    let [r, g, b] = t.albedo.map(linear_to_srgb);
    [r, g, b, byte(t.ao)]
}

fn encode_surface(t: &Texel) -> [u8; 4] {
    let n = t.normal;
    let len = libm::sqrt(n[0] * n[0] + n[1] * n[1] + n[2] * n[2]);
    let alpha2 = widened_alpha2(t.alpha2, len);
    let (x, y) = if len > 1e-6 {
        (n[0] / len, n[1] / len)
    } else {
        (0.0, 0.0)
    };
    let roughness = libm::sqrt(libm::sqrt(alpha2));
    [
        byte(x * 0.5 + 0.5),
        byte(y * 0.5 + 0.5),
        byte(roughness),
        byte(t.metallic),
    ]
}

/// Linear light to an sRGB byte.
pub fn linear_to_srgb(c: f64) -> u8 {
    let c = c.clamp(0.0, 1.0);
    let s = if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * libm::pow(c, 1.0 / 2.4) - 0.055
    };
    byte(s)
}

fn unit(c: u8) -> f64 {
    f64::from(c) / 255.0
}

fn byte(v: f64) -> u8 {
    // Clamped to 0..=255 first, so the cast can't wrap.
    libm::round(v.clamp(0.0, 1.0) * 255.0) as u8
}

fn idx(n: u32) -> usize {
    usize::try_from(n).expect("u32 fits in usize")
}

#[cfg(all(test, feature = "pipeline"))]
mod tests {
    use super::*;

    fn checker(name: &str) -> MaterialMaps {
        let size = 4;
        let n = 16;
        let tilt = |i: usize| {
            if (i % 4 + i / 4).is_multiple_of(2) {
                [200, 128, 200]
            } else {
                [56, 128, 200]
            }
        };
        MaterialMaps {
            name: name.into(),
            size,
            albedo: (0..n)
                .map(|i| {
                    if i % 2 == 0 {
                        [255, 255, 255]
                    } else {
                        [0, 0, 0]
                    }
                })
                .collect(),
            normal: (0..n).map(tilt).collect(),
            roughness: vec![64; n],
            metallic: vec![0; n],
            ao: vec![255; n],
            height: (0..n).map(|i| if i % 4 < 2 { 255 } else { 0 }).collect(),
            depth: 0.03,
        }
    }

    #[test]
    fn mips_average_in_linear_light_without_a_palette() {
        let array = MaterialArray::build(&[checker("c")]).expect("valid");
        assert_eq!(array.base[0].len(), MATERIAL_MIPS as usize);
        for (mip, level) in array.base[0].iter().enumerate() {
            assert_eq!(level.len(), (MATERIAL_SIZE as usize >> mip).pow(2) * 4);
        }
        // Black and white average to linear 0.5: sRGB 188, a colour neither texel has.
        let one = &array.base[0][1];
        assert_eq!(one[..4], [188, 188, 188, 255]);
        let last = &array.base[0][9];
        assert_eq!(last[..4], [188, 188, 188, 255]);
    }

    #[test]
    fn height_mips_average_and_depth_is_kept() {
        let array = MaterialArray::build(&[checker("c"), MaterialMaps::flat("f", [9; 3], 9, 9)])
            .expect("valid");
        assert_eq!(array.depth, [0.03, 0.0]);
        let h = &array.height[0];
        assert_eq!(h.len(), MATERIAL_MIPS as usize);
        assert_eq!(h[0].len(), (MATERIAL_SIZE as usize).pow(2));
        // Columns 0 and 1 are the surface, 2 and 3 the deepest.
        assert_eq!(h[0][..5], [255, 255, 0, 0, 255]);
        assert_eq!(h[1][..2], [255, 0]);
        assert_eq!(h[2][0], 128);
        assert_eq!(h[9], [128]);
        // A material without a height map is all surface.
        assert!(array.height[1][0].iter().all(|&b| b == 255));
        // with_height takes an 8-bit greyscale PNG of the same size.
        let png = encode_grey(4, &[7; 16]);
        let m = checker("c").with_height(&png, 0.05).expect("valid");
        assert_eq!((m.height[3], m.depth), (7, 0.05));
        for (png, depth, want) in [
            (encode_grey(2, &[7; 4]), 0.05, "2x2: the base map is 4x4"),
            (png.clone(), 0.0, "must be above 0"),
            (png.clone(), 0.2, "at most 0.1"),
            (b"no".to_vec(), 0.05, "not a PNG"),
        ] {
            let err = checker("c").with_height(&png, depth).expect_err(want);
            assert!(err.contains(want), "{err:?} lacks {want:?}");
        }
    }

    #[test]
    fn disagreeing_normals_widen_roughness() {
        let array = MaterialArray::build(&[checker("c")]).expect("valid");
        let rough = |mip: usize| array.surface[0][mip][2];
        // Mip 0 keeps the authored roughness; the 2x2 average of tilted
        // normals points straight out, and is rougher.
        assert_eq!(rough(0), 64);
        assert!(rough(1) > 100, "{}", rough(1));
        assert_eq!(array.surface[0][1][..2], [128, 128]);
        // Agreeing normals don't widen it.
        assert_eq!(widened_alpha2(0.25, 1.0), 0.25);
        assert!(widened_alpha2(0.25, 0.9) > 0.25);
    }

    #[test]
    fn tiles_fill_the_layer() {
        let array = MaterialArray::build(&[checker("c")]).expect("valid");
        let level = &array.base[0][0];
        let at = |x: usize, y: usize| level[(y * MATERIAL_SIZE as usize + x) * 4];
        for (x, y) in [(0, 0), (4, 0), (8, 12), (1, 0), (5, 4)] {
            assert_eq!(at(x, y), if x % 2 == 0 { 255 } else { 0 }, "{x},{y}");
        }
    }

    #[test]
    fn bad_sizes_are_rejected() {
        let mut m = checker("c");
        m.size = 3;
        assert!(matches!(
            MaterialArray::build(&[m]),
            Err(MaterialError::Size(..))
        ));
        let mut m = checker("c");
        m.ao.pop();
        assert!(matches!(
            MaterialArray::build(&[m]),
            Err(MaterialError::Texels { map: "ao", .. })
        ));
    }

    #[test]
    fn srgb_round_trips() {
        for c in [0u8, 1, 10, 100, 188, 254, 255] {
            assert_eq!(linear_to_srgb(crate::texture::srgb_to_linear(c)), c);
        }
    }
}
