//! Bitmap fonts: the text font format's atlas compiler, and text layout.
//!
//! The `pipeline` feature packs glyphs from text rows into one RGBA8 atlas
//! with white ink and coverage in the alpha channel. A
//! built-in 8x16 font covers printable ASCII, so text works with no asset.

use std::collections::BTreeMap;

use crate::format::Font as FontDef;

/// Most glyphs one font may have.
pub const MAX_GLYPHS: usize = 256;
/// Largest glyph width in pixels.
pub const MAX_GLYPH_W: u32 = 32;
/// Largest glyph height, line height and `y_offset` in pixels.
pub const MAX_GLYPH_H: u32 = 64;

/// An error from building a font.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum FontError {
    /// The line height is 0 or above [`MAX_GLYPH_H`].
    #[error("line_height must be 1 to {MAX_GLYPH_H}")]
    LineHeight,
    /// No glyphs, or more than [`MAX_GLYPHS`].
    #[error("a font needs 1 to {MAX_GLYPHS} glyphs, found {0}")]
    GlyphCount(usize),
    /// A glyph's rows are empty, ragged or too large.
    #[error(
        "glyph {0:?}: rows must be equal length, 1 to {MAX_GLYPH_W} wide and 1 to {MAX_GLYPH_H} high"
    )]
    GlyphSize(char),
    /// A glyph's rows use a character other than `#` and `.`.
    #[error("glyph {0:?}: rows may hold only '#' (ink) and '.' (empty), found {1:?}")]
    GlyphPixel(char, char),
    /// A glyph's `y_offset` is above [`MAX_GLYPH_H`].
    #[error("glyph {0:?}: y_offset must be at most {MAX_GLYPH_H}")]
    GlyphOffset(char),
    /// A glyph's advance is 0 or above twice [`MAX_GLYPH_W`].
    #[error("glyph {0:?}: advance must be 1 to 64")]
    GlyphAdvance(char),
    /// A control character, which never draws.
    #[error("glyph {0:?}: a control character can't be a glyph")]
    Control(char),
    /// Two glyphs for one character.
    #[error("glyph {0:?} is defined twice")]
    Duplicate(char),
    /// The fallback character has no glyph.
    #[error("fallback {0:?} has no glyph")]
    Fallback(char),
    /// The atlas PNG file named by `atlas` is missing.
    #[error("atlas PNG {0:?} doesn't exist")]
    AtlasMissing(String),
    /// The atlas PNG failed to decode or has invalid dimensions.
    #[error("atlas PNG {0:?}: {1}")]
    AtlasPng(String, String),
    /// A glyph's rectangle lies outside the atlas PNG or overlaps the reserved white block.
    #[error("glyph {0:?}: rect {1:?} is invalid for {2}x{3} atlas")]
    AtlasRect(char, [u32; 4], u32, u32),
    /// A font mixed text-row `glyphs` and PNG `atlas_glyphs`.
    #[error("font cannot mix text `glyphs` with PNG `atlas_glyphs`")]
    MixedGlyphs,
}

impl FontError {
    /// The character the error is about, to locate it in the file.
    pub fn glyph(&self) -> Option<char> {
        match *self {
            Self::GlyphSize(c)
            | Self::GlyphPixel(c, _)
            | Self::GlyphOffset(c)
            | Self::GlyphAdvance(c)
            | Self::Control(c)
            | Self::Duplicate(c)
            | Self::Fallback(c)
            | Self::AtlasRect(c, _, _, _) => Some(c),
            Self::LineHeight
            | Self::GlyphCount(_)
            | Self::AtlasMissing(_)
            | Self::AtlasPng(_, _)
            | Self::MixedGlyphs => None,
        }
    }
}

/// One glyph's coverage, ready to pack into an atlas.
#[derive(Clone, Debug, PartialEq)]
pub struct GlyphBitmap {
    /// The character it draws.
    pub ch: char,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Coverage, one byte per pixel, row by row.
    pub alpha: Vec<u8>,
    /// Pixels from the top of the line to the first row.
    pub y_offset: u32,
    /// Pen advance in pixels.
    pub advance: u32,
}

/// A single glyph's placement in the atlas and layout metrics.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glyph {
    /// Character codepoint.
    pub ch: char,
    /// Pixel rectangle `[x, y, width, height]` in the atlas texture.
    pub rect: [u32; 4],
    /// Normalized UV coordinates `[u0, v0, u1, v1]` in `0.0..=1.0`.
    pub uv: [f32; 4],
    /// Bearing / baseline offset `[x_offset, y_offset]` in pixels.
    pub offset: [f32; 2],
    /// Horizontal pen advance in pixels.
    pub advance: f32,
}

/// A built font atlas ready for GPU upload and layout.
#[derive(Clone, Debug, PartialEq)]
pub struct FontData {
    /// Name of the font.
    pub name: String,
    /// Nominal font size in pixels.
    pub size: f32,
    /// Line height / spacing in pixels.
    pub line_height: f32,
    /// Ascent above baseline in pixels.
    pub ascent: f32,
    /// Descent below baseline in pixels.
    pub descent: f32,
    /// Available glyphs by character.
    pub glyphs: BTreeMap<char, Glyph>,
    /// Atlas width in pixels.
    pub width: u32,
    /// Atlas height in pixels.
    pub height: u32,
    /// Atlas texture data in RGBA8 format.
    pub data: Vec<u8>,
    /// The character drawn in place of ones the font lacks.
    pub fallback: Option<char>,
    /// True when authored at native display pixels (proportional UI text)
    /// rather than pixel-art bitmap glyphs that multiply by integer UI scale.
    pub native_px: bool,
}

