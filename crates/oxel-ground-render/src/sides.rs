//! Shading for a ray that hit a resident cube. The caller binds the side
//! lookup to the same snapshot, address and signed face as the hit. No ray
//! needs to load a missing average or change the resolution of the world.
use crate::crowd::SurfaceMean;

/// Include the material's own highlight width in the second moment before
/// combining materials. This is the inverse of crowd_rough in crowd.wgsl.
/// Use the same tangent frame for every sample on a given face.
pub fn material(mut surface: SurfaceMean, roughness: f32, relief: f32) -> SurfaceMean {
    surface.slope = surface.slope.map(|v| v * relief);
    surface.square = surface.square * relief * relief + 2. * roughness.powi(4);
    surface
}

/// Perceptual roughness of a mean of [material] samples, including the
/// variation between their slopes. Resolve only once, after filtering.
pub fn roughness(surface: SurfaceMean) -> f32 {
    (0.5 * surface.spread()).min(1.).sqrt().sqrt()
}

/// Read a face of a 16-cell brick. `cell` is the hit in full-resolution
/// cells, `axis` is its normal axis, and `width` is the ray cone diameter
/// there (distance times angular width divided by the full cell pitch).
/// The resident stride is already reflected in the fallback material.
///
/// `read` takes the aligned low corner and edge in cells of a subcube on
/// this face. A missing entry falls back to the actual hit. For an interior
/// hit with no face, use the material directly.
pub fn sample(
    hit: SurfaceMean,
    cell: [u32; 3],
    axis: usize,
    ray: [f32; 3],
    width: f32,
    mut read: impl FnMut([u32; 3], u32) -> Option<SurfaceMean>,
) -> SurfaceMean {
    if width.is_nan() || width <= 0. || ray[axis] == 0. || !ray.iter().all(|x| x.is_finite()) {
        return hit;
    }
    // Projection stretches only along the ray's tangent. Avoid replacing
    // a narrow grazing footprint with a square as wide as its long axis.
    let length = ray.iter().map(|x| x * x).sum::<f32>().sqrt();
    let long = (width * length / ray[axis].abs()).min(16.);
    let edge = 1 << (width.clamp(1., 16.) as u32).ilog2();
    if edge == 1 && long < 2. {
        return hit;
    }
    // The width can lie anywhere between two stored levels. Use
    // the actual tile edge as the maximum space between oblique taps,
    // or the taps can land on opposite sides of the hit without seeing it.
    let taps = if length > 1.5 * ray[axis].abs() {
        ((long / edge as f32).ceil() as usize).next_power_of_two()
    } else {
        1
    };
    if taps == 1 {
        return read(cell.map(|i| i / edge * edge), edge).unwrap_or(hit);
    }
    let mut tangent = ray;
    tangent[axis] = 0.;
    let span = tangent.iter().map(|x| x * x).sum::<f32>().sqrt();
    let mut samples = [SurfaceMean::default(); 16];
    for (i, out) in samples[..taps].iter_mut().enumerate() {
        let t = ((i as f32 + 0.5) / taps as f32 - 0.5) * long / span.max(f32::MIN_POSITIVE);
        let corner = std::array::from_fn(|k| {
            let at = cell[k] as f32 + 0.5 + tangent[k] * t;
            (at.clamp(0., 15.) as u32 / edge) * edge
        });
        *out = read(corner, edge).unwrap_or(hit);
    }
    // Equal area taps. Keep the covered colour and moments together.
    let mut n = taps;
    while n >= 4 {
        for i in 0..n / 4 {
            samples[i] = SurfaceMean::quarters(std::array::from_fn(|k| samples[4 * i + k]));
        }
        n /= 4;
    }
    if n == 2 {
        let [a, b] = [samples[0], samples[1]];
        SurfaceMean::quarters([a, b, a, b])
    } else {
        samples[0]
    }
}
