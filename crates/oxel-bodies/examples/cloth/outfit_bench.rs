//! Benchmarks dynamic outdoor garments (`Outfit`) at Player, Nearby and Far LODs
//! using Linux per-thread CPU `schedstat`, and optionally renders a raytraced
//! swim-and-sun drying film when given an output directory.
#[path = "draw/mod.rs"]
mod draw;

use glam::{DQuat, DVec3, Vec3A};
use oxel_bodies::cloth::garment::{
    BONE_FOOT_L, BONE_FOOT_R, BONE_PELVIS, BONE_SHIN_L, BONE_SHIN_R, BONE_SPINE, BONE_THIGH_L,
    BONE_THIGH_R, PERSON_BONES, standing_person_frames,
};
use oxel_bodies::cloth::{Fabric, Form, Frame, Outfit, OutfitEnv, OutfitLod, OutfitSpec, Solid};

use std::time::Instant;

fn cpu_ns() -> Option<u64> {
    let raw = std::fs::read_to_string("/proc/thread-self/schedstat").ok()?;
    raw.split_whitespace().next()?.parse().ok()
}

fn time_ms(f: impl FnOnce()) -> f64 {
    let cpu0 = cpu_ns();
    let wall0 = Instant::now();
    f();
    if let (Some(t0), Some(t1)) = (cpu0, cpu_ns()) {
        t1.saturating_sub(t0) as f64 * 1e-6
    } else {
        wall0.elapsed().as_secs_f64() * 1e3
    }
}

fn walking_frames(origin: DVec3, t: f64) -> [Frame; PERSON_BONES] {
    let mut f = standing_person_frames(origin, 0.);
    let stride = (5.0 * t).sin();
    let bob = 0.025 * (10.0 * t).cos();
    for frame in &mut f {
        frame.at.y += bob;
    }
    f[BONE_PELVIS].turn = DQuat::from_rotation_y(0.12 * stride);
    f[BONE_SPINE].turn = DQuat::from_rotation_x(0.06 * stride);
    f[BONE_THIGH_L].turn = DQuat::from_rotation_x(0.38 * stride);
    f[BONE_THIGH_R].turn = DQuat::from_rotation_x(-0.38 * stride);
    f[BONE_SHIN_L].turn = DQuat::from_rotation_x((0.35 * (-stride)).max(0.));
    f[BONE_SHIN_R].turn = DQuat::from_rotation_x((0.35 * stride).max(0.));
    f[BONE_FOOT_L].turn = f[BONE_SHIN_L].turn;
    f[BONE_FOOT_R].turn = f[BONE_SHIN_R].turn;
    f
}

fn bench_lod(name: &str, lod: OutfitLod) {
    let rest = standing_person_frames(DVec3::ZERO, 0.);
    let mut outfit = Outfit::person(&rest, Fabric::shell(), OutfitSpec::default());
    let env = OutfitEnv {
        wind: Vec3A::new(6.0, 0., 2.0),
        sun_wm2: 800.,
        ..OutfitEnv::default()
    };
    let dt = 1. / 60.;
    // Warmup 30 ticks.
    for step in 1..=30 {
        let f = walking_frames(DVec3::ZERO, step as f64 * f64::from(dt));
        outfit.tick(&f, dt, &env, lod);
        let _ = outfit.lay_hem(0.);
        let _ = outfit.lay_hood(0.);
    }
    let ticks = 240usize;
    let total_ms = time_ms(|| {
        for step in 31..=(30 + ticks) {
            let f = walking_frames(DVec3::ZERO, step as f64 * f64::from(dt));
            outfit.tick(&f, dt, &env, lod);
            if lod != OutfitLod::Far {
                let _ = outfit.lay_hem(0.);
                let _ = outfit.lay_hood(0.);
            }
        }
    });
    let avg = total_ms / ticks as f64;
    let mut lay = 0.0;
    if lod != OutfitLod::Far {
        lay = time_ms(|| {
            for _ in 0..ticks {
                let _ = outfit.lay_hem(0.);
                let _ = outfit.lay_hood(0.);
            }
        }) / ticks as f64;
    }
    println!(
        "outfit {name:<6}: avg={avg:.3} ms/tick (sim={:.3} ms, lay={lay:.3} ms)",
        (avg - lay).max(0.),
    );
}

fn render_swim_and_sun(out: &str) {
    std::fs::create_dir_all(out).expect("create output dir");
    let rest = standing_person_frames(DVec3::ZERO, 0.);
    let mut outfit = Outfit::person(&rest, Fabric::cotton(), OutfitSpec::default());
    // Speed up drying slightly so a 4-second film shows full soak -> heavy wet droop -> dry in sun.
    outfit.hem.wet_params.dry_rate = 0.14;
    outfit.hood.wet_params.dry_rate = 0.14;
    let dt = 1. / 60.;
    let look = draw::Look {
        from: DVec3::new(1.35, 1.35, 1.85),
        to: DVec3::new(0.0, 1.05, 0.0),
        wide: 44.,
    };
    let floor = Solid::fixed(Form::Floor, DVec3::ZERO);
    // Phase 1 (ticks 1..=60): wading/swimming in water (`water_level = 1.48 m`).
    // Phase 2 (ticks 61..=240): emerging onto sunny windy shore (`sun_wm2 = 950`, `wind = 5 m/s`).
    for step in 1..=240 {
        let t = step as f64 * f64::from(dt);
        let in_water = step <= 60;
        let frames = walking_frames(DVec3::ZERO, t);
        let env = OutfitEnv {
            wind: Vec3A::new(5.0, 0., 1.5),
            water_level: in_water.then_some(1.48),
            water_flow: Vec3A::new(0.4, 0., 0.),
            humidity: 0.003,
            temp_k: 298.15,
            sun_wm2: if in_water { 200. } else { 950. },
            ..OutfitEnv::default()
        };
        outfit.tick(&frames, dt, &env, OutfitLod::Player);
        if step % 8 == 0 {
            let mut solids = outfit.rig.solids().to_vec();
            solids.push(floor.clone());
            draw::picture(
                &[&outfit.hem, &outfit.hood],
                &solids,
                &look,
                [640, 360],
                &format!("{out}/swim_sun_{step:03}.png"),
            );
        }
    }
    println!(
        "swim_and_sun done: final hem_wet={:.3} hood_wet={:.3}",
        outfit.hem_wetness(),
        outfit.hood_wetness()
    );
}

fn main() {
    bench_lod("player", OutfitLod::Player);
    bench_lod("nearby", OutfitLod::Nearby);
    bench_lod("far", OutfitLod::Far);
    if let Some(out) = std::env::args().nth(1) {
        render_swim_and_sun(&out);
    }
}
