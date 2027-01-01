//! Renders software-raytraced visual proof of wet cloth, realistic fabric tearing,
//! and walker garment patterns (`Sheet::skirt` + `Sheet::hood`) into a target folder.
#[path = "draw/mod.rs"]
mod draw;
use glam::{DQuat, DVec3, Vec3A};
use oxel_bodies::cloth::{Cloth, Fabric, Form, Frame, Pin, Rig, Sheet, Solid, Weave};

const DT: f32 = 1. / 60.;
const MOST: f32 = 1. / 240.;
const G: Vec3A = Vec3A::new(0., -9.81, 0.);

fn render_wet_vs_dry(out: &str) {
    let f = Fabric::cotton();
    let make = |x_off: f64, soak: f32, half_dip: bool| {
        let cut = Weave::new(Sheet::rectangle([15, 19], 0.06, &f), f);
        let mut c = Cloth::new(cut, |p| DVec3::new(x_off + p.x, 1.15 - p.y, 0.0));
        c.air.density = 1.2;
        c.air.wind.z.fill(3.8);
        if soak > 0. {
            c.soak(soak);
        } else if half_dip {
            for j in 11..19 {
                for i in 0..15 {
                    c.set_wet(c.weave.at(i, j), 1.0);
                }
            }
        }
        for i in 0..15 {
            let k = c.weave.at(i, 0);
            c.pins.push(Pin::fixed(k, 0, c.x[k].as_vec3a()));
        }
        c
    };
    let mut dry = make(-0.65, 0.0, false);
    let mut half = make(0.0, 0.0, true);
    let mut wet = make(0.65, 1.0, false);
    let mut solids = [
        Solid::fixed(Form::None, DVec3::ZERO),
        Solid::fixed(Form::Floor, DVec3::ZERO),
    ];
    let look = draw::Look {
        from: DVec3::new(1.85, 1.45, 3.6),
        to: DVec3::new(0.0, 1.20, 0.25),
        wide: 44.,
    };
    for step in 1..=180 {
        let t = step as f32 * DT;
        let gust = 2.6 + 0.9 * (2.5 * t).sin();
        dry.air.wind.z.fill(gust);
        half.air.wind.z.fill(gust);
        wet.air.wind.z.fill(gust);
        dry.tick(DT, MOST, G, &mut solids);
        half.tick(DT, MOST, G, &mut solids);
        wet.tick(DT, MOST, G, &mut solids);
        if step % 6 == 0 {
            draw::picture(
                &[&dry, &half, &wet],
                &solids[1..],
                &look,
                [640, 360],
                &format!("{out}/wet_vs_dry_{step:03}.png"),
            );
        }
    }
    println!(
        "wet_vs_dry done: dry_tip_z={:.3} half_tip_z={:.3} wet_tip_z={:.3}",
        dry.x[dry.weave.at(7, 18)].z,
        half.x[half.weave.at(7, 18)].z,
        wet.x[wet.weave.at(7, 18)].z
    );
}

fn render_tearing_banner(out: &str) {
    let f = Fabric {
        strength: [260., 260.],
        ..Fabric::cotton()
    };
    let cut = Weave::new(Sheet::rectangle([17, 17], 0.07, &f), f);
    let mut c = Cloth::new(cut, |p| DVec3::new(p.x, 1.25 - p.y, 0.0));
    c.air.density = 1.2;
    c.air.wind.z.fill(7.0);
    // Seed a central notch at the bottom edge so tension zips upward into fluttering flaps.
    c.tear_link(7, 16, 0);
    c.tear_link(7, 15, 0);
    let mut solids = [
        Solid::fixed(Form::None, DVec3::ZERO),
        Solid::fixed(Form::None, DVec3::ZERO),
        Solid::fixed(Form::Floor, DVec3::ZERO),
    ];
    for j in 0..17 {
        let l = c.weave.at(0, j);
        let r = c.weave.at(16, j);
        c.pins.push(Pin::fixed(l, 0, c.x[l].as_vec3a()));
        c.pins.push(Pin::fixed(r, 1, c.x[r].as_vec3a()));
    }
    let look = draw::Look {
        from: DVec3::new(0.35, 1.45, 3.8),
        to: DVec3::new(0.0, 1.20, 0.25),
        wide: 44.,
    };
    draw::picture(
        &[&c],
        &solids[2..],
        &look,
        [640, 384],
        &format!("{out}/tear_000.png"),
    );
    for step in 1..=150 {
        let pull = if step <= 90 { 0.08 } else { 0.0 };
        solids[0].speed = Vec3A::new(-pull, 0., 0.);
        solids[1].speed = Vec3A::new(pull, 0., 0.);
        c.tick(DT, MOST, G, &mut solids);
        solids[0].at += solids[0].speed.as_dvec3() * f64::from(DT);
        solids[1].at += solids[1].speed.as_dvec3() * f64::from(DT);
        if step % 5 == 0 {
            draw::picture(
                &[&c],
                &solids[2..],
                &look,
                [640, 384],
                &format!("{out}/tear_{step:03}.png"),
            );
        }
    }
    println!(
        "tearing_banner done: torn_links={} topo_rev={}",
        c.torn_link_count(),
        c.topology_revision()
    );
}

