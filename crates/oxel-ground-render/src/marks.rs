//! Paint, patches and spills on asphalt, as shapes in metres. The ground asks for them
//! at each pixel, see `marks.wgsl`, so they lie wherever the asphalt lies and go where
//! somebody digs it up.
use super::gpu::{Gpu, texture_entry};
use glam::Vec4;
use wgpu::{util::DeviceExt, *};

/// One shape on the asphalt. Those later in a list lie above the earlier ones.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mark {
    pub form: Form,
    pub coat: Coat,
}
/// Metres from the origin of the map, along +X and +Z.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Form {
    /// Straight, with square ends.
    Bar {
        ends: [[f64; 2]; 2],
        width: f64,
    },
    /// A straight piece of a broken line. `start` metres of its pattern lie before the
    /// first end. One shape for many dashes lets a pixel far away see their mean.
    Dashes {
        ends: [[f64; 2]; 2],
        width: f64,
        dash: f64,
        gap: f64,
        start: f64,
    },
    /// A piece of a ring around a middle, or a disc without a radius. The angles run from
    /// +X towards +Z, in radians.
    Ring {
        middle: [f64; 2],
        radius: f64,
        width: f64,
        from: f64,
        sweep: f64,
    },
    Triangle([[f64; 2]; 3]),
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Coat {
    /// Linear colour, and the share of it that is left, 0 to 1.
    Paint { colour: [f32; 3], left: f32 },
    /// Younger and darker asphalt, 1 for the newest.
    Patch(f32),
    /// Tar over a seam or a crack.
    Tar(f32),
    /// Oil that dripped. It fades to its edge.
    Oil(f32),
}

/// Metres along a square of the grid, and how far around itself each shape is looked for,
/// for pixels that are long under a flat view. `marks_wide` takes them for no longer than
/// twice that.
const SQUARE: f64 = 4.;
const AROUND: f64 = 0.75;

impl Form {
    /// The box around it.
    fn reach(&self) -> [[f64; 2]; 2] {
        let (points, out): (&[[f64; 2]], f64) = match self {
            Self::Bar { ends, width } | Self::Dashes { ends, width, .. } => (ends, 0.5 * width),
            Self::Ring {
                middle,
                radius,
                width,
                ..
            } => (std::slice::from_ref(middle), radius + 0.5 * width),
            Self::Triangle(corners) => (corners, 0.),
        };
        let edge = |pick: fn(f64, f64) -> f64, start: f64, out: f64| {
            [0, 1].map(|k| points.iter().map(|p| p[k]).fold(start, pick) + out)
        };
        [
            edge(f64::min, f64::INFINITY, -out),
            edge(f64::max, f64::NEG_INFINITY, out),
        ]
    }
    /// Its kind, the metres after which it repeats, and its numbers.
    fn written(&self) -> (u32, f64, [f64; 8]) {
        let bar = |[[ax, az], [bx, bz]]: [[f64; 2]; 2], width: f64, start: f64, dash: f64| {
            let long = (bx - ax).hypot(bz - az).max(1e-6);
            let (x, z) = ((bx - ax) / long, (bz - az) / long);
            let [mx, mz] = [0.5 * (ax + bx), 0.5 * (az + bz)];
            [mx, mz, x, z, 0.5 * long, 0.5 * width, start, dash]
        };
        match *self {
            Self::Bar { ends, width } => (0, 0., bar(ends, width, 0., 0.)),
            Self::Dashes {
                ends,
                width,
                dash,
                gap,
                start,
            } => {
                let period = dash + gap;
                let start = start.rem_euclid(period);
                (3, period, bar(ends, width, start, dash))
            }
            Self::Ring {
                middle: [x, z],
                radius,
                width,
                from,
                sweep,
            } => {
                let (sin, cos) = (from + 0.5 * sweep).sin_cos();
                let half = 0.5 * sweep.abs();
                (1, 0., [x, z, radius, 0.5 * width, half, cos, sin, 0.])
            }
            Self::Triangle([a, mut b, mut c]) => {
                // The inside lies to the same side of each edge.
                let turn = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
                if turn < 0. {
                    std::mem::swap(&mut b, &mut c);
                }
                (2, 0., [a[0], a[1], b[0], b[1], c[0], c[1], 0., 0.])
            }
        }
    }
}

