//! Palette textures and the texture array the renderer uploads (SPEC 7.6, 9.2).
//!
//! Every texture is stored in a 32x32 array layer, tiled to fill it: an 8x16
//! texture repeats 4 times across and twice down. Because texture
//! coordinates repeat anyway, sampling the layer at `uv / 32` shows exactly
//! the texture, and layer mip `k` is the texture's own mip `k`. Mips are
//! box-filtered in linear light and then snapped back to the texture's own
//! colours, so distant surfaces become flat palette colours instead of noise.

/// Edge length of an array layer.
pub const LAYER_SIZE: u32 = 32;
/// Mip levels per layer: 32, 16, 8, 4, 2, 1.
pub const MIP_LEVELS: u32 = 6;

/// A texture as authored: a grid of sRGB colours.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextureData {
    /// Width: 8, 16 or 32.
    pub width: u32,
    /// Height: 8, 16 or 32.
    pub height: u32,
    /// `width * height` sRGB colours, rows top to bottom; alpha 0 or 255.
    pub pixels: Vec<[u8; 4]>,
}

/// Errors from building textures.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum TextureError {
    /// A side isn't 8, 16 or 32.
    #[error("texture size {0}x{1}: each side must be 8, 16 or 32")]
    Size(u32, u32),
    /// The pixel count doesn't match the size.
    #[error("texture has {got} pixels, want {want}")]
    Pixels {
        /// Pixels given.
        got: usize,
        /// `width * height`.
        want: usize,
    },
}

impl TextureData {
    /// Checks the size and pixel count.
    ///
    /// # Errors
    ///
    /// Returns [`TextureError`] for a side other than 8, 16 or 32, or a wrong pixel count.
    pub fn validate(&self) -> Result<(), TextureError> {
        let ok = |n: u32| [8, 16, 32].contains(&n);
        if !ok(self.width) || !ok(self.height) {
            return Err(TextureError::Size(self.width, self.height));
        }
        let want = idx(self.width) * idx(self.height);
        if self.pixels.len() != want {
            return Err(TextureError::Pixels {
                got: self.pixels.len(),
                want,
            });
        }
        Ok(())
    }
}

/// All textures as one array: per layer, per mip level, RGBA8 sRGB bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextureArray {
    /// `levels[layer][mip]`: `(32 >> mip)^2 * 4` bytes.
    pub levels: Vec<Vec<Vec<u8>>>,
}

impl TextureArray {
    /// Builds the array, one layer per texture, in order.
    ///
    /// # Errors
    ///
    /// Returns the first texture's validation error.
    pub fn build(textures: &[TextureData]) -> Result<Self, TextureError> {
        let mut levels = Vec::with_capacity(textures.len());
        for tex in textures {
            tex.validate()?;
            levels.push(layer_mips(tex));
        }
        Ok(Self { levels })
    }
}

fn idx(n: u32) -> usize {
    usize::try_from(n).expect("u32 fits in usize")
}

fn layer_mips(tex: &TextureData) -> Vec<Vec<u8>> {
    let palette = distinct(&tex.pixels);
    let mut level: Vec<[u8; 4]> = (0..LAYER_SIZE * LAYER_SIZE)
        .map(|i| {
            let (x, y) = (i % LAYER_SIZE, i / LAYER_SIZE);
            tex.pixels[idx(y % tex.height) * idx(tex.width) + idx(x % tex.width)]
        })
        .collect();
    let mut out = Vec::new();
    let mut size = LAYER_SIZE;
    for mip in 0..MIP_LEVELS {
        if mip > 0 {
            level = downsample(&level, size, &palette);
            size /= 2;
        }
        out.push(level.iter().flatten().copied().collect());
    }
    out
}

/// Halves a level: 2x2 box filter in linear light, then the nearest texture colour.
fn downsample(src: &[[u8; 4]], size: u32, palette: &[[u8; 4]]) -> Vec<[u8; 4]> {
    let half = size / 2;
    let mut out = Vec::with_capacity(idx(half) * idx(half));
    for y in 0..half {
        for x in 0..half {
            let mut sum = [0.0f64; 3];
            let mut opaque = 0;
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let p = src[idx(2 * y + dy) * idx(size) + idx(2 * x + dx)];
                if p[3] == 0 {
                    continue;
                }
                opaque += 1;
                for c in 0..3 {
                    sum[c] += srgb_to_linear(p[c]);
                }
            }
            // A texel is opaque when most of its four children are.
            if opaque < 2 {
                out.push([0, 0, 0, 0]);
                continue;
            }
            let n = f64::from(opaque);
            let avg = [sum[0] / n, sum[1] / n, sum[2] / n];
            out.push(nearest(avg, palette));
        }
    }
    out
}

