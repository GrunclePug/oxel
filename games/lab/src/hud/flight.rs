//! The instruments of a ship: a ball that shows how it lies and flies, what the
//! engines give, and what is left.
use super::{AMBER, DIM, INK, LINE, MINT, PAPER, bold, bounds, panel, text};
use crate::craft::ship::Dials;
use egui::{
    Align2 as A, Color32 as Color, Mesh, Painter, Pos2, Rect, Shape, Stroke, Ui, Vec2,
    epaint::Vertex, pos2, vec2,
};
use glam::DVec3;
use oxel_space::{Against, Limit, Nose};
use std::{f64::consts::PI, sync::LazyLock};

const RED: Color = Color::from_rgb(255, 104, 80);

struct BallMesh {
    dirs: Vec<DVec3>,
    offsets: Vec<Vec2>,
    indices: Vec<u32>,
}

static BALL_MESH: LazyLock<BallMesh> = LazyLock::new(|| {
    const RINGS: u32 = 14;
    const SPOKES: u32 = 48;
    let count = ((RINGS + 1) * SPOKES) as usize;
    let mut dirs = Vec::with_capacity(count);
    let mut offsets = Vec::with_capacity(count);
    let mut indices = Vec::with_capacity((RINGS * SPOKES * 6) as usize);
    for ring in 0..=RINGS {
        for spoke in 0..SPOKES {
            let (off, turn) = (
                0.5 * PI * f64::from(ring) / f64::from(RINGS),
                2. * PI * f64::from(spoke) / f64::from(SPOKES),
            );
            let way = DVec3::new(off.sin() * turn.cos(), off.cos(), off.sin() * turn.sin());
            let flat = vec2(-way.x as f32, way.z as f32);
            let flat = if flat.length() > 1e-6 {
                flat.normalized()
            } else {
                vec2(0., 0.)
            };
            dirs.push(way);
            offsets.push(flat * (off / (0.5 * PI)) as f32);
            if ring > 0 {
                let (a, b) = ((ring - 1) * SPOKES, ring * SPOKES);
                let next = (spoke + 1) % SPOKES;
                indices.extend([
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
    BallMesh {
        dirs,
        offsets,
        indices,
    }
});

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
fn format_climb(climb: f64) -> String {
    let climb = if climb.abs() < 0.05 { 0. } else { climb };
    if climb.abs() < 1e3 {
        format!("{climb:+.1} m/s")
    } else {
        format!("{climb:+.0} m/s")
    }
}
fn altitude_label(d: &Dials, high: bool) -> &'static str {
    if high {
        if d.has_sea {
            "Above the sea"
        } else {
            "Altitude"
        }
    } else {
        "Above the ground"
    }
}
fn speed_label(against: Against) -> &'static str {
    match against {
        Against::Orbit => "Speed in orbit",
        Against::Ground => "Ground speed",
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
fn short_nose(d: &Dials) -> &'static str {
    match d.nose {
        _ if d.auto => "Auto",
        Nose::Hover => "Hover",
        Nose::Free => "Hand",
        Nose::Ahead => "Pro",
        Nose::Back => "Retro",
        Nose::Up => "Up",
        Nose::Down => "Down",
        Nose::North | Nose::South | Nose::Toward { .. } => "Course",
    }
}
fn facts(d: &Dials) -> (Vec<String>, Vec<String>) {
    let i = &d.i;
    let mut aero = vec![format!("Feels {:.1} g", i.load)];
    if i.mach > 0.3 {
        aero.push(format!("Mach {:.1}", i.mach));
    }
    if i.heat > 0.4 {
        aero.push(format!("Skin {:.0}%", 100. * i.heat));
    }
    let mut nav = Vec::new();
    if i.altitude > 20e3 {
        let ground = d.radius;
        let top = if i.orbit.axis > 0. {
            metres(i.orbit.high - ground)
        } else {
            "away".into()
        };
        nav.push(format!("Orbit {} to {top}", metres(i.orbit.low - ground)));
    }
    if let Some(b) = i.brake {
        nav.push(if b.wait > 0. {
            format!("Brake in {}", seconds(b.wait))
        } else {
            "Brake now".into()
        });
    }
    (aero, nav)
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

/// Unit directions of N/E/S/W on the local horizon, in ship axes (+Z ahead, +X left).
fn cardinal_dirs(up: DVec3, heading: f64) -> [(&'static str, DVec3); 4] {
    let ref_axis = if (DVec3::Z - up * up.z).length_squared() > 0.04 {
        DVec3::Z
    } else {
        DVec3::Y
    };
    let ahead_h = (ref_axis - up * ref_axis.dot(up)).normalize_or(DVec3::Z);
    let right_h = ahead_h.cross(up).normalize_or(DVec3::NEG_X);
    [("N", 0.0_f64), ("E", 0.5 * PI), ("S", PI), ("W", 1.5 * PI)].map(|(label, bearing)| {
        let rel = bearing - heading;
        (label, ahead_h * rel.cos() + right_h * rel.sin())
    })
}

fn format_heading(heading: f64) -> String {
    format!(
        "HDG {:03}°",
        heading.to_degrees().rem_euclid(360.).round() as u32 % 360
    )
}

/// The half of all directions that the nose points into, from behind it. The
/// distance from the middle is the angle to the nose, and left is left.
fn ball(p: &Painter, d: &Dials, middle: Pos2, radius: f32) {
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
    let grid = &*BALL_MESH;
    let mut mesh = Mesh {
        vertices: Vec::with_capacity(grid.dirs.len()),
        indices: grid.indices.clone(),
        ..Default::default()
    };
    for (way, offset) in grid.dirs.iter().zip(&grid.offsets) {
        let rise = way.dot(d.i.up).clamp(-1., 1.).asin();
        let sky = (rise / 0.03).clamp(-1., 1.) as f32 * 0.5 + 0.5;
        let tone = 1. - 0.35 * (rise.abs() / (0.5 * PI)) as f32;
        let mix = |a: f32, b: f32| ((a + (b - a) * sky) * tone) as u8;
        let color = Color::from_rgb(mix(118., 72.), mix(84., 132.), mix(56., 178.));
        mesh.vertices.push(Vertex {
            pos: middle + *offset * radius,
            uv: egui::epaint::WHITE_UV,
            color,
        });
    }
    p.add(Shape::mesh(mesh));
    // Lines at 30 and 60 degrees over and under the horizon, and the horizon.
    let up = d.i.up;
    let side = up.any_orthonormal_vector();
    let other = up.cross(side);
    for rise in [-60_f64, -30., 0., 30., 60.] {
        let (s, c) = rise.to_radians().sin_cos();
        let stroke = if rise == 0. {
            Stroke::new(1.6, PAPER)
        } else {
            Stroke::new(1., Color::from_white_alpha(70))
        };
        let mut run = Vec::new();
        for k in 0..=72 {
            let (y, x) = (PI * f64::from(k) / 36.).sin_cos();
            let (off, pt) = onto(up * s + (side * x + other * y) * c);
            if off < 0.5 * PI {
                run.push(pt);
            } else if run.len() >= 2 {
                p.add(Shape::line(std::mem::take(&mut run), stroke));
            } else {
                run.clear();
            }
        }
        if run.len() >= 2 {
            p.add(Shape::line(run, stroke));
        }
    }
    // Cardinal markers on the horizon ring.
    for (label, dir) in cardinal_dirs(up, d.heading) {
        let (off, pt) = onto(dir);
        if off <= 0.505 * PI {
            let delta = pt - middle;
            let limit = radius - 7.5;
            let at = if delta.length() > limit {
                middle + delta.normalized() * limit
            } else {
                pt
            };
            let colour = if label == "N" { AMBER } else { PAPER };
            p.rect_filled(
                Rect::from_center_size(at, vec2(12., 12.)),
                3,
                INK.gamma_multiply(0.65),
            );
            bold(p, at, A::CENTER_CENTER, label, 9.5, colour);
        }
    }
    if d.i.speed > 0.3 {
        for (way, sign) in [(d.i.ahead, 1.), (-d.i.ahead, -1.)] {
            let (off, at) = onto(way);
            let color = if sign > 0. { MINT } else { RED };
            if off > 0.5 * PI {
                let delta = at - middle;
                let dir = if delta.length() > 1e-4 {
                    delta.normalized()
                } else {
                    vec2(0., -1.)
                };
                let tip = middle + dir * (radius - 2.);
                let perp = vec2(-dir.y, dir.x);
                let base = middle + dir * (radius - 9.);
                p.add(Shape::convex_polygon(
                    vec![tip, base + perp * 4.5, base - perp * 4.5],
                    color,
                    Stroke::NONE,
                ));
                continue;
            }
            let stroke = Stroke::new(1.8, color);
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
        let why = if d.ground_capped {
            held(Limit::Ground)
        } else {
            held(i.limit)
        };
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
            format_climb(i.climb),
            14.,
            PAPER,
        );
        let low = format!(
            "Along {:.1}   Fuel {:.0}%   {}",
            left.hypot(ahead),
            100. * d.fuel[1],
            short_nose(d)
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
    let (w, h) = (364., 200.);
    let r = bounds(x, bottom - h, w, h);
    panel(ui, r, "flight");
    let p = ui.painter();
    let ball_cx = r.right() - 74.;
    ball(p, d, pos2(ball_cx, r.top() + 72.), 58.);
    let mode_text = match d.auto_phase {
        Some(phase) => format!("Autopilot · {phase}"),
        None => nose(d).to_owned(),
    };
    text(
        p,
        pos2(ball_cx, r.top() + 141.),
        A::CENTER_CENTER,
        mode_text,
        11.5,
        if d.auto { AMBER } else { PAPER },
    );
    text(
        p,
        pos2(ball_cx, r.top() + 155.),
        A::CENTER_CENTER,
        format_heading(d.heading),
        10.,
        DIM,
    );

    let number = |k: usize, name: &str, value: String, colour: Color| {
        let at = pos2(
            x + 12. + 104. * (k % 2) as f32,
            r.top() + 12. + 36. * (k / 2) as f32,
        );
        text(p, at, A::LEFT_TOP, name, 10.5, DIM);
        bold(p, at + vec2(0., 13.), A::LEFT_TOP, value, 16., colour);
    };
    number(
        0,
        altitude_label(d, high),
        metres(if high { i.altitude } else { i.height }),
        PAPER,
    );
    // Faster down than the legs stand, near the ground.
    let hard = i.climb < -3.5 && i.height < -2.2 * i.climb;
    number(
        1,
        "Up",
        format_climb(i.climb),
        if hard { RED } else { PAPER },
    );
    if high {
        number(
            2,
            speed_label(i.against),
            format!("{:.0} m/s", i.speed),
            PAPER,
        );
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
    let bar =
        |k: usize, name: &str, share: f64, mark: Option<f64>, value: String, colour: Color| {
            let y = r.top() + 92. + 17. * k as f32;
            text(p, pos2(x + 12., y), A::LEFT_CENTER, name, 10.5, DIM);
            let whole = bounds(x + 54., y - 3., 96., 6.);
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
            if let Some(t) = mark {
                let tx = whole.left() + whole.width() * t.clamp(0., 1.) as f32;
                p.rect_filled(bounds(tx - 1., y - 5., 2., 10.), 1, PAPER);
            }
            text(p, pos2(x + 157., y), A::LEFT_CENTER, value, 10.5, PAPER);
        };
    bar(
        0,
        "Thrust",
        thrust / most,
        d.throttle,
        format!("{:.2} g", thrust / (d.mass.max(1.) * 9.80665)),
        AMBER,
    );
    bar(
        1,
        "Fuel",
        d.fuel[1],
        None,
        format!("{:.0} t", d.fuel[0] / 1e3),
        if d.fuel[1] < 0.1 { RED } else { MINT },
    );
    bar(
        2,
        "Small",
        i.full[1],
        None,
        format!("{:.1} t", i.fuel[1] / 1e3),
        if i.full[1] < 0.1 { RED } else { MINT },
    );

    let (aero, nav) = facts(d);
    let heat_color = if i.heat > 0.8 { RED } else { PAPER };
    if nav.is_empty() {
        text(
            p,
            pos2(x + 12., r.bottom() - 31.),
            A::LEFT_CENTER,
            aero.join("   "),
            11.,
            heat_color,
        );
    } else {
        text(
            p,
            pos2(x + 12., r.bottom() - 48.),
            A::LEFT_CENTER,
            aero.join("   "),
            11.,
            heat_color,
        );
        text(
            p,
            pos2(x + 12., r.bottom() - 31.),
            A::LEFT_CENTER,
            nav.join("   "),
            11.,
            PAPER,
        );
    }
    let mut state = vec![
        if d.legs { "Legs out" } else { "Legs in" }.to_owned(),
        d.about.to_owned(),
    ];
    if d.stages > 0 {
        state.insert(0, format!("Stages {}", d.stages));
    }
    if !time.is_empty() {
        state.push(time);
    }
    text(
        p,
        pos2(x + 12., r.bottom() - 14.),
        A::LEFT_CENTER,
        state.join("   "),
        10.5,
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

#[cfg(test)]
mod tests {
    use super::*;
    use oxel_ground::systems::Time;
    use oxel_space::{Instruments, Orbit};

    fn sample_dials() -> Dials {
        let i = Instruments {
            about: 0,
            height: 25e3,
            altitude: 25e3,
            climb: -0.02,
            over: [0., 0.],
            against: Against::Orbit,
            speed: 2500.,
            ahead: DVec3::Z,
            up: DVec3::Y,
            push: DVec3::Y,
            orbit: Orbit {
                axis: 6500e3,
                round: 0.015,
                low: 6400e3,
                high: 6600e3,
                period: 5200.,
                to_low: 0.,
                to_high: 2600.,
                tilt: 0.,
            },
            arrival: None,
            brake: None,
            fuel: [0., 0.],
            full: [1., 1.],
            reserve: 1000.,
            hover: 10.,
            load: 3.4,
            mach: 7.2,
            press: 100.,
            heat: 0.85,
            warp: 1.,
            limit: Limit::None,
        };
        Dials {
            i,
            home: crate::craft::ship::home::home(),
            chart: 0,
            time: Time(0),
            ground: 0,
            away: true,
            waits: false,
            radius: 6371e3,
            mass: 50_000.,
            has_sea: false,
            nose: Nose::Free,
            auto: false,
            auto_phase: None,
            throttle: None,
            thrust: [0., 1.],
            fuel: [0., 1.],
            tilt: 0.,
            heading: 0.,
            legs: false,
            stages: 0,
            stands: false,
            about: "Moon",
            warp: 1.,
            ground_capped: false,
            said: vec![],
        }
    }

    #[test]
    fn climb_snaps_negative_zero() {
        assert_eq!(format_climb(-0.02), "+0.0 m/s");
        assert_eq!(format_climb(-0.0), "+0.0 m/s");
        assert_eq!(format_climb(0.04), "+0.0 m/s");
        assert_eq!(format_climb(-1.2), "-1.2 m/s");
    }

    #[test]
    fn altitude_label_checks_has_sea() {
        let mut d = sample_dials();
        assert_eq!(altitude_label(&d, true), "Altitude");
        d.has_sea = true;
        assert_eq!(altitude_label(&d, true), "Above the sea");
        assert_eq!(altitude_label(&d, false), "Above the ground");
    }

    #[test]
    fn facts_preserve_skin_percent_above_20km() {
        let d = sample_dials();
        let (aero, nav) = facts(&d);
        assert!(aero.iter().any(|s| s.contains("Skin 85%")), "{aero:?}");
        assert!(aero.iter().any(|s| s.contains("Mach 7.2")), "{aero:?}");
        assert!(nav.iter().any(|s| s.starts_with("Orbit ")), "{nav:?}");
    }

    #[test]
    fn navball_cardinals_match_compass_on_spawn() {
        // Spawning facing +Z (HDG 180°, South): S ahead (+Z), N behind (-Z),
        // E left (+X), W right (-X).
        let dirs = cardinal_dirs(DVec3::Y, PI);
        let expect = [
            ("N", DVec3::NEG_Z),
            ("E", DVec3::X),
            ("S", DVec3::Z),
            ("W", DVec3::NEG_X),
        ];
        for ((got_l, got_d), (want_l, want_d)) in dirs.iter().zip(&expect) {
            assert_eq!(got_l, want_l);
            assert!(
                (*got_d - *want_d).length() < 1e-9,
                "{got_l}: got {got_d}, want {want_d}"
            );
        }
        assert_eq!(format_heading(PI), "HDG 180°");
        assert_eq!(format_heading(0.0), "HDG 000°");
        assert_eq!(format_heading(2. * PI - 1e-4), "HDG 000°");
    }
}
