//! Packed 2D UI icon atlases loaded from `assets/icon/*.png`.
//!
//! Each PNG under `assets/icon/` becomes one named entry in [`UiAtlas`],
//! packed deterministically with 1px transparent padding into a power-of-two
//! RGBA8 atlas ready for GPU upload.

use std::collections::BTreeMap;

/// Largest width or height a single UI icon PNG may have, in pixels.
pub const MAX_ICON_SIZE: u32 = 256;
/// Largest width or height the packed icon atlas may grow to, in pixels.
pub const MAX_ATLAS_SIZE: u32 = 2048;

/// Index of a UI icon in a game's asset set, in name order.
#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    serde::Serialize,
    serde::Deserialize,
)]
pub struct IconId(pub u32);

/// Placement of one icon inside a [`UiAtlas`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IconEntry {
    /// Pixel rectangle `[x, y, width, height]` inside the atlas texture.
    pub rect: [u32; 4],
    /// Normalized UV coordinates `[u0, v0, u1, v1]` in `0.0..=1.0`.
    pub uv: [f32; 4],
}

/// A packed RGBA8 atlas of 2D UI icons.
#[derive(Clone, Debug, PartialEq)]
pub struct UiAtlas {
    /// Atlas width in pixels (always at least 1).
    pub width: u32,
    /// Atlas height in pixels (always at least 1).
    pub height: u32,
    /// Atlas texels in RGBA8 sRGB order, row-major top-to-bottom.
    pub data: Vec<u8>,
    /// Packed icons by name (file stem of `icon/<name>.png`), in sorted order.
    pub icons: BTreeMap<String, IconEntry>,
}

impl Default for UiAtlas {
    fn default() -> Self {
        Self::empty()
    }
}

impl UiAtlas {
    /// An empty 1×1 transparent atlas for games or tests with no UI icons.
    pub fn empty() -> Self {
        Self {
            width: 1,
            height: 1,
            data: vec![0, 0, 0, 0],
            icons: BTreeMap::new(),
        }
    }

    /// Number of icons packed in this atlas.
    pub fn len(&self) -> usize {
        self.icons.len()
    }

    /// Whether no icons are packed in this atlas.
    pub fn is_empty(&self) -> bool {
        self.icons.is_empty()
    }

    /// Looks up an icon entry by name.
    pub fn get(&self, name: &str) -> Option<IconEntry> {
        self.icons.get(name).copied()
    }

    /// Looks up an icon entry by its sorted [`IconId`].
    pub fn get_id(&self, id: IconId) -> Option<IconEntry> {
        usize::try_from(id.0)
            .ok()
            .and_then(|i| self.icons.values().nth(i).copied())
    }

    /// Normalized `[u0, v0, u1, v1]` UV coordinates for `name`, if present.
    pub fn uv(&self, name: &str) -> Option<[f32; 4]> {
        self.icons.get(name).map(|e| e.uv)
    }

    /// Pixel dimensions `[width, height]` for `name`, if present.
    pub fn size(&self, name: &str) -> Option<[u32; 2]> {
        self.icons.get(name).map(|e| [e.rect[2], e.rect[3]])
    }

