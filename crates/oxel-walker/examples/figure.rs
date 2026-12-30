//! Pictures of the person on foot, without a window.
//!
//! `cargo run --release -p oxel-walker --features draw --example figure -- <folder> [shot,shot]`
//!
//! Writes one picture for each shot and `sheet.png` with all of them. With
//! `--cost` it measures what one person adds to a frame of 2560 by 1440, and
//! `--mesh <file.glb>` shows another person than the bundled ones. `--suit`
//! puts the pressure suit on. Use `--base-body` for the reference in shorts. `--style <folder>` draws with the hooks of a style
//! (`light.wgsl`, `sky.wgsl` and so on), and `--glide` writes ten frames of each
//! shot from a camera that creeps sideways, to look for flicker.
//! `--seats <file>` takes the actual seat poses from clothes_fitting_poses
//! and leaves the vehicles out of the picture so the shoulders are visible.
use anyhow::{Context, Result};
use glam::{DQuat, DVec3, EulerRot};
use oxel_ground::{Column, Domain, Location, Mesh};
use oxel_ground_render::{
    Gpu, Meter, Renderer, Scene, Settings, Style, Sun, camera::Orbit, offscreen,
};
use oxel_walker::{
    draw::{Figure, Look, Outfit},
    skeleton::{FINGERS, JOINTS, Joint, PARENTS, PERSON, Placed, Pose},
};
use std::{collections::BTreeMap, f64::consts::PI, path::Path};

const SIZE: [u32; 2] = [1200, 1200];

/// Compact gravelly dirt with some grass-free unevenness, in metres.
fn yard([x, z]: [f64; 2]) -> Column {
    let bumps = 0.05 * (0.31 * x + 0.4 * (0.23 * z).sin()).sin() * (0.27 * z + 0.6).cos();
    let hill = 3. * (-((x + 26.).powi(2) + (z - 38.).powi(2)) / 260.).exp();
    Column {
        height: bumps + hill,
        soil: [0.03, 0.12, 0.1, 0.],
        compaction: 0.6,
        moisture: 0.06,
        ..Column::default()
    }
}

/// Turns of the joints in degrees, about X (pitch), Y (yaw) and Z (roll) of
/// the parent. A positive pitch leans or swings forward to the back.
type Turns = Vec<(Joint, [f64; 3])>;

/// Forward kinematics with the lowest point of the soles on the ground.
fn posed(place: Location, turns: &Turns) -> Pose {
    let mut joints = [Placed {
        at: [0.; 3],
        turn: [0., 0., 0., 1.],
    }; JOINTS];
    for i in 0..JOINTS {
        let local = turns
            .iter()
            .find(|(j, _)| *j as usize == i)
            .map_or([0.; 3], |t| t.1);
        let [x, y, z] = local.map(f64::to_radians);
        let local = DQuat::from_euler(EulerRot::YXZ, y, x, z);
        let head = DVec3::from(PERSON.heads[i]);
        let (at, turn) = match PARENTS[i] {
            None => (head, local),
            Some(p) => {
                let up = DQuat::from_array(joints[p as usize].turn);
                let arm = head - DVec3::from(PERSON.heads[p as usize]);
                (DVec3::from(joints[p as usize].at) + up * arm, up * local)
            }
        };
        joints[i] = Placed {
            at: at.to_array(),
            turn: turn.to_array(),
        };
    }
    let mut sole = f64::INFINITY;
    for (joint, z) in [
        (Joint::FootL, -0.08),
        (Joint::FootR, -0.08),
        (Joint::ToesL, 0.05),
        (Joint::ToesR, 0.05),
    ] {
        let p = joints[joint as usize];
        let down = DVec3::new(0., -PERSON.heads[joint as usize][1], z);
        sole = sole.min(p.at[1] + (DQuat::from_array(p.turn) * down).y);
    }
    for j in &mut joints {
        j.at[1] -= sole;
    }
    Pose { place, joints }
}

/// The same turns for both sides, mirrored.
fn both(left: Joint, right: Joint, [x, y, z]: [f64; 3]) -> [(Joint, [f64; 3]); 2] {
    [(left, [x, y, z]), (right, [x, -y, -z])]
}