fn distinct(pixels: &[[u8; 4]]) -> Vec<[u8; 4]> {
    let mut colors: Vec<[u8; 4]> = pixels.iter().copied().filter(|p| p[3] != 0).collect();
    colors.sort_unstable();
    colors.dedup();
    colors
}

fn nearest(linear: [f64; 3], palette: &[[u8; 4]]) -> [u8; 4] {
    let target = oklab(linear);
    let mut best = palette.first().copied().unwrap_or([0, 0, 0, 255]);
    let mut best_d = f64::INFINITY;
    for &p in palette {
        let lab = oklab([
            srgb_to_linear(p[0]),
            srgb_to_linear(p[1]),
            srgb_to_linear(p[2]),
        ]);
        let d = (0..3)
            .map(|i| (lab[i] - target[i]) * (lab[i] - target[i]))
            .sum::<f64>();
        // Ties go to the earlier (sorted) colour, so results never depend on float noise order.
        if d < best_d {
            best_d = d;
            best = p;
        }
    }
    best
}

/// Edge length of a palette LUT: 32 steps of each sRGB channel.
pub const LUT_SIZE: u32 = 32;

/// How much more a difference in hue and saturation counts than one in
/// lightness when mapping to the palette: lit colours stay in their colour
/// family and move along it in lightness, instead of jumping to whatever
/// other family happens to be closest.
pub const CHROMA_WEIGHT: f64 = 2.0;

/// The 5-bit LUT cell an 8-bit sRGB channel value falls in.
pub fn lut_cell(channel: u8) -> usize {
    usize::from(channel >> 3)
}

/// A palette lookup table: for each of `32^3` sRGB colour cells (red fastest,
/// then green, then blue; a cell holds the 8 values sharing their top five
/// bits), the palette colour nearest the cell's centre in OKLab, with
/// [`CHROMA_WEIGHT`] on hue and saturation, as RGBA8 sRGB bytes. Empty
/// palettes map every cell to black. Ramps are not used yet.
pub fn palette_lut(colors: &[[u8; 4]]) -> Vec<u8> {
    let labs: Vec<[f64; 3]> = colors
        .iter()
        .map(|c| {
            oklab([
                srgb_to_linear(c[0]),
                srgb_to_linear(c[1]),
                srgb_to_linear(c[2]),
            ])
        })
        .collect();
    let n = idx(LUT_SIZE);
    let center = |i: usize| {
        // Cell i holds sRGB bytes 8i to 8i + 7; its centre, in linear light.
        let srgb = (f64::from(u32::try_from(i).expect("under 32")) * 8.0 + 3.5) / 255.0;
        if srgb <= 0.04045 {
            srgb / 12.92
        } else {
            libm::pow((srgb + 0.055) / 1.055, 2.4)
        }
    };
    let mut out = Vec::with_capacity(n * n * n * 4);
    for b in 0..n {
        for g in 0..n {
            for r in 0..n {
                let target = oklab([center(r), center(g), center(b)]);
                let mut best = [0, 0, 0, 255];
                let mut best_d = f64::INFINITY;
                for (c, lab) in colors.iter().zip(&labs) {
                    let sq = |k: usize| (lab[k] - target[k]) * (lab[k] - target[k]);
                    let d = sq(0) + CHROMA_WEIGHT * (sq(1) + sq(2));
                    // The first of equally near colours wins, in authored order.
                    if d < best_d {
                        best_d = d;
                        best = *c;
                    }
                }
                out.extend_from_slice(&best);
            }
        }
    }
    out
}

/// sRGB byte to linear light.
pub fn srgb_to_linear(c: u8) -> f64 {
    let c = f64::from(c) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        libm::pow((c + 0.055) / 1.055, 2.4)
    }
}

