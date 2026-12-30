//! GPU packing for fetch-limited wind waves and their upwind lee-shelter grid.
use crate::frame::Frame;
use glam::Vec4;
use oxel_ground::{
    Location,
    sky::wind::Flow,
    wind_sea::{LEE_SIDE, WindSea},
};

/// Pack the shared [`WindSea`], upwind [`LeeMap`](oxel_ground::wind_sea::LeeMap)
/// (1 KiB inline `u8` grid — zero extra texture bindings), and [`Flow`] gusts into `frame`
/// with `f64`-anchored phases.
pub(crate) fn describe(
    frame: &mut Frame,
    sea: &WindSea,
    flow: &Flow,
    anchor: Location,
    time_s: f64,
    lag_s: f64,
) {
    let flow = flow.rewound(lag_s);
    let packed = sea.pack_gpu(anchor, time_s);
    for (dst, src) in frame.wind_waves.iter_mut().zip(packed.components) {
        *dst = Vec4::from_array(src);
    }
    let lee_meta = if let Some(lee) = &sea.lee
        && lee.side == LEE_SIDE
        && lee.shelter.len() == LEE_SIDE * LEE_SIDE
    {
        let words = lee.shelter.as_chunks::<4>().0.as_chunks::<4>().0;
        for (row, four) in frame.lee_grid.iter_mut().zip(words) {
            *row = four.map(u32::from_le_bytes);
        }
        let [ox, _, oz] = lee.origin.relative_to(anchor);
        let width = lee.side as f64 * lee.spacing_m;
        Vec4::new(ox as f32, oz as f32, (1. / width) as f32, lee.side as f32)
    } else {
        Vec4::ZERO
    };
    let drift = flow.way();
    let drift_along = (drift[0] * sea.wind_dir[0] + drift[1] * sea.wind_dir[1]).rem_euclid(1800.);
    frame.wind_meta = [
        Vec4::from_array(packed.wind_meta),
        Vec4::from_array(packed.spec_meta),
        lee_meta,
        Vec4::new(drift_along as f32, time_s.rem_euclid(3600.) as f32, 0., 0.),
    ];
    let gusts = flow.gust_phases(anchor);
    frame.wind_gusts = [
        Vec4::new(gusts[0], gusts[1], gusts[2], gusts[3]),
        Vec4::new(gusts[4], gusts[5], gusts[6], gusts[7]),
    ];
}
