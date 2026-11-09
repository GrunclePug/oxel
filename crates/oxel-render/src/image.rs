//! CPU images: PNG files, comparison and golden-image checks.

use std::fs::File;
use std::io::{BufReader, BufWriter};
use std::path::{Path, PathBuf};

use crate::RenderError;

/// An 8-bit RGBA image, rows top to bottom.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// `width * height * 4` bytes.
    pub rgba: Vec<u8>,
}

impl Image {
    /// Creates an image filled with `color`.
    pub fn new(width: u32, height: u32, color: [u8; 4]) -> Self {
        let n = pixels(width, height);
        Self {
            width,
            height,
            rgba: color.repeat(n),
        }
    }

    /// The pixel at `(x, y)`.
    ///
    /// # Panics
    ///
    /// Panics if the pixel is outside the image.
    pub fn get(&self, x: u32, y: u32) -> [u8; 4] {
        let i = self.offset(x, y);
        [
            self.rgba[i],
            self.rgba[i + 1],
            self.rgba[i + 2],
            self.rgba[i + 3],
        ]
    }

    /// The pixel at row-major index `i` (`y * width + x`).
    ///
    /// # Panics
    ///
    /// Panics if `i` is outside the image.
    pub fn get_index(&self, i: usize) -> [u8; 4] {
        let b = &self.rgba[i * 4..i * 4 + 4];
        [b[0], b[1], b[2], b[3]]
    }

    /// Sets the pixel at `(x, y)`.
    ///
    /// # Panics
    ///
    /// Panics if the pixel is outside the image.
    pub fn set(&mut self, x: u32, y: u32, color: [u8; 4]) {
        let i = self.offset(x, y);
        self.rgba[i..i + 4].copy_from_slice(&color);
    }

    fn offset(&self, x: u32, y: u32) -> usize {
        assert!(
            x < self.width && y < self.height,
            "pixel ({x}, {y}) outside image"
        );
        (index(y) * index(self.width) + index(x)) * 4
    }

