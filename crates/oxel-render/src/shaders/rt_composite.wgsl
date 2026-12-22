// The ray-traced tier's ambient occlusion handoff,
// appended to `composite.wgsl` in `Tier::Rt` only (`rt::composite_source`).
// `rt_ao_tex` stores `(open, w)` in `Rg8Unorm`: `open` is the unoccluded ray
// share `[0, 1]` and `w` is the continuous handoff weight computed in the
// shading pass (`0` = SSAO only, `1` = RTAO only, skipping SSAO taps).
@group(0) @binding(12) var rt_ao_tex: texture_2d<f32>;

fn composite_ao(pix: vec2<i32>, center: vec3<f32>, n: vec3<f32>, mask: u32) -> f32 {
    let _mask = mask;
    let sample = textureLoad(rt_ao_tex, pix, 0).rg;
    let w = sample.g;
    if w <= 0.0 {
        return ssao(center, n);
    }
    let rtao = clamp(1.0 - comp.fog2.w * (1.0 - sample.r) * SSAO_SCALE, 0.0, 1.0);
    if w >= 1.0 {
        return rtao;
    }
    return mix(ssao(center, n), rtao, w);
}
