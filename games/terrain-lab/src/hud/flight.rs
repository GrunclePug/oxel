//! The instruments of a ship: a ball that shows how it lies and flies, what the
//! engines give, and what is left.
use super::{AMBER, DIM, INK, LINE, MINT, PAPER, bold, bounds, panel, text};
use crate::craft::ship::Dials;
use egui::{
    Align2 as A, Color32 as Color, Mesh, Painter, Pos2, Shape, Stroke, Ui, epaint::Vertex, pos2,
    vec2,
};
use glam::DVec3;
use std::f64::consts::PI;
use terrain_space::{Limit, Nose};

const RED: Color = Color::from_rgb(255, 104, 80);

/// Metres as somebody reads them at a glance.
fn metres(m: f64) -> String {
    match m.abs() {
        a if a < 0.05 => "0.0 m".into(),
        a if a < 100. => format!("{m:.1} m"),
        a if a < 10e3 => format!("{m:.0} m"),
        a if a < 1e6 => format!("{:.1} km", m / 1e3),
        _ => format!("{:.0} km", m / 1e3),
    }
}
fn seconds(s: f64) -> String {
    let s = s.max(0.) as u64;
    if s < 3600 {
        format!("{}:{:02}", s / 60, s % 60)
    } else {
        format!("{} h {:02}", s / 3600, s / 60 % 60)
    }
}
fn nose(d: &Dials) -> &'static str {
    match d.nose {
        _ if d.auto => "Autopilot",
        Nose::Hover => "Hover",
        Nose::Free => "By hand",
        Nose::Ahead => "Nose along the speed",
        Nose::Back => "Nose against the speed",
        Nose::Up => "Nose up",
        Nose::Down => "Nose down",
        Nose::North | Nose::South | Nose::Toward { .. } => "Nose on its course",
    }
}
/// Why time runs no faster.
fn held(limit: Limit) -> &'static str {
    match limit {
        Limit::None => "",
        Limit::Ground => "near the ground",
        Limit::Air => "in the air",
        Limit::Engine => "engines run",
        Limit::Turning => "it turns",
        Limit::Company => "a stage is near",
        Limit::Brake => "brake soon",
        Limit::Arrival => "arrival soon",
        Limit::Unknown => "looking ahead",
    }
}

/// The half of all directions that the nose points into, from behind it. The
/// distance from the middle is the angle to the nose, and left is left.
fn ball(p: &Painter, d: &Dials, middle: Pos2, radius: f32) {
    const RINGS: u32 = 14;
    const SPOKES: u32 = 48;
    let onto = |way: DVec3| {
        let off = way.y.clamp(-1., 1.).acos();
        let flat = vec2(-way.x as f32, way.z as f32);
        let flat = if flat.length() > 1e-6 {
            flat.normalized()
        } else {
            vec2(0., 0.)
        };
        (off, middle + flat * radius * (off / (0.5 * PI)) as f32)
    };
    let mut mesh = Mesh::default();
    for ring in 0..=RINGS {
        for spoke in 0..SPOKES {
            let (off, turn) = (
                0.5 * PI * f64::from(ring) / f64::from(RINGS),
                2. * PI * f64::from(spoke) / f64::from(SPOKES),
            );
            let way = DVec3::new(off.sin() * turn.cos(), off.cos(), off.sin() * turn.sin());
            let rise = way.dot(d.i.up).clamp(-1., 1.).asin();
            let sky = (rise / 0.03).clamp(-1., 1.) as f32 * 0.5 + 0.5;
            let tone = 1. - 0.35 * (rise.abs() / (0.5 * PI)) as f32;
            let mix = |a: f32, b: f32| ((a + (b - a) * sky) * tone) as u8;
            let color = Color::from_rgb(mix(118., 72.), mix(84., 132.), mix(56., 178.));
            mesh.vertices.push(Vertex {
                pos: onto(way).1,
                uv: egui::epaint::WHITE_UV,
                color,
            });
            if ring > 0 {
                let (a, b) = ((ring - 1) * SPOKES, ring * SPOKES);
                let next = (spoke + 1) % SPOKES;
                mesh.indices.extend([
                    a + spoke,
                    b + spoke,
                    b + next,
                    a + spoke,
                    b + next,
                    a + next,
                ]);
            }
        }
    }
    p.add(Shape::mesh(mesh));
    // Lines at 30 and 60 degrees over and under the horizon, and the horizon.
    let up = d.i.up;
    let side = up.any_orthonormal_vector();
    let other = up.cross(side);
    for rise in [-60_f64, -30., 0., 30., 60.] {
        let (s, c) = rise.to_radians().sin_cos();
        let line: Vec<_> = (0..=72)
            .map(|k| {
                let (y, x) = (PI * f64::from(k) / 36.).sin_cos();
                onto(up * s + (side * x + other * y) * c)
            })
            .collect();
        let stroke = if rise == 0. {
            Stroke::new(1.6, PAPER)
        } else {
            Stroke::new(1., Color::from_white_alpha(70))
        };
        for pair in line.windows(2).filter(|w| w.iter().all(|e| e.0 < 0.5 * PI)) {
            p.line_segment([pair[0].1, pair[1].1], stroke);
        }
    }
    if d.i.speed > 0.3 {
        for (way, sign) in [(d.i.ahead, 1.), (-d.i.ahead, -1.)] {
            let (off, at) = onto(way);
            if off > 0.5 * PI {
                continue;
            }
            let stroke = Stroke::new(1.8, if sign > 0. { MINT } else { RED });
            p.circle_stroke(at, 6., stroke);
            if sign > 0. {
                for arm in [vec2(1., 0.), vec2(-1., 0.), vec2(0., -1.)] {
                    p.line_segment([at + arm * 6., at + arm * 11.], stroke);
                }
            } else {
                p.line_segment([at + vec2(-4., -4.), at + vec2(4., 4.)], stroke);
                p.line_segment([at + vec2(-4., 4.), at + vec2(4., -4.)], stroke);
            }
        }
    }
    // The nose.
    for (a, b) in [
        ((-15., 0.), (-5., 0.)),
        ((-5., 0.), (0., 5.)),
        ((0., 5.), (5., 0.)),
        ((5., 0.), (15., 0.)),
    ] {
        p.line_segment(
            [middle + vec2(a.0, a.1), middle + vec2(b.0, b.1)],
            Stroke::new(2., AMBER),
        );
    }
    p.circle_stroke(middle, radius, Stroke::new(1.5, LINE));
}