    /// Decodes and deterministically shelf-packs `(name, png_bytes)` icons into
    /// a power-of-two RGBA8 atlas with 1px transparent padding between icons.
    ///
    /// # Errors
    /// Returns `(icon_name, message)` for the first invalid PNG, out-of-range
    /// dimension, duplicate name, or atlas overflow above [`MAX_ATLAS_SIZE`].
    #[cfg(feature = "pipeline")]
    pub fn build(inputs: &[(&str, &[u8])]) -> Result<Self, (String, String)> {
        if inputs.is_empty() {
            return Ok(Self::empty());
        }

        struct Decoded {
            name: String,
            width: u32,
            height: u32,
            rgba: Vec<u8>,
        }

        let mut decoded = Vec::with_capacity(inputs.len());
        let mut seen = BTreeMap::new();
        for &(name, bytes) in inputs {
            if seen.insert(name, ()).is_some() {
                return Err((name.to_string(), format!("icon {name:?} appears twice")));
            }
            let (width, height, rgba) =
                decode_png_rgba(bytes).map_err(|e| (name.to_string(), e))?;
            if width == 0 || height == 0 || width > MAX_ICON_SIZE || height > MAX_ICON_SIZE {
                return Err((
                    name.to_string(),
                    format!("{width}x{height}: icons must be 1 to {MAX_ICON_SIZE} px per side"),
                ));
            }
            decoded.push(Decoded {
                name: name.to_string(),
                width,
                height,
                rgba,
            });
        }

        // Tallest first, tie-break by name for deterministic packing.
        decoded.sort_by(|a, b| b.height.cmp(&a.height).then_with(|| a.name.cmp(&b.name)));

        let pad: u32 = 1;
        let sizes: &[u32] = &[64, 128, 256, 512, 1024, MAX_ATLAS_SIZE];
        let mut chosen: Option<(u32, Vec<Placement>)> = None;

        for &side in sizes {
            if let Some(placed) = pack_shelves(&decoded, side, side, pad, |d| (d.width, d.height)) {
                chosen = Some((side, placed));
                break;
            }
        }

        let Some((side, placed)) = chosen else {
            return Err((
                decoded[0].name.clone(),
                format!(
                    "{} icons exceed the {MAX_ATLAS_SIZE}x{MAX_ATLAS_SIZE} UI icon atlas limit",
                    decoded.len()
                ),
            ));
        };
        let (width, height) = (side, side);

        let total = usize::try_from(width)
            .ok()
            .and_then(|w| w.checked_mul(usize::try_from(height).ok()?))
            .and_then(|n| n.checked_mul(4))
            .expect("atlas byte size fits in usize");
        let mut data = vec![0u8; total];
        let mut icons = BTreeMap::new();
        let fw = width as f32;
        let fh = height as f32;

        for Placement {
            index: idx,
            x: px,
            y: py,
        } in placed
        {
            let icon = &decoded[idx];
            for y in 0..icon.height {
                let src = usize::try_from(y * icon.width * 4).expect("src fits");
                let dst = usize::try_from(((py + y) * width + px) * 4).expect("dst fits");
                let row_bytes = usize::try_from(icon.width * 4).expect("row fits");
                data[dst..dst + row_bytes].copy_from_slice(&icon.rgba[src..src + row_bytes]);
            }
            let entry = IconEntry {
                rect: [px, py, icon.width, icon.height],
                uv: [
                    px as f32 / fw,
                    py as f32 / fh,
                    (px + icon.width) as f32 / fw,
                    (py + icon.height) as f32 / fh,
                ],
            };
            icons.insert(icon.name.clone(), entry);
        }

        Ok(Self {
            width,
            height,
            data,
            icons,
        })
    }
}

#[cfg(feature = "pipeline")]
struct Placement {
    index: usize,
    x: u32,
    y: u32,
}

#[cfg(feature = "pipeline")]
fn pack_shelves<T>(
    items: &[T],
    atlas_w: u32,
    atlas_h: u32,
    pad: u32,
    dims: impl Fn(&T) -> (u32, u32),
) -> Option<Vec<Placement>> {
    let mut x = pad;
    let mut y = pad;
    let mut shelf_h = 0u32;
    let mut out = Vec::with_capacity(items.len());
    for (i, item) in items.iter().enumerate() {
        let (w, h) = dims(item);
        if w + pad * 2 > atlas_w || h + pad * 2 > atlas_h {
            return None;
        }
        if x + w + pad > atlas_w {
            x = pad;
            y = y.checked_add(shelf_h)?.checked_add(pad)?;
            shelf_h = 0;
        }
        if y + h + pad > atlas_h {
            return None;
        }
        out.push(Placement { index: i, x, y });
        x = x.checked_add(w)?.checked_add(pad)?;
        shelf_h = shelf_h.max(h);
    }
    Some(out)
}