fn stand() -> Turns {
    use Joint::*;
    let mut t: Turns = vec![(Chest, [2., 0., 0.]), (Head, [-2., 0., 0.])];
    t.extend(both(ThighL, ThighR, [-2., 5., 2.]));
    t.extend(both(ShinL, ShinR, [4., 0., 0.]));
    t.extend(both(FootL, FootR, [-2., 0., -2.]));
    t.extend(both(UpperArmL, UpperArmR, [3., 0., -8.]));
    t.extend(both(ForearmL, ForearmR, [-6., 0., 0.]));
    t
}
fn walk() -> Turns {
    use Joint::*;
    vec![
        (Pelvis, [3., -6., 0.]),
        (Spine, [1., 4., 0.]),
        (Chest, [1., 8., 0.]),
        (Head, [-4., -6., 0.]),
        (ThighL, [-29., 6., 0.]),
        (ShinL, [6., 0., 0.]),
        (FootL, [9., 0., 0.]),
        (ThighR, [16., 6., 0.]),
        (ShinR, [14., 0., 0.]),
        (FootR, [4., 0., 0.]),
        (ToesR, [-30., 0., 0.]),
        (UpperArmL, [24., 0., 0.]),
        (ForearmL, [-14., 0., 0.]),
        (UpperArmR, [-22., 0., 0.]),
        (ForearmR, [-28., 0., 0.]),
    ]
}
fn crouch() -> Turns {
    use Joint::*;
    let mut t: Turns = vec![
        (Pelvis, [22., 0., 0.]),
        (Spine, [14., 0., 0.]),
        (Chest, [12., 0., 0.]),
        (Head, [-35., 0., 0.]),
    ];
    t.extend(both(ThighL, ThighR, [-128., 8., 10.]));
    t.extend(both(ShinL, ShinR, [122., 0., 0.]));
    t.extend(both(FootL, FootR, [-16., 0., 0.]));
    t.extend(both(UpperArmL, UpperArmR, [-62., 0., 6.]));
    t.extend(both(ForearmL, ForearmR, [-50., 0., 0.]));
    t
}
/// The left foot in the air with its toes 60 degrees down.
fn tipped() -> Turns {
    use Joint::*;
    let mut t = stand();
    t.retain(|t| !matches!(t.0, ThighL | ShinL | FootL));
    t.extend([
        (ThighL, [-30., 5., 2.]),
        (ShinL, [55., 0., 0.]),
        (FootL, [60., 0., 0.]),
    ]);
    t
}
fn arms_up() -> Turns {
    use Joint::*;
    let mut t = stand();
    t.retain(|(j, _)| !matches!(j, UpperArmL | UpperArmR | ForearmL | ForearmR));
    t.extend(both(ClavicleL, ClavicleR, [0., 0., 18.]));
    t.extend(both(UpperArmL, UpperArmR, [0., 0., 128.]));
    t.extend(both(ForearmL, ForearmR, [-20., 0., 0.]));
    t
}
/// Every finger as far as it goes.
fn fists() -> Turns {
    let mut t = stand();
    for finger in 0..FINGERS {
        for (k, bend) in [70., 95., 60.].into_iter().enumerate() {
            let [left, right] = [false, true].map(|right| Joint::finger(finger, k, right));
            // The thumb closes across the others.
            let turn = if finger == 0 {
                [[10., 25., -20.], [0., 40., -10.], [0., 45., 0.]][k]
            } else {
                [0., 0., -bend]
            };
            t.extend(both(left, right, turn));
        }
    }
    t
}
fn arms_ahead() -> Turns {
    use Joint::*;
    let mut t = stand();
    t.retain(|(j, _)| !matches!(j, UpperArmL | UpperArmR | ForearmL | ForearmR));
    t.extend(both(UpperArmL, UpperArmR, [-88., 0., -10.]));
    t.extend(both(ForearmL, ForearmR, [-8., 0., 0.]));
    t
}
/// The moment of a sprint with the widest step.
fn sprint() -> Turns {
    use Joint::*;
    vec![
        (Pelvis, [12., -8., 0.]),
        (Spine, [3., 5., 0.]),
        (Chest, [3., 12., 0.]),
        (Head, [-16., -9., 0.]),
        (ThighL, [-68., 4., 0.]),
        (ShinL, [72., 0., 0.]),
        (FootL, [-6., 0., 0.]),
        (ThighR, [18., 4., 0.]),
        (ShinR, [22., 0., 0.]),
        (FootR, [22., 0., 0.]),
        (ToesR, [-24., 0., 0.]),
        (UpperArmL, [48., 0., -4.]),
        (ForearmL, [-88., 0., 0.]),
        (UpperArmR, [-34., 0., 6.]),
        (ForearmR, [-92., 0., 0.]),
    ]
}
/// Flat on the back.
fn lying() -> Turns {
    let mut t = stand();
    t.push((Joint::Pelvis, [-88., 0., 0.]));
    t
}
/// Elbows and hands turned to their limits.
fn wrung() -> Turns {
    use Joint::*;
    let mut t = stand();
    t.retain(|(j, _)| !matches!(j, UpperArmL | UpperArmR | ForearmL | ForearmR));
    t.extend([
        (UpperArmL, [-75., 0., 0.]),
        (ForearmL, [-120., 0., 0.]),
        (HandL, [0., 80., 0.]),
    ]);
    t.extend([
        (UpperArmR, [0., 0., -85.]),
        (ForearmR, [0., 0., 0.]),
        (HandR, [0., 85., 0.]),
    ]);
    for finger in 1..FINGERS {
        for k in 0..3 {
            let [left, right] = [false, true].map(|right| Joint::finger(finger, k, right));
            t.extend(both(left, right, [0., 0., -60.]));
        }
    }
    t
}

