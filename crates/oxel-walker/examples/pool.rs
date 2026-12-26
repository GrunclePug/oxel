//! `pool [scene]...`: somebody in 4 m of still water. Prints how they lie and what
//! pushes them, and writes a strip of stick figures from the side and from above
//! to `target/captures/walker`. Scenes: tread, crawl, sprint, naked, dive, stream,
//! beach, which goes down one in twelve.
use oxel_ground::{Contact, Ground, Location};
use oxel_systems::ground::Surface;
use oxel_walker::{Intent, Person, Shown, skeleton::Joint::*};
use std::fmt::Write;

const DEEP: f64 = 4.;

/// The way the water goes, and how steeply a beach comes up to its surface at 0.
struct Pool([f64; 2], f64);
impl Ground for Pool {
    fn sample(&self, _: f64, z: f64) -> Surface {
        let height = if self.1 > 0. {
            (DEEP - self.1 * z).max(0.)
        } else {
            0.
        };
        let long = 1_f64.hypot(self.1);
        let normal = if height > 0. {
            [0., 1. / long, self.1 / long]
        } else {
            [0., 1., 0.]
        };
        Surface {
            height,
            normal,
            water_depth: (DEEP - height).max(0.),
            water_velocity: self.0,
            ..Surface::default()
        }
    }
    fn apply(&mut self, _: Contact) {}
    fn stir(&mut self, _: [f64; 3], push: [f64; 3]) -> [f64; 3] {
        [push[0], 0., push[2]]
    }
}

