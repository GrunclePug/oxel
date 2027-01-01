//! A cut through the actual bark, right down to the buttresses.
use super::*;
use oxel_ground::{Column, Domain};
use oxel_plants::{
    Tree,
    forest::{Edge, Forest},
    shape::{self, Detail, Dress, Part, Surface, Vertex},
    species::{BIRCH, OAK, PINE, SPRUCE},
};

const SUMMER: Dress = Dress {
    leaves: 1.,
    snow: 0.,
};

fn pieces(tree: Tree) -> [Drawn; 2] {
    let mut world = Domain::new_empty(|_: [f64; 2]| Column {
        soil: [0.1, 0.4, 0.7, 0.],
        ..Column::default()
    });
    let forest = Forest::join(&mut world);
    let at = Location::new(4., 0., 4.);
    let tree = forest.plant(&mut world, tree, at, 0.);
    forest.saw(&mut world, tree, 0.8, [1., 0., 0.]);
    world.step_empty(1. / 60., at);
    forest.moved(&world).try_into().expect("a stump and a log")
}

fn point(v: Vertex) -> DVec3 {
    DVec3::from_array(v.position.map(f64::from))
}

fn triangles(p: &Part) -> impl Iterator<Item = [Vertex; 3]> + '_ {
    p.indices
        .as_chunks::<3>()
        .0
        .iter()
        .map(|t| t.map(|i| p.vertices[i as usize]))
}

/// Count every crossing of an original edge, including the diagonals between rings.
/// A nominal radius or a new ring through the same surface is not the same section.
fn section(bark: &Part, cut: f64) -> Vec<DVec3> {
    let mut hits = vec![];
    for v in triangles(bark).filter(|v| v[0].limb == 0) {
        let p = v.map(point);
        for k in 0..3 {
            let (a, b) = (p[k], p[(k + 1) % 3]);
            if a.y <= cut && b.y > cut {
                hits.push(a.lerp(b, (cut - a.y) / (b.y - a.y)));
            }
        }
    }
    assert!(hits.len() >= 3);
    hits
}