/// Linear sRGB to OKLab (Ottosson 2020).
pub fn oklab(c: [f64; 3]) -> [f64; 3] {
    let l = 0.412_221_470_8 * c[0] + 0.536_332_536_3 * c[1] + 0.051_445_992_9 * c[2];
    let m = 0.211_903_498_2 * c[0] + 0.680_699_545_1 * c[1] + 0.107_396_956_6 * c[2];
    let s = 0.088_302_461_9 * c[0] + 0.281_718_837_6 * c[1] + 0.629_978_700_5 * c[2];
    let (l, m, s) = (libm::cbrt(l), libm::cbrt(m), libm::cbrt(s));
    [
        0.210_454_255_3 * l + 0.793_617_785_0 * m - 0.004_072_046_8 * s,
        1.977_998_495_1 * l - 2.428_592_205_0 * m + 0.450_593_709_9 * s,
        0.025_904_037_1 * l + 0.782_771_766_2 * m - 0.808_675_766_0 * s,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn checker(width: u32, height: u32, a: [u8; 4], b: [u8; 4]) -> TextureData {
        let pixels = (0..width * height)
            .map(|i| {
                if (i % width + i / width).is_multiple_of(2) {
                    a
                } else {
                    b
                }
            })
            .collect();
        TextureData {
            width,
            height,
            pixels,
        }
    }

    fn px(level: &[u8], edge: usize, x: usize, y: usize) -> [u8; 4] {
        let i = (y * edge + x) * 4;
        [level[i], level[i + 1], level[i + 2], level[i + 3]]
    }

    #[test]
    fn mips_keep_the_texture_palette() {
        let a = [200, 40, 40, 255];
        let b = [40, 40, 200, 255];
        let arr = TextureArray::build(&[checker(16, 16, a, b)]).expect("valid");
        let levels = &arr.levels[0];
        assert_eq!(levels.len(), 6);
        for (mip, bytes) in levels.iter().enumerate() {
            let edge = 32 >> mip;
            assert_eq!(bytes.len(), edge * edge * 4, "mip {mip}");
            for p in bytes.as_chunks::<4>().0 {
                assert!(*p == a || *p == b, "mip {mip} has off-palette {p:?}");
            }
        }
        // Level 0 is the texture tiled: texel (x, y) of the layer is texel (x % 16, y % 16).
        assert_eq!(px(&levels[0], 32, 0, 0), a);
        assert_eq!(px(&levels[0], 32, 1, 0), b);
        assert_eq!(px(&levels[0], 32, 16, 0), a);
        assert_eq!(px(&levels[0], 32, 17, 1), a);
    }

    #[test]
    fn non_square_textures_tile_the_layer() {
        let mut t = checker(8, 16, [1, 1, 1, 255], [2, 2, 2, 255]);
        t.pixels[0] = [9, 9, 9, 255];
        let arr = TextureArray::build(&[t]).expect("valid");
        let l0 = &arr.levels[0][0];
        for (x, y) in [(0, 0), (8, 0), (16, 16), (24, 16)] {
            assert_eq!(px(l0, 32, x, y), [9, 9, 9, 255], "({x}, {y})");
        }
        assert_ne!(px(l0, 32, 4, 0), [9, 9, 9, 255]);
    }

    #[test]
    fn mips_are_deterministic_and_validated() {
        let t = checker(8, 8, [10, 20, 30, 255], [250, 240, 230, 255]);
        assert_eq!(
            TextureArray::build(std::slice::from_ref(&t)),
            TextureArray::build(&[t])
        );
        let bad = TextureData {
            width: 12,
            height: 8,
            pixels: vec![[0; 4]; 96],
        };
        assert_eq!(TextureArray::build(&[bad]), Err(TextureError::Size(12, 8)));
        let short = TextureData {
            width: 8,
            height: 8,
            pixels: vec![[0; 4]; 63],
        };
        assert!(matches!(
            TextureArray::build(&[short]),
            Err(TextureError::Pixels { got: 63, want: 64 })
        ));
    }

    #[test]
    fn luts_map_palette_colours_to_themselves() {
        let palette = [
            [13, 11, 16, 255],
            [117, 112, 128, 255],
            [240, 138, 44, 255],
            [255, 210, 122, 255],
        ];
        let lut = palette_lut(&palette);
        assert_eq!(lut.len(), 32 * 32 * 32 * 4);
        let cell = lut_cell;
        for p in palette {
            let i = ((cell(p[2]) * 32 + cell(p[1])) * 32 + cell(p[0])) * 4;
            assert_eq!(&lut[i..i + 4], &p, "{p:?}");
        }
        // Every cell holds a palette colour.
        assert!(lut.as_chunks::<4>().0.iter().all(|c| palette.contains(c)));
        assert_eq!(palette_lut(&palette), lut, "deterministic");
    }

    #[test]
    fn oklab_of_white_and_black() {
        let w = oklab([1.0, 1.0, 1.0]);
        assert!((w[0] - 1.0).abs() < 1e-3 && w[1].abs() < 1e-3 && w[2].abs() < 1e-3);
        let k = oklab([0.0, 0.0, 0.0]);
        assert!(k.iter().all(|v| v.abs() < 1e-9));
    }
}