/// A glyph positioned in screen/layout coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PositionedGlyph {
    /// Character.
    pub ch: char,
    /// Screen rectangle `[x, y, width, height]`.
    pub rect: [f32; 4],
    /// Texture UV coordinates `[u0, v0, u1, v1]`.
    pub uv: [f32; 4],
}

/// Result of laying out a string.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextLayout {
    /// Positioned glyphs to draw.
    pub glyphs: Vec<PositionedGlyph>,
    /// Total width of laid-out text in pixels.
    pub width: f32,
    /// Total height of laid-out text in pixels.
    pub height: f32,
}

impl FontData {
    /// Returns the white pixel UV coordinates in this atlas for solid drawing.
    pub fn white_uv(&self) -> [f32; 4] {
        // Pixel (2, 2) in block 0 is guaranteed solid white.
        let u0 = 1.0 / self.width as f32;
        let v0 = 1.0 / self.height as f32;
        let u1 = 3.0 / self.width as f32;
        let v1 = 3.0 / self.height as f32;
        [u0, v0, u1, v1]
    }

    /// Lays out `text` with an integer UI scale and optional max width for word-wrapping.
    pub fn layout(&self, text: &str, scale: f32, max_width: Option<f32>) -> TextLayout {
        let mut glyphs = Vec::new();
        let mut max_x: f32 = 0.0;
        let mut cursor_x: f32 = 0.0;
        let mut cursor_y: f32 = 0.0;
        let line_height = self.line_height * scale;

        let space_advance = self
            .glyphs
            .get(&' ')
            .map_or((self.size * 0.5).round() * scale, |g| g.advance * scale);

        for line in text.split('\n') {
            if let Some(max_w) = max_width {
                let words: Vec<&str> = line.split(' ').collect();
                let mut first_word = true;
                for word in words {
                    let word_w: f32 = word
                        .chars()
                        .map(|c| self.glyph(c).map_or(0.0, |g| g.advance * scale))
                        .sum();

                    if !first_word
                        && cursor_x + space_w(space_advance) + word_w > max_w
                        && cursor_x > 0.0
                    {
                        cursor_x = 0.0;
                        cursor_y += line_height;
                    } else if !first_word {
                        cursor_x += space_advance;
                    }

                    for c in word.chars() {
                        if let Some(g) = self.glyph(c) {
                            if g.rect[2] > 0 && g.rect[3] > 0 {
                                let gx = cursor_x + g.offset[0] * scale;
                                let gy = cursor_y + g.offset[1] * scale;
                                let gw = (g.rect[2] as f32) * scale;
                                let gh = (g.rect[3] as f32) * scale;
                                glyphs.push(PositionedGlyph {
                                    ch: c,
                                    rect: [gx, gy, gw, gh],
                                    uv: g.uv,
                                });
                            }
                            cursor_x += g.advance * scale;
                        }
                    }
                    if cursor_x > max_x {
                        max_x = cursor_x;
                    }
                    first_word = false;
                }
            } else {
                for c in line.chars() {
                    if c == '\t' {
                        let tab_w = space_advance * 4.0;
                        cursor_x = ((cursor_x / tab_w).floor() + 1.0) * tab_w;
                        continue;
                    }
                    if let Some(g) = self.glyph(c) {
                        if g.rect[2] > 0 && g.rect[3] > 0 {
                            let gx = cursor_x + g.offset[0] * scale;
                            let gy = cursor_y + g.offset[1] * scale;
                            let gw = (g.rect[2] as f32) * scale;
                            let gh = (g.rect[3] as f32) * scale;
                            glyphs.push(PositionedGlyph {
                                ch: c,
                                rect: [gx, gy, gw, gh],
                                uv: g.uv,
                            });
                        }
                        cursor_x += g.advance * scale;
                    }
                }
                if cursor_x > max_x {
                    max_x = cursor_x;
                }
            }
            cursor_x = 0.0;
            cursor_y += line_height;
        }

        let total_h = if text.is_empty() { 0.0 } else { cursor_y };

        TextLayout {
            glyphs,
            width: max_x,
            height: total_h,
        }
    }

    /// Measures the total width and height of `text` at `scale`.
    pub fn measure(&self, text: &str, scale: f32) -> [f32; 2] {
        let layout = self.layout(text, scale, None);
        [layout.width, layout.height]
    }

    /// Validates a text font and packs its glyphs into an atlas.
    ///
    /// # Errors
    /// The first rule the font breaks: line height, glyph count, a glyph's
    /// rows, offset or advance, a control or duplicate character, or a
    /// fallback with no glyph. A font with a PNG atlas needs
    /// `FontData::from_def_with`.
    pub fn from_def(name: &str, def: &FontDef) -> Result<Self, FontError> {
        if def.line_height == 0 || def.line_height > MAX_GLYPH_H {
            return Err(FontError::LineHeight);
        }
        if let Some(atlas) = &def.atlas {
            return Err(FontError::AtlasMissing(atlas.clone()));
        }
        Self::from_rows(name, def)
    }