fn render_walker_garments(out: &str) {
    let mut rig = Rig::from_capsules(
        [
            (0, DVec3::new(0., -0.08, 0.), DVec3::new(0., 0.08, 0.), 0.14),
            (1, DVec3::new(0., 0.0, 0.), DVec3::new(0., 0.22, 0.), 0.15),
            (
                2,
                DVec3::new(-0.08, -0.34, 0.),
                DVec3::new(-0.08, -0.02, 0.),
                0.085,
            ),
            (
                3,
                DVec3::new(0.08, -0.34, 0.),
                DVec3::new(0.08, -0.02, 0.),
                0.085,
            ),
        ],
        0.3,
    );
    let frames = |t: f64| {
        let stride = (4.0 * t).sin();
        [
            Frame {
                at: DVec3::new(0., 1.0, 0.),
                turn: DQuat::from_rotation_y(0.15 * stride),
            },
            Frame {
                at: DVec3::new(0., 1.18, 0.),
                turn: DQuat::from_rotation_x(0.08 * stride),
            },
            Frame {
                at: DVec3::new(0., 0.96, 0.),
                turn: DQuat::from_rotation_x(0.35 * stride),
            },
            Frame {
                at: DVec3::new(0., 0.96, 0.),
                turn: DQuat::from_rotation_x(-0.35 * stride),
            },
        ]
    };
    let f0 = frames(0.);
    rig.snap(&f0);
    let shell = Fabric::shell();
    let around = 20;
    let along = 7;
    let (top_r, bot_r, h) = ([0.18, 0.15], [0.23, 0.19], 0.30);
    let skirt = Sheet::skirt(around, along, top_r, bot_r, h, &shell);
    let mut jacket = Cloth::new(Weave::new(skirt, shell), |flat| {
        let j = ((flat.y / h) * (along - 1) as f64)
            .round()
            .clamp(0., (along - 1) as f64) as usize;
        let t = j as f64 / (along - 1) as f64;
        let rx = top_r[0] * (1. - t) + bot_r[0] * t;
        let rz = top_r[1] * (1. - t) + bot_r[1] * t;
        let theta = flat.x / (0.5 * (rx + rz)).max(0.1);
        DVec3::new(rx * theta.cos(), 1.08 - flat.y, rz * theta.sin())
    });
    jacket.air.wind.x.fill(6.0);
    let (p0, q0) = rig.bone_world_pose(&f0, 0);
    let (p1, q1) = rig.bone_world_pose(&f0, 1);
    for i in 0..around {
        let k = jacket.weave.at(i, 0);
        let x = jacket.x[k];
        jacket.pins.push(Pin::fixed_blended(
            k,
            0,
            (q0.inverse() * (x - p0)).as_vec3a(),
            1,
            (q1.inverse() * (x - p1)).as_vec3a(),
            0.5,
        ));
    }
    let look = draw::Look {
        from: DVec3::new(1.1, 1.25, 1.35),
        to: DVec3::new(0.0, 0.95, 0.0),
        wide: 42.,
    };
    for step in 1..=90 {
        let f = frames(step as f64 * f64::from(DT));
        let solids = rig.advance(&f, DT);
        jacket.tick(DT, MOST, G, solids);
        if step % 3 == 0 {
            let mut scene_solids = solids.to_vec();
            scene_solids.push(Solid::fixed(Form::Floor, DVec3::ZERO));
            draw::picture(
                &[&jacket],
                &scene_solids,
                &look,
                [720, 432],
                &format!("{out}/garment_{step:03}.png"),
            );
        }
    }
    println!("walker_garments done");
}

fn main() {
    let out = std::env::args().nth(1).expect("output folder");
    std::fs::create_dir_all(&out).expect("create output folder");
    render_wet_vs_dry(&out);
    render_tearing_banner(&out);
    render_walker_garments(&out);
}
