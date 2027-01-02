//! End-to-end walker garment integration test: articulated `Rig`, cylindrical `Sheet::tube`
//! jacket hem with `Pin::fixed`, knit hood sheet, and `Strands` (pack straps + boot laces)
//! walking and turning in a 10 m/s crosswind across 15, 60, and 240 Hz, followed by a
//! 500 m rigid relocation.
use glam::{DQuat, DVec3, Vec3A};
use oxel_bodies::cloth::{
    Bone, Cloth, Fabric, Frame, Pin, Rig, Sheet, StrandPin, StrandSpec, Strands, Weave, place::MOST,
};

const G: Vec3A = Vec3A::new(0., -9.81, 0.);
const AIR_DENSITY: f32 = 1.2;

/// Frames: 0 = torso/pelvis, 1 = left thigh, 2 = right thigh, 3 = left boot, 4 = right boot.
fn walker_frames(t: f64, origin: DVec3, base_yaw: f64) -> [Frame; 5] {
    let walk_speed = 1.3;
    let yaw = base_yaw + 0.35 * (0.6 * t).sin();
    let root_rot = DQuat::from_rotation_y(yaw);
    let forward = root_rot * DVec3::Z;
    let bob = 0.03 * (2. * std::f64::consts::TAU * 1.0 * t).sin();
    let root = origin + forward * (walk_speed * t) + DVec3::Y * (1.0 + bob);

    let phase = std::f64::consts::TAU * 1.0 * t;
    let swing = 0.35 * phase.sin();

    let torso = Frame {
        at: root,
        turn: root_rot,
    };
    let hip_l = root + root_rot * DVec3::new(-0.11, -0.08, 0.);
    let hip_r = root + root_rot * DVec3::new(0.11, -0.08, 0.);
    let thigh_l_rot = root_rot * DQuat::from_rotation_x(swing);
    let thigh_r_rot = root_rot * DQuat::from_rotation_x(-swing);
    let thigh_l = Frame {
        at: hip_l,
        turn: thigh_l_rot,
    };
    let thigh_r = Frame {
        at: hip_r,
        turn: thigh_r_rot,
    };
    let knee_l = hip_l + thigh_l_rot * DVec3::new(0., -0.44, 0.);
    let knee_r = hip_r + thigh_r_rot * DVec3::new(0., -0.44, 0.);
    let boot_l = Frame {
        at: knee_l + thigh_l_rot * DVec3::new(0., -0.42, 0.),
        turn: thigh_l_rot,
    };
    let boot_r = Frame {
        at: knee_r + thigh_r_rot * DVec3::new(0., -0.42, 0.),
        turn: thigh_r_rot,
    };
    [torso, thigh_l, thigh_r, boot_l, boot_r]
}

fn build_rig() -> Rig {
    let bones = vec![
        // 0: torso capsule
        Bone::capsule(
            0,
            DVec3::new(0., -0.05, 0.),
            DVec3::new(0., 0.42, 0.),
            0.16,
            0.35,
        ),
        // 1: left thigh
        Bone::capsule(
            1,
            DVec3::new(0., -0.02, 0.),
            DVec3::new(0., -0.40, 0.),
            0.085,
            0.35,
        ),
        // 2: right thigh
        Bone::capsule(
            2,
            DVec3::new(0., -0.02, 0.),
            DVec3::new(0., -0.40, 0.),
            0.085,
            0.35,
        ),
        // 3: left boot
        Bone::capsule(
            3,
            DVec3::new(0., 0., -0.06),
            DVec3::new(0., 0., 0.12),
            0.055,
            0.4,
        ),
        // 4: right boot
        Bone::capsule(
            4,
            DVec3::new(0., 0., -0.06),
            DVec3::new(0., 0., 0.12),
            0.055,
            0.4,
        ),
    ];
    Rig::new(bones)
}