/// Over the lower left corner of the screen.
pub fn dials(ui: &Ui, d: &Dials, x: f32, bottom: f32, compact: bool) {
    let i = &d.i;
    let high = i.altitude > 60e3;
    let [left, ahead] = i.over;
    let (thrust, most) = (d.thrust[0], d.thrust[1].max(1.));
    let time = if d.warp > 1. {
        let why = held(i.limit);
        if why.is_empty() {
            format!("Time ×{:.0}", i.warp)
        } else {
            format!("Time ×{:.0} of {:.0}, {why}", i.warp, d.warp)
        }
    } else {
        String::new()
    };
    if compact {
        let r = bounds(x, bottom - 58., 208., 58.);
        panel(ui, r, "flight");
        let p = ui.painter();
        bold(
            p,
            pos2(x + 12., r.top() + 16.),
            A::LEFT_CENTER,
            metres(i.height),
            14.,
            PAPER,
        );
        bold(
            p,
            pos2(r.right() - 12., r.top() + 16.),
            A::RIGHT_CENTER,
            format!("{:+.1} m/s", i.climb),
            14.,
            PAPER,
        );
        let low = format!(
            "Along {:.1}   Fuel {:.0}%   {}",
            left.hypot(ahead),
            100. * d.fuel[1],
            nose(d)
        );
        text(
            p,
            pos2(x + 12., r.top() + 41.),
            A::LEFT_CENTER,
            low,
            11.,
            DIM,
        );
        return;
    }
    let (w, h) = (396., 186.);
    let r = bounds(x, bottom - h, w, h);
    panel(ui, r, "flight");
    let p = ui.painter();
    ball(p, d, pos2(r.right() - 82., r.top() + 84.), 68.);
    text(
        p,
        pos2(r.right() - 82., r.bottom() - 17.),
        A::CENTER_CENTER,
        nose(d),
        12.,
        if d.auto { AMBER } else { PAPER },
    );

    let number = |k: usize, name: &str, value: String, colour: Color| {
        let at = pos2(
            x + 14. + 112. * (k % 2) as f32,
            r.top() + 13. + 38. * (k / 2) as f32,
        );
        text(p, at, A::LEFT_TOP, name, 11., DIM);
        bold(p, at + vec2(0., 13.), A::LEFT_TOP, value, 17., colour);
    };
    number(
        0,
        if high {
            "Above the sea"
        } else {
            "Above the ground"
        },
        metres(if high { i.altitude } else { i.height }),
        PAPER,
    );
    // Faster down than the legs stand, near the ground.
    let hard = i.climb < -3. && i.height < -5. * i.climb;
    number(
        1,
        "Up",
        if i.climb.abs() < 1e3 {
            format!("{:+.1} m/s", i.climb)
        } else {
            format!("{:+.0} m/s", i.climb)
        },
        if hard { RED } else { PAPER },
    );
    if high {
        number(2, "Speed in orbit", format!("{:.0} m/s", i.speed), PAPER);
        number(3, "Still to give", format!("{:.0} m/s", i.reserve), PAPER);
    } else {
        let along = left.hypot(ahead);
        number(
            2,
            "Along",
            if along < 1e3 {
                format!("{along:.1} m/s")
            } else {
                format!("{along:.0} m/s")
            },
            PAPER,
        );
        number(
            3,
            "Lean",
            format!("{:.0}°", d.tilt.to_degrees()),
            if d.tilt > 0.35 && i.height < 50. {
                RED
            } else {
                PAPER
            },
        );
    }
    let bar = |k: usize, name: &str, share: f64, value: String, colour: Color| {
        let y = r.top() + 98. + 17. * k as f32;
        text(p, pos2(x + 14., y), A::LEFT_CENTER, name, 11., DIM);
        let whole = bounds(x + 60., y - 3., 100., 6.);
        p.rect_filled(whole, 2, LINE);
        p.rect_filled(
            bounds(
                whole.left(),
                whole.top(),
                whole.width() * share.clamp(0., 1.) as f32,
                6.,
            ),
            2,
            colour,
        );
        text(p, pos2(x + 168., y), A::LEFT_CENTER, value, 11., PAPER);
    };
    bar(
        0,
        "Thrust",
        thrust / most,
        format!("{:.2} g", thrust / d.weight.max(1.) * d.gravity / 9.80665),
        AMBER,
    );
    bar(
        1,
        "Fuel",
        d.fuel[1],
        format!("{:.0} t", d.fuel[0] / 1e3),
        if d.fuel[1] < 0.1 { RED } else { MINT },
    );
    bar(
        2,
        "Small",
        i.full[1],
        format!("{:.1} t", i.fuel[1] / 1e3),
        if i.full[1] < 0.1 { RED } else { MINT },
    );

    let mut facts = vec![format!("Feels {:.1} g", i.load)];
    if i.mach > 0.3 {
        facts.push(format!("Mach {:.1}", i.mach));
    }
    if i.heat > 0.4 {
        facts.push(format!("Skin {:.0}%", 100. * i.heat));
    }
    if i.altitude > 20e3 {
        let ground = d.radius;
        let top = if i.orbit.axis > 0. {
            metres(i.orbit.high - ground)
        } else {
            "away".into()
        };
        facts = vec![format!("Orbit {} to {top}", metres(i.orbit.low - ground))];
    }
    if let Some(b) = i.brake {
        facts.push(if b.wait > 0. {
            format!("Brake in {}", seconds(b.wait))
        } else {
            "Brake now".into()
        });
    }
    text(
        p,
        pos2(x + 14., r.bottom() - 32.),
        A::LEFT_CENTER,
        facts.join("    "),
        12.,
        if i.heat > 0.8 { RED } else { PAPER },
    );
    let mut state = vec![
        if d.legs { "Legs out" } else { "Legs in" }.to_owned(),
        d.about.to_owned(),
    ];
    if d.stages > 0 {
        state.insert(0, format!("Stages {}", d.stages));
    }
    if !time.is_empty() {
        state = vec![time];
    }
    text(
        p,
        pos2(x + 14., r.bottom() - 15.),
        A::LEFT_CENTER,
        state.join("    "),
        11.,
        DIM,
    );

    // What has just happened, over the panel.
    let fresh = d.said.iter().filter(|s| s.1 < 8.);
    for (k, (what, ago)) in fresh.rev().enumerate() {
        let y = r.top() - 18. - 25. * k as f32;
        let fade = ((8. - ago) / 2.).clamp(0., 1.) as f32;
        let font = egui::FontId::proportional(13.);
        let line = p.layout_no_wrap(what.clone(), font, PAPER.gamma_multiply(fade));
        let back = bounds(x, y - 11., line.size().x + 20., 22.);
        p.rect_filled(back, 5, INK.gamma_multiply(0.8 * fade));
        p.galley(pos2(x + 10., y - 0.5 * line.size().y), line, PAPER);
    }
}