    /// Writes the image as an RGBA PNG.
    ///
    /// # Errors
    ///
    /// Returns I/O and encoding errors.
    pub fn write_png(&self, path: &Path) -> Result<(), RenderError> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| RenderError::io(path, e))?;
        }
        let file = File::create(path).map_err(|e| RenderError::io(path, e))?;
        let mut encoder = png::Encoder::new(BufWriter::new(file), self.width, self.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder
            .write_header()
            .map_err(|e| RenderError::png(path, e))?;
        writer
            .write_image_data(&self.rgba)
            .map_err(|e| RenderError::png(path, e))?;
        writer.finish().map_err(|e| RenderError::png(path, e))
    }

    /// Reads an 8-bit RGBA PNG, as written by [`Image::write_png`].
    ///
    /// # Errors
    ///
    /// Returns I/O and decoding errors, and an error for any other pixel format.
    pub fn read_png(path: &Path) -> Result<Self, RenderError> {
        let file = File::open(path).map_err(|e| RenderError::io(path, e))?;
        let decoder = png::Decoder::new(BufReader::new(file));
        let mut reader = decoder
            .read_info()
            .map_err(|e| RenderError::png_read(path, e))?;
        let size = reader
            .output_buffer_size()
            .ok_or_else(|| RenderError::Format(format!("{}: image too large", path.display())))?;
        let mut buf = vec![0; size];
        let info = reader
            .next_frame(&mut buf)
            .map_err(|e| RenderError::png_read(path, e))?;
        if info.color_type != png::ColorType::Rgba || info.bit_depth != png::BitDepth::Eight {
            return Err(RenderError::Format(format!(
                "{}: want 8-bit RGBA, found {:?} {:?}",
                path.display(),
                info.color_type,
                info.bit_depth
            )));
        }
        buf.truncate(info.buffer_size());
        Ok(Self {
            width: info.width,
            height: info.height,
            rgba: buf,
        })
    }

    /// Reads a PNG of any colour type and depth: palette and 16-bit images
    /// are reduced to 8 bits, grey is spread to RGB, and a missing alpha
    /// becomes opaque.
    ///
    /// # Errors
    ///
    /// Returns I/O and decoding errors.
    pub fn read_png_any(path: &Path) -> Result<Self, RenderError> {
        let file = File::open(path).map_err(|e| RenderError::io(path, e))?;
        let mut decoder = png::Decoder::new(BufReader::new(file));
        decoder.set_transformations(png::Transformations::normalize_to_color8());
        let mut reader = decoder
            .read_info()
            .map_err(|e| RenderError::png_read(path, e))?;
        let size = reader
            .output_buffer_size()
            .ok_or_else(|| RenderError::Format(format!("{}: image too large", path.display())))?;
        let (color, _) = reader.output_color_type();
        let mut buf = vec![0; size];
        let info = reader
            .next_frame(&mut buf)
            .map_err(|e| RenderError::png_read(path, e))?;
        buf.truncate(info.buffer_size());
        let rgba = match color {
            png::ColorType::Rgba => buf,
            png::ColorType::Rgb => buf
                .as_chunks::<3>()
                .0
                .iter()
                .flat_map(|p| [p[0], p[1], p[2], 255])
                .collect(),
            png::ColorType::GrayscaleAlpha => buf
                .as_chunks::<2>()
                .0
                .iter()
                .flat_map(|p| [p[0], p[0], p[0], p[1]])
                .collect(),
            png::ColorType::Grayscale => buf.iter().flat_map(|&g| [g, g, g, 255]).collect(),
            png::ColorType::Indexed => {
                return Err(RenderError::Format(format!(
                    "{}: palette not expanded",
                    path.display()
                )));
            }
        };
        Ok(Self {
            width: info.width,
            height: info.height,
            rgba,
        })
    }

    /// Copies a rectangle out of the image.
    ///
    /// # Panics
    ///
    /// Panics if the rectangle extends outside the image.
    pub fn crop(&self, x: u32, y: u32, width: u32, height: u32) -> Self {
        assert!(
            x + width <= self.width && y + height <= self.height,
            "crop outside image"
        );
        let mut out = Self::new(width, height, [0; 4]);
        for row in 0..height {
            let src = self.offset(x, y + row);
            let dst = index(row) * index(width) * 4;
            let len = index(width) * 4;
            out.rgba[dst..dst + len].copy_from_slice(&self.rgba[src..src + len]);
        }
        out
    }

    /// Scales the image up by an integer factor, nearest neighbour.
    pub fn upscale(&self, factor: u32) -> Self {
        let mut out = Self::new(self.width * factor, self.height * factor, [0; 4]);
        for y in 0..out.height {
            for x in 0..out.width {
                out.set(x, y, self.get(x / factor, y / factor));
            }
        }
        out
    }
}

fn index(n: u32) -> usize {
    usize::try_from(n).expect("u32 fits in usize")
}

fn pixels(width: u32, height: u32) -> usize {
    index(width) * index(height)
}

/// How different two images may be and still match.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tolerance {
    /// A pixel differs when any channel differs by more than this.
    pub channel: u8,
    /// The images match when at most this fraction of pixels differ.
    pub max_fraction: f64,
}

impl Default for Tolerance {
    fn default() -> Self {
        Self {
            channel: 8,
            max_fraction: 0.001,
        }
    }
}

/// The result of comparing two images of the same size.
#[derive(Clone, Debug)]
pub struct Comparison {
    /// Pixels that differ beyond the channel tolerance.
    pub differing: u32,
    /// All pixels.
    pub total: u32,
    /// The expected image, darkened, with differing pixels in magenta.
    pub diff: Image,
}

impl Comparison {
    /// Whether the images match under `tolerance`.
    pub fn matches(&self, tolerance: Tolerance) -> bool {
        f64::from(self.differing) <= tolerance.max_fraction * f64::from(self.total)
    }
}