#[test]
fn walker_jacket_hood_and_strands_survive_wind_rates_and_relocation() {
    let wind = Vec3A::new(10., 0., 0.);
    let shell = Fabric::shell();
    let knit = Fabric::knit();

    for hz in [15u32, 60, 240] {
        let dt = 1. / hz as f32;
        let frames0 = walker_frames(0., DVec3::ZERO, 0.);
        let mut rig = build_rig();
        rig.snap(&frames0);
        let (torso_mid, torso_turn) = rig.bone_world_pose(&frames0, 0);

        // Closed cylindrical jacket hem around torso/hips: 28 columns x 6 rows, 5 cm cells
        // (1.40 m circumference, radius ~0.223 m clearing torso 0.16 m and hips 0.195 m).
        let around = 28usize;
        let along = 6usize;
        let cell = 0.05;
        let tube_radius = around as f64 * cell / std::f64::consts::TAU;
        let hem_sheet = Sheet::tube(around, along, cell, &shell);
        let mut jacket = Cloth::new(Weave::new(hem_sheet, shell), |p| {
            let theta = p.x / (around as f64 * cell) * std::f64::consts::TAU;
            let row_drop = p.y + 0.5 * (along as f64 - 1.) * cell; // 0 at waist, 0.25 at hem
            let local = DVec3::new(
                tube_radius * theta.cos(),
                0.02 - row_drop,
                tube_radius * theta.sin(),
            );
            frames0[0].at + frames0[0].turn * local
        });
        jacket.set_self_collide(false);
        for k in 0..jacket.x.len() {
            if jacket.weave.light[k] > 0. {
                jacket.weave.speed.z[k] = 1.3;
            }
        }
        jacket.air.density = AIR_DENSITY;
        for k in 0..jacket.x.len() {
            jacket.air.wind.set(k, wind);
        }
        // Lock top waist ring (j = 0) rigidly to torso bone via `Pin::fixed`.
        for i in 0..around {
            let k = jacket.weave.at(i, 0);
            let arm = (torso_turn.inverse() * (jacket.x[k] - torso_mid)).as_vec3a();
            jacket.pins.push(Pin::fixed(k, 0, arm));
        }

        // Knit hood draped behind the upper torso.
        let hood_sheet = Sheet::rectangle([7, 6], 0.04, &knit);
        let mut hood = Cloth::new(Weave::new(hood_sheet, knit), |p| {
            let drop = p.y + 0.5 * 5. * 0.04;
            let local = DVec3::new(p.x, 0.44 - drop, -0.18 - 0.1 * drop);
            frames0[0].at + frames0[0].turn * local
        });
        hood.set_self_collide(false);
        for k in 0..hood.x.len() {
            if hood.weave.light[k] > 0. {
                hood.weave.speed.z[k] = 1.3;
            }
        }
        hood.air.density = AIR_DENSITY;
        for k in 0..hood.x.len() {
            hood.air.wind.set(k, wind);
        }
        for i in 0..7 {
            let k = hood.weave.at(i, 0);
            let arm = (torso_turn.inverse() * (hood.x[k] - torso_mid)).as_vec3a();
            hood.pins.push(Pin::fixed(k, 0, arm));
        }

        // Strands: 2 pack straps on torso + 2 boot laces on boots.
        let specs = [
            StrandSpec::strap(9, 0.32),
            StrandSpec::strap(9, 0.32),
            StrandSpec::lace(10, 0.20, false),
            StrandSpec::lace(10, 0.20, false),
        ];
        let (boot_l_mid, boot_l_turn) = rig.bone_world_pose(&frames0, 3);
        let (boot_r_mid, boot_r_turn) = rig.bone_world_pose(&frames0, 4);
        let strap_l_top = frames0[0].at + DVec3::new(-0.12, 0.28, -0.17);
        let strap_r_top = frames0[0].at + DVec3::new(0.12, 0.28, -0.17);
        let lace_l_top = boot_l_mid + DVec3::new(0., 0.06, 0.);
        let lace_r_top = boot_r_mid + DVec3::new(0., 0.06, 0.);
        let mut strands = Strands::new(&specs, |s, k| {
            let d = f64::from(specs[s].rest_len) * k as f64;
            match s {
                0 => strap_l_top - DVec3::Y * d,
                1 => strap_r_top - DVec3::Y * d,
                2 => lace_l_top + DVec3::Z * d,
                _ => lace_r_top + DVec3::Z * d,
            }
        });
        strands.pin(StrandPin {
            strand: 0,
            node: 0,
            solid: 0,
            arm: (torso_turn.inverse() * (strap_l_top - torso_mid)).as_vec3a(),
        });
        strands.pin(StrandPin {
            strand: 1,
            node: 0,
            solid: 0,
            arm: (torso_turn.inverse() * (strap_r_top - torso_mid)).as_vec3a(),
        });
        strands.pin(StrandPin {
            strand: 2,
            node: 0,
            solid: 3,
            arm: (boot_l_turn.inverse() * (lace_l_top - boot_l_mid)).as_vec3a(),
        });
        strands.pin(StrandPin {
            strand: 3,
            node: 0,
            solid: 4,
            arm: (boot_r_turn.inverse() * (lace_r_top - boot_r_mid)).as_vec3a(),
        });

        let ticks = (2 * hz) as usize;
        let mut worst_seam_strain = 0f64;
        let mut worst_thigh_pen = 0f32;
        let mut worst_pin_err = 0f64;

        for tick in 1..=ticks {
            let t = tick as f64 / f64::from(hz);
            let frames = walker_frames(t, DVec3::ZERO, 0.);
            let solids = rig.advance(&frames, dt);
            jacket.tick(dt, MOST, G, solids);
            hood.tick(dt, MOST, G, solids);
            strands.tick(dt, MOST, G, wind, AIR_DENSITY, solids);

            assert!(jacket.x.iter().all(|x| x.is_finite()), "{hz} Hz jacket NaN");
            assert!(hood.x.iter().all(|x| x.is_finite()), "{hz} Hz hood NaN");
            for s in 0..4 {
                assert!(
                    strands.positions(s).iter().all(|x| x.is_finite()),
                    "{hz} Hz strand {s} NaN"
                );
            }

            // Check closing seam (column around-1 <-> column 0) stays closed (positive stretch).
            for j in 0..along {
                let a = jacket.x[jacket.weave.at(around - 1, j)];
                let b = jacket.x[jacket.weave.at(0, j)];
                worst_seam_strain = worst_seam_strain.max(a.distance(b) / cell - 1.);
            }

            // Check fixed waist pins track torso arc accurately.
            let (tm, tt) = rig.bone_world_pose(&frames, 0);
            for p in &jacket.pins {
                let target = tm + tt * p.arm.as_dvec3();
                worst_pin_err = worst_pin_err.max(jacket.x[p.point].distance(target));
            }

            // Check hem vertices clear both thigh capsules.
            for bone_idx in [1usize, 2] {
                let (bm, bt) = rig.bone_world_pose(&frames, bone_idx);
                let form = &rig.bones()[bone_idx].form;
                for i in 0..around {
                    for j in 1..along {
                        let x = jacket.x[jacket.weave.at(i, j)];
                        let own = (bt.inverse() * (x - bm)).as_vec3a();
                        let gap = form.gap(own, shell.thick as f32).0;
                        worst_thigh_pen = worst_thigh_pen.max(-gap);
                    }
                }
            }
        }
        assert!(
            worst_seam_strain < 0.10,
            "{hz} Hz: jacket closing seam stretched by {worst_seam_strain:.4}"
        );
        assert!(
            worst_pin_err < 1e-3,
            "{hz} Hz: fixed pin lagged by {worst_pin_err:.5} m"
        );
        assert!(
            worst_thigh_pen < 0.012,
            "{hz} Hz: jacket penetrated thigh by {worst_thigh_pen:.4} m"
        );

        // Relocate the walker 500 m away and rotate 1.2 rad: zero stretch spike!
        let last_t = ticks as f64 / f64::from(hz);
        let old_frames = walker_frames(last_t, DVec3::ZERO, 0.);
        let pivot = old_frames[0].at;
        let delta_pos = DVec3::new(400., 5., -300.);
        let delta_rot = DQuat::from_rotation_y(1.2);
        let pre_jacket_strain = jacket.weave.strain(&jacket.x).fold(0f64, f64::max);
        let pre_hood_strain = hood.weave.strain(&hood.x).fold(0f64, f64::max);
        let rot_wind = delta_rot.as_quat() * wind;
        jacket.transform(delta_pos, delta_rot, pivot);
        hood.transform(delta_pos, delta_rot, pivot);
        strands.transform(delta_pos, delta_rot, pivot);
        strands.reset_motion();
        for k in 0..jacket.x.len() {
            jacket.air.wind.set(k, rot_wind);
        }
        for k in 0..hood.x.len() {
            hood.air.wind.set(k, rot_wind);
        }

        let new_frames: [Frame; 5] = old_frames.map(|fr| Frame {
            at: pivot + delta_rot * (fr.at - pivot) + delta_pos,
            turn: (delta_rot * fr.turn).normalize(),
        });
        rig.snap(&new_frames);
        let solids = rig.advance(&new_frames, dt);
        jacket.tick(dt, MOST, G, solids);
        hood.tick(dt, MOST, G, solids);
        strands.tick(dt, MOST, G, rot_wind, AIR_DENSITY, solids);

        let post_jacket_strain = jacket.weave.strain(&jacket.x).fold(0f64, f64::max);
        let post_hood_strain = hood.weave.strain(&hood.x).fold(0f64, f64::max);
        assert!(
            post_jacket_strain < (pre_jacket_strain + 0.04).max(0.08),
            "{hz} Hz: relocation spiked jacket strain from {pre_jacket_strain:.4} to {post_jacket_strain:.4}"
        );
        assert!(
            post_hood_strain < (pre_hood_strain + 0.04).max(0.08),
            "{hz} Hz: relocation spiked hood strain from {pre_hood_strain:.4} to {post_hood_strain:.4}"
        );
        for s in 0..4 {
            assert!(
                strands.strain(s) < 0.05,
                "{hz} Hz: relocation spiked strand {s} strain to {:.4}",
                strands.strain(s)
            );
        }
    }
}