struct Shot {
    name: &'static str,
    turns: Turns,
    /// Of the camera around the person, 0 looks at the face.
    yaw: f64,
    pitch: f64,
    range: f64,
    /// The middle of the image: height, how far to the left of the person and
    /// how far ahead.
    aim: [f64; 3],
    shovel: bool,
    first_person: bool,
}

fn shots() -> Vec<Shot> {
    let shot = |name, turns, yaw: f64, pitch, range, [up, left]: [f64; 2]| Shot {
        name,
        turns,
        yaw,
        pitch,
        range,
        aim: [up, left, 0.],
        shovel: false,
        first_person: false,
    };
    let mut all = vec![
        shot("front", stand(), 0., 0.06, 2.6, [0.93, 0.]),
        shot("three-quarter", stand(), 0.65, 0.12, 2.6, [0.93, 0.]),
        shot("side", stand(), 1.57, 0.06, 2.6, [0.93, 0.]),
        shot("back", stand(), 3.0, 0.1, 2.6, [0.93, 0.]),
        shot("face", stand(), 0.35, 0.02, 0.62, [1.64, 0.]),
        shot("profile", stand(), 1.4, 0.02, 0.62, [1.64, 0.]),
        shot("eyes", stand(), 0.2, 0., 0.3, [1.66, 0.01]),
        shot("nape", stand(), 2.6, 0.1, 0.75, [1.58, 0.]),
        shot("chest", stand(), 0.4, 0.1, 1.1, [1.3, 0.]),
        shot("hands", stand(), 0.9, 0.1, 0.62, [0.80, 0.34]),
        shot("palm", stand(), -0.9, 0.0, 0.55, [0.80, 0.34]),
        shot("fists", fists(), 0.9, 0.1, 0.5, [0.80, 0.34]),
        shot("play", stand(), 2.8, 0.3, 3.6, [1.25, 0.]),
        shot("middle", stand(), 0.4, 0.1, 7., [0.95, 0.]),
        shot("boots", stand(), 0.6, 0.3, 0.8, [0.12, 0.]),
        shot("boots-side", stand(), 1.57, 0.02, 0.62, [0.12, 0.]),
        shot("boots-above", stand(), 0., 1.05, 0.8, [0.05, 0.]),
        shot("tipped", tipped(), 1.3, 0.05, 0.9, [0.22, 0.]),
        shot("tipped-below", tipped(), 2.6, -0.1, 0.8, [0.25, 0.1]),
        shot("pack-below", stand(), 2.7, -0.55, 1.1, [1.1, 0.]),
        shot("crouch-below", crouch(), 2.8, -0.4, 1.2, [0.7, 0.]),
        shot("walk", walk(), 1.2, 0.08, 2.8, [0.9, 0.]),
        shot("crouch", crouch(), 0.8, 0.12, 2.1, [0.55, 0.]),
        shot("crouch-side", crouch(), 1.57, 0.08, 2.1, [0.55, 0.]),
        shot("arms-up", arms_up(), 0.3, 0.05, 3.1, [1.15, 0.]),
        shot("arms-ahead", arms_ahead(), 0.9, 0.1, 2.6, [1.2, 0.]),
        shot("sprint", sprint(), 1.3, 0.08, 2.8, [0.95, 0.]),
        shot("sprint-front", sprint(), 0.4, 0.08, 2.8, [0.95, 0.]),
        shot("lying", lying(), 0.9, 0.6, 2.8, [0.15, 0.]),
        shot("cuffs", arms_up(), 0.2, -0.25, 1.3, [1.85, 0.5]),
        shot("hem", crouch(), 2.6, 0.2, 1.2, [0.6, 0.]),
        shot("wrung", wrung(), 0.25, 0.08, 2.4, [1.15, 0.]),
        shot("sixty-metres", stand(), 0.5, 0.05, 60., [0.9, 0.]),
        shot("shovel", stand(), 0.5, 0.1, 2.8, [0.9, 0.2]),
        // What the person sees: the last number of the place is not used.
        shot("own-ahead", stand(), PI, 0.45, 0.5, [0., 0.]),
        shot("own-down", stand(), PI, 1.1, 0.5, [0., 0.]),
        shot("own-feet", stand(), PI, 1.5, 0.5, [0., 0.]),
        shot("own-eyes", walk(), PI, 1.05, 0.5, [0., 0.]),
        shot("own-hands", arms_ahead(), PI, 0.3, 0.5, [0., 0.]),
        shot("own-sprint", sprint(), PI, 0.9, 0.5, [0., 0.]),
        shot("own-crouch", crouch(), PI, 1.0, 0.5, [0., 0.]),
    ];
    for s in &mut all {
        s.shovel = s.name == "shovel";
        s.first_person = s.name.starts_with("own-");
    }
    all
}