fn figure(svg: &mut String, shown: &Shown, x: f64, y: f64) {
    let pose = shown.pose();
    let hips = pose.place.relative_to(Location::ZERO);
    for above in [false, true] {
        let p = |j: oxel_walker::skeleton::Joint| {
            let a = pose.joints[j as usize].at;
            if above {
                [a[2] * 100. + x, y + 170. - a[0] * 100.]
            } else {
                [a[2] * 100. + x, y - (hips[1] + a[1] - DEEP) * 100.]
            }
        };
        for (colour, bones) in [
            (
                "#999",
                vec![
                    (Pelvis, ThighR),
                    (ThighR, ShinR),
                    (ShinR, FootR),
                    (FootR, ToesR),
                    (Neck, UpperArmR),
                    (UpperArmR, ForearmR),
                    (ForearmR, HandR),
                    (HandR, FingersR),
                ],
            ),
            (
                "#111",
                vec![(Pelvis, Spine), (Spine, Chest), (Chest, Neck), (Neck, Head)],
            ),
            (
                "#c33",
                vec![
                    (Pelvis, ThighL),
                    (ThighL, ShinL),
                    (ShinL, FootL),
                    (FootL, ToesL),
                    (Neck, UpperArmL),
                    (UpperArmL, ForearmL),
                    (ForearmL, HandL),
                    (HandL, FingersL),
                ],
            ),
        ] {
            for (a, b) in bones {
                let ([x, y], [u, v]) = (p(a), p(b));
                writeln!(svg, r#"<line x1="{x:.1}" y1="{y:.1}" x2="{u:.1}" y2="{v:.1}" stroke="{colour}" stroke-width="4"/>"#).expect("a string takes any text");
            }
        }
        let [x, y] = p(Head);
        writeln!(svg, r##"<circle cx="{x:.1}" cy="{y:.1}" r="10" fill="none" stroke="#111" stroke-width="3"/>"##).expect("a string takes any text");
    }
}

fn main() {
    // Ticks per second, and when the dive starts.
    let set = |name: &str, usual: f64| {
        std::env::var(name).map_or(usual, |v| v.parse().expect("a number"))
    };
    let (dt, dives) = (1. / set("TICKS", 60.), set("DIVES", 16.));
    // Ticks for each row, and for each figure from a time on.
    let (rows, every) = (set("ROWS", 30.) as usize, set("EVERY", 8.) as usize);
    for scene in std::env::args().skip(1) {
        let beach = scene == "beach";
        let quiet = std::env::var("QUIET").is_ok();
        let mut pool = Pool(
            if scene == "stream" {
                [0.8, 0.]
            } else {
                [0.; 2]
            },
            if beach { 0.08 } else { 0. },
        );
        let mut who = Person::new(
            Location::ZERO.translated([0., if beach { DEEP } else { 0. }, 0.]),
            0.,
        );
        if scene == "naked" {
            who.build.clothes = 1.;
        }
        let mut svg = String::new();
        println!(
            "{scene}\n   t     z    hips   eyes     v     vy  tilt  below     trunk      arms      legs  power left"
        );
        let (mut from, mut turns, mut last) = (None, 0., 0.);
        let deep = scene == "dive";
        let long = if beach {
            60.
        } else if deep {
            32.
        } else {
            24.
        };
        let start = set("FROM", if deep { dives } else { 18. });
        for i in 0..(long / dt) as usize {
            let t = i as f64 * dt;
            who.intent = Intent {
                go: if scene != "tread" && (beach || t > 10.) {
                    [0., 1.]
                } else {
                    [0.; 2]
                },
                run: scene == "sprint",
                crouch: deep && (dives..dives + 4.).contains(&t),
                jump: deep && t > 25.,
                ..Intent::default()
            };
            who.meet(&mut pool, Location::ZERO, dt);
            let shown = who.shown();
            let Some(s) = who.swimming() else {
                if beach && i % rows == 0 {
                    let ([_, y, z], v) = (who.hips().relative_to(Location::ZERO), who.velocity());
                    println!(
                        "{t:5.2} {z:5.2} {:7.3} on foot, deep {:.2} {:5.2} {:5.2} falls {}",
                        y - DEEP,
                        0.08 * z,
                        v[2],
                        v[1],
                        who.books().falls
                    );
                }
                continue;
            };
            turns += (s.stroke - last).rem_euclid(1.);
            last = s.stroke;
            let z = who.hips().relative_to(Location::ZERO)[2];
            if t >= 17. && from.is_none() {
                from = Some((t, z, turns));
            }
            if t >= start && (i % every == 0) {
                let k = ((t - start) / dt / every as f64).round();
                if k < 24. {
                    figure(
                        &mut svg,
                        &shown,
                        130. + (k % 6.) * 230.,
                        120. + (k / 6.).floor() * if deep { 420. } else { 260. },
                    );
                }
            }
            if i % rows == 0 && !quiet {
                let y = who.hips().relative_to(Location::ZERO)[1] - DEEP;
                let eyes = who.eye().relative_to(Location::ZERO)[1] - DEEP;
                let v = who.velocity();
                let p = s.pushes;
                println!(
                    "{t:5.2} {z:5.2} {y:7.3} {eyes:6.3} {:5.2} {:6.2} {:5.1} {:5.2}  {:4.0} {:4.0} {:4.0} {:4.0} {:4.0} {:4.0} {:5.1} {:.2}",
                    v[2],
                    v[1],
                    s.tilt.to_degrees(),
                    s.below,
                    p[0][2],
                    p[0][1],
                    p[1][2] + p[2][2],
                    p[1][1] + p[2][1],
                    p[3][2] + p[4][2],
                    p[3][1] + p[4][1],
                    who.power(),
                    who.stamina()
                );
            }
        }
        if let Some((t, z, n)) = from {
            let time = long - t;
            let far = who.hips().relative_to(Location::ZERO)[2] - z;
            let rate = (turns - n) / time;
            println!(
                "speed {:.3} m/s, {:.1} strokes a minute, {:.2} m each",
                far / time,
                60. * rate,
                far / time / rate
            );
        }
        let b = who.books();
        let left: Vec<f64> = (0..3)
            .map(|k| {
                b.feet[k] + b.water[k] + b.wind[k] + b.weight[k] - who.mass() * who.velocity()[k]
            })
            .collect();
        println!("momentum left over {left:?}\n");
        std::fs::create_dir_all("target/captures/walker").expect("make target/captures/walker");
        let tall = if deep { 420 } else { 260 };
        let mut lines = String::new();
        for r in 0..4 {
            let y = 120 + r * tall;
            write!(
                lines,
                r##"<line x1="0" x2="1420" y1="{y}" y2="{y}" stroke="#48c" stroke-width="2"/>"##
            )
            .expect("a string takes any text");
        }
        std::fs::write(
            format!("target/captures/walker/pool-{scene}.svg"),
            format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="1420" height="{}"><rect width="100%" height="100%" fill="#fff"/>{lines}{svg}</svg>"##, 4 * tall + 20),
        )
        .expect("write the strip");
    }
}
