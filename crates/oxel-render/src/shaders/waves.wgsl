// Matches oxel_core::water::waves. Coordinates repeat every 128 metres.
struct Wave {
    frequency: vec2<f32>,
    step: u32,
    weight: f32,
}

const OCEAN_WAVES = array(
    Wave(vec2<f32>(5.0, 1.0), 17895697u, 0.65),
    Wave(vec2<f32>(8.0, -3.0), 22369621u, 0.24),
    Wave(vec2<f32>(11.0, 7.0), 29826162u, 0.11),
);
const LAKE_WAVES = array(
    Wave(vec2<f32>(19.0, 13.0), 30422685u, 0.58),
    Wave(vec2<f32>(26.0, 24.0), 43546544u, 0.28),
    Wave(vec2<f32>(34.0, -11.0), 50704475u, 0.14),
);
const RIVER_WAVES = array(
    Wave(vec2<f32>(21.0, 4.0), 0u, 0.54),
    Wave(vec2<f32>(33.0, -8.0), 0u, 0.31),
    Wave(vec2<f32>(43.0, 11.0), 0u, 0.15),
);
const WAVE_TAU = 6.283185307179586;

// Height, derivatives in the wave's plane, and radial derivative of the fade.
fn water_wave(kind: u32, amplitude: f32, uv: vec2<f32>, rel: vec2<f32>, tick: u32, subtick: f32, flow: u32, footprint: f32) -> vec4<f32> {
    if amplitude <= 0.0 { return vec4<f32>(0.0); }
    var waves = OCEAN_WAVES;
    var crest = 0.24;
    var fade_range = vec2<f32>(28.0, 112.0);
    if kind == 2u {
        waves = LAKE_WAVES;
        crest = 0.10;
        fade_range = vec2<f32>(12.0, 42.0);
    }
    if kind == 3u {
        waves = RIVER_WAVES;
        crest = 0.12;
        fade_range = vec2<f32>(14.0, 48.0);
    }
    let distance = length(rel);
    if distance >= fade_range.y { return vec4<f32>(0.0); }
    let span = fade_range.y - fade_range.x;
    let t = clamp((distance - fade_range.x) / span, 0.0, 1.0);
    let fade = 1.0 - t * t * (3.0 - 2.0 * t);
    var result = vec3<f32>(0.0);
    for (var i = 0u; i < 3u; i++) {
        let wave = waves[i];
        let step = select(wave.step, flow * u32(wave.frequency.x), kind == 3u);
        let travel = (f32(tick * step) + f32(bitcast<i32>(step)) * subtick) * (1.0 / 4294967296.0);
        let phase = fract(dot(wave.frequency, fract(uv / 128.0)) - travel) * WAVE_TAU;
        let s = sin(phase);
        let cycles = footprint * length(wave.frequency) / 128.0;
        let fundamental = 1.0 - smoothstep(0.17, 0.42, cycles);
        // The sharpened crest contributes a second harmonic. Its height
        // and slope must fade before that harmonic reaches Nyquist.
        let sharpness = crest * (1.0 - smoothstep(0.17, 0.42, 2.0 * cycles));
        let h = fundamental * s + sharpness * (s * s - 0.5);
        let slope = cos(phase) * (fundamental + 2.0 * sharpness * s) * (WAVE_TAU / 128.0);
        result += wave.weight * vec3<f32>(h, slope * wave.frequency);
    }
    return amplitude * vec4<f32>(result * fade, -6.0 * t * (1.0 - t) / span * result.x);
}