/// Decodes a PNG into 8-bit RGBA pixels `(width, height, data)`.
///
/// Accepts 8-bit RGBA, RGB, indexed, greyscale, and greyscale+alpha PNGs.
#[cfg(feature = "pipeline")]
pub(crate) fn decode_png_rgba(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::ALPHA);
    let mut reader = decoder.read_info().map_err(|e| format!("not a PNG: {e}"))?;
    let size = reader
        .output_buffer_size()
        .ok_or("the image is too large")?;
    let mut buf = vec![0u8; size];
    let info = reader
        .next_frame(&mut buf)
        .map_err(|e| format!("not a PNG: {e}"))?;
    if info.bit_depth != png::BitDepth::Eight {
        return Err(format!("want 8-bit PNG, found {:?}", info.bit_depth));
    }
    buf.truncate(info.buffer_size());
    let rgba = match info.color_type {
        png::ColorType::Rgba => buf,
        png::ColorType::Rgb => {
            let mut out = Vec::with_capacity((info.width * info.height * 4) as usize);
            for chunk in buf.as_chunks::<3>().0 {
                out.extend_from_slice(&[chunk[0], chunk[1], chunk[2], 255]);
            }
            out
        }
        png::ColorType::GrayscaleAlpha => {
            let mut out = Vec::with_capacity((info.width * info.height * 4) as usize);
            for chunk in buf.as_chunks::<2>().0 {
                out.extend_from_slice(&[chunk[0], chunk[0], chunk[0], chunk[1]]);
            }
            out
        }
        png::ColorType::Grayscale => {
            let mut out = Vec::with_capacity((info.width * info.height * 4) as usize);
            for &g in &buf {
                out.extend_from_slice(&[g, g, g, 255]);
            }
            out
        }
        other => return Err(format!("unsupported PNG color type {other:?}")),
    };
    Ok((info.width, info.height, rgba))
}

#[cfg(all(test, feature = "pipeline"))]
mod tests {
    use super::*;

    fn encode_rgba(w: u32, h: u32, rgba: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut encoder = png::Encoder::new(&mut out, w, h);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().expect("header");
        writer.write_image_data(rgba).expect("data");
        writer.finish().expect("finish");
        out
    }

    #[test]
    fn empty_atlas_is_valid_1x1() {
        let atlas = UiAtlas::empty();
        assert_eq!((atlas.width, atlas.height), (1, 1));
        assert_eq!(atlas.data.len(), 4);
        assert!(atlas.is_empty());
        assert_eq!(atlas.uv("missing"), None);
    }

    #[test]
    fn packs_multiple_icons_with_padding_and_exact_pixels() {
        let red = [255, 0, 0, 255].repeat(16 * 16);
        let blue = [0, 64, 255, 200].repeat(32 * 32);
        let red_png = encode_rgba(16, 16, &red);
        let blue_png = encode_rgba(32, 32, &blue);

        let atlas = UiAtlas::build(&[("red", &red_png), ("blue", &blue_png)]).expect("atlas");
        assert_eq!(atlas.len(), 2);
        assert!(atlas.width.is_power_of_two());
        assert!(atlas.height.is_power_of_two());
        assert_eq!(atlas.size("red"), Some([16, 16]));
        assert_eq!(atlas.size("blue"), Some([32, 32]));

        let b = atlas.get("blue").expect("blue entry");
        let r = atlas.get("red").expect("red entry");
        // Non-overlapping with at least 1px padding around every edge.
        assert!(b.rect[0] >= 1 && b.rect[1] >= 1);
        assert!(r.rect[0] >= 1 && r.rect[1] >= 1);

        // Verify copied pixel matches blue exactly and adjacent padding is transparent.
        let sample = |x: u32, y: u32| {
            let i = ((y * atlas.width + x) * 4) as usize;
            [
                atlas.data[i],
                atlas.data[i + 1],
                atlas.data[i + 2],
                atlas.data[i + 3],
            ]
        };
        assert_eq!(sample(b.rect[0], b.rect[1]), [0, 64, 255, 200]);
        assert_eq!(sample(b.rect[0] - 1, b.rect[1]), [0, 0, 0, 0]);
        assert_eq!(sample(r.rect[0], r.rect[1]), [255, 0, 0, 255]);
        // IconId order matches BTreeMap alphabetical order ("blue" = 0, "red" = 1).
        assert_eq!(atlas.get_id(IconId(0)), Some(b));
        assert_eq!(atlas.get_id(IconId(1)), Some(r));
    }
}