/// The natural style with the hooks that the folder has.
fn style(folder: Option<&String>) -> Style {
    let mut style = Style::natural();
    let Some(folder) = folder else { return style };
    for (file, hook) in [
        ("light", &mut style.light),
        ("ground", &mut style.ground),
        ("water", &mut style.water),
        ("depths", &mut style.depths),
        ("sky", &mut style.sky),
        ("clouds", &mut style.clouds),
        ("air", &mut style.air),
        ("grain", &mut style.grain),
        ("spray", &mut style.spray),
        ("finish", &mut style.finish),
    ] {
        if let Ok(code) =
            std::fs::read_to_string(Path::new(folder).join(file).with_extension("wgsl"))
        {
            *hook = code.into();
        }
    }
    style
}

fn camera(place: Location, s: &Shot) -> Orbit {
    let mut aim = [s.aim[1], s.aim[0], s.aim[2]];
    if s.first_person {
        // The eyes, as `Person` has them, and the middle of the picture before them.
        let head = posed(place, &s.turns).joints[Joint::Head as usize];
        let eye = DVec3::from(head.at) + DQuat::from_array(head.turn) * DVec3::new(0., 0.043, 0.10);
        let way = DVec3::new(0., -s.pitch.sin(), s.pitch.cos());
        aim = (eye + s.range * way).to_array();
    }
    Orbit {
        target: place.translated(aim),
        yaw: PI + s.yaw,
        pitch: s.pitch,
        range: s.range,
        following: false,
        align: false,
        ..Orbit::default()
    }
}