/// What `marks.wgsl` reads.
fn written(marks: &[Mark]) -> Vec<Vec4> {
    if marks.is_empty() {
        return vec![Vec4::ZERO; 3];
    }
    let reaches: Vec<_> = marks.iter().map(|m| m.form.reach()).collect();
    let low = [0, 1].map(|k| {
        let first = reaches
            .iter()
            .map(|r| r[0][k])
            .fold(f64::INFINITY, f64::min);
        ((first - AROUND) / SQUARE).floor()
    });
    let square = |[x, z]: [f64; 2], out: f64| {
        [(x + out) / SQUARE - low[0], (z + out) / SQUARE - low[1]].map(|v| v.floor() as usize)
    };
    let boxes: Vec<_> = reaches
        .iter()
        .map(|[a, b]| [square(*a, -AROUND), square(*b, AROUND)])
        .collect();
    let [wide, deep] = [0, 1].map(|k| boxes.iter().map(|b| b[1][k]).max().unwrap_or(0) + 1);
    let mut lists = vec![vec![]; wide * deep];
    for (i, [a, b]) in boxes.iter().enumerate() {
        for z in a[1]..=b[1] {
            for x in a[0]..=b[0] {
                lists[z * wide + x].push(i);
            }
        }
    }
    let shapes = 2 + lists.len() + lists.iter().map(|l| l.len().div_ceil(4)).sum::<usize>();
    let mut out = vec![
        Vec4::new(
            (low[0] * SQUARE) as f32,
            (low[1] * SQUARE) as f32,
            wide as f32,
            deep as f32,
        ),
        Vec4::splat((1. / SQUARE) as f32),
    ];
    let mut next = 2 + lists.len();
    for list in &lists {
        out.push(Vec4::new(next as f32, list.len() as f32, 0., 0.));
        next += list.len().div_ceil(4);
    }
    for four in lists.iter().flat_map(|list| list.chunks(4)) {
        let mut entry = Vec4::ZERO;
        for (k, i) in four.iter().enumerate() {
            entry[k] = (shapes + 3 * i) as f32;
        }
        out.push(entry);
    }
    for mark in marks {
        let (form, period, numbers) = mark.form.written();
        let (coat, colour, share) = match mark.coat {
            Coat::Paint { colour, left } => {
                // Roots keep the dark ones apart in 8 bits, and a float holds three of those.
                let [r, g, b] = colour.map(|c| (c.clamp(0., 1.).sqrt() * 255.).round());
                (0, r + 256. * (g + 256. * b), left)
            }
            Coat::Patch(share) => (1, 0., share),
            Coat::Tar(share) => (2, 0., share),
            Coat::Oil(share) => (3, 0., share),
        };
        out.push(Vec4::new(
            (form + 4 * coat) as f32,
            colour,
            share,
            period as f32,
        ));
        let [a, b, c, d, e, f, g, h] = numbers.map(|v| v as f32);
        out.extend([Vec4::new(a, b, c, d), Vec4::new(e, f, g, h)]);
    }
    out
}

/// The list as rows of a texture. Compute passes with buffers of their own share this group, and
/// a card needs to have no more than eight storage buffers for one of them.
const ROW: u32 = 1024;
pub(crate) fn upload(gpu: &Gpu, marks: &[Mark]) -> TextureView {
    let mut list = written(marks);
    let rows = (list.len() as u32).div_ceil(ROW);
    list.resize((rows * ROW) as usize, Vec4::ZERO);
    let texture = gpu.device.create_texture_with_data(
        &gpu.queue,
        &TextureDescriptor {
            label: Some("Marks on asphalt"),
            size: Extent3d {
                width: ROW,
                height: rows,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: TextureFormat::Rgba32Float,
            usage: TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        },
        util::TextureDataOrder::LayerMajor,
        bytemuck::cast_slice(&list),
    );
    texture.create_view(&Default::default())
}
pub(crate) fn entry(binding: u32) -> BindGroupLayoutEntry {
    let whole = TextureSampleType::Float { filterable: false };
    BindGroupLayoutEntry {
        visibility: ShaderStages::FRAGMENT | ShaderStages::COMPUTE,
        ..texture_entry(binding, whole, TextureViewDimension::D2)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar(ends: [[f64; 2]; 2]) -> Mark {
        Mark {
            form: Form::Bar { ends, width: 0.1 },
            coat: Coat::Tar(1.),
        }
    }

    /// Each square knows all shapes that reach into it, in their order.
    #[test]
    fn every_point_of_a_mark_finds_it_in_its_square() {
        let marks: Vec<_> = (0..60)
            .map(|i| {
                let a = f64::from(i);
                bar([
                    [a.sin() * 70., a * 9. - 400.],
                    [a.cos() * 70., a * 9. - 380.],
                ])
            })
            .collect();
        let data = written(&marks);
        let grid = data[0];
        let shapes = data.len() - 3 * marks.len();
        for (i, mark) in marks.iter().enumerate() {
            let Form::Bar { ends: [a, b], .. } = mark.form else {
                unreachable!()
            };
            for t in 0..=40 {
                let t = f64::from(t) / 40.;
                let at = [0, 1].map(|k| (a[k] + (b[k] - a[k]) * t) as f32);
                let x = ((at[0] - grid.x) * data[1].x).floor();
                let z = ((at[1] - grid.y) * data[1].x).floor();
                assert!(x >= 0. && z >= 0. && x < grid.z && z < grid.w);
                let list = data[2 + (z * grid.z + x) as usize];
                let found: Vec<_> = (0..list.y as usize)
                    .map(|k| data[list.x as usize + k / 4][k % 4] as usize)
                    .collect();
                assert!(found.contains(&(shapes + 3 * i)), "{i} at {at:?}");
                assert!(found.is_sorted());
            }
        }
    }
    #[test]
    fn no_marks_make_an_empty_grid() {
        assert_eq!(written(&[])[0], Vec4::ZERO);
    }
}