    /// Validates either a text-row font or a PNG-backed atlas font.
    ///
    /// # Errors
    /// Returns [`FontError`] for any invalid metric, missing/invalid PNG,
    /// out-of-bounds glyph rectangle, duplicate/control character, or missing
    /// fallback glyph.
    #[cfg(feature = "pipeline")]
    pub fn from_def_with(
        name: &str,
        def: &FontDef,
        atlas_png: Option<&[u8]>,
    ) -> Result<Self, FontError> {
        if def.line_height == 0 || def.line_height > MAX_GLYPH_H {
            return Err(FontError::LineHeight);
        }
        if let Some(atlas_name) = &def.atlas {
            if !def.glyphs.is_empty() {
                return Err(FontError::MixedGlyphs);
            }
            if def.atlas_glyphs.is_empty() || def.atlas_glyphs.len() > MAX_GLYPHS {
                return Err(FontError::GlyphCount(def.atlas_glyphs.len()));
            }
            let bytes = atlas_png.ok_or_else(|| FontError::AtlasMissing(atlas_name.clone()))?;
            let (width, height, mut data) = crate::icon::decode_png_rgba(bytes)
                .map_err(|e| FontError::AtlasPng(atlas_name.clone(), e))?;
            if width < 4 || height < 4 || width > 4096 || height > 4096 {
                return Err(FontError::AtlasPng(
                    atlas_name.clone(),
                    format!("{width}x{height}: atlas must be 4 to 4096 px per side"),
                ));
            }
            // Guarantee solid white in (0..4, 0..4) for `white_uv()` solid quads.
            for y in 0..4u32 {
                for x in 0..4u32 {
                    let i = usize::try_from((y * width + x) * 4).expect("atlas index fits");
                    data[i..i + 4].copy_from_slice(&[255, 255, 255, 255]);
                }
            }
            let fw = width as f32;
            let fh = height as f32;
            let mut glyphs = BTreeMap::new();
            for g in &def.atlas_glyphs {
                if g.ch.is_control() {
                    return Err(FontError::Control(g.ch));
                }
                if glyphs.contains_key(&g.ch) {
                    return Err(FontError::Duplicate(g.ch));
                }
                let [gx, gy, gw, gh] = g.rect;
                if gx.checked_add(gw).is_none_or(|r| r > width)
                    || gy.checked_add(gh).is_none_or(|b| b > height)
                {
                    return Err(FontError::AtlasRect(g.ch, g.rect, width, height));
                }
                // Non-empty glyphs must not overlap the reserved (0..4, 0..4) white block.
                if gw > 0 && gh > 0 && gx < 4 && gy < 4 {
                    return Err(FontError::AtlasRect(g.ch, g.rect, width, height));
                }
                if !(g.advance.is_finite() && g.advance > 0.0 && g.advance <= 128.0) {
                    return Err(FontError::GlyphAdvance(g.ch));
                }
                if !g.offset[0].is_finite() || !g.offset[1].is_finite() {
                    return Err(FontError::GlyphOffset(g.ch));
                }
                glyphs.insert(
                    g.ch,
                    Glyph {
                        ch: g.ch,
                        rect: g.rect,
                        uv: [
                            gx as f32 / fw,
                            gy as f32 / fh,
                            (gx + gw) as f32 / fw,
                            (gy + gh) as f32 / fh,
                        ],
                        offset: g.offset,
                        advance: g.advance,
                    },
                );
            }
            if !glyphs.contains_key(&def.fallback) {
                return Err(FontError::Fallback(def.fallback));
            }
            let lh = def.line_height as f32;
            return Ok(Self {
                name: name.to_string(),
                size: def.size.unwrap_or(lh),
                line_height: lh,
                ascent: def.ascent.unwrap_or(lh),
                descent: def.descent.unwrap_or(0.0),
                glyphs,
                width,
                height,
                data,
                fallback: Some(def.fallback),
                native_px: def.native_px,
            });
        }
        Self::from_rows(name, def)
    }

    /// The part of [`Self::from_def`] that packs glyphs made of text rows.
    fn from_rows(name: &str, def: &FontDef) -> Result<Self, FontError> {
        if !def.atlas_glyphs.is_empty() {
            return Err(FontError::MixedGlyphs);
        }
        if def.glyphs.is_empty() || def.glyphs.len() > MAX_GLYPHS {
            return Err(FontError::GlyphCount(def.glyphs.len()));
        }
        let mut bitmaps: Vec<GlyphBitmap> = Vec::with_capacity(def.glyphs.len());
        for g in &def.glyphs {
            if g.ch.is_control() {
                return Err(FontError::Control(g.ch));
            }
            if bitmaps.iter().any(|b| b.ch == g.ch) {
                return Err(FontError::Duplicate(g.ch));
            }
            let rows: Vec<&str> = g
                .rows
                .lines()
                .map(str::trim)
                .filter(|r| !r.is_empty())
                .collect();
            let width = rows.first().map_or(0, |r| r.chars().count());
            let width = u32::try_from(width).unwrap_or(u32::MAX);
            let height = u32::try_from(rows.len()).unwrap_or(u32::MAX);
            if width == 0
                || width > MAX_GLYPH_W
                || height > MAX_GLYPH_H
                || rows
                    .iter()
                    .any(|r| u32::try_from(r.chars().count()) != Ok(width))
            {
                return Err(FontError::GlyphSize(g.ch));
            }
            let mut alpha = Vec::with_capacity(rows.len() * rows[0].len());
            for c in rows.iter().flat_map(|r| r.chars()) {
                alpha.push(match c {
                    '#' => 255,
                    '.' => 0,
                    other => return Err(FontError::GlyphPixel(g.ch, other)),
                });
            }
            if g.y_offset > MAX_GLYPH_H {
                return Err(FontError::GlyphOffset(g.ch));
            }
            let advance = g.advance.unwrap_or(width + 1);
            if advance == 0 || advance > 2 * MAX_GLYPH_W {
                return Err(FontError::GlyphAdvance(g.ch));
            }
            bitmaps.push(GlyphBitmap {
                ch: g.ch,
                width,
                height,
                alpha,
                y_offset: g.y_offset,
                advance,
            });
        }
        if !bitmaps.iter().any(|b| b.ch == def.fallback) {
            return Err(FontError::Fallback(def.fallback));
        }
        let mut font = compile_font_atlas(name, def.line_height, &bitmaps);
        font.fallback = Some(def.fallback);
        font.native_px = def.native_px;
        Ok(font)
    }