#[test]
fn a_saw_leaves_the_section_it_met() {
    let [stub, log] = pieces(Tree::new(&SPRUCE, 0.23, 14.));
    let mut errors = [0_f64; 3];
    let mut cases = 0;
    let mut open_edges = 0;
    let mut overlap = 0;
    for kind in [&SPRUCE, &PINE, &BIRCH, &OAK] {
        for (look, dbh, height) in [(0, 0.08, 6.), (1, 0.31, 18.), (2, 0.80, 31.)] {
            let tree = Tree::new(kind, dbh, height);
            let bow = Bow::new(&tree, look);
            let whole = shape::mesh(&tree, look, Detail::Near, SUMMER);
            for cut in [0.05, 0.17, 0.51, 1.07, 2.] {
                let rim = section(&whole[0], cut);
                for (end, mut piece) in [log.clone(), stub.clone()].into_iter().enumerate() {
                    piece.tree = tree;
                    piece.looks = look;
                    piece.links.truncate(1);
                    piece.links[0].span = [[cut, height], [0., cut]][end];
                    piece.links[0].body = (DVec3::ZERO, DQuat::IDENTITY);
                    piece.links[0].lies = 0.;
                    piece.yaw = 1.15;
                    let parts = piece.mesh(Detail::Near, SUMMER);
                    let posed = [[0.; 2], [0.12, -0.07]].map(|leans| {
                        let mut posed = piece.clone();
                        posed.leans = leans;
                        posed.lay(&bow, [1.; 2]);
                        posed
                    });
                    let mut balance = HashMap::new();
                    let mut edge = vec![];
                    let mut area = 0.;
                    for part in &parts {
                        let bark = part.material.surface == Surface::Bark;
                        let rings = part.material.surface == Surface::Rings;
                        if !bark && !rings {
                            continue;
                        }
                        for face in triangles(part).filter(|f| f[0].limb == 0) {
                            let p = face.map(point);
                            // A closed join uses each section edge twice, in
                            // opposite directions, down to the last f32 bit.
                            for (i, j) in [(0, 1), (1, 2), (2, 0)] {
                                let [a, b] = [i, j].map(|k| face[k].position);
                                if a[1] == cut as f32 && b[1] == cut as f32 {
                                    let [a, b] = [a, b].map(|v| v.map(f32::to_bits));
                                    *balance.entry([a.min(b), a.max(b)]).or_insert(0_i32) +=
                                        if a < b { 1 } else { -1 };
                                }
                            }
                            if bark {
                                overlap += usize::from(p.iter().all(|p| (p.y - cut).abs() < 1e-7));
                                edge.extend(p.into_iter().filter(|p| (p.y - cut).abs() < 1e-7));
                            } else {
                                let [a, b, c] = p;
                                area += (b - a).cross(c - a).y.abs() / 2.;
                            }
                            for piece in &posed {
                                let joint = &piece.links[0];
                                let tip = joint.put(cut * DVec3::Y);
                                let normal = joint.turn * DVec3::Y * [-1., 1.][end];
                                for v in face {
                                    let above = (point(piece.pose(&v)) - tip).dot(normal);
                                    errors[0] =
                                        errors[0].max(if rings { above.abs() } else { above });
                                }
                            }
                        }
                    }
                    let miss = |a: &DVec3, b: &[DVec3]| {
                        b.iter()
                            .map(|p| p.distance(*a))
                            .fold(f64::INFINITY, f64::min)
                    };
                    for (a, b) in [(&edge, &rim), (&rim, &edge)] {
                        for p in a {
                            errors[1] = errors[1].max(miss(p, b));
                        }
                    }
                    let mut rim = rim.clone();
                    let axis = rim.iter().sum::<DVec3>() / rim.len() as f64;
                    let angle = |p: &DVec3| (p.z - axis.z).atan2(p.x - axis.x);
                    rim.sort_by(|a, b| angle(a).total_cmp(&angle(b)));
                    let ground = rim
                        .iter()
                        .zip(rim.iter().cycle().skip(1))
                        .map(|(a, b)| (*a - axis).cross(*b - axis).y.abs() * 0.5)
                        .sum::<f64>();
                    errors[2] = errors[2].max((area - ground).abs() / ground);
                    open_edges += balance.values().filter(|&&n| n != 0).count();
                    cases += 1;
                }
            }
        }
    }
    eprintln!(
        "{cases} ends, worst plane and bark error in m, relative area error {errors:?}, open edges {open_edges}, coplanar bark faces {overlap}"
    );
    assert!(
        errors[0] <= 0.001
            && errors[1] <= 0.002
            && errors[2] < 1e-4
            && open_edges == 0
            && overlap == 0,
        "{errors:?}"
    );
}
use oxel_ground::Mesh;
use oxel_ground_render::{
    Actors, Meter, Renderer, Scene, Settings, Style, Sun, camera::Orbit, offscreen,
};

const SIZE: [u32; 2] = [432, 240];

fn staged() -> [Drawn; 3] {
    let [stump, log] = pieces(Tree::new(&PINE, 0.34, 14.));
    let mut stems = [stump.clone(), log, stump];
    for (i, piece) in stems.iter_mut().enumerate() {
        piece.looks = 1;
        piece.sways = 0.;
        piece.yaw = 0.;
        piece.leans = [0.; 2];
        piece.links.truncate(1);
        let h = &mut piece.links[0];
        h.span = [[0., 0.8], [0.8, 14.], [0., 14.]][i];
        h.body = (
            DVec3::ZERO,
            if i == 1 {
                DQuat::from_rotation_x(PI / 2.)
            } else {
                DQuat::IDENTITY
            },
        );
        h.lies = if i == 1 { 1. } else { 0. };
        piece.origin = Location::new((1. - i as f64) * 0.48, if i == 1 { 1.6 } else { 0.8 }, 0.);
        piece.name.place = if i == 2 { 2 } else { 1 };
        if i == 2 {
            piece.ends = [Edge::Grown; 2];
        }
    }
    stems
}

struct View {
    gpu: Gpu,
    grown: Grown,
    seen: Seen,
    moment: Moment,
    renderer: Renderer,
    mesh: Mesh,
    world: Domain,
    target: wgpu::Texture,
}