fn look(place: Location, s: &Shot, outfit: Outfit) -> Look {
    Look {
        outfit,
        shovel: s.shovel.then_some(Placed {
            at: [0.42, 0., 0.12],
            turn: [0., 0., 0., 1.],
        }),
        first_person: s.first_person,
        ground: Some(([0.; 3], [0., 1., 0.])),
        ..Look::new(posed(place, &s.turns))
    }
}

struct Studio {
    gpu: Gpu,
    renderer: Renderer,
    world: Domain,
    mesh: Mesh,
}

impl Studio {
    fn draw(
        &mut self,
        figure: &mut Figure,
        camera: &Orbit,
        size: [u32; 2],
        output: &wgpu::Texture,
    ) {
        self.world.mesh(camera.target, 1800., 3, &mut self.mesh);
        let floor = self.world.sample(camera.eye()).height;
        let lens = camera.lens(self.mesh.anchor, size, floor);
        let scene = Scene {
            mesh: &self.mesh,
            particles: self.world.particles(),
            imprints: Some(self.world.imprints()),
            foam: &[],
            swell: None,
            wakes: &[],
            churns: &[],
            flames: &[],
            globe: None,
            lens: &lens,
            settings: Settings::default(),
        };
        let mut commands = self.gpu.device.create_command_encoder(&Default::default());
        let view = output.create_view(&Default::default());
        self.renderer
            .draw(&self.gpu, &mut commands, &view, scene, figure);
        self.gpu.queue.submit([commands.finish()]);
    }
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let folder = args.first().context("name a folder for the pictures")?;
    let only = args.get(1).filter(|a| !a.starts_with("--"));
    let after = |flag| {
        args.iter()
            .position(|a| a == flag)
            .and_then(|i| args.get(i + 1))
    };
    let mesh = after("--mesh");
    let frames = if args.iter().any(|a| a == "--glide") {
        10
    } else {
        1
    };
    std::fs::create_dir_all(folder)?;
    let world = Domain::new_empty(yard);
    let mut place = Location::new(1.3, 0., -0.8);
    place.local[1] = world.sample(place).height - 0.003;
    let gpu = Gpu::new(&wgpu::Instance::default(), None)?;
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let renderer = Renderer::new(
        &gpu,
        SIZE,
        format,
        style(after("--style")),
        Sun::default(),
        None,
    )?;
    let mut figure = match mesh {
        Some(path) => {
            let file = std::fs::read(path)?;
            Figure::from_glb(&gpu, &[&file, &file])?
        }
        None if args.iter().any(|a| a == "--base-body") => Figure::base_body(&gpu)?,
        None => Figure::new(&gpu)?,
    };
    oxel_ground_render::Actors::restyle(&mut figure, &renderer.kit(&gpu))?;
    let mut studio = Studio {
        gpu,
        renderer,
        world,
        mesh: Mesh::default(),
    };