    /// The glyph for `c`, or the font's fallback glyph when it has none.
    pub fn glyph(&self, c: char) -> Option<&Glyph> {
        self.glyphs
            .get(&c)
            .or_else(|| self.fallback.and_then(|f| self.glyphs.get(&f)))
    }

    /// Builds the built-in crisp 8x16 bitmap font atlas.
    pub fn default_font() -> Self {
        const ATLAS_W: u32 = 128;
        const ATLAS_H: u32 = 128;
        let mut data = vec![0u8; (ATLAS_W * ATLAS_H * 4) as usize];

        // Block 0 (x=0..8, y=0..16): fill (0..8, 0..8) with pure white for solid quads
        for y in 0..8 {
            for x in 0..8 {
                let idx = ((y * ATLAS_W + x) * 4) as usize;
                data[idx..idx + 4].copy_from_slice(&[255, 255, 255, 255]);
            }
        }

        let mut glyphs = BTreeMap::new();

        for (i, &bitmap) in FONT_8X16.iter().enumerate() {
            let ch = char::from_u32(32 + i as u32).unwrap_or(' ');
            let block_idx = i + 1; // 1..=95
            let col = (block_idx % 16) as u32;
            let row = (block_idx / 16) as u32;
            let bx = col * 8;
            let by = row * 16;

            for (py, &row_bits) in bitmap.iter().enumerate() {
                for px in 0..8 {
                    let bit = (row_bits >> (7 - px)) & 1;
                    if bit == 1 {
                        let idx = (((by + py as u32) * ATLAS_W + (bx + px as u32)) * 4) as usize;
                        data[idx..idx + 4].copy_from_slice(&[255, 255, 255, 255]);
                    }
                }
            }

            let u0 = bx as f32 / ATLAS_W as f32;
            let v0 = by as f32 / ATLAS_H as f32;
            let u1 = (bx + 8) as f32 / ATLAS_W as f32;
            let v1 = (by + 16) as f32 / ATLAS_H as f32;

            glyphs.insert(
                ch,
                Glyph {
                    ch,
                    rect: [bx, by, 8, 16],
                    uv: [u0, v0, u1, v1],
                    offset: [0.0, 0.0],
                    advance: 8.0,
                },
            );
        }

        Self {
            name: "default_8x16".to_string(),
            size: 16.0,
            line_height: 18.0,
            ascent: 14.0,
            descent: 2.0,
            glyphs,
            width: ATLAS_W,
            height: ATLAS_H,
            data,
            fallback: Some('?'),
            native_px: false,
        }
    }
}

fn space_w(val: f32) -> f32 {
    val
}

/// Packs glyph bitmaps into a square power-of-two RGBA8 atlas: white ink with
/// the coverage in alpha, one grid cell per glyph, and cell 0 solid white for
/// filled quads ([`FontData::white_uv`]). The font has no fallback glyph.
///
/// # Panics
/// If the atlas would be wider than 32,768 pixels, which a validated font
/// (at most [`MAX_GLYPHS`] glyphs of at most [`MAX_GLYPH_W`] by [`MAX_GLYPH_H`]) never is.
pub fn compile_font_atlas(name: &str, line_height: u32, bitmaps: &[GlyphBitmap]) -> FontData {
    const COLS: u32 = 16;
    // Cells are at least 4x4, so cell 0 holds the white texels white_uv reads.
    let cell_w = bitmaps.iter().map(|g| g.width).max().unwrap_or(1).max(4);
    let cell_h = bitmaps.iter().map(|g| g.height).max().unwrap_or(1).max(4);
    let cells = u32::try_from(bitmaps.len() + 1).expect("glyph count fits in u32");
    let rows = cells.div_ceil(COLS);
    let side = (COLS * cell_w)
        .max(rows * cell_h)
        .next_power_of_two()
        .max(64);
    assert!(side <= 32_768, "font atlas {side} px is too large");
    let at = |x: u32, y: u32| usize::try_from((y * side + x) * 4).expect("atlas index fits");
    let mut data = vec![0u8; at(0, side)];
    for y in 0..cell_h {
        for x in 0..cell_w {
            data[at(x, y)..at(x, y) + 4].copy_from_slice(&[255; 4]);
        }
    }
    let size = |v: u32| f32::from(u16::try_from(v).expect("glyph sizes fit in u16"));
    let atlas = size(side);
    let mut glyphs = BTreeMap::new();
    for (cell, g) in (1u32..).zip(bitmaps) {
        let (bx, by) = ((cell % COLS) * cell_w, (cell / COLS) * cell_h);
        for py in 0..g.height {
            for px in 0..g.width {
                let i = usize::try_from(py * g.width + px).expect("glyph index fits");
                let a = g.alpha.get(i).copied().unwrap_or(0);
                if a > 0 {
                    let o = at(bx + px, by + py);
                    data[o..o + 4].copy_from_slice(&[255, 255, 255, a]);
                }
            }
        }
        glyphs.insert(
            g.ch,
            Glyph {
                ch: g.ch,
                rect: [bx, by, g.width, g.height],
                uv: [
                    size(bx) / atlas,
                    size(by) / atlas,
                    size(bx + g.width) / atlas,
                    size(by + g.height) / atlas,
                ],
                offset: [0.0, size(g.y_offset)],
                advance: size(g.advance),
            },
        );
    }
    let lh = size(line_height);
    FontData {
        name: name.to_string(),
        size: lh,
        line_height: lh,
        ascent: lh,
        descent: 0.0,
        glyphs,
        width: side,
        height: side,
        data,
        fallback: None,
        native_px: false,
    }
}

