//! A cut through the actual bark, right down to the buttresses.
use super::*;
use oxel_ground::{Column, Domain};
use oxel_plants::{
    Tree,
    forest::{Edge, Forest},
    shape::{self, Detail, Dress, Part, Surface, Vertex},
    species::{BIRCH, OAK, PINE, SPRUCE},
};

mod bar;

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
    focus: Location,
    prepare: f64,
    settings: Settings,
}

impl View {
    fn new(trees: &[Drawn]) -> Self {
        Self::paint(trees, false)
    }
    fn paint(trees: &[Drawn], natural: bool) -> Self {
        let (gpu, seen, mut moment) = super::alone();
        moment.wait = true;
        let style = Style {
            name: "Fresh wood".into(),
            light: "fn style_light(m:Material,p:vec3f,n:vec3f,sun:f32,env:vec3f)->vec3f {return m.albedo;}".into(),
            sky: "fn style_sky(ray:vec3f)->vec3f {return vec3f(0.);}".into(),
            air: "fn style_air(p:vec3f,c:vec3f)->vec3f {return c;}".into(),
            finish: "fn style_finish(uv:vec2f)->vec3f {return behind_at(uv);}".into(),
            ..Style::natural()
        };
        let size = if natural { [1080, 800] } else { SIZE };
        let target = offscreen(&gpu.device, size);
        let style = if natural { Style::natural() } else { style };
        let renderer =
            Renderer::new(&gpu, size, target.format(), style, Sun::default(), None).unwrap();
        let mut grown = Grown::default();
        grown.nursery.opens(gpu.rays);
        grown.hands = Some(Hands::new(
            seen.plan,
            (seen.lush, moment.winter),
            &grown.nursery,
            (2, false),
        ));
        grown.crowd.restyle(&renderer.kit(&gpu)).unwrap();
        if natural {
            grown.crowd.wear(pictures(&gpu).unwrap());
        } else {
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
        }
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
            focus: Location::new(0., 1.6, 0.),
            prepare: 0.,
            settings: Settings {
                targets: true,
                ..Settings::default()
            },
        }
    }
    fn frame(
        &mut self,
        trees: &[Drawn],
        jitter: [f32; 2],
        range: f64,
    ) -> oxel_ground_render::camera::Lens {
        self.frame_at(trees, jitter, range, 0., 0.70)
    }
    fn frame_at(
        &mut self,
        trees: &[Drawn],
        jitter: [f32; 2],
        range: f64,
        yaw: f64,
        pitch: f64,
    ) -> oxel_ground_render::camera::Lens {
        self.seen.pieces = trees.into();
        self.render_at(jitter, range, yaw, pitch)
    }
    fn render_at(
        &mut self,
        jitter: [f32; 2],
        range: f64,
        yaw: f64,
        pitch: f64,
    ) -> oxel_ground_render::camera::Lens {
        let gpu = &self.gpu;
        let camera = Orbit {
            target: self.focus,
            yaw,
            pitch,
            range,
            ..Orbit::chase(self.world.pose())
        };
        let lens = camera.lens(
            self.mesh.anchor,
            [self.target.width(), self.target.height()],
            f64::MIN,
        );
        self.moment.eye = camera.eye();
        let start = Instant::now();
        self.grown.place(gpu, &self.seen, &self.moment);
        self.prepare = start.elapsed().as_secs_f64() * 1000.;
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
                    jitter,
                    ..self.settings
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
    check_jitter(staged(), 10, "ends");
}

#[test]
fn the_two_sides_of_a_felling_cut_stay_put() {
    let mut trees = staged();
    let cuts = bar::meeting(&trees[0], 0.8);
    trees[0].end_cuts[1] = cuts;
    trees[1].end_cuts[0] = cuts;
    // Stay inside the back cut. The torn edge, like the bark silhouette,
    // really does move over the neighbouring pixel as the sample moves.
    check_jitter(trees, 5, "hinges");
}

