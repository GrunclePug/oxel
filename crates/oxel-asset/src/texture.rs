//! Text textures and the texture array the renderer uploads (SPEC 7.6, 9.2).
//!
//! Every texture is stored in a 32x32 array layer, tiled to fill it: an 8x16
//! texture repeats 4 times across and twice down. Because texture
//! coordinates repeat anyway, sampling the layer at `uv / 32` shows exactly
//! the texture, and layer mip `k` is the texture's own mip `k`. Mips are
//! box-filtered in linear light, like the material maps' (`pbr.rs`).

use crate::pbr::linear_to_srgb;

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
            level = downsample(&level, size);
            size /= 2;
        }
        out.push(level.iter().flatten().copied().collect());
    }
    out
}

/// Halves a level: a 2x2 box filter of the opaque children, in linear light.
fn downsample(src: &[[u8; 4]], size: u32) -> Vec<[u8; 4]> {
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
            let [r, g, b] = sum.map(|s| linear_to_srgb(s / n));
            out.push([r, g, b, 255]);
        }
    }
    out
}

/// A texture's mean opaque colour in linear light (white if it has none).
pub fn mean_linear(tex: &TextureData) -> [f32; 3] {
    let mut sum = [0.0f64; 3];
    let mut n = 0u32;
    for p in tex.pixels.iter().filter(|p| p[3] != 0) {
        n += 1;
        for c in 0..3 {
            sum[c] += srgb_to_linear(p[c]);
        }
    }
    if n == 0 {
        return [1.0; 3];
    }
    // Narrowing to the vertex colour's precision.
    sum.map(|s| (s / f64::from(n)) as f32)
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
    fn mips_average_in_linear_light() {
        let a = [255, 0, 0, 255];
        let b = [0, 0, 255, 255];
        let arr = TextureArray::build(&[checker(16, 16, a, b)]).expect("valid");
        let levels = &arr.levels[0];
        assert_eq!(levels.len(), 6);
        for (mip, bytes) in levels.iter().enumerate() {
            let edge = 32 >> mip;
            assert_eq!(bytes.len(), edge * edge * 4, "mip {mip}");
        }
        // Level 0 is the texture tiled: texel (x, y) of the layer is texel (x % 16, y % 16).
        assert_eq!(px(&levels[0], 32, 0, 0), a);
        assert_eq!(px(&levels[0], 32, 1, 0), b);
        assert_eq!(px(&levels[0], 32, 16, 0), a);
        assert_eq!(px(&levels[0], 32, 17, 1), a);
        // Half red and half blue in linear light: 0.5 each, sRGB 188. No
        // palette snapping: the mix is a colour the texture doesn't have.
        for (mip, level) in levels.iter().enumerate().skip(1) {
            assert_eq!(px(level, 32 >> mip, 0, 0), [188, 0, 188, 255], "mip {mip}");
        }
    }

    #[test]
    fn mips_keep_the_cutout_rule() {
        let clear = [0, 0, 0, 0];
        let solid = [90, 90, 90, 255];
        // Three of four children transparent: the parent is transparent.
        let mut t = checker(8, 8, clear, clear);
        t.pixels[0] = solid;
        let arr = TextureArray::build(&[t]).expect("valid");
        assert_eq!(px(&arr.levels[0][1], 16, 0, 0), clear);
        // Two of four opaque: the parent is their colour.
        let arr = TextureArray::build(&[checker(8, 8, solid, clear)]).expect("valid");
        assert_eq!(px(&arr.levels[0][1], 16, 0, 0), solid);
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
    fn mean_colour_skips_transparent_texels() {
        let t = checker(8, 8, [255, 255, 255, 255], [0, 0, 0, 0]);
        assert_eq!(mean_linear(&t), [1.0; 3]);
        let t = checker(8, 8, [255, 255, 255, 255], [0, 0, 0, 255]);
        assert_eq!(mean_linear(&t), [0.5; 3]);
    }
}