    let outfit = if args.iter().any(|a| a == "--suit") && !args.iter().any(|a| a == "--base-body") {
        Outfit::SUIT
    } else {
        Outfit::OUTDOORS
    };
    if args.iter().any(|a| a == "--cost") {
        return cost(&mut studio, &mut figure, place, outfit);
    }
    let output = offscreen(&studio.gpu.device, SIZE);
    let mut made = vec![];
    if let Some(path) = after("--seats") {
        let seats: Vec<(String, Vec<Placed>)> = serde_json::from_slice(&std::fs::read(path)?)?;
        for (i, (seat, bones)) in seats.into_iter().enumerate() {
            let mut joints: [Placed; JOINTS] = bones.try_into().ok().context("a full skeleton")?;
            let adjust = DVec3::Y * 0.8 - DVec3::from(joints[Joint::Pelvis as usize].at);
            for joint in &mut joints {
                joint.at = (DVec3::from(joint.at) + adjust).to_array();
            }
            let chest = joints[Joint::Chest as usize];
            let front = DQuat::from_array(chest.turn) * DVec3::Z;
            let camera = Orbit {
                target: place.translated(chest.at),
                range: 1.38,
                yaw: PI + front.x.atan2(front.z) + 0.72,
                pitch: 0.14,
                ..Orbit::default()
            };
            figure.show(&[Look {
                outfit,
                ..Look::new(Pose { place, joints })
            }]);
            studio.draw(&mut figure, &camera, SIZE, &output);
            let image = studio.gpu.screenshot(&output)?;
            let path = Path::new(folder).join(format!("seat-{i}.png"));
            println!("{seat} in {}", path.display());
            image.save(path)?;
            made.push(image);
        }
    }
    for s in shots()
        .iter()
        .filter(|_| after("--seats").is_none())
        .filter(|s| only.is_none_or(|o| o.split(',').any(|o| s.name == o)))
    {
        for frame in 0..frames {
            let mut eye = camera(place, s);
            eye.yaw += 0.0007 * f64::from(frame);
            figure.show(&[look(place, s, outfit)]);
            studio.draw(&mut figure, &eye, SIZE, &output);
            let image = studio.gpu.screenshot(&output)?;
            let end = if frames > 1 {
                format!("-{frame}")
            } else {
                String::new()
            };
            image.save(Path::new(folder).join(format!("{}{end}.png", s.name)))?;
            made.push(image);
        }
    }
    let side = 600;
    let columns = 4.min(made.len() as u32);
    let mut sheet =
        image::RgbaImage::new(columns * side, (made.len() as u32).div_ceil(columns) * side);
    for (i, image) in (0..).zip(&made) {
        let small =
            image::imageops::resize(image, side, side, image::imageops::FilterType::Triangle);
        image::imageops::replace(
            &mut sheet,
            &small,
            i64::from(i % columns * side),
            i64::from(i / columns * side),
        );
    }
    let sheet_path = Path::new(folder).join("sheet.png");
    sheet.save(&sheet_path)?;
    println!("wrote {} pictures and {}", made.len(), sheet_path.display());
    Ok(())
}

/// Median time of each pass with and without one person. The person also hides
/// ground, so the passes that grew are summed on their own.
fn cost(studio: &mut Studio, figure: &mut Figure, place: Location, outfit: Outfit) -> Result<()> {
    let size = [2560, 1440];
    let output = offscreen(&studio.gpu.device, size);
    studio.renderer.meter = Meter::start(&studio.gpu)?;
    let all = shots();
    for s in all
        .iter()
        .filter(|s| ["front", "back", "face", "sixty-metres"].contains(&s.name))
    {
        // For each number of people the times of each pass, frame after frame.
        let mut times = [BTreeMap::new(), BTreeMap::new()];
        for _ in 0..200 {
            for (people, passes) in times.iter_mut().enumerate() {
                figure.show(&[look(place, s, outfit)][..people]);
                studio.draw(figure, &camera(place, s), size, &output);
                // The last entry is the whole span.
                for (pass, ms) in studio
                    .renderer
                    .meter
                    .read(&studio.gpu)?
                    .into_iter()
                    .filter(|t| t.0 != "All")
                {
                    passes
                        .entry(pass.to_string())
                        .or_insert_with(Vec::new)
                        .push(ms);
                }
            }
        }
        let [empty, person] = times.map(|passes| {
            let middle = |mut t: Vec<f64>| {
                t.sort_by(f64::total_cmp);
                t[t.len() / 2]
            };
            passes
                .into_iter()
                .map(|(pass, t)| (pass, middle(t)))
                .collect::<BTreeMap<_, f64>>()
        });
        let grew: Vec<_> = person
            .iter()
            .map(|(pass, ms)| (pass, ms - empty.get(pass).unwrap_or(&0.)))
            .filter(|(_, more)| *more > 0.002)
            .collect();
        println!(
            "{}: {:.3} ms empty, {:.3} ms with a person, passes that grew {:.3} ms {}",
            s.name,
            empty.values().sum::<f64>(),
            person.values().sum::<f64>(),
            grew.iter().map(|g| g.1).sum::<f64>(),
            grew.iter()
                .map(|(pass, more)| format!("{pass} {more:+.3}"))
                .collect::<Vec<_>>()
                .join(", "),
        );
    }
    Ok(())
}