fn check_jitter(trees: [Drawn; 3], half: u32, name: &str) {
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
            image.save(format!("{out}/{name}.png")).unwrap();
        }
        // Patches inside each end, and the same uncut bark.
        for (j, mid) in [135, 216, 297].into_iter().enumerate() {
            for y in 120 - half..120 + half {
                for x in mid - half..mid + half {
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
    let area = 4 * half * half;
    let samples = 60 * u64::from(area);
    let mean = change.map(|c| c as f64 / (59. * f64::from(area) * 2.));
    eprintln!(
        "stump, log, control: changes in display levels {mean:?}, exposed end pixels {grain:?} of {samples}"
    );
    assert!(
        mean[0] <= mean[2] + 0.01 && mean[1] <= mean[2] + 0.01,
        "{mean:?}"
    );
    assert_eq!(grain, [samples, samples, 0]);
}

#[test]
#[ignore = "run alone, with timestamp queries"]
fn cost_of_two_hundred_stumps() {
    let [stump, _, standing] = staged();
    for (profile, stem) in [(false, stump.clone()), (false, standing), (true, stump)] {
        let sawn = stem.ends.contains(&Edge::Sawn);
        let stumps: Vec<_> = (0..200)
            .map(|i| {
                let mut p = stem.clone();
                p.name.place = i;
                p.slot = oxel_ground::systems::Slot::fixed(i);
                p.origin = Location::new(f64::from(i % 20) - 9.5, 0., f64::from(i / 20) - 4.5);
                if sawn {
                    p.links[0].span[1] = 0.24 + f64::from(i) * 0.002;
                    if profile {
                        p.end_cuts[1] = bar::meeting(&p, p.links[0].span[1]);
                    }
                }
                p
            })
            .collect();
        let mut view = View::new(&stumps);
        // The rendering thread receives a snapshot. Keep the fixture's
        // allocation and the copy of every branch outside the clock too.
        view.seen.pieces = stumps.into();
        view.renderer.meter = Meter::start(&view.gpu).unwrap();
        let mut samples = vec![];
        for i in 0..51 {
            let start = Instant::now();
            view.render_at([0.; 2], 17., 0., 0.70);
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
            "200 stems (sawn={sawn}, profile={profile}), median prepare and submit, GPU, elapsed ms {median:?}, triangles view/shadow {:?}",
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

fn split(stem: &[Drawn; 3], number: u32, height: f64) -> [Drawn; 2] {
    let mut pair = [stem[0].clone(), stem[1].clone()];
    for (i, p) in pair.iter_mut().enumerate() {
        p.name.place = number;
        p.slot = oxel_ground::systems::Slot::fixed(2 * number + i as u32);
        p.links[0].span = [[0., height], [height, p.tree.height]][i];
    }
    pair
}

#[test]
#[ignore = "timed profile and timestamp queries"]
fn cost_of_the_first_cut_of_a_class() {
    let mut over = 0;
    for kind in [&SPRUCE, &PINE, &OAK] {
        let mut stem = staged();
        for p in &mut stem {
            p.tree = Tree::new(kind, 0.78, 31.);
            p.links[0].span[1] = p.tree.height;
        }
        stem[2].name.place = 0;
        let mut view = View::new(&stem);
        view.renderer.meter = Meter::start(&view.gpu).unwrap();
        // Compile the pipelines and show the uncut tree first.
        for _ in 0..6 {
            view.frame(&stem[2..], [0.; 2], 1.6);
            view.renderer.meter.read(&view.gpu).unwrap();
        }
        view.moment.wait = false;
        for (i, z) in [0.38, 0.61, 0.94].into_iter().enumerate() {
            let pair = split(&stem, i as u32, z);
            if i > 0 {
                // Further trees are still in their tile when the saw
                // reaches them. Keep that standing copy for one frame.
                let piece = &pair[0];
                let class = Class::of(&piece.tree, piece.looks, false);
                let one = Copy {
                    size: class.stretch(&piece.tree),
                    ..Copy::default()
                };
                view.grown.stood.insert(piece.name, (piece.origin, one));
            }
            // Measure the request and the upload separately. Include both
            // rendering frames, but no waiting on the rendering thread.
            for stage in ["request", "upload"] {
                let start = Instant::now();
                view.frame(&pair, [0.; 2], 1.6);
                let submitted = start.elapsed().as_secs_f64() * 1e3;
                let spans = view.renderer.meter.read(&view.gpu).unwrap();
                eprintln!(
                    "{} cut {} {stage}, preparation {:.3}, CPU through submission {:.3}, GPU {:.3}, elapsed {:.3} ms",
                    kind.shape,
                    i + 1,
                    view.prepare,
                    submitted,
                    spans.last().unwrap().1,
                    start.elapsed().as_secs_f64() * 1e3
                );
                over += usize::from(view.prepare > 2.);
                if stage == "request" {
                    assert_eq!(view.grown.crowd.plots.len(), 1);
                    view.complete();
                    eprintln!(
                        "{} cut {} ready after {:.3} ms",
                        kind.shape,
                        i + 1,
                        start.elapsed().as_secs_f64() * 1e3
                    );
                }
            }
            assert_eq!(view.grown.crowd.plots.len(), 2);
        }
    }
    assert_eq!(over, 0, "cuts that held the rendering thread for over 2 ms");
}

#[test]
#[ignore = "measure allocation on a graphics device"]
fn five_hundred_cuts_reuse_their_space() {
    let mut stem = staged();
    for p in &mut stem {
        p.tree = Tree::new(&PINE, 0.58, 26.);
    }
    let mut view = View::new(&stem);
    let start = view.grown.crowd.geometry_bytes();
    let mut at_one_hundred = [0; 2];
    for i in 0..500 {
        let pair = split(&stem, i, 0.05 + f64::from(i % 25) * 0.11);
        view.seen.pieces = pair.into();
        view.grown.place(&view.gpu, &view.seen, &view.moment);
        view.gpu.queue.submit([]);
        if (i + 1) % 25 == 0 {
            view.gpu.wait().unwrap();
        }
        if i == 99 {
            at_one_hundred = view.grown.crowd.geometry_bytes();
        }
    }
    let after = view.grown.crowd.geometry_bytes();
    eprintln!(
        "bytes in use and reserved: before {start:?} after 100 {at_one_hundred:?} after 500 {after:?}"
    );
    assert_eq!(after, at_one_hundred);
}

impl View {
    fn complete(&mut self) {
        loop {
            let (finished, more) = self.grown.hands.as_ref().unwrap().wait(None);
            for done in finished {
                self.grown.take(&self.gpu, done);
            }
            if !more {
                break;
            }
        }
    }
}

#[test]
fn a_worker_replaces_the_parent_in_one_picture() {
    let stem = staged();
    let mut view = View::new(&stem);
    view.moment.wait = false;
    let pair = split(&stem, 1, 0.8);
    let mut whole = stem[2].clone();
    whole.name = pair[0].name;
    view.frame(&[whole], [0.; 2], 1.6);
    let old = view.grown.crowd.plots[0].clone();
    view.frame(&pair, [0.; 2], 1.6);
    assert!(Arc::ptr_eq(&old, &view.grown.crowd.plots[0]));
    // The standing shape in the first picture. Even if both meshes
    // finished meanwhile, the next picture has not taken them yet.
    assert_eq!(view.grown.crowd.plots.len(), 1);
    view.complete();
    view.frame(&pair, [0.; 2], 1.6);
    let before = view.grown.crowd.plots.clone();
    assert_eq!(before.len(), 2);
    let again = split(&stem, 1, 0.53);
    view.frame(&again, [0.; 2], 1.6);
    let held = &view.grown.crowd.plots;
    assert_eq!(held.len(), 2);
    assert!(before.iter().zip(held).all(|(a, b)| Arc::ptr_eq(a, b)));
    view.complete();
    view.frame(&again, [0.; 2], 1.6);
    let after = &view.grown.crowd.plots;
    assert_eq!(after.len(), 2);
    assert!(before.iter().zip(after).all(|(a, b)| !Arc::ptr_eq(a, b)));
}

#[test]
fn sections_return_their_room_beyond_the_horizon() {
    let stem = staged();
    let mut view = View::new(&stem);
    let initial = view.grown.crowd.geometry_bytes()[0];
    let mut pair = split(&stem, 1, 0.8);
    view.frame(&pair, [0.; 2], 1.6);
    assert!(view.grown.crowd.geometry_bytes()[0] > initial);
    let far = view.moment.picture.woods.horizon + 100.;
    for piece in &mut pair {
        piece.origin = Location::new(far, 0., 0.);
    }
    view.frame(&pair, [0.; 2], 1.6);
    assert!(view.grown.crowd.plots.is_empty());
    assert_eq!(view.grown.crowd.geometry_bytes()[0], initial);
}

#[test]
#[ignore = "measure allocation on a graphics device"]
fn five_hundred_visible_pairs_release_their_buffers() {
    let mut stem = staged();
    for piece in &mut stem {
        piece.tree = Tree::new(&PINE, 0.58, 26.);
    }
    let mut view = View::new(&stem);
    let start = view.grown.crowd.geometry_bytes();
    let all: Vec<_> = (0..500)
        .flat_map(|i| split(&stem, i, 0.05 + f64::from(i % 25) * 0.11))
        .collect();
    view.seen.pieces = all.into();
    view.grown.place(&view.gpu, &view.seen, &view.moment);
    view.gpu.queue.submit([]);
    view.gpu.wait().unwrap();
    assert_eq!(view.grown.crowd.plots.len(), 1000);
    let full = view.grown.crowd.geometry_bytes();
    assert!(full[0] > start[0]);
    view.seen.pieces = vec![].into();
    view.grown.place(&view.gpu, &view.seen, &view.moment);
    let empty = view.grown.crowd.geometry_bytes();
    eprintln!(
        "bytes in use and reserved: starting {start:?}, 500 pairs present {full:?}, after removal {empty:?}"
    );
    assert_eq!(start, empty);
}

#[test]
fn retinting_the_inner_bark_keeps_one_coat() {
    let tree = Tree::new(&PINE, 0.48, 20.);
    let trunk = shape::mesh(&tree, 1, Detail::Near, SUMMER);
    let cut = shape::Timber::of(&trunk).between([0., 1.], [Edge::Grown, Edge::Sawn]);
    let mut rim = cut
        .into_iter()
        .find(|p| p.material.surface == Surface::Rings && p.material.pages.is_none())
        .unwrap();
    let mut coats = vec![];
    for n in 0..300 {
        let tint = [n as f32 / 300., 0.58, 0.37];
        rim.material.low = tint;
        rim.material.high = tint;
        let (corners, _) =
            crate::plants::class::corners(std::slice::from_ref(&rim), &mut coats, None);
        assert_eq!(coats.len(), 1);
        assert_eq!(corners[0].uv, [tint[0], tint[1]]);
        assert_eq!(corners[0].tone, tint[2]);
    }
}

#[test]
fn a_section_that_outgrows_its_place_leaves_no_old_room() {
    let stem = staged();
    let mut view = View::new(&stem);
    let start = view.grown.crowd.geometry_bytes();
    // Give a very short stump the log's much larger span in the same
    // slot. Retiring it must return every allocation, early and late.
    let mut pair = split(&stem, 1, 0.05);
    for height in [0.05, 0.46, 2., 6., 12.] {
        pair[0].links[0].span[1] = height;
        view.seen.pieces = std::slice::from_ref(&pair[0]).into();
        view.grown.place(&view.gpu, &view.seen, &view.moment);
    }
    assert!(view.grown.crowd.geometry_bytes()[0] > start[0]);
    view.grown.clear();
    assert_eq!(view.grown.crowd.geometry_bytes(), start);
}

#[test]
fn a_job_finished_after_the_tree_left_can_never_replace_a_new_one() {
    let stem = staged();
    let mut view = View::new(&stem);
    view.moment.wait = false;
    let pair = split(&stem, 1, 0.61);
    view.frame(&pair, [0.; 2], 1.6);
    let (late, more) = view.grown.hands.as_ref().unwrap().wait(None);
    assert!(!more && !late.is_empty());
    // Leave and re-enter before receiving the first worker's answer.
    // Even a tree of the same name and span has its own new request.
    view.frame(&[], [0.; 2], 1.6);
    view.frame(&pair, [0.; 2], 1.6);
    for done in late {
        view.grown.take(&view.gpu, done);
    }
    view.frame(&pair, [0.; 2], 1.6);
    assert!(view.grown.crowd.plots.is_empty());
    view.complete();
    view.frame(&pair, [0.; 2], 1.6);
    assert_eq!(view.grown.crowd.plots.len(), 2);
}

#[test]
fn leaving_the_wood_cancels_its_waiting_sections() {
    let stem = staged();
    let mut view = View::new(&stem);
    view.moment.wait = false;
    // Hold all requests in the queue until the exercise is over.
    view.grown.hands = Some(Hands::new(
        view.seen.plan,
        (view.seen.lush, false),
        &view.grown.nursery,
        (0, false),
    ));
    let cuts: Vec<_> = (0..32).flat_map(|i| split(&stem, i, 0.76)).collect();
    view.seen.pieces = cuts.into();
    view.grown.place(&view.gpu, &view.seen, &view.moment);
    let pending = |v: &View| {
        let queue = v.grown.hands.as_ref().unwrap().table.open();
        (queue.cuts.len(), queue.left[1])
    };
    assert_eq!(pending(&view), (32, 32));
    view.seen.pieces = Arc::default();
    view.grown.place(&view.gpu, &view.seen, &view.moment);
    assert_eq!(pending(&view), (0, 0));
}