/// Clean 8x16 standard bitmap font for printable ASCII 32 (' ') through 126 ('~').
/// 95 glyphs, each 16 bytes.
static FONT_8X16: [[u8; 16]; 95] = [
    // 32: ' '
    [
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 33: '!'
    [
        0x00, 0x00, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x00, 0x00, 0x18, 0x18, 0x00, 0x00,
        0x00,
    ],
    // 34: '"'
    [
        0x00, 0x66, 0x66, 0x66, 0x24, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 35: '#'
    [
        0x00, 0x00, 0x24, 0x24, 0x7e, 0x24, 0x24, 0x7e, 0x24, 0x24, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 36: '$'
    [
        0x00, 0x18, 0x3c, 0x5a, 0x58, 0x38, 0x1c, 0x1a, 0x5a, 0x3c, 0x18, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 37: '%'
    [
        0x00, 0x00, 0x62, 0x64, 0x08, 0x10, 0x20, 0x26, 0x46, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 38: '&'
    [
        0x00, 0x00, 0x38, 0x44, 0x44, 0x38, 0x54, 0x4c, 0x44, 0x3a, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 39: '\''
    [
        0x00, 0x18, 0x18, 0x08, 0x10, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 40: '('
    [
        0x00, 0x00, 0x0c, 0x18, 0x30, 0x30, 0x30, 0x30, 0x18, 0x0c, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 41: ')'
    [
        0x00, 0x00, 0x30, 0x18, 0x0c, 0x0c, 0x0c, 0x0c, 0x18, 0x30, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 42: '*'
    [
        0x00, 0x00, 0x00, 0x10, 0x54, 0x38, 0x54, 0x10, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 43: '+'
    [
        0x00, 0x00, 0x00, 0x18, 0x18, 0x7e, 0x18, 0x18, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 44: ','
    [
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x18, 0x18, 0x08, 0x10, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 45: '-'
    [
        0x00, 0x00, 0x00, 0x00, 0x00, 0x7e, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 46: '.'
    [
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x18, 0x18, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 47: '/'
    [
        0x00, 0x00, 0x02, 0x06, 0x0c, 0x18, 0x30, 0x60, 0x40, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 48: '0'
    [
        0x00, 0x00, 0x3c, 0x66, 0x6e, 0x76, 0x66, 0x66, 0x66, 0x3c, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 49: '1'
    [
        0x00, 0x00, 0x18, 0x38, 0x18, 0x18, 0x18, 0x18, 0x18, 0x7e, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 50: '2'
    [
        0x00, 0x00, 0x3c, 0x66, 0x06, 0x0c, 0x18, 0x30, 0x60, 0x7e, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 51: '3'
    [
        0x00, 0x00, 0x3c, 0x66, 0x06, 0x1c, 0x06, 0x06, 0x66, 0x3c, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 52: '4'
    [
        0x00, 0x00, 0x0c, 0x1c, 0x34, 0x64, 0x7e, 0x04, 0x04, 0x0e, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 53: '5'
    [
        0x00, 0x00, 0x7e, 0x60, 0x7c, 0x06, 0x06, 0x06, 0x66, 0x3c, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 54: '6'
    [
        0x00, 0x00, 0x1c, 0x30, 0x60, 0x7c, 0x66, 0x66, 0x66, 0x3c, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 55: '7'
    [
        0x00, 0x00, 0x7e, 0x06, 0x0c, 0x18, 0x18, 0x30, 0x30, 0x30, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 56: '8'
    [
        0x00, 0x00, 0x3c, 0x66, 0x66, 0x3c, 0x66, 0x66, 0x66, 0x3c, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 57: '9'
    [
        0x00, 0x00, 0x3c, 0x66, 0x66, 0x66, 0x3e, 0x06, 0x0c, 0x38, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 58: ':'
    [
        0x00, 0x00, 0x00, 0x18, 0x18, 0x00, 0x00, 0x18, 0x18, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 59: ';'
    [
        0x00, 0x00, 0x00, 0x18, 0x18, 0x00, 0x00, 0x18, 0x18, 0x08, 0x10, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 60: '<'
    [
        0x00, 0x00, 0x0c, 0x18, 0x30, 0x60, 0x30, 0x18, 0x0c, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 61: '='
    [
        0x00, 0x00, 0x00, 0x7e, 0x00, 0x7e, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 62: '>'
    [
        0x00, 0x00, 0x30, 0x18, 0x0c, 0x06, 0x0c, 0x18, 0x30, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 63: '?'
    [
        0x00, 0x00, 0x3c, 0x66, 0x06, 0x0c, 0x18, 0x18, 0x00, 0x18, 0x18, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 64: '@'
    [
        0x00, 0x00, 0x3c, 0x42, 0x99, 0xa5, 0xa5, 0x9d, 0x40, 0x3c, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 65: 'A'
    [
        0x00, 0x00, 0x18, 0x3c, 0x66, 0x66, 0x7e, 0x66, 0x66, 0x66, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 66: 'B'
    [
        0x00, 0x00, 0x7c, 0x66, 0x66, 0x7c, 0x66, 0x66, 0x66, 0x7c, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 67: 'C'
    [
        0x00, 0x00, 0x3c, 0x66, 0x60, 0x60, 0x60, 0x60, 0x66, 0x3c, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 68: 'D'
    [
        0x00, 0x00, 0x78, 0x6c, 0x66, 0x66, 0x66, 0x66, 0x6c, 0x78, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 69: 'E'
    [
        0x00, 0x00, 0x7e, 0x60, 0x60, 0x78, 0x60, 0x60, 0x60, 0x7e, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 70: 'F'
    [
        0x00, 0x00, 0x7e, 0x60, 0x60, 0x78, 0x60, 0x60, 0x60, 0x60, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 71: 'G'
    [
        0x00, 0x00, 0x3c, 0x66, 0x60, 0x60, 0x6e, 0x66, 0x66, 0x3c, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 72: 'H'
    [
        0x00, 0x00, 0x66, 0x66, 0x66, 0x7e, 0x66, 0x66, 0x66, 0x66, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 73: 'I'
    [
        0x00, 0x00, 0x3c, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x3c, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 74: 'J'
    [
        0x00, 0x00, 0x1e, 0x06, 0x06, 0x06, 0x06, 0x06, 0x66, 0x3c, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 75: 'K'
    [
        0x00, 0x00, 0x66, 0x6c, 0x78, 0x70, 0x78, 0x6c, 0x66, 0x66, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 76: 'L'
    [
        0x00, 0x00, 0x60, 0x60, 0x60, 0x60, 0x60, 0x60, 0x60, 0x7e, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 77: 'M'
    [
        0x00, 0x00, 0x63, 0x77, 0x7f, 0x6b, 0x63, 0x63, 0x63, 0x63, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 78: 'N'
    [
        0x00, 0x00, 0x66, 0x76, 0x7e, 0x7e, 0x6e, 0x66, 0x66, 0x66, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 79: 'O'
    [
        0x00, 0x00, 0x3c, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x3c, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 80: 'P'
    [
        0x00, 0x00, 0x7c, 0x66, 0x66, 0x7c, 0x60, 0x60, 0x60, 0x60, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 81: 'Q'
    [
        0x00, 0x00, 0x3c, 0x66, 0x66, 0x66, 0x66, 0x66, 0x6e, 0x3c, 0x06, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 82: 'R'
    [
        0x00, 0x00, 0x7c, 0x66, 0x66, 0x7c, 0x78, 0x6c, 0x66, 0x66, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 83: 'S'
    [
        0x00, 0x00, 0x3c, 0x66, 0x60, 0x3c, 0x06, 0x06, 0x66, 0x3c, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 84: 'T'
    [
        0x00, 0x00, 0x7e, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 85: 'U'
    [
        0x00, 0x00, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x3c, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 86: 'V'
    [
        0x00, 0x00, 0x66, 0x66, 0x66, 0x66, 0x66, 0x3c, 0x3c, 0x18, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 87: 'W'
    [
        0x00, 0x00, 0x63, 0x63, 0x63, 0x6b, 0x7f, 0x77, 0x63, 0x63, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 88: 'X'
    [
        0x00, 0x00, 0x66, 0x66, 0x3c, 0x18, 0x18, 0x3c, 0x66, 0x66, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 89: 'Y'
    [
        0x00, 0x00, 0x66, 0x66, 0x66, 0x3c, 0x18, 0x18, 0x18, 0x18, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 90: 'Z'
    [
        0x00, 0x00, 0x7e, 0x06, 0x0c, 0x18, 0x30, 0x60, 0x60, 0x7e, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 91: '['
    [
        0x00, 0x00, 0x3c, 0x30, 0x30, 0x30, 0x30, 0x30, 0x30, 0x3c, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 92: '\\'
    [
        0x00, 0x00, 0x40, 0x60, 0x30, 0x18, 0x0c, 0x06, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 93: ']'
    [
        0x00, 0x00, 0x3c, 0x0c, 0x0c, 0x0c, 0x0c, 0x0c, 0x0c, 0x3c, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 94: '^'
    [
        0x00, 0x18, 0x3c, 0x66, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 95: '_'
    [
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x7e, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 96: '`'
    [
        0x00, 0x30, 0x18, 0x0c, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 97: 'a'
    [
        0x00, 0x00, 0x00, 0x00, 0x3c, 0x06, 0x3e, 0x66, 0x66, 0x3e, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 98: 'b'
    [
        0x00, 0x60, 0x60, 0x60, 0x7c, 0x66, 0x66, 0x66, 0x66, 0x7c, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 99: 'c'
    [
        0x00, 0x00, 0x00, 0x00, 0x3c, 0x66, 0x60, 0x60, 0x66, 0x3c, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 100: 'd'
    [
        0x00, 0x06, 0x06, 0x06, 0x3e, 0x66, 0x66, 0x66, 0x66, 0x3e, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 101: 'e'
    [
        0x00, 0x00, 0x00, 0x00, 0x3c, 0x66, 0x7e, 0x60, 0x66, 0x3c, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 102: 'f'
    [
        0x00, 0x1c, 0x30, 0x30, 0x7c, 0x30, 0x30, 0x30, 0x30, 0x30, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 103: 'g'
    [
        0x00, 0x00, 0x00, 0x00, 0x3e, 0x66, 0x66, 0x66, 0x3e, 0x06, 0x66, 0x3c, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 104: 'h'
    [
        0x00, 0x60, 0x60, 0x60, 0x7c, 0x66, 0x66, 0x66, 0x66, 0x66, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 105: 'i'
    [
        0x00, 0x18, 0x18, 0x00, 0x38, 0x18, 0x18, 0x18, 0x18, 0x3c, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 106: 'j'
    [
        0x00, 0x0c, 0x0c, 0x00, 0x1c, 0x0c, 0x0c, 0x0c, 0x0c, 0x0c, 0x6c, 0x38, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 107: 'k'
    [
        0x00, 0x60, 0x60, 0x60, 0x66, 0x6c, 0x78, 0x6c, 0x66, 0x66, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 108: 'l'
    [
        0x00, 0x38, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x3c, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 109: 'm'
    [
        0x00, 0x00, 0x00, 0x00, 0x76, 0x7f, 0x6b, 0x6b, 0x6b, 0x6b, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 110: 'n'
    [
        0x00, 0x00, 0x00, 0x00, 0x7c, 0x66, 0x66, 0x66, 0x66, 0x66, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 111: 'o'
    [
        0x00, 0x00, 0x00, 0x00, 0x3c, 0x66, 0x66, 0x66, 0x66, 0x3c, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 112: 'p'
    [
        0x00, 0x00, 0x00, 0x00, 0x7c, 0x66, 0x66, 0x66, 0x7c, 0x60, 0x60, 0x60, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 113: 'q'
    [
        0x00, 0x00, 0x00, 0x00, 0x3e, 0x66, 0x66, 0x66, 0x3e, 0x06, 0x06, 0x06, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 114: 'r'
    [
        0x00, 0x00, 0x00, 0x00, 0x7c, 0x66, 0x60, 0x60, 0x60, 0x60, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 115: 's'
    [
        0x00, 0x00, 0x00, 0x00, 0x3e, 0x60, 0x3c, 0x06, 0x66, 0x3c, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 116: 't'
    [
        0x00, 0x10, 0x30, 0x7e, 0x30, 0x30, 0x30, 0x30, 0x36, 0x1c, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 117: 'u'
    [
        0x00, 0x00, 0x00, 0x00, 0x66, 0x66, 0x66, 0x66, 0x66, 0x3e, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 118: 'v'
    [
        0x00, 0x00, 0x00, 0x00, 0x66, 0x66, 0x66, 0x66, 0x3c, 0x18, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 119: 'w'
    [
        0x00, 0x00, 0x00, 0x00, 0x63, 0x63, 0x6b, 0x6b, 0x7f, 0x36, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 120: 'x'
    [
        0x00, 0x00, 0x00, 0x00, 0x66, 0x3c, 0x18, 0x3c, 0x66, 0x66, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 121: 'y'
    [
        0x00, 0x00, 0x00, 0x00, 0x66, 0x66, 0x66, 0x66, 0x3e, 0x06, 0x66, 0x3c, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 122: 'z'
    [
        0x00, 0x00, 0x00, 0x00, 0x7e, 0x0c, 0x18, 0x30, 0x60, 0x7e, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 123: '{'
    [
        0x00, 0x00, 0x0e, 0x18, 0x18, 0x70, 0x18, 0x18, 0x0e, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 124: '|'
    [
        0x00, 0x00, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 125: '}'
    [
        0x00, 0x00, 0x70, 0x18, 0x18, 0x0e, 0x18, 0x18, 0x70, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
    // 126: '~'
    [
        0x00, 0x00, 0x32, 0x4c, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ],
];

#[cfg(all(test, feature = "pipeline"))]
mod tests {
    use super::*;

    #[test]
    fn default_font_has_printable_ascii() {
        let font = FontData::default_font();
        assert_eq!(font.glyphs.len(), 95);
        assert!(font.glyphs.contains_key(&'A'));
        assert!(font.glyphs.contains_key(&' '));
        assert!(font.glyphs.contains_key(&'~'));
        assert_eq!(font.width, 128);
        assert_eq!(font.height, 128);

        // White pixel check
        let uv = font.white_uv();
        assert!(uv[0] > 0.0 && uv[2] < 1.0);
    }

    #[test]
    fn text_layout_calculates_dimensions_and_glyphs() {
        let font = FontData::default_font();
        let layout = font.layout("Hello\nWorld", 1.0, None);
        assert_eq!(layout.glyphs.len(), 10);
        assert_eq!(layout.width, 40.0); // 5 chars * 8px
        assert_eq!(layout.height, 36.0); // 2 lines * 18px

        let measure = font.measure("Hello", 2.0);
        assert_eq!(measure[0], 80.0); // 5 chars * 16px
    }

    #[test]
    fn text_layout_word_wrapping() {
        let font = FontData::default_font();
        let layout = font.layout("one two three", 1.0, Some(50.0));
        // "one two" is 7 * 8 = 56 > 50, so "two" or "three" wraps
        assert!(layout.height > 18.0);
    }

    fn def(text: &str) -> FontDef {
        ron::from_str(text).unwrap_or_else(|e| panic!("{e}"))
    }

    const TINY: &str = r##"Font(
    line_height: 6,
    glyphs: [
        (ch: 'L', rows: "
            #..
            #..
            ###
        ", y_offset: 1),
        (ch: '?', rows: "
            ##
            .#
        ", advance: Some(4)),
    ],
)"##;

    /// The atlas texel's alpha at `(x, y)`.
    fn alpha(font: &FontData, x: u32, y: u32) -> u8 {
        let i = usize::try_from((y * font.width + x) * 4 + 3).expect("fits");
        font.data[i]
    }

    #[test]
    fn text_font_packs_its_rows_into_the_atlas() {
        let font = FontData::from_def("tiny", &def(TINY)).expect("valid");
        assert_eq!((font.width, font.height), (64, 64));
        assert_eq!(font.line_height, 6.0);
        let l = font.glyphs[&'L'];
        assert_eq!(l.rect, [4, 0, 3, 3], "cell 1 of a 4x4 grid");
        assert_eq!(l.offset, [0.0, 1.0]);
        assert_eq!(l.advance, 4.0, "width plus one by default");
        // The ink lands where the rows put it, and nowhere else in the cell.
        let ink: Vec<u8> = (0..3)
            .flat_map(|y| (0..3).map(move |x| (x, y)))
            .map(|(x, y)| alpha(&font, 4 + x, y))
            .collect();
        assert_eq!(ink, [255, 0, 0, 255, 0, 0, 255, 255, 255]);
        // Cell 0 is solid white for filled quads.
        let [u0, v0, u1, v1] = font.white_uv();
        let px = |u: f32| (u * 64.0) as u32;
        for y in px(v0)..px(v1) {
            for x in px(u0)..px(u1) {
                assert_eq!(alpha(&font, x, y), 255);
            }
        }
        assert_eq!(font.glyphs[&'?'].advance, 4.0);
    }

    #[test]
    fn missing_characters_draw_the_fallback_glyph() {
        let font = FontData::from_def("tiny", &def(TINY)).expect("valid");
        let layout = font.layout("LZ", 1.0, None);
        assert_eq!(layout.glyphs.len(), 2, "Z draws as the fallback");
        assert_eq!(layout.glyphs[1].uv, font.glyphs[&'?'].uv);
        assert_eq!(layout.glyphs[1].rect[0], 4.0, "after L's advance");
        // The built-in font falls back to '?' too.
        let builtin = FontData::default_font();
        let layout = builtin.layout("°", 1.0, None);
        assert_eq!(layout.glyphs.len(), 1);
        assert_eq!(layout.glyphs[0].uv, builtin.glyphs[&'?'].uv);
    }

    #[test]
    fn text_font_rules_are_enforced() {
        let cases = [
            (
                TINY.replace("line_height: 6", "line_height: 0"),
                FontError::LineHeight,
            ),
            (TINY.replace("###", "##"), FontError::GlyphSize('L')),
            (TINY.replace("###", "#x#"), FontError::GlyphPixel('L', 'x')),
            (TINY.replace("'?'", "'L'"), FontError::Duplicate('L')),
            (
                TINY.replace("line_height: 6,", "line_height: 6, fallback: '!',"),
                FontError::Fallback('!'),
            ),
            (
                TINY.replace("Some(4)", "Some(0)"),
                FontError::GlyphAdvance('?'),
            ),
            (
                TINY.replace("y_offset: 1", "y_offset: 65"),
                FontError::GlyphOffset('L'),
            ),
            (TINY.replace("'L'", "'\\n'"), FontError::Control('\n')),
        ];
        for (text, want) in cases {
            assert_eq!(
                FontData::from_def("tiny", &def(&text)),
                Err(want.clone()),
                "{want}"
            );
        }
    }

    #[test]
    fn png_atlas_font_loads_proportional_metrics_and_white_block() {
        let mut rgba = vec![0u8; 32 * 32 * 4];
        // Paint glyph 'A' at (8, 4, 6, 10)
        for y in 4..14 {
            for x in 8..14 {
                let i = (y * 32 + x) * 4;
                rgba[i..i + 4].copy_from_slice(&[255, 255, 255, 200]);
            }
        }
        let mut png_bytes = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut png_bytes, 32, 32);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut w = enc.write_header().expect("header");
            w.write_image_data(&rgba).expect("data");
            w.finish().expect("finish");
        }
        let ron_text = r#"Font(
            line_height: 20,
            size: Some(16.0),
            ascent: Some(15.0),
            descent: Some(5.0),
            native_px: true,
            atlas: Some("ui.png"),
            atlas_glyphs: [
                (ch: ' ', rect: (0, 0, 0, 0), offset: (0.0, 0.0), advance: 4.5),
                (ch: 'A', rect: (8, 4, 6, 10), offset: (1.0, 5.0), advance: 8.5),
                (ch: '?', rect: (16, 4, 6, 10), offset: (0.0, 5.0), advance: 7.0),
            ],
        )"#;
        let font =
            FontData::from_def_with("ui", &def(ron_text), Some(&png_bytes)).expect("valid atlas");
        assert!(font.native_px);
        assert_eq!(font.size, 16.0);
        assert_eq!(font.line_height, 20.0);
        assert_eq!(alpha(&font, 2, 2), 255, "white_uv block filled");
        assert_eq!(alpha(&font, 10, 6), 200, "glyph pixel preserved");
        // Space advances without emitting a zero-area quad.
        let layout = font.layout("A A", 1.0, None);
        assert_eq!(layout.glyphs.len(), 2);
        assert!((layout.width - (8.5 + 4.5 + 8.5)).abs() < 1e-4);
    }
}
