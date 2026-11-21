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

// A smooth transition between the two world-anchored lattices.
fn water_mip(level: f32, nearest: bool) -> vec2<f32> {
    let rho = 16.0 / exp2(floor(level + select(0.0, 0.5, nearest)));
    let blend = select(smoothstep(0.38, 0.62, fract(level)), 0.0, nearest);
    return vec2<f32>(rho, blend);
}

fn water_texel(uv: vec2<f32>, rho: f32, blend: f32) -> vec2<f32> {
    let fine = (floor(uv * rho) + 0.5) / rho;
    let coarse = (floor(uv * rho * 0.5) + 0.5) * 2.0 / rho;
    return mix(fine, coarse, blend);
}

struct WaterWaveSample {
    // Height, derivatives in the wave's plane, and radial derivative of the fade.
    shape: vec4<f32>,
    slope_variance: f32,
}

fn water_wave(kind: u32, amplitude: f32, uv: vec2<f32>, rel: vec2<f32>, tick: u32, subtick: f32, flow: u32, footprint: f32) -> WaterWaveSample {
    if amplitude <= 0.0 { return WaterWaveSample(vec4<f32>(0.0), 0.0); }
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
    let span = fade_range.y - fade_range.x;
    let t = clamp((distance - fade_range.x) / span, 0.0, 1.0);
    let fade = 1.0 - t * t * (3.0 - 2.0 * t);
    let retained = vec2<f32>(fade);
    var result = vec3<f32>(0.0);
    var variance = 0.0;
    for (var i = 0u; i < 3u; i++) {
        let wave = waves[i];
        let cycles = footprint * length(wave.frequency) / 128.0;
        let fundamental = 1.0 - smoothstep(0.17, 0.42, cycles);
        // The sharpened crest contributes a second harmonic. Its height
        // and slope must fade before that harmonic reaches Nyquist.
        let sharpness = crest * (1.0 - smoothstep(0.17, 0.42, 2.0 * cycles));
        if fade > 0.0 && fundamental > 0.0 {
            let step = select(wave.step, flow * u32(wave.frequency.x), kind == 3u);
            let travel = (f32(tick * step) + f32(bitcast<i32>(step)) * subtick) * (1.0 / 4294967296.0);
            let phase = fract(dot(wave.frequency, fract(uv / 128.0)) - travel) * WAVE_TAU;
            let s = sin(phase);
            let h = fundamental * s + sharpness * (s * s - 0.5);
            let slope = cos(phase) * (fundamental + 2.0 * sharpness * s) * (WAVE_TAU / 128.0);
            result += wave.weight * vec3<f32>(h, slope * wave.frequency);
        }
        // Each sinusoidal slope contributes half its squared amplitude.
        // Transfer the power lost to both filters into the specular lobe.
        let filtered = retained * vec2<f32>(fundamental, sharpness);
        let k = wave.weight * WAVE_TAU / 128.0;
        variance += 0.5 * k * k * dot(wave.frequency, wave.frequency)
            * (1.0 + crest * crest - dot(filtered, filtered));
    }
    return WaterWaveSample(
        amplitude * vec4<f32>(result * fade, -6.0 * t * (1.0 - t) / span * result.x),
        amplitude * amplitude * max(variance, 0.0)
    );
}