/// Compares two images pixel by pixel. Returns `None` when the sizes differ.
pub fn compare(expected: &Image, actual: &Image, channel: u8) -> Option<Comparison> {
    if expected.width != actual.width || expected.height != actual.height {
        return None;
    }
    let mut diff = expected.clone();
    let mut differing = 0;
    let pairs = expected
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(actual.rgba.as_chunks::<4>().0);
    for (i, (e, a)) in pairs.enumerate() {
        let off = e.iter().zip(a).any(|(x, y)| x.abs_diff(*y) > channel);
        let px = &mut diff.rgba[i * 4..i * 4 + 4];
        if off {
            differing += 1;
            px.copy_from_slice(&[255, 0, 255, 255]);
        } else {
            for c in &mut px[..3] {
                *c /= 3;
            }
        }
    }
    Some(Comparison {
        differing,
        total: expected
            .width
            .checked_mul(expected.height)
            .expect("an image with width * height * 4 bytes in memory has under 2^32 pixels"),
        diff,
    })
}

/// Checks `actual` against the golden PNG at `golden`.
///
/// With `OXEL_BLESS` set in the environment, writes `actual` as the new golden
/// instead, but only when the golden is missing or no longer matches: goldens
/// taken from CI stay in place while local renders agree with them. On a mismatch, writes `actual.png`, `expected.png` and `diff.png`
/// to `target/oxel-test-out/<golden path>/` in the workspace.
///
/// # Errors
///
/// Returns a message describing the mismatch, or why the golden couldn't be read.
pub fn check_golden(golden: &Path, actual: &Image, tolerance: Tolerance) -> Result<(), String> {
    let bless = std::env::var_os("OXEL_BLESS").is_some();
    check_or_bless(golden, actual, tolerance, bless)
}

fn check_or_bless(
    golden: &Path,
    actual: &Image,
    tolerance: Tolerance,
    bless: bool,
) -> Result<(), String> {
    if bless {
        let matches = Image::read_png(golden)
            .ok()
            .and_then(|e| compare(&e, actual, tolerance.channel))
            .is_some_and(|c| c.matches(tolerance));
        if matches {
            return Ok(());
        }
        return actual.write_png(golden).map_err(|e| e.to_string());
    }
    let out = test_out_dir(golden);
    let expected = match Image::read_png(golden) {
        Ok(img) => img,
        Err(e) => {
            let _ = actual.write_png(&out.join("actual.png"));
            return Err(format!(
                "{e}; run `make golden` on lavapipe to create it (actual image in {})",
                out.display()
            ));
        }
    };
    let Some(cmp) = compare(&expected, actual, tolerance.channel) else {
        let _ = actual.write_png(&out.join("actual.png"));
        return Err(format!(
            "{}: size {}x{}, golden is {}x{}",
            golden.display(),
            actual.width,
            actual.height,
            expected.width,
            expected.height
        ));
    };
    if cmp.matches(tolerance) {
        return Ok(());
    }
    let _ = actual.write_png(&out.join("actual.png"));
    let _ = expected.write_png(&out.join("expected.png"));
    let _ = cmp.diff.write_png(&out.join("diff.png"));
    Err(format!(
        "{}: {} of {} pixels differ (allowed {:.3}%); see {}",
        golden.display(),
        cmp.differing,
        cmp.total,
        tolerance.max_fraction * 100.0,
        out.display()
    ))
}