impl View {
    fn new(trees: &[Drawn]) -> Self {
        let (gpu, seen, moment) = super::alone();
        let style = Style {
            name: "Fresh wood".into(),
            light: "fn style_light(m:Material,p:vec3f,n:vec3f,sun:f32,env:vec3f)->vec3f {return m.albedo;}".into(),
            sky: "fn style_sky(ray:vec3f)->vec3f {return vec3f(0.);}".into(),
            air: "fn style_air(p:vec3f,c:vec3f)->vec3f {return c;}".into(),
            finish: "fn style_finish(uv:vec2f)->vec3f {return behind_at(uv);}".into(),
            ..Style::natural()
        };
        let target = offscreen(&gpu.device, SIZE);
        let renderer =
            Renderer::new(&gpu, SIZE, target.format(), style, Sun::default(), None).unwrap();
        let mut grown = Grown::default();
        grown.crowd.restyle(&renderer.kit(&gpu)).unwrap();
        let tiles: Vec<_> = shape::pictures::BARK
            .iter()
            .map(|p| {
                let rgb = if p.name == "sawn" {
                    [0, 220, 0]
                } else {
                    [220, 0, 0]
                };
                oxel_ground_render::crowd::Picture {
                    colour: image::RgbImage::from_pixel(8, 8, image::Rgb(rgb)),
                    relief: image::RgbImage::from_pixel(8, 8, image::Rgb([128, 128, 128])),
                }
            })
            .collect();
        grown
            .crowd
            .wear(Pictures::new(&gpu.device, &gpu.queue, &tiles, &[]).unwrap());
        for t in trees {
            let class = Class::of(&t.tree, t.looks, false);
            if grown.shapes.contains_key(&class) {
                continue;
            }
            for levels in [Levels::Most, Levels::Finest] {
                let made = Made::new(&class, levels, gpu.rays);
                grown.take(&gpu, Done::Class(class, levels, Box::new(made)));
            }
        }
        let mut world = Domain::new_empty(|_: [f64; 2]| Column::default());
        world.step_empty(1. / 60., Location::ZERO);
        let mut mesh = Mesh::default();
        world.mesh(Location::ZERO, 100., 1, &mut mesh);
        Self {
            gpu,
            seen,
            moment,
            renderer,
            mesh,
            world,
            grown,
            target,
        }
    }
    fn frame(
        &mut self,
        trees: &[Drawn],
        jitter: [f32; 2],
        range: f64,
    ) -> oxel_ground_render::camera::Lens {
        let gpu = &self.gpu;
        let camera = Orbit {
            target: Location::new(0., 1.6, 0.),
            yaw: 0.,
            pitch: 0.70,
            range,
            ..Orbit::chase(self.world.pose())
        };
        let lens = camera.lens(self.mesh.anchor, SIZE, f64::MIN);
        self.moment.eye = camera.eye();
        self.grown.crowd.plots = trees
            .iter()
            .map(|p| self.grown.piece(gpu, &self.seen, &self.moment, p).unwrap())
            .collect();
        let mut cmd = gpu.device.create_command_encoder(&Default::default());
        self.renderer.draw(
            gpu,
            &mut cmd,
            &self.target.create_view(&Default::default()),
            Scene {
                mesh: &self.mesh,
                particles: &[],
                imprints: None,
                foam: &[],
                swell: None,
                wakes: &[],
                churns: &[],
                flames: &[],
                globe: None,
                lens: &lens,
                settings: Settings {
                    targets: true,
                    jitter,
                    ..Settings::default()
                },
            },
            &mut self.grown.crowd,
        );
        gpu.queue.submit([cmd.finish()]);
        lens
    }
}