/// `target/oxel-test-out/<golden path without extension>` in the workspace
/// containing `golden`, so `make golden-ci` can map CI's images back.
fn test_out_dir(golden: &Path) -> PathBuf {
    let mut dir = golden.parent();
    while let Some(d) = dir {
        if d.join("Cargo.lock").exists() {
            let rel = golden.strip_prefix(d).unwrap_or(golden).with_extension("");
            return d.join("target/oxel-test-out").join(rel);
        }
        dir = d.parent();
    }
    std::env::temp_dir()
        .join("oxel-test-out")
        .join(golden.file_stem().unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn golden_check_writes_failures_and_blesses_only_changes() {
        let ws = tempfile::tempdir().expect("tempdir");
        std::fs::write(ws.path().join("Cargo.lock"), "").expect("write");
        let golden = ws.path().join("tests/golden/g.png");
        let out = ws.path().join("target/oxel-test-out/tests/golden/g");
        let a = Image::new(20, 10, [50, 50, 50, 255]);
        let tol = Tolerance::default();

        let missing = check_or_bless(&golden, &a, tol, false).expect_err("no golden yet");
        assert!(missing.contains("make golden"), "{missing}");
        assert!(out.join("actual.png").exists());

        check_or_bless(&golden, &a, tol, true).expect("bless writes it");
        check_or_bless(&golden, &a, tol, false).expect("now matches");

        // Within tolerance: blessing keeps the existing golden.
        let mut near = a.clone();
        near.set(0, 0, [55, 50, 50, 255]);
        check_or_bless(&golden, &near, tol, true).expect("bless");
        assert_eq!(Image::read_png(&golden).expect("read"), a);

        let mut far = a.clone();
        for x in 0..5 {
            far.set(x, 0, [200, 0, 0, 255]);
        }
        let err = check_or_bless(&golden, &far, tol, false).expect_err("beyond tolerance");
        assert!(err.contains("5 of 200 pixels"), "{err}");
        for f in ["actual.png", "expected.png", "diff.png"] {
            assert!(out.join(f).exists(), "{f}");
        }
        let small = Image::new(10, 10, [0; 4]);
        let err = check_or_bless(&golden, &small, tol, false).expect_err("size");
        assert!(err.contains("10x10"), "{err}");
    }

    #[test]
    fn test_output_mirrors_the_golden_path() {
        let ws = tempfile::tempdir().expect("tempdir");
        std::fs::write(ws.path().join("Cargo.lock"), "").expect("write");
        let golden = ws.path().join("games/x/tests/golden/walk-090.png");
        assert_eq!(
            test_out_dir(&golden),
            ws.path()
                .join("target/oxel-test-out/games/x/tests/golden/walk-090")
        );
    }

    #[test]
    fn png_round_trip_and_crop() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut img = Image::new(4, 3, [10, 20, 30, 255]);
        img.set(3, 2, [1, 2, 3, 4]);
        img.set(1, 1, [9, 9, 9, 9]);
        let path = dir.path().join("a.png");
        img.write_png(&path).expect("write");
        let back = Image::read_png(&path).expect("read");
        assert_eq!(back, img);
        let c = img.crop(1, 1, 3, 2);
        assert_eq!((c.width, c.height), (3, 2));
        assert_eq!(c.get(0, 0), [9, 9, 9, 9]);
        assert_eq!(c.get(2, 1), [1, 2, 3, 4]);
        let up = c.upscale(2);
        assert_eq!(up.get(5, 3), [1, 2, 3, 4]);
    }

    #[test]
    fn comparison_counts_pixels_beyond_the_channel_tolerance() {
        let a = Image::new(10, 10, [100, 100, 100, 255]);
        type Change = (u32, u32, [u8; 4]);
        let cases: &[(&[Change], u32)] = &[
            (&[], 0),
            (&[(0, 0, [108, 100, 100, 255])], 0),
            (&[(0, 0, [109, 100, 100, 255])], 1),
            (&[(1, 1, [0, 0, 0, 255]), (9, 9, [100, 100, 100, 0])], 2),
        ];
        for &(changes, want) in cases {
            let mut b = a.clone();
            for &(x, y, c) in changes {
                b.set(x, y, c);
            }
            let cmp = compare(&a, &b, 8).expect("same size");
            assert_eq!(cmp.differing, want);
        }
        let one = Comparison {
            differing: 1,
            total: 1000,
            diff: a.clone(),
        };
        assert!(one.matches(Tolerance::default()));
        let two = Comparison {
            differing: 2,
            ..one
        };
        assert!(!two.matches(Tolerance::default()));
        assert!(compare(&a, &Image::new(9, 10, [0; 4]), 8).is_none());
    }
}