#[test]
fn end_grain_stays_put_through_sixty_jitters() {
    let trees = staged();
    let mut view = View::new(&trees);
    let mut before: Option<image::RgbaImage> = None;
    let mut change = [0_u64; 3];
    let mut grain = [0_u64; 3];
    for i in 0..60 {
        let phase = |n| ((i * n) % 61) as f32 / 61. - 0.5;
        view.frame(&trees, [phase(17), phase(37)], 1.6);
        let image = view.gpu.screenshot(&view.target).unwrap();
        if let Ok(out) = std::env::var("OXEL_SECTIONS")
            && i == 0
        {
            image.save(format!("{out}/ends.png")).unwrap();
        }
        // 20 x 20 pixels inside each end, and the same uncut bark.
        for (j, mid) in [135, 216, 297].into_iter().enumerate() {
            for y in 110..130 {
                for x in mid - 10..mid + 10 {
                    let p = image.get_pixel(x, y);
                    grain[j] += u64::from(p[1] > p[0]);
                    if let Some(old) = &before {
                        let q = old.get_pixel(x, y);
                        change[j] +=
                            u64::from(p[0].abs_diff(q[0])) + u64::from(p[1].abs_diff(q[1]));
                    }
                }
            }
        }
        before = Some(image);
    }
    let mean = change.map(|c| c as f64 / (59. * 400. * 2.));
    eprintln!(
        "stump, log, control: changes in display levels {mean:?}, exposed end pixels {grain:?} of 24000"
    );
    assert!(
        mean[0] <= mean[2] + 0.01 && mean[1] <= mean[2] + 0.01,
        "{mean:?}"
    );
    assert_eq!(grain, [24000, 24000, 0]);
}

#[test]
#[ignore = "run alone, with timestamp queries"]
fn cost_of_two_hundred_stumps() {
    let [stump, _, standing] = staged();
    for stem in [stump, standing] {
        let sawn = stem.ends.contains(&Edge::Sawn);
        let stumps: Vec<_> = (0..200)
            .map(|i| {
                let mut p = stem.clone();
                p.name.place = i;
                p.slot = oxel_ground::systems::Slot::fixed(i);
                p.origin = Location::new(f64::from(i % 20) - 9.5, 0., f64::from(i / 20) - 4.5);
                if sawn {
                    p.links[0].span[1] = 0.24 + f64::from(i) * 0.002;
                }
                p
            })
            .collect();
        let mut view = View::new(&stumps);
        view.renderer.meter = Meter::start(&view.gpu).unwrap();
        let mut samples = vec![];
        for i in 0..51 {
            let start = Instant::now();
            view.frame(&stumps, [0.; 2], 17.);
            let cpu = start.elapsed().as_secs_f64() * 1e3;
            let spans = view.renderer.meter.read(&view.gpu).unwrap();
            if i >= 11 {
                samples.push([
                    cpu,
                    spans.last().unwrap().1,
                    start.elapsed().as_secs_f64() * 1e3,
                ]);
            }
        }
        let median: [f64; 3] = std::array::from_fn(|k| {
            samples.sort_by(|a, b| a[k].total_cmp(&b[k]));
            samples[samples.len() / 2][k]
        });
        eprintln!(
            "200 stems (sawn={sawn}), median prepare and submit, GPU, elapsed ms {median:?}, triangles view/shadow {:?}",
            view.grown.crowd.triangles()
        );
    }
}

#[test]
fn each_half_returns_to_its_own_previous_place() {
    let [mut stump, mut log, mut tree] = staged();
    tree.name = stump.name;
    tree.origin = Location::new(0., 0.8, 0.);
    let mut view = View::new(std::slice::from_ref(&tree));
    let class = Class::of(&tree.tree, tree.looks, false);
    let bow = view.grown.shapes[&class].bow;
    let stretch = class.stretch(&tree.tree).map(f64::from);
    let centre = DVec3::Y * 0.8 + bow.at(false, 0.8 / stretch[1]) * stretch[0];
    tree.lay(&bow, stretch);
    let mut old = [tree.clone(), tree.clone()];
    view.frame(&[tree], [0.; 2], 1.6);
    let (mut valid, mut worst) = ([0; 2], [0_f64; 2]);
    // Start far enough apart that neither half hides the other's end.
    // The first picture includes a quarter turn as the log tips over.
    for step in [1., 2., 3.] {
        let delta = 0.28 + step * 0.04;
        stump.origin = Location::new(delta, 0.8, 0.);
        log.origin = Location::new(-delta, 1.6, 0.);
        let mut now = [stump.clone(), log.clone()];
        for p in &mut now {
            p.lay(&bow, stretch);
        }
        let lens = view.frame(&now, [0.; 2], 1.6);
        let project = |p| {
            let q = lens.view_proj_f64.project_point3(p);
            [216. * (1. + q.x), 120. * (1. - q.y)]
        };
        let motion = view
            .gpu
            .read_pixels(view.renderer.targets().unwrap().motion)
            .unwrap();
        let vectors = motion.as_chunks::<8>().0;
        let image = view.gpu.screenshot(&view.target).unwrap();
        for part in 0..2 {
            let origin = DVec3::from_array(now[part].origin.relative_to(lens.anchor));
            let prior = DVec3::from_array(old[part].origin.relative_to(lens.anchor));
            let joint = &now[part].links[0];
            let plane = origin + joint.put(centre);
            let normal = joint.turn * DVec3::Y;
            let [x, y] = project(plane).map(|x| x as usize);
            for j in y - 4..y + 4 {
                for i in x - 4..x + 4 {
                    let c = image.get_pixel(i as u32, j as u32);
                    assert!(c[1] > c[0], "missing end at {i}, {j} on piece {part}");
                    // Reproject the particular bit of end grain under the pixel.
                    let xy = [i as f64 + 0.5, j as f64 + 0.5];
                    let (from, ray) = lens.ray(xy);
                    let from = DVec3::from_array(from.relative_to(lens.anchor));
                    let hit = from + ray * (normal.dot(plane - from) / normal.dot(ray));
                    let local = joint.matrix().inverse().transform_point3(hit - origin);
                    let [u, v] = project(prior + old[part].links[0].put(local));
                    let bytes = vectors[j * 432 + i].as_chunks::<4>().0;
                    let mv = [0, 1].map(|k| f32::from_le_bytes(bytes[k]));
                    valid[part] += usize::from(oxel_ground_render::motion_known(mv));
                    let error = (xy[0] - u - f64::from(mv[0])).hypot(xy[1] - v - f64::from(mv[1]));
                    worst[part] = worst[part].max(error);
                }
            }
        }
        old = now;
    }
    eprintln!("stump and log, known motion {valid:?} of 192, maximum error in pixels {worst:?}");
    assert_eq!(valid, [192, 192]);
    assert!(worst.into_iter().all(|v| v < 0.25), "{worst:?}");
}

/// Exercise actual ring heights, two cuts within one belt, roots and
/// second leaders at every level used in shadows and reflections.
#[test]
fn no_wood_crosses_either_end_even_at_a_fork() {
    use oxel_plants::{
        forest::PLAIN,
        shape::{Stand, Timber, TreeModel},
    };
    for kind in [&SPRUCE, &PINE, &BIRCH, &OAK] {
        let tree = Tree::aged(kind, 60.);
        let model = TreeModel::new(&tree, PLAIN, SUMMER);
        let [fork, tip] = Stand::new(&tree, PLAIN).forks().unwrap();
        for level in [Detail::Near, Detail::Middle, Detail::Far, Detail::Distant] {
            let parts = model.mesh(level);
            let timber = Timber::of(&parts);
            let first = parts[0]
                .vertices
                .iter()
                .map(|v| v.position[1])
                .find(|&y| y > 0.)
                .unwrap();
            for cut in [0.05, first, 0.5 * (fork + tip) as f32] {
                for (span, ends) in [
                    ([0., cut], [Edge::Grown, Edge::Sawn]),
                    ([cut, tree.height as f32], [Edge::Sawn, Edge::Grown]),
                    ([cut, cut + 0.001], [Edge::Sawn; 2]),
                ] {
                    let pieces = timber.between(span, ends);
                    let mut exposed = [false; 2];
                    for part in &pieces {
                        for v in &part.vertices {
                            let y = v.position[1];
                            for end in 0..2 {
                                if ends[end] == Edge::Grown {
                                    continue;
                                }
                                let on = (y - span[end]) * [-1., 1.][end];
                                assert!(on <= 1e-6, "{} {level:?} {span:?} {v:?}", kind.name);
                                exposed[end] |=
                                    part.material.surface == Surface::Rings && on.abs() <= 1e-6;
                            }
                        }
                    }
                    assert_eq!(
                        exposed,
                        ends.map(|e| e == Edge::Sawn),
                        "{} {level:?} {span:?}",
                        kind.name
                    );
                }
            }
        }
    }
}
