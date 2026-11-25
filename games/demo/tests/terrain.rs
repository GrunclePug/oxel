//! The terrain walk (docs/terrain.md): goldens of every shot, a crack check
//! over the LOD borders from above, and (ignored, run by `make terrain-walk`)
//! rotation crawl and frame times.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use oxel_core::CameraState;
use oxel_core::glam::DVec3;
use oxel_demo::walk::{self, Shot, Spots, View};
use oxel_render::{
    AdapterChoice, CrawlCount, CrawlFrame, Gpu, Image, RenderConfig, Renderer, Tolerance,
    check_golden, crawl,
};
use oxel_terrain::World;

/// Headless view distance: the whole island (4 km across) from anywhere on
/// it; the sea apron reaches beyond.
const HEADLESS_VIEW: f64 = 6000.0;
/// Full view distance, for frame times on a real GPU.
const FULL_VIEW: f64 = 12_000.0;

fn island() -> &'static Arc<World> {
    static W: OnceLock<Arc<World>> = OnceLock::new();
    W.get_or_init(|| walk::world(oxel_terrain::default_threads()))
}

fn golden_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden")
}

fn config(profile: bool) -> RenderConfig {
    RenderConfig {
        width: 384,
        height: 216,
        profile,
        look: walk::look(),
        ..RenderConfig::default()
    }
}

fn renderer(gpu: &Gpu, view: f64, profile: bool) -> Renderer {
    let assets = oxel_demo::assets::asset_set();
    let mut r = Renderer::new(gpu, config(profile), &assets).expect("renderer");
    r.set_terrain(gpu, Some(walk::terrain(island(), view)))
        .expect("the terrain materials are map sets");
    r
}

/// Pixels the world pass left empty: no surface wrote a distance there.
fn holes(dist: &[f32]) -> usize {
    dist.iter().filter(|&&d| d <= 0.0).count()
}

#[test]
fn walk_shots_match_goldens() {
    let gpu = Gpu::new(&AdapterChoice::Software).expect("lavapipe");
    let assets = oxel_demo::assets::asset_set();
    let spots = Spots::find(island());
    let mut failures = Vec::new();
    for shot in walk::shots(&spots) {
        let mut r = renderer(&gpu, HEADLESS_VIEW, false);
        let snap = walk::snapshot(&assets, island(), &shot);
        let info = r.render(&gpu, &snap, &snap, 1.0);
        assert!(
            info.terrain_patches.1 > 0,
            "{}: no terrain drawn",
            shot.name
        );
        let image = r.capture(&gpu).expect("capture");
        let golden = golden_dir().join(format!("terrain-{}.png", shot.name));
        if let Err(e) = check_golden(&golden, &image, Tolerance::default()) {
            failures.push(e);
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
#[ignore = "representation-screen captures; writes target/terrain-attribute-shots"]
fn attribute_screen_shots() {
    let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/terrain-attribute-shots");
    std::fs::create_dir_all(&out).expect("capture directory");
    let gpu = Gpu::new(&AdapterChoice::Software).expect("lavapipe");
    let assets = oxel_demo::assets::asset_set();
    let spots = Spots::find(island());
    for shot in walk::shots(&spots)
        .into_iter()
        .filter(|s| matches!(s.name, "scree" | "ridge"))
    {
        let mut r = renderer(&gpu, HEADLESS_VIEW, false);
        let snap = walk::snapshot(&assets, island(), &shot);
        r.render(&gpu, &snap, &snap, 1.0);
        r.capture(&gpu)
            .expect("capture")
            .write_png(&out.join(format!("{}.png", shot.name)))
            .expect("write capture");
    }
}

/// Loading simulation water must preserve the terrain's rendered surface.
#[test]
fn exact_water_shots_match_goldens() {
    use oxel_core::Chunks;
    use oxel_core::water::WaterBody;
    use oxel_terrain::stream::{TerrainSource, required_around, water};
    let gpu = Gpu::new(&AdapterChoice::Software).unwrap();
    let spots = Spots::find(island());
    let assets = oxel_demo::assets::asset_set();
    for (name, at) in [("sea", spots.beach), ("river", spots.valley)] {
        let feet = DVec3::new(at[0], walk::ground(island(), at[0], at[1]), at[1]);
        let coords = required_around(&[feet], 1);
        let mut chunks = Chunks::new(Box::new(TerrainSource::new(island().clone()))).unwrap();
        chunks.require(&coords).unwrap();
        let resident = water(&chunks.view(), &coords);
        let mut snap = walk::snapshot(&assets, island(), &walk::shots(&spots)[1]);
        if name == "river" {
            let river = resident
                .bodies
                .iter()
                .find_map(|b| match b {
                    WaterBody::River(r) => Some(r),
                    _ => None,
                })
                .expect("valley river");
            assert!(river.speed > 0.0);
            let center = river
                .sections()
                .iter()
                .min_by(|a, b| {
                    a.center
                        .distance_squared(feet)
                        .total_cmp(&b.center.distance_squared(feet))
                })
                .unwrap()
                .center;
            snap.camera = walk::look_at(center + DVec3::new(3.0, 3.0, 6.0), center);
        }
        snap.instances.clear();
        snap.water = Some(Arc::new(oxel_demo::island::water_scene(resident)));
        let mut r = renderer(&gpu, HEADLESS_VIEW, false);
        r.render(&gpu, &snap, &snap, 1.0);
        let first = r.capture(&gpu).unwrap();
        if name == "sea" {
            let exact_canvas = r.capture_canvas(&gpu).unwrap();
            let (distances, _) = r.capture_debug(&gpu).unwrap();
            let water = snap.water.take();
            r.render(&gpu, &snap, &snap, 1.0);
            let sampled = r.capture_canvas(&gpu).unwrap();
            snap.water = Some(Arc::default());
            r.render(&gpu, &snap, &snap, 1.0);
            let dry = r.capture_canvas(&gpu).unwrap();
            let distant_water: Vec<_> = distances
                .iter()
                .enumerate()
                .filter(|(i, d)| {
                    **d > 512.0 && sampled.rgba[i * 4..i * 4 + 3] != dry.rgba[i * 4..i * 4 + 3]
                })
                .map(|(i, _)| i)
                .collect();
            assert!(
                distant_water.len() > 100,
                "visible sampled sea beyond residency"
            );
            for i in distant_water {
                assert_eq!(
                    &exact_canvas.rgba[i * 4..i * 4 + 3],
                    &sampled.rgba[i * 4..i * 4 + 3],
                    "distant sea survives exact resident water"
                );
            }
            snap.water = water;
        }
        check_golden(
            &golden_dir().join(format!("exact-water-{name}.png")),
            &first,
            Tolerance::default(),
        )
        .unwrap();
        if name == "sea" {
            snap.water = Some(Arc::default());
            r.render(&gpu, &snap, &snap, 1.0);
            assert!(r.water_bodies().bodies.is_empty());
            let cleared = r.capture(&gpu).unwrap();
            snap.water = None;
            r.render(&gpu, &snap, &snap, 1.0);
            assert_ne!(
                cleared,
                r.capture(&gpu).unwrap(),
                "explicit empty water suppresses sampled sea and apron"
            );
        }
        if name == "river" {
            let styled = snap.water.take().unwrap();
            r.render(&gpu, &snap, &snap, 1.0);
            assert_eq!(
                first,
                r.capture(&gpu).unwrap(),
                "the river and its palette are independent of simulation residency"
            );
            snap.water = Some(styled);
            snap.tick = oxel_core::Tick(120);
            r.render(&gpu, &snap, &snap, 1.0);
            let flowing = r.capture(&gpu).unwrap();
            assert_ne!(first, flowing, "current advects the river");
            check_golden(
                &golden_dir().join("exact-water-river-flow.png"),
                &flowing,
                Tolerance::default(),
            )
            .unwrap();
        }
    }
}

#[test]
fn continuous_water_frames_match_goldens() {
    water_frames_match_goldens(|name| {
        !is_low_bank_fixture(name)
            && !name.starts_with("river-seam")
            && !name.starts_with("below-sea")
            && !matches!(
                name,
                "bend-shallows-grazing"
                    | "lake-chop-waterline"
                    | "lake-swimmer-head"
                    | "river-bed-shadow"
                    | "river-sun-casters"
                    | "river-foliage-shadow"
                    | "river-wide-foliage-shadow"
                    | "river-snell-bank"
                    | "lake-phase-sweep"
            )
            && !name.starts_with("lake-head-")
    });
}

#[test]
fn near_surface_frames_match_goldens() {
    water_frames_match_goldens(|name| matches!(name, "lake-chop-waterline" | "lake-swimmer-head"));
}

#[test]
fn lake_phase_sweep_frames_match_goldens() {
    water_frames_match_goldens(|name| name == "lake-phase-sweep");
}

#[test]
fn head_contact_frames_match_goldens() {
    water_frames_match_goldens(|name| name.starts_with("lake-head-"));
}

#[test]
fn lake_window_rim_is_independent_of_a_figure() {
    use oxel_core::glam::DVec2;
    use oxel_demo::water_frames::{FRAMES, frame_terrain, snapshot_at};

    let name = "lake-swimmer-head";
    let shot = FRAMES.iter().position(|&frame| frame == name).unwrap();
    let gpu = Gpu::new(&AdapterChoice::Software).unwrap();
    let assets = oxel_demo::assets::asset_set();
    let mut failures = Vec::new();
    for scale in [1, 2] {
        let (width, height) = (384 * scale, 216 * scale);
        let mut renderer = Renderer::new(
            &gpu,
            RenderConfig {
                width,
                height,
                ..config(false)
            },
            &assets,
        )
        .unwrap();
        renderer
            .set_terrain(&gpu, Some(frame_terrain(name)))
            .unwrap();
        let figure = snapshot_at(shot, 0).unwrap();
        let mut empty = figure.clone();
        empty.instances.clear();
        let mut renders = Vec::new();
        for snap in [&empty, &figure] {
            let proj = renderer.render(&gpu, snap, snap, 1.0).projection;
            let image = renderer.capture(&gpu).unwrap();
            let (_, mask) = renderer.capture_debug(&gpu).unwrap();
            renders.push((proj, image, mask));
        }
        let (proj, empty, _) = &renders[0];
        let (_, figure, mask) = &renders[1];
        let (left, top) = proj.screen_crop();
        for image in [empty, figure] {
            // The open-sky wing is blue throughout the window. Trace its
            // blue threshold from above, and require the crossing to follow
            // one ray elevation. A straight cut across the wing fails this
            // check even if it leaves part of the original arc below it.
            let mut elevations = Vec::new();
            for x in 4 * scale..124 * scale {
                let edge = (0..height / 2).find(|&y| image.get(x, y)[2] < 60).unwrap();
                assert!(edge > 12 * scale, "dark cut at column {x}");
                assert!(
                    (edge + 3 * scale..height / 2).all(|y| image.get(x, y)[2] < 60),
                    "blue sky reappeared below the first edge at column {x}"
                );
                let dir = proj.canvas_dir(DVec2::new(
                    f64::from(x + left) + 0.5,
                    f64::from(edge + top) + 0.5,
                ));
                elevations.push(dir.y);
            }
            let lo = elevations.iter().copied().fold(f64::INFINITY, f64::min);
            let hi = elevations.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            println!("{width}x{height}: Snell rim ray y {lo:.4}..{hi:.4}");
            assert!(hi - lo < 0.025, "Snell rim deviated from its arc");
        }
        let mut changed = 0;
        let mut visible_figure = 0;
        for y in 0..height {
            for x in 0..width {
                let i = ((y + top) * proj.canvas.0 + x + left) as usize;
                let diff = (0..3)
                    .map(|c| empty.get(x, y)[c].abs_diff(figure.get(x, y)[c]))
                    .max()
                    .unwrap();
                if mask[i] & 4 == 0 {
                    visible_figure += usize::from(diff >= 4);
                } else if y < height / 2 && (x < width / 3 || x >= 2 * width / 3) {
                    changed += usize::from(diff >= 3);
                }
            }
        }
        println!(
            "{width}x{height}: {changed} changes outside the figure, {visible_figure} silhouette pixels"
        );
        assert!(visible_figure > 100 * scale as usize);
        if changed != 0 {
            failures.push((width, changed));
        }
    }
    assert!(
        failures.is_empty(),
        "uncovered Snell window changed: {failures:?}"
    );
}

#[test]
fn lake_contact_reflection_is_continuous_at_level_pitch() {
    use oxel_core::InstanceFlags;
    use oxel_core::glam::DVec2;
    use oxel_demo::water_frames::{FRAMES, frame_terrain, snapshot_at};
    use oxel_render::WaterDebug;

    let shot = FRAMES
        .iter()
        .position(|&frame| frame == "lake-head-1m")
        .unwrap();
    let mut scene = snapshot_at(shot, 0).unwrap();
    let heading = scene.camera.rotation() * DVec3::NEG_Z;
    let forward = DVec3::new(heading.x, 0.0, heading.z).normalize();
    scene.instances[0].pos += forward * 0.75;
    scene.instances[0].flags = InstanceFlags::STATIC;
    let contact = scene.instances[0].pos + DVec3::Y * 1.65;
    let gpu = Gpu::new(&AdapterChoice::Software).unwrap();
    let assets = oxel_demo::assets::asset_set();
    for (width, height) in [(384, 216), (768, 432)] {
        let settings = RenderConfig {
            width,
            height,
            water_debug: WaterDebug::NoTransmission,
            ..config(false)
        };
        let mut renderer = Renderer::new(&gpu, settings, &assets).unwrap();
        renderer
            .set_terrain(&gpu, Some(frame_terrain("lake-waterline")))
            .unwrap();
        let mut captures = Vec::new();
        for pitch in [-1.0_f64, 1.0] {
            scene.camera.pitch = pitch.to_radians();
            // Keep the canvas rays aligned while exercising opposite
            // anchor signs at the two camera pitches.
            let mut state = renderer.state();
            state.anchor = Some(
                CameraState {
                    pitch: pitch * 1e-8,
                    ..scene.camera
                }
                .rotation(),
            );
            renderer.resume(&state);
            let projection = renderer.render(&gpu, &scene, &scene, 1.0).projection;
            assert_eq!((projection.anchor * DVec3::NEG_Z).y.signum(), pitch);
            let image = renderer.capture_canvas(&gpu).unwrap();
            let (_, mask) = renderer.capture_debug(&gpu).unwrap();
            let mut offscreen = scene.clone();
            offscreen.instances[0].pos += forward.cross(DVec3::Y) * 20.0;
            renderer.render(&gpu, &offscreen, &offscreen, 1.0);
            let empty = renderer.capture_canvas(&gpu).unwrap();
            captures.push((projection, image, mask, empty));
        }
        let (proj, image, mask, empty) = &captures[0];
        let (next_proj, next_image, next_mask, next_empty) = &captures[1];
        let head = proj.world_to_canvas(contact).unwrap();
        let radius = proj.focal * 0.3 / (contact - proj.eye).length();
        let contrast = |a: [u8; 4], b: [u8; 4]| {
            a[..3]
                .iter()
                .zip(b)
                .map(|(&v, c)| f64::from(v) - f64::from(c))
                .sum::<f64>()
                / 3.0
        };
        let mut differences = Vec::new();
        let mut changed = [0, 0];
        let (canvas_width, canvas_height) = proj.canvas;
        for y in 0..canvas_height {
            for x in 0..canvas_width {
                let pixel = DVec2::new(f64::from(x) + 0.5, f64::from(y) + 0.5);
                if (pixel - head).length() > radius {
                    continue;
                }
                let i = (y * canvas_width + x) as usize;
                let world = proj.eye + proj.canvas_dir(pixel);
                let j = next_proj.world_to_canvas(world).unwrap().floor().as_uvec2();
                if j.x >= canvas_width || j.y >= canvas_height {
                    continue;
                }
                let j = (j.y * canvas_width + j.x) as usize;
                if mask[i] & 12 != 12 || next_mask[j] & 12 != 12 {
                    continue;
                }
                let before = contrast(image.get_index(i), empty.get_index(i));
                let after = contrast(next_image.get_index(j), next_empty.get_index(j));
                changed[0] += usize::from(before.abs() >= 4.0);
                changed[1] += usize::from(after.abs() >= 4.0);
                differences.push((before - after).abs());
            }
        }
        differences.sort_by(f64::total_cmp);
        assert!(differences.len() > 200);
        let p99 = differences[differences.len() * 99 / 100];
        println!(
            "{width}x{height}: {} contact samples, {changed:?} figure changes, p99 {p99:.2}",
            differences.len()
        );
        assert!(
            p99 <= 2.0,
            "{width}x{height} contact reflection popped across level"
        );

        // Move the culled figure just inside the canvas edge. Its visible
        // silhouette must enter without changing the central bank reflection.
        let mut entering = scene.clone();
        entering.instances[0].pos += forward.cross(DVec3::Y) * 1.5;
        let entry = renderer.render(&gpu, &entering, &entering, 1.0).projection;
        let (left, top) = entry.screen_crop();
        let entered = renderer.capture_canvas(&gpu).unwrap();
        let (_, entered_mask) = renderer.capture_debug(&gpu).unwrap();
        let mut silhouette = 0;
        let mut central_reflection = 0;
        for y in 0..canvas_height {
            for x in 0..canvas_width {
                let i = (y * canvas_width + x) as usize;
                if (left + 3 * width / 4..left + width).contains(&x)
                    && (top..top + height).contains(&y)
                    && entered_mask[i] & 4 == 0
                {
                    silhouette += usize::from(
                        (entered.get_index(i)[0]).abs_diff(next_empty.get_index(i)[0]) >= 4,
                    );
                }
                if (canvas_width / 3..2 * canvas_width / 3).contains(&x)
                    && entered_mask[i] & 12 == 12
                {
                    central_reflection += 1;
                    assert_eq!(entered.get_index(i), next_empty.get_index(i));
                }
            }
        }
        assert!(silhouette > 50 && central_reflection > 1000);
    }
}

#[test]
fn lake_phase_sweep_uses_opaque_distance() {
    use oxel_core::glam::{DVec2, Vec3Swizzles};
    use oxel_core::water::WaterWaves;
    use oxel_demo::water_frames::{FRAMES, PHASE_SWEEP_TICKS, frame_terrain, snapshot_at};
    use oxel_render::sky::Atmosphere;
    use oxel_render::{Tonemap, WaterDebug};

    let name = "lake-phase-sweep";
    let shot = FRAMES.iter().position(|&frame| frame == name).unwrap();
    let gpu = Gpu::new(&AdapterChoice::Software).expect("lavapipe");
    let assets = oxel_demo::assets::asset_set();
    let sky = snapshot_at(shot, 0).unwrap().environment.sky.unwrap();
    let exposure = f64::from(Atmosphere::new(sky.haze).light(&sky).exposure);
    for (width, height) in [(384, 216), (768, 432)] {
        let mut settings = config(false);
        settings.width = width;
        settings.height = height;
        settings.look.tonemap = Tonemap::Aces;
        settings.look.saturation = 1.0;
        settings.look.contrast = 1.0;
        settings.look.aerial = 0.0;
        settings.look.ssao = 0.0;
        settings.water_debug = WaterDebug::NoCaustics;
        let mut renderer = Renderer::new(&gpu, settings, &assets).unwrap();
        renderer
            .set_terrain(&gpu, Some(frame_terrain(name)))
            .unwrap();

        let mut depths = Vec::new();
        let mut wrong = [0; 2];
        let mut dry_near_samples = 0;
        for tick in PHASE_SWEEP_TICKS {
            let snap = snapshot_at(shot, tick).unwrap();
            let proj = renderer.render(&gpu, &snap, &snap, 1.0).projection;
            let wet = renderer.capture_canvas(&gpu).unwrap();
            let (_, mask) = renderer.capture_debug(&gpu).unwrap();
            let mut dry = snap.clone();
            dry.water = Some(Arc::new(Default::default()));
            renderer.render(&gpu, &dry, &dry, 1.0);
            let opaque = renderer.capture_canvas(&gpu).unwrap();
            let (dist, _) = renderer.capture_debug(&gpu).unwrap();
            let (left, top) = proj.screen_crop();
            let forward = proj.anchor * DVec3::NEG_Z;
            let waves = WaterWaves::LAKE;
            let height_at = |xz| waves.displacement(xz, tick as f64, 0.0, 0.0);
            let eye_depth = 0.08 + height_at(proj.eye.xz());
            let lighting = oxel_core::libm::exp(-0.14 * eye_depth);
            let scatter = 0.032 * exposure;
            depths.push(eye_depth);
            let grid = proj.eye.xz().floor() - DVec2::ONE;
            let heights: [[f64; 4]; 4] = std::array::from_fn(|z| {
                std::array::from_fn(|x| height_at(grid + DVec2::new(x as f64, z as f64)))
            });
            let mut samples = [0; 2];
            let mut phase_wrong = [0; 2];
            for y in top..top + height {
                for x in left..left + width {
                    let i = (y * proj.canvas.0 + x) as usize;
                    let ray = proj.canvas_dir(DVec2::new(f64::from(x) + 0.5, f64::from(y) + 0.5));
                    let near = ray * (0.05 / ray.dot(forward));
                    let q = proj.eye.xz() + near.xz();
                    let a = q.floor();
                    let f = q - a;
                    let cell = (a - grid).as_usizevec2();
                    let b = if f.x > f.y {
                        heights[cell.y][cell.x + 1]
                    } else {
                        heights[cell.y + 1][cell.x]
                    };
                    // Independently interpolate the lake grid triangle.
                    let surface = heights[cell.y][cell.x] * (1.0 - f.max_element())
                        + b * (f.x - f.y).abs()
                        + heights[cell.y + 1][cell.x + 1] * f.min_element();
                    let depth = 0.08 + surface - near.y;
                    // One near-height texel can straddle a triangle edge.
                    if depth.abs() < 0.0005 {
                        continue;
                    }
                    dry_near_samples += u32::from(depth < 0.0);
                    if mask[i] & 4 != 0 {
                        samples[0] += 1;
                        phase_wrong[0] += u32::from((mask[i] & 8 != 0) != (depth > 0.0));
                        // The trough of default chop is above this eye.
                        // A downward ray to nearby geometry cannot cross it.
                        phase_wrong[1] += u32::from(ray.y < 0.0 && (0.05..=6.0).contains(&dist[i]));
                        continue;
                    }
                    let original = opaque.get_index(i)[1];
                    let actual = wet.get_index(i)[1];
                    if depth < 0.0 {
                        phase_wrong[0] += u32::from(actual.abs_diff(original) > 2);
                        continue;
                    }
                    if dist[i] <= 0.0 {
                        phase_wrong[0] +=
                            u32::from(!matches_aces_green(actual, scatter * lighting, 2));
                        continue;
                    }
                    if !(0.05..=6.0).contains(&dist[i]) {
                        continue;
                    }
                    if !(45..230).contains(&original) {
                        continue;
                    }
                    samples[1] += 1;
                    let expected = phase_green(original, dist[i], lighting, scatter, 0.14);
                    phase_wrong[1] += u32::from(!matches_aces_green(actual, expected, 4));
                }
            }
            println!(
                "{width}x{height} tick {tick} depth {eye_depth:.3}: {phase_wrong:?} errors over {samples:?} surface/opaque samples"
            );
            assert!(samples.into_iter().all(|n| n > width));
            for (total, phase) in wrong.iter_mut().zip(phase_wrong) {
                *total += phase;
            }
        }
        assert!(depths.iter().any(|&depth| depth < 0.06));
        assert!(depths.iter().any(|&depth| depth > 0.10));
        assert!(dry_near_samples > 0, "the trough must cross the near plane");
        assert_eq!(wrong, [0, 0], "medium and opaque-hit transmittance");
    }
}

fn phase_green(opaque: u8, distance: f32, lighting: f64, scatter: f64, absorption: f64) -> f64 {
    // Invert ACES before applying Beer-Lambert transmission to the opaque colour.
    let lit = srgb_to_linear(opaque);
    let a = 2.51 - lit * 2.43;
    let b = 0.03 - lit * 0.59;
    let value = ((b * b + 4.0 * a * lit * 0.14).sqrt() - b) / (2.0 * a);
    let transmit = oxel_core::libm::exp(-absorption * f64::from(distance));
    lighting * (value * transmit + scatter * (1.0 - transmit))
}

#[test]
fn direct_water_uses_the_hit_on_a_grazing_triangle() {
    use oxel_core::glam::Vec3Swizzles;
    use oxel_core::water::{WaterBody, WaterLook, WaterScene, WaterWaves};
    use oxel_demo::water_frames::{FRAMES, frame_terrain, snapshot_at};
    use oxel_render::terrain::OceanDomain;
    use oxel_render::{TerrainField, TerrainSamples, Tonemap, WaterDebug};

    struct LakeAbsorption(Arc<dyn TerrainField>, f32);
    impl TerrainField for LakeAbsorption {
        fn bounds(&self) -> ([f64; 2], [f64; 2]) {
            self.0.bounds()
        }
        fn sea_level(&self) -> Option<f64> {
            self.0.sea_level()
        }
        fn ocean_domain(&self) -> Option<OceanDomain> {
            self.0.ocean_domain()
        }
        fn sea_look(&self) -> WaterLook {
            self.0.sea_look()
        }
        fn water_geometry(&self) -> Option<WaterScene> {
            let mut scene = self.0.water_geometry()?;
            for (body, look) in scene.water.bodies.iter().zip(&mut scene.looks) {
                if matches!(body, WaterBody::Pool(_)) {
                    look.absorption[1] = self.1;
                }
            }
            Some(scene)
        }
        fn sample(&self, origin: [f64; 2], spacing: f64, side: usize) -> TerrainSamples {
            self.0.sample(origin, spacing, side)
        }
    }

    let name = "lake-phase-sweep";
    let shot = FRAMES.iter().position(|&frame| frame == name).unwrap();
    let mut frame = snapshot_at(shot, 50).unwrap();
    frame.camera.pos += DVec3::new(0.71, 0.0, 0.53);
    frame.environment.sky = None;
    frame.environment.ambient = [0.7; 3];

    let gpu = Gpu::new(&AdapterChoice::Software).expect("lavapipe");
    let mut settings = config(false);
    settings.width = 768;
    settings.height = 432;
    settings.look.tonemap = Tonemap::Aces;
    settings.look.saturation = 1.0;
    settings.look.contrast = 1.0;
    settings.look.exposure = 1.0;
    settings.look.ssao = 0.0;
    settings.water_debug = WaterDebug::NoCaustics;
    let mut renderer = Renderer::new(&gpu, settings, &oxel_demo::assets::asset_set()).unwrap();
    let mut dry = frame.clone();
    dry.water = Some(Arc::new(Default::default()));
    for absorption in [0.14, 0.65] {
        let mut terrain = frame_terrain(name);
        terrain.field = Arc::new(LakeAbsorption(terrain.field, absorption as f32));
        renderer.set_terrain(&gpu, Some(terrain)).unwrap();
        let projection = renderer.render(&gpu, &frame, &frame, 1.0).projection;
        let (left, top) = projection.screen_crop();
        let index = ((top + 253) * projection.canvas.0 + left + 500) as usize;
        let actual = renderer.capture_canvas(&gpu).unwrap().get_index(index)[1];
        let (distance, mask) = renderer.capture_debug(&gpu).unwrap();
        assert_eq!(mask[index] & 4, 0, "the triangle must be directly visible");
        let distance = distance[index];
        assert!(
            (2.35..2.45).contains(&distance),
            "opaque hit at {distance} m"
        );

        renderer.render(&gpu, &dry, &dry, 1.0);
        let opaque = renderer.capture_canvas(&gpu).unwrap().get_index(index)[1];
        let eye_depth = 0.08 + WaterWaves::LAKE.displacement(projection.eye.xz(), 50.0, 0.0, 0.0);
        let lighting = oxel_core::libm::exp(-absorption * eye_depth);
        let expected = phase_green(opaque, distance, lighting, 0.032, absorption);
        // 0.145.0 used a 6.21 m lighting offset for the same opaque hit.
        let snapped = phase_green(opaque, 6.21, lighting, 0.032, absorption);
        println!("absorption {absorption}: hit {distance:.3} m, green {actual}, dry {opaque}");
        assert!(
            matches_aces_green(actual, expected, 2) && !matches_aces_green(actual, snapped, 2),
            "absorption {absorption}: green {actual}, dry {opaque}, expected linear {expected}, snapped {snapped}"
        );
    }
}

fn matches_aces_green(actual: u8, exposure_scaled_light: f64, tolerance: u8) -> bool {
    let x = exposure_scaled_light;
    let mapped = x * (2.51 * x + 0.03) / (x * (2.43 * x + 0.59) + 0.14);
    let low = srgb_to_linear(actual.saturating_sub(tolerance));
    let high = srgb_to_linear(actual.saturating_add(tolerance));
    (low..=high).contains(&mapped)
}

fn srgb_to_linear(channel: u8) -> f64 {
    let c = f64::from(channel) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        oxel_core::libm::pow((c + 0.055) / 1.055, 2.4)
    }
}

#[test]
fn river_bank_frames_match_goldens() {
    water_frames_match_goldens(|name| is_low_bank_fixture(name) || name == "bend-shallows-grazing");
}

#[test]
fn river_bed_shadow_frames_match_goldens() {
    water_frames_match_goldens(|name| name == "river-bed-shadow");
}

#[test]
fn snell_bank_frames_match_goldens() {
    water_frames_match_goldens(|name| name == "river-snell-bank");
}

#[test]
fn snell_window_transmits_the_rising_bank_material() {
    use oxel_demo::water_frames::{FRAMES, frame_terrain, snapshot_at};
    use oxel_render::WaterDebug;

    let name = "river-snell-bank";
    let shot = FRAMES.iter().position(|&frame| frame == name).unwrap();
    let snap = snapshot_at(shot, 10).unwrap();
    let gpu = Gpu::new(&AdapterChoice::Software).unwrap();
    let assets = oxel_demo::assets::asset_set();
    let terrain = frame_terrain(name);
    let mut recolored = terrain.clone();
    recolored.materials[0] = terrain.materials[6];
    for scale in [1, 2] {
        let (width, height) = (384 * scale, 216 * scale);
        let mut renderer = Renderer::new(
            &gpu,
            RenderConfig {
                width,
                height,
                water_debug: WaterDebug::NoReflectionTrace,
                ..config(false)
            },
            &assets,
        )
        .unwrap();
        renderer.set_terrain(&gpu, Some(terrain.clone())).unwrap();
        let proj = renderer.render(&gpu, &snap, &snap, 1.0).projection;
        let normal = renderer.capture(&gpu).unwrap();
        let geometry = renderer.capture_debug(&gpu).unwrap();
        renderer.set_terrain(&gpu, Some(recolored.clone())).unwrap();
        renderer.render(&gpu, &snap, &snap, 1.0);
        let contrast = renderer.capture(&gpu).unwrap();
        assert_eq!(renderer.capture_debug(&gpu).unwrap(), geometry);

        // Only the upper bank's grass material changes. Count the visible
        // response on water pixels under the tree line with reflection off.
        let (_, mask) = geometry;
        let (left, top) = proj.screen_crop();
        let mut transmitted = 0;
        for y in 55 * scale..110 * scale {
            for x in 45 * scale..165 * scale {
                let index = ((y + top) * proj.canvas.0 + x + left) as usize;
                if mask[index] & 12 == 12
                    && (0..3).any(|c| normal.get(x, y)[c].abs_diff(contrast.get(x, y)[c]) >= 4)
                {
                    transmitted += 1;
                }
            }
        }
        println!("{width}x{height}: {transmitted} transmitted bank pixels");
        assert!(
            transmitted >= 450 * scale * scale,
            "{width}x{height}: missing refracted bank below the tree line"
        );
    }
}

#[test]
fn river_foliage_shadow_frames_match_goldens() {
    water_frames_match_goldens(|name| name == "river-foliage-shadow");
}

#[test]
fn off_camera_tree_shadows_cross_river_columns_like_model_shadows() {
    use oxel_core::glam::{DQuat, DVec2};
    use oxel_core::{Instance, InstanceFlags};
    use oxel_demo::water_frames::{FRAMES, SHADOW_BED_HEIGHT, frame_terrain, snapshot};
    use oxel_render::WaterDebug;

    let name = "river-foliage-shadow";
    let terrain = frame_terrain(name);
    let frame = snapshot(FRAMES.iter().position(|&n| n == name).unwrap()).unwrap();
    // Use the identical off-camera meshes as ordinary snapshot casters.
    let mut models = frame.clone();
    models.instances = (0..2)
        .flat_map(|cz| terrain.field.foliage(-1, cz))
        .map(|plant| Instance {
            key: plant.key,
            model: plant.mid,
            pos: plant.pos,
            scale: plant.scale,
            rot: DQuat::from_rotation_y(plant.yaw),
            fade: 0,
            flags: InstanceFlags::STATIC | InstanceFlags::CASTS_SHADOW,
            skinned: None,
        })
        .collect();
    assert_eq!(models.instances.len(), 36);
    let gpu = Gpu::new(&AdapterChoice::Software).unwrap();
    let assets = oxel_demo::assets::asset_set();
    let mut measured = Vec::new();
    for (width, height) in [(384, 216), (768, 432)] {
        let mut settings = RenderConfig {
            width,
            height,
            ..config(false)
        };
        settings.stabilizer.enabled = false;
        let mut renderer = Renderer::new(&gpu, settings, &assets).unwrap();
        renderer.set_terrain(&gpu, Some(terrain.clone())).unwrap();
        let projection = renderer.render(&gpu, &frame, &frame, 1.0).projection;
        let foliage = renderer.capture_canvas(&gpu).unwrap();
        let (_, mask) = renderer.capture_debug(&gpu).unwrap();
        let cached = renderer.render(&gpu, &frame, &frame, 1.0);
        assert_eq!(cached.cascade_redraws, 0);
        renderer.set_water_debug(WaterDebug::NoSunCastersFoliage);
        renderer.render(&gpu, &models, &models, 1.0);
        let model = renderer.capture_canvas(&gpu).unwrap();
        renderer.render(&gpu, &frame, &frame, 1.0);
        let lit = renderer.capture_canvas(&gpu).unwrap();

        let mut bins = [(0u32, 0i32, 0i32); 4];
        for (i, mask) in mask.into_iter().enumerate() {
            let water = mask & 4 != 0;
            let w = projection.canvas.0 as usize;
            let ray = projection.canvas_dir(DVec2::new((i % w) as f64 + 0.5, (i / w) as f64 + 0.5));
            if ray.y >= 0.0 {
                continue;
            }
            let ground = if water { SHADOW_BED_HEIGHT } else { 0.8 };
            let hit = projection.eye + ray * ((ground - projection.eye.y) / ray.y);
            if !(59.0..69.0).contains(&hit.z)
                || (water && !(2.0..5.0).contains(&hit.x))
                || (!water && !(11.0..15.0).contains(&hit.x))
            {
                continue;
            }
            let loss = |image: &oxel_render::Image| -> i32 {
                lit.get_index(i)[..3]
                    .iter()
                    .zip(&image.get_index(i)[..3])
                    .map(|(&a, &b)| i32::from(a) - i32::from(b))
                    .sum()
            };
            let bin = &mut bins[usize::from(water) * 2 + usize::from(hit.z >= 64.0)];
            bin.0 += 1;
            bin.1 += loss(&foliage);
            bin.2 += loss(&model);
        }
        let means =
            bins.map(|(n, f, m)| (n, f64::from(f) / f64::from(n), f64::from(m) / f64::from(n)));
        println!(
            "{width}x{height} dry then wet, before and after z=64 (pixels, foliage, models): {means:?}"
        );
        measured.push(means);
    }
    for means in measured {
        let [(_, before, _), (_, after, _), ..] = means;
        assert!(
            (0.95..=1.05).contains(&(after / before)),
            "dry-bank shadow changed strength across z=64: {before:.2} to {after:.2}"
        );
        for (count, foliage, model) in means {
            assert!(
                count > 50 && model > 3.0,
                "the off-camera model must shade each band"
            );
            // On 0.151.0, foliage beyond z=64 lost 0.00/0.003 RGB-sum levels
            // on dry ground/the bed at both sizes; models still lost 7.68–121.22.
            assert!(
                (foliage - model).abs() < 1.0,
                "foliage {foliage:.2}, model {model:.2}"
            );
        }
    }
}

#[test]
fn wide_shadow_only_foliage_keeps_the_bank_shadow_across_the_column_join() {
    use oxel_core::glam::DVec2;
    use oxel_demo::water_frames::{FRAMES, client, frame_terrain, snapshot};
    use oxel_render::WaterDebug;

    let name = "river-wide-foliage-shadow";
    let terrain = frame_terrain(name);
    let frame = snapshot(FRAMES.iter().position(|&n| n == name).unwrap()).unwrap();
    assert_eq!(terrain.field.foliage(-7, 0).len(), 1);
    assert_eq!(terrain.field.foliage(-9, 1).len(), 1);
    let gpu = Gpu::new(&AdapterChoice::Software).unwrap();
    let assets = (client(name).assets)();
    let mut renderer = Renderer::new(&gpu, config(false), &assets).unwrap();
    renderer.set_terrain(&gpu, Some(terrain)).unwrap();
    let projection = renderer.render(&gpu, &frame, &frame, 1.0).projection;
    let shadowed = renderer.capture_canvas(&gpu).unwrap();
    renderer.set_water_debug(WaterDebug::NoSunCastersFoliage);
    renderer.render(&gpu, &frame, &frame, 1.0);
    let lit = renderer.capture_canvas(&gpu).unwrap();
    let mut count = [0_u32; 2];
    let mut sum = [0_i32; 2];
    for y in 0..projection.canvas.1 {
        for x in 0..projection.canvas.0 {
            let ray = projection.canvas_dir(DVec2::new(f64::from(x) + 0.5, f64::from(y) + 0.5));
            if ray.y >= 0.0 {
                continue;
            }
            let hit = projection.eye + ray * ((0.8 - projection.eye.y) / ray.y);
            if !(59.0..69.0).contains(&hit.z) || !(11.0..15.0).contains(&hit.x) {
                continue;
            }
            let i = usize::from(hit.z >= 64.0);
            count[i] += 1;
            sum[i] += lit.get(x, y)[..3]
                .iter()
                .zip(&shadowed.get(x, y)[..3])
                .map(|(&a, &b)| i32::from(a) - i32::from(b))
                .sum::<i32>();
        }
    }
    let [before, after] = std::array::from_fn(|i| f64::from(sum[i]) / f64::from(count[i]));
    println!("wide canopy shadow at z=64, RGB-sum loss: {before:.2} and {after:.2}");
    assert!(count.into_iter().all(|n| n > 200));
    assert!(before > 50.0 && (0.95..=1.05).contains(&(after / before)));
}

#[test]
fn distant_ground_keeps_its_light_beyond_the_foliage_draw_range() {
    use oxel_core::{EntityKey, chunk::CHUNK_SIZE, glam::DVec2, snapshot::Sky};
    use oxel_demo::assets::model;
    use oxel_render::foliage::Plant;
    use oxel_render::{Terrain, TerrainField, TerrainSamples, WaterDebug};

    struct DistanceBand(bool);

    impl TerrainField for DistanceBand {
        fn bounds(&self) -> ([f64; 2], [f64; 2]) {
            ([-192.0, -256.0], [192.0, 64.0])
        }

        fn sea_level(&self) -> Option<f64> {
            None
        }

        fn ocean_domain(&self) -> Option<oxel_render::terrain::OceanDomain> {
            None
        }

        fn sea_look(&self) -> oxel_core::water::WaterLook {
            Default::default()
        }

        fn water_geometry(&self) -> Option<oxel_core::water::WaterScene> {
            None
        }

        fn sample(&self, _origin: [f64; 2], _spacing: f64, side: usize) -> TerrainSamples {
            let mut weights = [0; oxel_render::terrain::TERRAIN_MATERIALS];
            weights[0] = 255;
            TerrainSamples {
                side,
                heights: vec![0.0; side * side],
                normals: vec![[0.0, 1.0, 0.0]; side * side],
                weights: vec![weights; side * side],
                water: vec![f32::NAN; side * side],
            }
        }

        fn foliage(&self, cx: i32, cz: i32) -> Vec<Plant> {
            (0..24_u32)
                .flat_map(|i| (0..12_u32).map(move |j| (i, j)))
                .filter_map(|(i, j)| {
                    let x = -46.0 + 4.0 * f64::from(i);
                    let z = -52.0 - 7.0 * f64::from(j);
                    if (self.0 && x.abs() < 5.0)
                        || (!self.0 && j >= 4)
                        || (cx, cz)
                            != (
                                (x / CHUNK_SIZE).floor() as i32,
                                (z / CHUNK_SIZE).floor() as i32,
                            )
                    {
                        return None;
                    }
                    Some(Plant {
                        key: EntityKey(1 + u64::from(i * 12 + j)),
                        pos: DVec3::new(x, 0.0, z),
                        yaw: f64::from(i + j),
                        tilt: oxel_core::glam::DQuat::IDENTITY,
                        scale: 2.5,
                        near: model::FOLIAGE_TREE_NEAR,
                        mid: model::FOLIAGE_TREE_MID,
                        impostors: [model::FOLIAGE_TREE_VIEW0; 8],
                        range: 48.0,
                        near_range: 0.0,
                        casts_shadow: true,
                    })
                })
                .collect()
        }
    }

    let gpu = Gpu::new(&AdapterChoice::Software).unwrap();
    let assets = oxel_demo::assets::asset_set();
    let mut renderer = Renderer::new(&gpu, config(false), &assets).unwrap();
    let mut measured = Vec::new();
    for road in [false, true] {
        let sun = if road {
            DVec3::new(-1.0, 0.38, 0.45)
        } else {
            DVec3::new(0.0, 0.35, 1.0)
        }
        .normalize();
        let mut scene = oxel_core::Snapshot::default();
        scene.camera.pos = DVec3::new(0.0, 5.0, 0.0);
        scene.camera.pitch = -0.12;
        scene.environment.sky = Some(Sky {
            hour: 16.0,
            sun,
            moon: -sun,
            pole: DVec3::Y,
            illuminance: 32.0,
            haze: 1.0,
            daylight: 1.0,
        });
        renderer
            .set_terrain(
                &gpu,
                Some(Terrain {
                    field: Arc::new(DistanceBand(road)),
                    materials: walk::MATERIALS,
                    view_distance: 192.0,
                }),
            )
            .unwrap();
        renderer.set_water_debug(WaterDebug::Off);
        let frame = renderer.render(&gpu, &scene, &scene, 1.0);
        assert_eq!(frame.drawn, 0, "distant trees showed up in the ground band");
        let normal = renderer.capture_canvas(&gpu).unwrap();
        let (depth, _) = renderer.capture_debug(&gpu).unwrap();
        let w = frame.projection.canvas.0 as usize;
        let mut total = 0.0;
        let mut count = 0;
        for (i, d) in depth.into_iter().enumerate() {
            let ray = frame
                .projection
                .canvas_dir(DVec2::new((i % w) as f64 + 0.5, (i / w) as f64 + 0.5));
            let hit = frame.projection.eye + f64::from(d) * ray;
            if !(50.0..=150.0).contains(&-hit.z)
                || hit.y.abs() > 0.1
                || hit.x.abs() > if road { 4.0 } else { 25.0 }
            {
                continue;
            }
            count += 1;
            let [r, g, b, _] = normal.get_index(i);
            total += 0.2126 * f64::from(r) + 0.7152 * f64::from(g) + 0.0722 * f64::from(b);
        }
        assert!(count > 100);
        let mean = total / f64::from(count);
        // Ground-only means measured with the 0.151.0 renderer on lavapipe.
        let reference = if road { 117.542 } else { 117.190 };
        println!(
            "road={road}: {count} ground pixels, display luma {mean:.3}, reference {reference:.3}"
        );
        measured.push((mean, reference));
    }
    for (mean, reference) in measured {
        assert!(
            (mean - reference).abs() <= 1.0,
            "distant ground luma {mean:.3}, reference {reference:.3}"
        );
    }
}

#[test]
fn forwarding_world_field_keeps_the_generated_water_frame_identical() {
    use oxel_core::water::{WaterLook, WaterScene};
    use oxel_demo::water_frames::{FRAMES, frame_terrain, snapshot};
    use oxel_render::terrain::OceanDomain;
    use oxel_render::{TerrainField, TerrainSamples};

    struct Forward(Arc<dyn TerrainField>);
    impl TerrainField for Forward {
        fn bounds(&self) -> ([f64; 2], [f64; 2]) {
            self.0.bounds()
        }
        fn sea_level(&self) -> Option<f64> {
            self.0.sea_level()
        }
        fn ocean_domain(&self) -> Option<OceanDomain> {
            self.0.ocean_domain()
        }
        fn sea_look(&self) -> WaterLook {
            self.0.sea_look()
        }
        fn water_geometry(&self) -> Option<WaterScene> {
            self.0.water_geometry()
        }
        fn sample(&self, origin: [f64; 2], spacing: f64, side: usize) -> TerrainSamples {
            self.0.sample(origin, spacing, side)
        }
    }
    let gpu = Gpu::new(&AdapterChoice::Software).unwrap();
    let assets = oxel_demo::assets::asset_set();
    let mut renderer = Renderer::new(&gpu, config(false), &assets).unwrap();
    for name in ["ocean-beach", "bend-bank"] {
        let scene = snapshot(FRAMES.iter().position(|&frame| frame == name).unwrap()).unwrap();
        let mut terrain = frame_terrain(name);
        renderer.set_terrain(&gpu, Some(terrain.clone())).unwrap();
        renderer.render(&gpu, &scene, &scene, 1.0);
        let image = renderer.capture_canvas(&gpu).unwrap();
        let depth_mask = renderer.capture_debug(&gpu).unwrap();
        assert!(depth_mask.1.iter().any(|m| m & 4 != 0));
        terrain.field = Arc::new(Forward(terrain.field));
        renderer.set_terrain(&gpu, Some(terrain)).unwrap();
        renderer.render(&gpu, &scene, &scene, 1.0);
        assert_eq!(renderer.capture_canvas(&gpu).unwrap(), image, "{name}");
        assert_eq!(renderer.capture_debug(&gpu).unwrap(), depth_mask, "{name}");
    }
}

#[test]
fn river_bed_shadow_survives_the_cascade_overlap() {
    use oxel_asset::{AssetSet, MeshData, ModelId};
    use oxel_core::glam::{DQuat, DVec2};
    use oxel_core::{EntityKey, Instance, InstanceFlags};
    use oxel_demo::water_frames::{FRAMES, SHADOW_BED_HEIGHT, frame_terrain, snapshot};
    use oxel_render::WaterDebug;
    use oxel_render::sun::{Basis, cascade};

    let name = "river-bed-shadow";
    let terrain = frame_terrain(name);
    let mut scene = snapshot(FRAMES.iter().position(|&frame| frame == name).unwrap()).unwrap();
    let feet = scene.instances[0].pos;
    let sun = scene.environment.sky.as_ref().unwrap().sun;
    let basis = Basis::toward(sun);
    let near = cascade(&basis, scene.camera.pos, 8.0);
    let gpu = Gpu::new(&AdapterChoice::Software).unwrap();
    let mut assets = oxel_demo::assets::asset_set();
    let model = ModelId(u32::try_from(assets.models.len()).unwrap());
    assets.models.extend(
        AssetSet::from_meshes(vec![MeshData::cuboid([32.0, 0.02, 32.0], [0.5; 3])], vec![]).models,
    );
    // A uniform near-contact shadow crosses the split. The receiving
    // terrain and transmitting river are both rendered by the demo field.
    scene.instances = vec![Instance {
        key: EntityKey(101),
        model,
        pos: DVec3::new(feet.x, SHADOW_BED_HEIGHT + 0.09, feet.z),
        rot: DQuat::IDENTITY,
        scale: 1.0,
        flags: InstanceFlags::STATIC | InstanceFlags::CASTS_SHADOW | InstanceFlags::SHADOW_ONLY,
        fade: 0,
        skinned: None,
    }];
    for (width, height) in [(384, 216), (768, 432)] {
        let mut config = RenderConfig {
            width,
            height,
            look: oxel_render::Look {
                ssao: 0.0,
                ..walk::look()
            },
            ..config(false)
        };
        config.stabilizer.enabled = false;
        let mut renderer = Renderer::new(&gpu, config, &assets).unwrap();
        renderer.set_terrain(&gpu, Some(terrain.clone())).unwrap();
        let projection = renderer.render(&gpu, &scene, &scene, 1.0).projection;
        let (_, mask) = renderer.capture_debug(&gpu).unwrap();
        let shaded = renderer.capture_canvas(&gpu).unwrap();
        renderer.set_water_debug(WaterDebug::NoShadows);
        renderer.render(&gpu, &scene, &scene, 1.0);
        let lit = renderer.capture_canvas(&gpu).unwrap();
        let mut bins = [(0u32, 0i32); 6];
        for (i, mask) in mask.into_iter().enumerate() {
            if mask & 4 == 0 {
                continue;
            }
            let w = width as usize;
            let ray = projection.canvas_dir(DVec2::new((i % w) as f64 + 0.5, (i / w) as f64 + 0.5));
            let hit = projection.eye + ray * ((SHADOW_BED_HEIGHT - projection.eye.y) / ray.y);
            let q = basis.to_light(hit - near.center);
            let lateral = q.x.abs().max(q.y.abs());
            if ray.y >= 0.0 || !(6.4..7.9).contains(&lateral) || hit.distance(feet) > 9.0 {
                continue;
            }
            let contrast: i32 = lit.get_index(i)[..3]
                .iter()
                .zip(&shaded.get_index(i)[..3])
                .map(|(&a, &b)| i32::from(a) - i32::from(b))
                .sum();
            let bin = &mut bins[((lateral - 6.4) * 4.0) as usize];
            bin.0 += 1;
            bin.1 += contrast;
        }
        let means = bins.map(|(n, sum)| f64::from(sum) / f64::from(n));
        println!("{width}x{height} submerged shadow across overlap {bins:?}: {means:?}");
        assert!(
            bins.iter().all(|&(n, _)| n > 20),
            "too little bed across the split"
        );
        // The 0.147.0 shader reaches zero in the last band at 1x.
        assert!(
            means.iter().all(|&mean| mean > 40.0),
            "shadow faded out: {means:?}"
        );
        assert!(
            means
                .windows(2)
                .all(|pair| (pair[0] - pair[1]).abs() < 10.0),
            "shadow step: {means:?}"
        );
    }
}

#[test]
fn sun_caster_diagnostics_keep_river_geometry_and_point_shadows() {
    use oxel_demo::water_frames::{FRAMES, frame_terrain, snapshot};
    use oxel_render::WaterDebug::{self, *};

    let name = "river-sun-casters";
    let scene = snapshot(FRAMES.iter().position(|&frame| frame == name).unwrap()).unwrap();
    let terrain = frame_terrain(name);
    let assets = oxel_demo::assets::asset_set();
    let gpu = Gpu::new(&AdapterChoice::Software).unwrap();
    for (width, height) in [(384, 216), (768, 432)] {
        let mut renderer = Renderer::new(
            &gpu,
            RenderConfig {
                width,
                height,
                ..config(false)
            },
            &assets,
        )
        .unwrap();
        renderer.set_terrain(&gpu, Some(terrain.clone())).unwrap();
        let baseline = renderer.render(&gpu, &scene, &scene, 1.0);
        assert_eq!(baseline.cascade_redraws, 4);
        assert!(baseline.shadow_faces > 0);
        let normal = renderer.capture_canvas(&gpu).unwrap();
        let geometry = renderer.capture_debug(&gpu).unwrap();
        let bed_color_count = |image: &Image, color| {
            geometry
                .1
                .iter()
                .enumerate()
                .filter(|&(i, mask)| mask & 4 != 0 && image.get_index(i) == color)
                .count()
        };
        let mut categories = None;
        for mode in [
            SunCasters,
            SunCoverage,
            NoSunCastersTerrain,
            NoSunCastersWater,
            NoSunCastersModels,
            NoSunCastersFoliage,
        ] {
            renderer.set_water_debug(mode);
            let info = renderer.render(&gpu, &scene, &scene, 1.0);
            assert_eq!(info.shadow_faces, 0, "{mode:?} invalidated point shadows");
            assert_eq!(info.drawn, baseline.drawn, "{mode:?} changed visible draws");
            assert_eq!(renderer.capture_debug(&gpu).unwrap(), geometry, "{mode:?}");
            let image = renderer.capture_canvas(&gpu).unwrap();
            let water_changes = geometry
                .1
                .iter()
                .enumerate()
                .filter(|&(i, mask)| mask & 4 != 0 && image.get_index(i) != normal.get_index(i))
                .count();
            println!("{width}x{height} {mode:?}: {water_changes} changed water pixels");
            if mode == NoSunCastersWater {
                assert!(image == normal, "water wrote opaque sun shadows");
                assert_eq!(
                    info.cascade_redraws, 0,
                    "water changed the sun caster lists"
                );
            } else {
                assert!(water_changes > 20, "{mode:?} missed the river bed");
                if mode != SunCoverage {
                    assert!(
                        info.cascade_redraws > 0,
                        "{mode:?} reused a stale caster map"
                    );
                }
            }
            let terrain = [249, 160, 56, 255];
            let models = [246, 69, 56, 255];
            let foliage = [69, 228, 80, 255];
            let light = [211, 211, 211, 255];
            match mode {
                SunCasters => {
                    for color in [terrain, models, foliage, light] {
                        assert!(bed_color_count(&image, color) > 100, "missing {color:?}");
                    }
                    categories = Some(image);
                }
                SunCoverage => {
                    for color in [[31, 131, 144, 255], [89, 211, 105, 255], light] {
                        assert!(bed_color_count(&image, color) > 100, "missing {color:?}");
                    }
                }
                NoSunCastersTerrain | NoSunCastersModels | NoSunCastersFoliage => {
                    let categories = categories.as_ref().unwrap();
                    let expected = match mode {
                        NoSunCastersTerrain => terrain,
                        NoSunCastersModels => models,
                        _ => foliage,
                    };
                    for color in [terrain, models, foliage] {
                        let changed = geometry
                            .1
                            .iter()
                            .enumerate()
                            .filter(|&(i, mask)| {
                                mask & 4 != 0
                                    && categories.get_index(i) == color
                                    && normal.get_index(i) != image.get_index(i)
                            })
                            .count();
                        if color == expected {
                            assert!(
                                changed > bed_color_count(categories, color) / 2,
                                "{mode:?}: {changed} pixels for {color:?}"
                            );
                        } else {
                            assert!(
                                changed < bed_color_count(categories, color) / 4,
                                "{mode:?}: {changed} pixels for {color:?}"
                            );
                        }
                    }
                }
                _ => {}
            }
            renderer.set_water_debug(WaterDebug::Off);
            renderer.render(&gpu, &scene, &scene, 1.0);
            assert!(
                renderer.capture_canvas(&gpu).unwrap() == normal,
                "{mode:?} left stale shadows"
            );
        }
        // Exercise the water submission itself. Removing the course and ocean
        // affects the rasterized surface but leaves both shadow caches valid.
        let mut dry = scene.clone();
        dry.water = Some(Arc::default());
        let dry_info = renderer.render(&gpu, &dry, &dry, 1.0);
        assert_eq!(dry_info.cascade_redraws, 0);
        assert_eq!(dry_info.shadow_faces, 0);
        assert_ne!(renderer.capture_debug(&gpu).unwrap().1, geometry.1);
    }
}

#[test]
fn flat_beach_coverage_matches_the_unbounded_ocean_at_the_shore() {
    use oxel_app::WorldField;
    use oxel_core::Tick;
    use oxel_core::water::{WaterLook, WaterScene};
    use oxel_render::terrain::OceanDomain;
    use oxel_render::{Terrain, TerrainField, TerrainSamples, WaterDebug};
    use oxel_terrain::{CellKind, Recipe};

    struct Beach {
        world: WorldField,
        unrestricted: bool,
    }
    const SLOPE: f64 = 0.015;
    impl TerrainField for Beach {
        fn bounds(&self) -> ([f64; 2], [f64; 2]) {
            self.world.bounds()
        }
        fn sea_level(&self) -> Option<f64> {
            self.world.sea_level()
        }
        fn ocean_domain(&self) -> Option<OceanDomain> {
            if self.unrestricted {
                None
            } else {
                self.world.ocean_domain()
            }
        }
        fn sea_look(&self) -> WaterLook {
            self.world.sea_look()
        }
        fn water_geometry(&self) -> Option<WaterScene> {
            None
        }
        fn sample(&self, origin: [f64; 2], spacing: f64, side: usize) -> TerrainSamples {
            let mut weights = [0; oxel_render::TERRAIN_MATERIALS];
            weights[5] = 255;
            TerrainSamples {
                side,
                heights: (0..side * side)
                    .map(|i| (SLOPE * (origin[0] + (i % side) as f64 * spacing)) as f32)
                    .collect(),
                normals: vec![[-SLOPE as f32, 1.0, 0.0]; side * side],
                weights: vec![weights; side * side],
                water: vec![f32::NAN; side * side],
            }
        }
    }
    let mut recipe = Recipe::parse(walk::RECIPE).unwrap();
    recipe.size_m = 256.0;
    recipe.cell_m = 4.0;
    recipe.sea_level_m = 0.0;
    let mut world = World::generate(&recipe, 1);
    for i in 0..world.nx * world.nz {
        let (x, _) = world.cell_centre(i);
        world.kind[i] = if x < 0.0 {
            CellKind::Ocean
        } else {
            CellKind::Land
        };
        world.height[i] = (x * SLOPE) as f32;
        world.river_width[i] = 0.0;
    }
    let world = Arc::new(world);
    let gpu = Gpu::new(&AdapterChoice::Software).unwrap();
    let assets = oxel_demo::assets::asset_set();
    let mut scene = oxel_core::Snapshot {
        camera: walk::look_at(DVec3::new(12.0, 4.0, 0.0), DVec3::new(0.0, 0.0, 0.0)),
        ..Default::default()
    };
    let mut render = |unrestricted| {
        let mut renderer = Renderer::new(
            &gpu,
            RenderConfig {
                water_debug: WaterDebug::Domain,
                ..config(false)
            },
            &assets,
        )
        .unwrap();
        renderer
            .set_terrain(
                &gpu,
                Some(Terrain {
                    field: Arc::new(Beach {
                        world: WorldField::new(Arc::clone(&world)),
                        unrestricted,
                    }),
                    materials: walk::MATERIALS,
                    view_distance: 256.0,
                }),
            )
            .unwrap();
        [0, 30, 60, 90].map(|tick| {
            scene.tick = Tick(tick);
            let projection = renderer.render(&gpu, &scene, &scene, 1.0).projection;
            let (distance, mask) = renderer.capture_debug(&gpu).unwrap();
            let mut wet_beach = Vec::new();
            for (i, mask) in mask.into_iter().enumerate() {
                if mask & 4 == 0 || !(0.0..40.0).contains(&distance[i]) {
                    continue;
                }
                let width = projection.canvas.0 as usize;
                let p = projection.eye
                    + projection.canvas_dir(oxel_core::glam::DVec2::new(
                        (i % width) as f64 + 0.5,
                        (i / width) as f64 + 0.5,
                    )) * f64::from(distance[i]);
                if p.x > -3.0 {
                    wet_beach.push(i);
                }
            }
            wet_beach
        })
    };
    let control = render(true);
    let covered = render(false);
    println!(
        "wet pixels within 3 m of the shoreline: {:?}",
        control.each_ref().map(Vec::len)
    );
    assert!(
        control.iter().map(Vec::len).sum::<usize>() > 100,
        "the fixture must show the shoreline"
    );
    assert_eq!(
        covered, control,
        "the ocean domain clipped water at the shore"
    );
}

#[test]
fn inland_domain_excludes_the_ocean_and_covers_the_inside_bend() {
    use oxel_demo::water_frames::{frame_terrain, snapshot};
    use oxel_render::WaterDebug;

    let gpu = Gpu::new(&AdapterChoice::Software).unwrap();
    let assets = oxel_demo::assets::asset_set();
    for scale in [1, 2] {
        let (width, height) = (384 * scale, 216 * scale);
        let mut renderer = Renderer::new(
            &gpu,
            RenderConfig {
                width,
                height,
                water_debug: WaterDebug::Domain,
                ..config(false)
            },
            &assets,
        )
        .unwrap();
        for (shot, name) in [(36, "below-sea-bend"), (37, "below-sea-basin")] {
            renderer.set_water_debug(WaterDebug::Domain);
            renderer
                .set_terrain(&gpu, Some(frame_terrain(name)))
                .unwrap();
            let scene = snapshot(shot).unwrap();
            let projection = renderer.render(&gpu, &scene, &scene, 1.0).projection;
            let (distance, mask) = renderer.capture_debug(&gpu).unwrap();
            let image = renderer.capture(&gpu).unwrap();
            let (left, top) = projection.screen_crop();
            let mut sea = 0;
            let mut missing_ribbon = 0;
            for y in 0..height {
                for x in 0..width {
                    let i = ((top + y) * projection.canvas.0 + left + x) as usize;
                    let [r, g, b, _] = image.get(x, y);
                    let water = mask[i] & 4 != 0;
                    // The camera can see the true ocean in the far distance.
                    // Probe only inland water within 200 m of the fixture.
                    if water
                        && distance[i] < 200.0
                        && (name == "below-sea-basin" || (g > r.saturating_add(20) && b >= g))
                    {
                        sea += 1;
                    }
                    if name == "below-sea-bend"
                        && (96 * scale..288 * scale).contains(&x)
                        && (90 * scale..133 * scale).contains(&y)
                        && !(water && g > r.saturating_add(20) && g > b.saturating_add(20))
                    {
                        missing_ribbon += 1;
                    }
                }
            }
            println!(
                "{name} {width}x{height}: {sea} inland sea pixels, {missing_ribbon} missing bend pixels"
            );
            assert_eq!((sea, missing_ribbon), (0, 0));
            renderer.set_water_debug(WaterDebug::Off);
            renderer.render(&gpu, &scene, &scene, 1.0);
            check_golden(
                &golden_dir().join(format!("water-{name}-{width}x{height}.png")),
                &renderer.capture(&gpu).unwrap(),
                Tolerance::default(),
            )
            .unwrap();
        }
    }
}

#[test]
fn below_sea_river_keeps_the_submerged_bed_and_figure_at_every_phase() {
    use oxel_core::water::WaterScene;
    use oxel_demo::water_frames::{frame_terrain, snapshot_at};
    use oxel_render::{TerrainField, TerrainSamples};

    // An independent control with the same terrain, ribbon, optics and
    // camera but no sea plane. Every visible inland ray should agree.
    struct NoSea(Arc<dyn TerrainField>);
    impl TerrainField for NoSea {
        fn bounds(&self) -> ([f64; 2], [f64; 2]) {
            self.0.bounds()
        }
        fn sea_level(&self) -> Option<f64> {
            None
        }
        fn ocean_domain(&self) -> Option<oxel_render::terrain::OceanDomain> {
            self.0.ocean_domain()
        }
        fn sea_look(&self) -> oxel_core::water::WaterLook {
            self.0.sea_look()
        }
        fn water_geometry(&self) -> Option<WaterScene> {
            self.0.water_geometry()
        }
        fn sample(&self, origin: [f64; 2], spacing: f64, side: usize) -> TerrainSamples {
            self.0.sample(origin, spacing, side)
        }
    }

    let gpu = Gpu::new(&AdapterChoice::Software).unwrap();
    let assets = oxel_demo::assets::asset_set();
    let terrain = frame_terrain("below-sea-under");
    let control = oxel_render::Terrain {
        field: Arc::new(NoSea(terrain.field.clone())),
        ..terrain.clone()
    };
    let water = terrain.field.water_geometry().unwrap().water;
    for scale in [1, 2] {
        let (width, height) = (384 * scale, 216 * scale);
        let new_renderer = || {
            Renderer::new(
                &gpu,
                RenderConfig {
                    width,
                    height,
                    ..config(false)
                },
                &assets,
            )
            .unwrap()
        };
        let mut renderer = new_renderer();
        let mut no_sea = new_renderer();
        renderer.set_terrain(&gpu, Some(terrain.clone())).unwrap();
        no_sea.set_terrain(&gpu, Some(control.clone())).unwrap();
        for tick in (0..=240).step_by(30) {
            let mut scene = snapshot_at(38, tick).unwrap();
            let projection = renderer.render(&gpu, &scene, &scene, 1.0).projection;
            let (distance, mask) = renderer.capture_debug(&gpu).unwrap();
            let image = renderer.capture(&gpu).unwrap();
            no_sea.render(&gpu, &scene, &scene, 1.0);
            let reference = no_sea.capture(&gpu).unwrap();
            let (_, reference_mask) = no_sea.capture_debug(&gpu).unwrap();
            let (left, top) = projection.screen_crop();
            let (mut bed, mut underside, mut air_side, mut differences) = (0, 0, 0, 0);
            for y in 0..height {
                for x in 0..width {
                    let i = ((top + y) * projection.canvas.0 + left + x) as usize;
                    let ray = projection.canvas_dir(oxel_core::glam::DVec2::new(
                        f64::from(left + x) + 0.5,
                        f64::from(top + y) + 0.5,
                    ));
                    let near =
                        projection.eye + ray * (0.05 / ray.dot(projection.anchor * DVec3::NEG_Z));
                    let hit = projection.eye + ray * f64::from(distance[i]);
                    let on_surface = mask[i] & 4 != 0;
                    let near_depth = water.depth_at(near);
                    assert!(
                        near_depth > 0.008,
                        "{width}x{height} near plane is above the river at ({x}, {y})"
                    );
                    if on_surface && distance[i] < 200.0 {
                        if mask[i] & 8 != 0 {
                            underside += 1;
                        } else {
                            air_side += 1;
                        }
                    } else if distance[i] > 0.0 && distance[i] < 15.0 && hit.y < -0.3 {
                        bed += 1;
                    }
                    if distance[i] > 0.0 && distance[i] < 200.0 {
                        differences += usize::from(
                            image.get(x, y) != reference.get(x, y) || mask[i] != reference_mask[i],
                        );
                    }
                }
            }
            println!(
                "{width}x{height} tick {tick}: {bed} bed, {underside} underside, {air_side} air-side, {differences} control differences"
            );
            assert!(
                bed > width * height / 8 && underside > width * height / 8,
                "{width}x{height} tick {tick}: {bed} bed and {underside} underside pixels"
            );
            assert_eq!(
                differences, 0,
                "{width}x{height} tick {tick}: inland medium differs from the no-ocean control"
            );

            scene.instances.clear();
            renderer.render(&gpu, &scene, &scene, 1.0);
            let (without_distance, without_mask) = renderer.capture_debug(&gpu).unwrap();
            let figure = mask
                .iter()
                .enumerate()
                .filter(|&(i, &m)| {
                    (m | without_mask[i]) & 4 == 0
                        && (2.8..4.0).contains(&distance[i])
                        && without_distance[i] > distance[i] + 0.15
                })
                .count();
            println!(
                "{width}x{height} tick {tick}: {bed} bed, {underside} underside and {figure} directly visible figure pixels"
            );
            assert!(
                figure > (30 * scale * scale) as usize,
                "the figure is obscured"
            );
            if tick == 0 {
                check_golden(
                    &golden_dir().join(format!("water-below-sea-under-{width}x{height}.png")),
                    &image,
                    Tolerance::default(),
                )
                .unwrap();
            }
        }
    }
}

fn is_low_bank_fixture(name: &str) -> bool {
    matches!(name, "bend-low-bank" | "bend-low-bank-calm")
}

#[test]
fn generated_river_fans_keep_bank_heights_downhill() {
    use oxel_core::glam::Vec3Swizzles;
    use oxel_core::water::WaterBody;
    use oxel_demo::water_frames::frame_terrain;

    let geometry = frame_terrain("river-seam").field.water_geometry().unwrap();
    let mut checked = 0;
    let mut joined = 0;
    let mut max_shift = 0.0_f64;
    let mut max_rise = 0.0_f64;
    for body in &geometry.water.bodies {
        let WaterBody::River(river) = body else {
            continue;
        };
        checked += 1;
        let sections = river.sections();
        let mut triangles = river.triangles();
        let mut previous = [f64::INFINITY; 2];
        let mut end = None;
        for (i, section) in sections.iter().enumerate() {
            let banks = if i + 1 < sections.len() {
                // The two triangles share a diagonal and carry both banks
                // of this section, followed by both of the next section.
                let [a, c, b] = triangles.next().unwrap();
                let [_, d, _] = triangles.next().unwrap();
                end = Some([b, c]);
                [a, d]
            } else {
                end.unwrap()
            };
            for (side, (vertex, sign)) in banks.iter().zip([-1.0, 1.0]).enumerate() {
                let nominal =
                    section.center.xz() + section.tangent.perp() * (section.half_width * sign);
                let height = vertex.position.y;
                if vertex.position.xz().distance_squared(nominal) < 1e-16 {
                    max_shift = max_shift.max((height - section.center.y).abs());
                } else {
                    joined += 1;
                }
                max_rise = max_rise.max(height - previous[side]);
                previous[side] = height;
            }
        }
        assert!(triangles.next().is_none());
    }
    assert!(
        checked > 1 && joined > 0,
        "probe must include trimmed rivers"
    );
    println!(
        "{checked} generated rivers, {joined} joined vertices: maximum bank shift {max_shift:.3} m and rise {max_rise:.3} m"
    );
    assert!(
        max_shift < 1e-8,
        "an unmoved bank shifted by {max_shift:.3} m"
    );
    assert!(max_rise < 1e-8, "a bank rose by {max_rise:.3} m downstream");
}

#[test]
fn river_seam_has_one_surface_at_the_inside_bend() {
    use oxel_core::glam::{DVec2, Vec3Swizzles};
    use oxel_core::water::WaterBody;
    use oxel_demo::water_frames::{WAVE_TICKS, frame_terrain, snapshot_at};

    let terrain = frame_terrain("river-seam");
    let geometry = terrain.field.water_geometry().unwrap();
    let min = DVec2::new(-660.0, 1113.0);
    let max = DVec2::new(-637.0, 1120.0);
    let triangles: Vec<_> = geometry
        .water
        .bodies
        .iter()
        .filter_map(|body| match body {
            WaterBody::River(river) if river.touches(min, max) => Some(river.triangles()),
            _ => None,
        })
        .flatten()
        .collect();
    let mut covered = 0;
    let mut widest_stack = 0.0_f64;
    for z in 0..28 {
        for x in 0..92 {
            let p = min + DVec2::new(f64::from(x), f64::from(z)) * 0.25;
            let mut low = f64::INFINITY;
            let mut high = f64::NEG_INFINITY;
            for &[a, b, c] in &triangles {
                let ab = (b.position - a.position).xz();
                let ac = (c.position - a.position).xz();
                let q = p - a.position.xz();
                let det = ab.perp_dot(ac);
                if det.abs() < 1e-12 {
                    continue;
                }
                let u = q.perp_dot(ac) / det;
                let v = ab.perp_dot(q) / det;
                if u >= 0.0 && v >= 0.0 && u + v <= 1.0 {
                    let height = a.position.y
                        + u * (b.position.y - a.position.y)
                        + v * (c.position.y - a.position.y);
                    low = low.min(height);
                    high = high.max(height);
                }
            }
            if low.is_finite() {
                covered += 1;
                widest_stack = widest_stack.max(high - low);
            }
        }
    }
    assert!(covered > 1000, "the probe must cover the inside bend");
    assert!(
        widest_stack < 1e-6,
        "stacked ribbon heights differ by {widest_stack:.3} m"
    );

    let gpu = Gpu::new(&AdapterChoice::Software).unwrap();
    let assets = oxel_demo::assets::asset_set();
    for (width, height) in [(384, 216), (768, 432)] {
        let mut renderer = Renderer::new(
            &gpu,
            RenderConfig {
                width,
                height,
                ..config(false)
            },
            &assets,
        )
        .unwrap();
        renderer.set_terrain(&gpu, Some(terrain.clone())).unwrap();
        for tick in WAVE_TICKS {
            let scene = snapshot_at(29, tick).unwrap();
            let p = renderer.render(&gpu, &scene, &scene, 1.0).projection;
            let (left, top) = p.screen_crop();
            let (distances, mask) = renderer.capture_debug(&gpu).unwrap();
            let scale = width / 384;
            let samples = (top + 25 * scale..top + 98 * scale).flat_map(|y| {
                (left + 132 * scale..left + 252 * scale).map(move |x| (y * p.canvas.0 + x) as usize)
            });
            let mut visible = 0;
            let mut underside = 0;
            let mut depth_step = 0.0_f32;
            for i in samples {
                visible += u32::from(mask[i] & 4 != 0);
                underside += u32::from(mask[i] & 8 != 0);
                if mask[i] & 4 != 0 && mask[i + 1] & 4 != 0 {
                    depth_step = depth_step.max((distances[i + 1] - distances[i]).abs());
                }
            }
            println!(
                "river-seam {width}x{height} tick {tick}: deepest horizontal step {depth_step:.3} m"
            );
            assert!(
                visible > 7500 * scale * scale,
                "missing open water at tick {tick}"
            );
            assert_eq!(
                underside, 0,
                "water showed its underside above the reach at tick {tick}"
            );
            assert!(depth_step < 0.8, "an occluding edge remains at tick {tick}");
            if tick == 0 {
                let image = renderer.capture(&gpu).unwrap();
                // Follow the former projected crease and subtract the colour
                // gradient measured at the wider flanks.
                let scale = i32::try_from(scale).unwrap();
                let mut sums = [0_i32; 3];
                for y in 32 * scale..64 * scale {
                    let x = 203 * scale - 43 * (y - 60 * scale) / 100;
                    let [a, b, c, d] =
                        [-3, -1, 1, 3].map(|dx| image.get((x + dx * scale) as u32, y as u32));
                    for channel in 0..3 {
                        sums[channel] += 3 * (i32::from(c[channel]) - i32::from(b[channel]))
                            - (i32::from(d[channel]) - i32::from(a[channel]));
                    }
                }
                let step = f64::from(sums.into_iter().map(i32::abs).max().unwrap())
                    / f64::from(64 * scale);
                println!("former crease: {step:.2} display levels");
                assert!(
                    step < 1.5,
                    "the former crease has a {step:.2}-level colour step"
                );
                check_golden(
                    &golden_dir().join(format!("water-river-seam-{width}x{height}.png")),
                    &image,
                    Tolerance::default(),
                )
                .unwrap();
            }
        }
    }
}

#[test]
fn water_debug_knockouts_stay_in_water() {
    use oxel_core::{chunk::CHUNK_SIZE, glam::DVec2};
    use oxel_demo::water_frames::{FRAMES, frame_terrain, snapshot};
    use oxel_render::WaterDebug::{self, *};

    let gpu = Gpu::new(&AdapterChoice::Software).unwrap();
    let assets = oxel_demo::assets::asset_set();
    for (width, height) in [(384, 216), (768, 432)] {
        let mut renderer = Renderer::new(
            &gpu,
            RenderConfig {
                width,
                height,
                // Isolate the water pass from the opaque AO taps that read the surface normal.
                look: oxel_render::Look {
                    ssao: 0.0,
                    ..walk::look()
                },
                ..config(false)
            },
            &assets,
        )
        .unwrap();
        for (name, modes) in [
            (
                "river-seam",
                &[
                    NoBedColour,
                    NoTransmission,
                    NoDepthAbsorption,
                    NoReflectedSky,
                    NoFoam,
                    NoLatticeSnap,
                    NoCourseFrame,
                    NoRefractionOffset,
                    NoShadows,
                    Domain,
                    ShadowCascades,
                ][..],
            ),
            ("bend-bank-figure", &[NoCaustics][..]),
            ("lake-shore", &[NoShoreHeight][..]),
            ("lake-under-lamp", &[NoReflectionTrace][..]),
        ] {
            renderer
                .set_terrain(&gpu, Some(frame_terrain(name)))
                .unwrap();
            let shot = FRAMES.iter().position(|&frame| frame == name).unwrap();
            let scene = snapshot(shot).unwrap();
            renderer.set_water_debug(WaterDebug::Off);
            renderer.render(&gpu, &scene, &scene, 1.0);
            let normal = renderer.capture_canvas(&gpu).unwrap();
            let (dist, mask) = renderer.capture_debug(&gpu).unwrap();
            let mut captures = Vec::new();
            for &mode in modes {
                renderer.set_water_debug(mode);
                let projection = renderer.render(&gpu, &scene, &scene, 1.0).projection;
                let image = renderer.capture_canvas(&gpu).unwrap();
                let (new_dist, new_mask) = renderer.capture_debug(&gpu).unwrap();
                if mode != NoShoreHeight {
                    assert_eq!(new_mask, mask, "{mode:?} changed coverage");
                    assert_eq!(new_dist, dist, "{mode:?} changed geometry");
                }
                let mut changed = 0;
                let mut added_water = 0;
                for i in 0..mask.len() {
                    let water = mask[i] & 4 != 0;
                    let new_water = new_mask[i] & 4 != 0;
                    assert!(!water || new_water, "{mode:?} removed water coverage");
                    added_water += usize::from(!water && new_water);
                    if image.get_index(i) != normal.get_index(i) {
                        assert!(new_water, "{mode:?} changed a non-water pixel at {i}");
                        changed += 1;
                    }
                }
                println!(
                    "{name} {width}x{height} {mode:?}: {changed} changed, {added_water} gained water"
                );
                assert!(changed > 0, "{mode:?} had no effect");
                if mode == NoShoreHeight {
                    assert!(added_water > 0, "the shore height cutoff did not move");
                }
                if mode == Domain {
                    let mut edges = 0;
                    for (i, &m) in mask.iter().enumerate() {
                        let distance = f64::from(dist[i]);
                        if m & 4 == 0 || distance > 50.0 {
                            continue;
                        }
                        let x = i as u32 % projection.canvas.0;
                        let y = i as u32 / projection.canvas.0;
                        let ray = projection
                            .canvas_dir(DVec2::new(f64::from(x) + 0.5, f64::from(y) + 0.5));
                        let p = projection.eye + distance * ray;
                        let edge_distance =
                            |v: f64| (v - (v / CHUNK_SIZE).round() * CHUNK_SIZE).abs();
                        let nearest_edge = edge_distance(p.x).min(edge_distance(p.z));
                        let white = image.get_index(i)[..3].iter().all(|&c| c > 180);
                        if nearest_edge < 0.115 {
                            assert!(white, "missing 64 m column edge");
                            edges += 1;
                        } else if nearest_edge > 0.125 {
                            assert!(!white, "a column edge is misplaced");
                        }
                    }
                    assert!(edges > 0, "the fixture must show a column edge");
                }
                assert!(
                    !captures.contains(&image),
                    "{mode:?} duplicated another mode"
                );
                captures.push(image);
            }
        }
    }
}

fn water_frames_match_goldens(include: impl Fn(&str) -> bool) {
    use oxel_core::Tick;
    use oxel_demo::water_frames::{
        CROSSING_TICKS, FRAMES, PHASE_SWEEP_TICKS, SHALLOW_TICKS, WAVE_TICKS, capture_sequence,
        crossing, frame_terrain, snapshot, snapshot_at, terrain, wave_sequence,
    };
    let gpu = Gpu::new(&AdapterChoice::Software).expect("lavapipe");
    let assets = oxel_demo::assets::asset_set();
    let mut failures = Vec::new();
    for (width, height) in [(384, 216), (768, 432)] {
        let mut r = Renderer::new(
            &gpu,
            RenderConfig {
                width,
                height,
                ..config(false)
            },
            &assets,
        )
        .expect("renderer");
        r.set_terrain(&gpu, Some(terrain())).unwrap();
        for (shot, name) in FRAMES.into_iter().enumerate() {
            if !include(name) {
                continue;
            }
            let mut snap = if name == "river-snell-bank" {
                snapshot_at(shot, 10).unwrap()
            } else {
                snapshot(shot).unwrap()
            };
            let custom_terrain = matches!(
                name,
                "bend-downstream-calm"
                    | "bend-channel-calm"
                    | "bend-low-bank-calm"
                    | "lake-waterline"
                    | "lake-grazing-calm"
                    | "lake-under-lamp"
                    | "lake-crossing"
                    | "lake-chop-waterline"
                    | "river-bed-shadow"
                    | "river-foliage-shadow"
                    | "river-wide-foliage-shadow"
                    | "river-snell-bank"
            );
            if custom_terrain {
                r.set_terrain(&gpu, Some(frame_terrain(name))).unwrap();
            }
            let projection = r.render(&gpu, &snap, &snap, 1.0).projection;
            let image = r.capture(&gpu).unwrap();
            let path = golden_dir().join(format!("water-{name}-{width}x{height}.png"));
            if let Err(e) = check_golden(&path, &image, Tolerance::default()) {
                failures.push(e);
            }
            if name == "lake-under" {
                check_lake_underside(&image);
            }
            if name == "lake-swimmer-head" {
                check_head_streaks(&image);
            }
            if name.starts_with("lake-head-") {
                check_head_contact(&gpu, &mut r, &snap, projection, &image, name);
            }
            if name == "ocean-crossing" {
                // The seabed ends in this gap below the reflected swell.
                // At tick zero the empty underwater pixels used to admit
                // sky and gain as many as 24 blue levels in this column.
                let scale = width / 384;
                let x = 200 * scale;
                let water = image.get(x, 106 * scale);
                for y in 108 * scale..114 * scale {
                    let pixel = image.get(x, y);
                    assert!(
                        pixel[..3]
                            .iter()
                            .zip(water)
                            .all(|(a, b)| a.abs_diff(b) <= 2),
                        "sky leaked into the underwater horizon at {width}x{height}, row {y}"
                    );
                }
            }
            if matches!(
                name,
                "lake-grazing" | "lake-under-lamp" | "lake-waterline" | "lake-crossing"
            ) {
                check_underside_reflection(&gpu, &r, projection, &image, name, 0);
            }
            if name == "lake-under-lamp" {
                check_lamp_reflection(&gpu, &mut r, projection, &snap, &image);
            }
            if name == "lake-waterline" {
                check_waterline(&image);
                check_water_side(&gpu, &r, projection, 0.08);
                snap.camera.pos.y += 0.13;
                let projection = r.render(&gpu, &snap, &snap, 1.0).projection;
                check_water_side(&gpu, &r, projection, -0.05);
            }
            check_river_seams(name, 0, &image);
            if is_low_bank_fixture(name) {
                check_low_bank_seam(&gpu, &r, projection, &image, name, 0);
            }
            check_far_water_bands(name, 0, &image);
            if crossing(name) || matches!(name, "lake-chop-waterline" | "lake-phase-sweep") {
                let ticks = if name == "lake-phase-sweep" {
                    PHASE_SWEEP_TICKS
                } else {
                    CROSSING_TICKS
                };
                for tick in ticks.into_iter().skip(1) {
                    let snap = snapshot_at(shot, tick).unwrap();
                    let projection = r.render(&gpu, &snap, &snap, 1.0).projection;
                    let frame = r.capture(&gpu).unwrap();
                    if name == "lake-crossing" {
                        check_underside_reflection(&gpu, &r, projection, &frame, name, tick);
                    }
                    let path =
                        golden_dir().join(format!("water-{name}-{width}x{height}-{tick:06}.png"));
                    if let Err(e) = check_golden(&path, &frame, Tolerance::default()) {
                        failures.push(e);
                    }
                }
            }
            if capture_sequence(name) {
                let (initial, mask) = r.capture_debug(&gpu).unwrap();
                let ticks = if matches!(name, "bend-shallows" | "bend-shallows-grazing") {
                    SHALLOW_TICKS.as_slice()
                } else {
                    WAVE_TICKS.as_slice()
                };
                for &tick in &ticks[1..] {
                    snap.tick = Tick(tick);
                    let projection = r.render(&gpu, &snap, &snap, 1.0).projection;
                    let frame = r.capture(&gpu).unwrap();
                    let path =
                        golden_dir().join(format!("water-{name}-{width}x{height}-{tick:06}.png"));
                    if let Err(e) = check_golden(&path, &frame, Tolerance::default()) {
                        failures.push(e);
                    }
                    check_river_seams(name, tick, &frame);
                    if is_low_bank_fixture(name) {
                        check_low_bank_seam(&gpu, &r, projection, &frame, name, tick);
                    }
                    check_far_water_bands(name, tick, &frame);
                    if name == "lake-chop" {
                        check_lake_chop(tick, &image, &frame);
                    }
                    let (distance, next_mask) = r.capture_debug(&gpu).unwrap();
                    // Ignore changed colours from the pre-existing animated
                    // micro-normal and caustic paths. The depth must move.
                    let moved = initial
                        .iter()
                        .zip(distance)
                        .zip(mask.iter().zip(next_mask))
                        .filter(|&((&a, b), (&m, n))| m & n & 4 != 0 && (a - b).abs() > 0.003)
                        .count();
                    println!("{name} {width}x{height} tick {tick}: {moved} displaced water pixels");
                    if wave_sequence(name) {
                        assert!(
                            moved > (width * height / 100) as usize,
                            "{name}: wave geometry did not move"
                        );
                    } else {
                        assert_eq!(moved, 0, "{name}: calm geometry moved");
                    }
                }
            }
            if custom_terrain {
                r.set_terrain(&gpu, Some(terrain())).unwrap();
            }
            if name == "ocean-horizon" {
                // Give sub-horizon rays enough vertical separation to resolve
                // the flat apron at ranges beyond the terrain's view distance.
                snap.camera.pos.y += 45.0;
                let p = r.render(&gpu, &snap, &snap, 1.0).projection;
                let (dist, _) = r.capture_debug(&gpu).unwrap();
                let (left, top) = p.screen_crop();
                let stride = p.canvas.0 as usize;
                let center: Vec<_> = (top..top + height)
                    .map(|row| dist[row as usize * stride + (left + width / 2) as usize])
                    .collect();
                assert!(
                    center.iter().any(|&d| d > HEADLESS_VIEW as f32),
                    "sea beyond terrain"
                );
                let first = center.iter().position(|&d| d > 0.0).expect("sea in frame");
                assert!(
                    center[first..].iter().all(|&d| d > 0.0),
                    "open gap in the ocean"
                );
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

fn check_head_streaks(image: &Image) {
    let scale = image.width / 384;
    // The head starts near row 99. The patch above it covers both the
    // dark refracted streaks and the specular streaks from the reflection.
    let mut streaks = 0;
    for x in 166 * scale..225 * scale {
        for y in 55 * scale..88 * scale {
            let a = image.get(x - 2 * scale, y);
            let b = image.get(x, y);
            let c = image.get(x + 2 * scale, y);
            if (0..3).any(|i| {
                b[i].saturating_sub(a[i].max(c[i])) >= 4 || a[i].min(c[i]).saturating_sub(b[i]) >= 4
            }) {
                streaks += 1;
            }
        }
    }
    println!(
        "{}x{}: {streaks} head streak pixels",
        image.width, image.height
    );
    // Original lavapipe images registered 151 at 1x and 743 at 2x.
    assert!(streaks <= 16 * scale * scale, "streaks above the swimmer");
}

fn check_head_contact(
    gpu: &Gpu,
    renderer: &mut Renderer,
    snap: &oxel_core::Snapshot,
    proj: oxel_render::Projection,
    image: &Image,
    name: &str,
) {
    let (_, mask) = renderer.capture_debug(gpu).unwrap();
    let mut empty = snap.clone();
    empty.instances.clear();
    renderer.render(gpu, &empty, &empty, 1.0);
    let background = renderer.capture(gpu).unwrap();
    let contact = snap.instances[0].pos + DVec3::Y * 1.65;
    let pixel = proj.world_to_canvas(contact).unwrap();
    let (left, top) = proj.screen_crop();
    let x0 = pixel.x - f64::from(left);
    let y0 = pixel.y - f64::from(top);
    let scale = proj.focal / (contact - proj.eye).length();
    // Compare the water pixels around the head and shoulders with the
    // same interface without the swimmer. The direct silhouette is
    // excluded by the water mask, including hair at the contact itself.
    let mut changes = 0;
    let mut silhouette = 0;
    let mut contact_pixels = 0;
    let mut missing_bank = 0;
    for y in 0..image.height {
        let dy = f64::from(y) + 0.5 - y0;
        if !(-0.8 * scale..=0.28 * scale).contains(&dy) {
            continue;
        }
        for x in 0..image.width {
            let dx = (f64::from(x) + 0.5 - x0).abs();
            let i = ((y + top) * proj.canvas.0 + x + left) as usize;
            let pixel = image.get(x, y);
            let empty = background.get(x, y);
            // A hole in the transmitted bank reveals blue sky. Include
            // the adjacent bank outside the projection of the shoulders.
            if mask[i] & 4 != 0 && dx <= 0.75 * scale {
                missing_bank += u32::from(
                    empty[0].saturating_sub(empty[2]) >= 10
                        && pixel[2].saturating_sub(pixel[0]) >= 12,
                );
            }
            if dx > 0.27 * scale {
                continue;
            }
            let changed = (0..3).any(|c| pixel[c].abs_diff(empty[c]) >= 4);
            if mask[i] & 4 == 0 {
                silhouette += u32::from(changed);
                contact_pixels += u32::from(changed && dy.abs() <= 0.07 * scale);
            } else {
                changes += u32::from(changed);
            }
        }
    }
    println!(
        "{name} {}x{}: {changes} water pixels changed around {silhouette} direct silhouette pixels, {missing_bank} missing bank pixels",
        image.width, image.height
    );
    assert!(
        contact_pixels > 0,
        "contact probe must cover the head at the interface"
    );
    let limits = match name {
        "lake-head-1m" => [55, 220],
        "lake-head-3m" => [18, 95],
        "lake-head-6m" => [4, 16],
        _ => unreachable!("a head contact fixture"),
    };
    let limit = limits[usize::from(image.width > 384)];
    assert!(
        changes <= limit,
        "{name}: {changes} stray water pixels exceeds {limit}"
    );
    assert_eq!(missing_bank, 0, "{name}: sky broke the transmitted bank");
}

#[test]
fn lake_reflection_meets_the_submerged_bank() {
    use oxel_demo::water_frames::{CROSSING_TICKS, FRAMES, frame_terrain, snapshot_at};

    let gpu = Gpu::new(&AdapterChoice::Software).expect("lavapipe");
    let assets = oxel_demo::assets::asset_set();
    let mut failures = Vec::new();
    for scale in [1, 2] {
        let (width, height) = (384 * scale, 216 * scale);
        let mut renderer = Renderer::new(
            &gpu,
            RenderConfig {
                width,
                height,
                ..config(false)
            },
            &assets,
        )
        .unwrap();
        renderer
            .set_terrain(&gpu, Some(frame_terrain("lake-waterline")))
            .unwrap();
        for (name, ticks) in [
            ("lake-waterline", &[0][..]),
            ("lake-under-lamp", &[0][..]),
            ("lake-crossing", &CROSSING_TICKS[..]),
        ] {
            let shot = FRAMES.iter().position(|&frame| frame == name).unwrap();
            for &tick in ticks {
                let snap = snapshot_at(shot, tick).unwrap();
                let projection = renderer.render(&gpu, &snap, &snap, 1.0).projection;
                let image = renderer.capture(&gpu).unwrap();
                let (left, top) = projection.screen_crop();
                let (distance, mask) = renderer.capture_debug(&gpu).unwrap();
                let geometry = |x, y| {
                    let index = ((top + y) * projection.canvas.0 + left + x) as usize;
                    (distance[index] > 0.0, mask[index])
                };
                let longest = underside_boundary_span(&image, geometry);
                println!("{name} {width}x{height} tick {tick}: bank seam span {longest}");
                if name == "lake-under-lamp" {
                    check_grazing_speckle(name, &image, |x, y| geometry(x, y).1 & 8 != 0);
                }
                if longest > 32 * scale {
                    failures.push(format!(
                        "{name} {width}x{height} tick {tick}: bank seam spans {longest} columns"
                    ));
                }
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

fn underside_boundary_span(image: &Image, geometry: impl Fn(u32, u32) -> (bool, u8)) -> u32 {
    let scale = image.width / 384;
    let radius = 3 * scale;
    let history = (2 * scale + 2) as usize;
    let height = image.height as usize;
    let mut spans = vec![vec![[0_u32; 3]; height]; history];
    let mut longest = 0;
    for x in 0..image.width {
        let column = x as usize % history;
        spans[column].fill([0; 3]);
        for y in radius..image.height - radius {
            if geometry(x, y).1 & 8 == 0
                || !(y + 1..=y + radius).any(|row| {
                    let (opaque, mask) = geometry(x, row);
                    opaque && mask & 4 == 0
                })
            {
                continue;
            }
            let center = image.get(x, y);
            for (channel, value) in center[..3].iter().enumerate() {
                let dip = (1..=radius).any(|d| {
                    let (opaque, lower_mask) = geometry(x, y + d);
                    let above = image.get(x, y - d)[channel];
                    let below = image.get(x, y + d)[channel];
                    geometry(x, y - d).1 & 8 != 0
                        && opaque
                        && (lower_mask & 4 == 0 || lower_mask & 8 != 0)
                        && u16::from(*value) + 6 <= u16::from(above.min(below))
                });
                if !dip {
                    continue;
                }
                // A seam can change by one row per column. Count its actual
                // supporting columns across gaps of up to two base pixels.
                let mut span = 1;
                for dx in 1..=(2 * scale + 1).min(x) {
                    let prior = (x - dx) as usize % history;
                    for row in y.saturating_sub(dx)..=(y + dx).min(image.height - 1) {
                        span = span.max(1 + spans[prior][row as usize][channel]);
                    }
                }
                spans[column][y as usize][channel] = span;
                longest = longest.max(span);
            }
        }
    }
    longest
}

#[test]
fn waterline_probe_rejects_a_drifting_one_row_dip() {
    for scale in [1, 2] {
        let width = 384 * scale;
        let boundary = |x: u32| 8 * scale + x / (16 * scale);
        let geometry = |x, y| (true, if y <= boundary(x) { 4 | 8 } else { 0 });
        let mut image = Image::new(width, 48 * scale, [28, 48, 47, 255]);
        assert_eq!(underside_boundary_span(&image, geometry), 0);
        for x in 0..width {
            image.set(x, boundary(x) - 1, [28, 31, 47, 255]);
        }
        let span = underside_boundary_span(&image, geometry);
        assert_eq!(span, width);
        assert!(span > 32 * scale);
    }
}

#[test]
fn waves_respect_the_dry_bend_bank() {
    use oxel_core::{
        Tick,
        glam::{DVec2, Vec3Swizzles},
    };
    use oxel_demo::water_frames::{WAVE_TICKS, snapshot, terrain};

    let gpu = Gpu::new(&AdapterChoice::Software).unwrap();
    let assets = oxel_demo::assets::asset_set();
    let terrain = terrain();
    let scene = terrain.field.water_geometry().unwrap();
    for (width, height) in [(384, 216), (768, 432)] {
        let mut r = Renderer::new(
            &gpu,
            RenderConfig {
                width,
                height,
                ..config(false)
            },
            &assets,
        )
        .unwrap();
        r.set_terrain(&gpu, Some(terrain.clone())).unwrap();
        let area_scale = (width / 384).pow(2);
        for (shot, name, water_min, shore_min) in [
            (9, "bend-bank-figure", 30_000, 2_500),
            (2, "lake-shore", 12_000, 6_000),
            (12, "lake-grazing-above", 40_000, 9_000),
            (18, "lake-bank-figure", 23_000, 14_000),
            (11, "ocean-beach", 3_500, 8),
        ] {
            let mut snap = snapshot(shot).unwrap();
            snap.instances.clear();
            snap.water = Some(Arc::default());
            let p = r.render(&gpu, &snap, &snap, 1.0).projection;
            let (ground, _) = r.capture_debug(&gpu).unwrap();
            snap.water = None;
            let (left, top) = p.screen_crop();
            // The close terrain is drawn on the metre grid, with each quad
            // split from (0,0) to (1,1).
            let origin = p.eye.xz().floor() - DVec2::splat(48.0);
            let samples = terrain.field.sample(origin.to_array(), 1.0, 97);
            for tick in WAVE_TICKS {
                snap.tick = Tick(tick);
                r.render(&gpu, &snap, &snap, 1.0);
                let (wet, mask) = r.capture_debug(&gpu).unwrap();
                let (mut covered, mut occluded, mut on_dry_ground, mut at_shore) = (0, 0, 0, 0);
                for y in top..top + height {
                    for x in left..left + width {
                        let i = (y * p.canvas.0 + x) as usize;
                        if mask[i] & 4 == 0 {
                            continue;
                        }
                        occluded += u32::from(ground[i] > 0.0 && wet[i] > ground[i] + 0.001);
                        let ray = p.canvas_dir(DVec2::new(f64::from(x) + 0.5, f64::from(y) + 0.5));
                        let surface = p.eye + ray * f64::from(wet[i]);
                        let q = surface.xz() - origin;
                        if q.min_element() < 0.0 || q.max_element() >= 96.0 || wet[i] > 46.0 {
                            continue;
                        }
                        let Some(level) = scene
                            .water
                            .bodies
                            .iter()
                            .filter_map(|body| body.over(surface.xz()).map(|(y, _)| y))
                            .max_by(f64::total_cmp)
                            .or_else(|| {
                                terrain
                                    .field
                                    .sea_level()
                                    .filter(|level| (surface.y - level).abs() < 0.8)
                            })
                        else {
                            continue;
                        };
                        let cell = q.floor();
                        let f = q - cell;
                        let i = cell.y as usize * samples.side + cell.x as usize;
                        let a = f64::from(samples.heights[i]);
                        let d = f64::from(samples.heights[i + samples.side + 1]);
                        let (b, u, v) = if f.x > f.y {
                            (samples.heights[i + 1], f.x, f.y)
                        } else {
                            (samples.heights[i + samples.side], f.y, f.x)
                        };
                        let bottom = (1.0 - u) * a + (u - v) * f64::from(b) + v * d;
                        covered += 1;
                        on_dry_ground += u32::from(bottom > level + 0.008);
                        at_shore += u32::from((bottom - level).abs() < 0.15);
                    }
                }
                println!(
                    "{name} {width}x{height} tick {tick}: {covered} water, {occluded} behind terrain, {on_dry_ground} over dry ground, {at_shore} at shore"
                );
                assert!(
                    covered >= water_min * area_scale,
                    "{name}: too little water"
                );
                assert!(
                    at_shore >= shore_min * area_scale,
                    "{name}: too little shoreline"
                );
                assert_eq!(occluded, 0);
                assert_eq!(
                    on_dry_ground, 0,
                    "{name} tick {tick}: crest over a dry footprint"
                );
            }
        }
    }
}

#[test]
fn crests_in_front_of_shallows_silhouettes() {
    use oxel_core::{
        Tick,
        glam::{DVec2, Vec3Swizzles},
    };
    use oxel_demo::water_frames::{calm_river_terrain, snapshot, terrain};

    let gpu = Gpu::new(&AdapterChoice::Software).unwrap();
    let assets = oxel_demo::assets::asset_set();
    let field = terrain();
    let scene = field.field.water_geometry().unwrap();
    for (width, height) in [(384, 216), (768, 432)] {
        let mut r = Renderer::new(
            &gpu,
            RenderConfig {
                width,
                height,
                ..config(false)
            },
            &assets,
        )
        .unwrap();
        for (shot, phases) in [
            (15, &[(45, [5, 20]), (60, [10, 35])][..]),
            (26, &[(45, [7, 24])][..]),
        ] {
            let mut snap = snapshot(shot).unwrap();
            r.set_terrain(&gpu, Some(calm_river_terrain())).unwrap();
            let p = r.render(&gpu, &snap, &snap, 1.0).projection;
            let (_, calm_mask) = r.capture_debug(&gpu).unwrap();
            let mut dry = snap.clone();
            dry.water = Some(Arc::default());
            r.render(&gpu, &dry, &dry, 1.0);
            let (opaque, _) = r.capture_debug(&gpu).unwrap();
            dry.instances.clear();
            r.render(&gpu, &dry, &dry, 1.0);
            let (ground, _) = r.capture_debug(&gpu).unwrap();
            r.set_terrain(&gpu, Some(field.clone())).unwrap();
            let (left, top) = p.screen_crop();
            for &(tick, minimum) in phases {
                snap.tick = Tick(tick);
                r.render(&gpu, &snap, &snap, 1.0);
                let (wet, mask) = r.capture_debug(&gpu).unwrap();
                let (mut legs, mut bank) = (0, 0);
                for y in top..top + height {
                    for x in left..left + width {
                        let i = (y * p.canvas.0 + x) as usize;
                        if mask[i] & 4 == 0 || calm_mask[i] & 4 != 0 || opaque[i] <= wet[i] + 0.001
                        {
                            continue;
                        }
                        let ray = p.canvas_dir(DVec2::new(f64::from(x) + 0.5, f64::from(y) + 0.5));
                        let surface = p.eye + ray * f64::from(wet[i]);
                        let Some(level) = scene
                            .water
                            .bodies
                            .iter()
                            .filter_map(|body| body.over(surface.xz()).map(|(y, _)| y))
                            .max_by(f64::total_cmp)
                        else {
                            continue;
                        };
                        if surface.y <= level + 0.002 {
                            continue;
                        }
                        if opaque[i] < ground[i] - 0.002 {
                            legs += 1;
                        } else if (p.eye + ray * f64::from(ground[i])).y > level + 0.015
                            && wet[i] > 12.0
                        {
                            bank += 1;
                        }
                    }
                }
                println!(
                    "bend shallows shot {shot} {width}x{height} tick {tick}: {legs} crest pixels on legs, {bank} on far bank"
                );
                let (count, silhouette) = if shot == 15 {
                    (legs, "legs")
                } else {
                    (bank, "far bank")
                };
                let minimum = if width == 384 { minimum[0] } else { minimum[1] };
                assert!(
                    count >= minimum,
                    "{width}x{height} tick {tick}: {count} crest pixels against {silhouette}, expected {minimum}"
                );
            }
        }
    }
}

#[test]
fn radial_water_bands() {
    use oxel_core::Tick;
    use oxel_demo::water_frames::{WAVE_TICKS, frame_terrain, snapshot};

    let gpu = Gpu::new(&AdapterChoice::Software).unwrap();
    let assets = oxel_demo::assets::asset_set();
    for (width, height) in [(384, 216), (768, 432)] {
        let mut r = Renderer::new(
            &gpu,
            RenderConfig {
                width,
                height,
                ..config(false)
            },
            &assets,
        )
        .unwrap();
        for (shot, name) in [
            (10, "bend-channel"),
            (17, "bend-channel-calm"),
            (12, "lake-grazing-above"),
            (16, "lake-grazing-calm"),
        ] {
            r.set_terrain(&gpu, Some(frame_terrain(name))).unwrap();
            let mut snap = snapshot(shot).unwrap();
            for tick in WAVE_TICKS {
                snap.tick = Tick(tick);
                let p = r.render(&gpu, &snap, &snap, 1.0).projection;
                let image = r.capture(&gpu).unwrap();
                let (distance, mask) = r.capture_debug(&gpu).unwrap();
                let steps = radial_band_steps(p, &image, &distance, &mask);
                println!("{name} {width}x{height} tick {tick}: {steps:.2?} band steps");
                assert!(steps.iter().flatten().count() >= 3);
                let limit = match name {
                    "lake-grazing-calm" if width == 768 => 3.1,
                    "lake-grazing-calm" | "bend-channel-calm" => 1.9,
                    _ => 2.8,
                };
                assert!(
                    steps.iter().flatten().all(|&step| step < limit),
                    "hard brightness step across {name} at tick {tick}"
                );
            }
        }
    }
}

fn radial_band_steps(
    p: oxel_render::Projection,
    image: &Image,
    distance: &[f32],
    mask: &[u8],
) -> [Option<f64>; 9] {
    use oxel_core::glam::DVec2;
    let (width, height) = (image.width, image.height);
    let scale = width / 384;
    let (left, top) = p.screen_crop();
    let mut sums = [[0; 3]; 9];
    let mut columns = [0; 9];
    for x in width / 8..width * 7 / 8 {
        let index = |y| ((top + y) * p.canvas.0 + left + x) as usize;
        let level = |y| {
            let ray = p.canvas_dir(DVec2::new(
                f64::from(left + x) + 0.5,
                f64::from(top + y) + 0.5,
            ));
            let footprint = f64::from(distance[index(y)]) / (p.focal * ray.y.abs().max(0.1));
            oxel_core::libm::log2((footprint * 16.0).max(1.0)) + 0.25
        };
        for y in height / 3..height - 3 * scale {
            let rows = [y - scale, y, y + scale, y + 2 * scale];
            if rows.iter().any(|&y| mask[index(y)] & 4 == 0) {
                continue;
            }
            let a = level(y);
            let b = level(y + scale);
            let band = (a - 0.5).floor();
            if !(0.0..9.0).contains(&band) || b >= band + 0.5 || a - b > 0.3 {
                continue;
            }
            let band = band as usize;
            columns[band] += 1;
            let [a, b, c, d] = rows.map(|y| image.get(x, y));
            for channel in 0..3 {
                sums[band][channel] += 3 * (i32::from(c[channel]) - i32::from(b[channel]))
                    - (i32::from(d[channel]) - i32::from(a[channel]));
            }
        }
    }
    std::array::from_fn(|band| {
        let n = columns[band];
        (n >= 40 * scale).then(|| {
            f64::from(sums[band].into_iter().map(i32::abs).max().unwrap()) / f64::from(2 * n)
        })
    })
}

#[test]
fn calm_lake_lattice_bands_without_the_bed() {
    use oxel_demo::water_frames::{frame_terrain, snapshot};
    use oxel_render::ProfileOmit;
    let gpu = Gpu::new(&AdapterChoice::Software).unwrap();
    let assets = oxel_demo::assets::asset_set();
    // The 2x band at level 2.5 remains visible with the bed removed.
    // At 3.5 the old coarse snap and the blended shader separate.
    for (width, height, band, limit) in [(384, 216, 2, 0.32), (768, 432, 3, 0.35)] {
        let mut renderer = Renderer::new(
            &gpu,
            RenderConfig {
                width,
                height,
                profile_omit: Some(ProfileOmit::TerrainLevels(0, 7)),
                ..config(true)
            },
            &assets,
        )
        .unwrap();
        renderer
            .set_terrain(&gpu, Some(frame_terrain("lake-grazing-calm")))
            .unwrap();
        let snap = snapshot(16).unwrap();
        let p = renderer.render(&gpu, &snap, &snap, 1.0).projection;
        let image = renderer.capture(&gpu).unwrap();
        let (distance, mask) = renderer.capture_debug(&gpu).unwrap();
        let steps = radial_band_steps(p, &image, &distance, &mask);
        let step = steps[band].expect("enough water pixels across the target band");
        println!("calm lake without terrain {width}x{height}: {steps:.3?}");
        assert!(
            step < limit,
            "calm lake {width}x{height}: band {band} step {step:.3} exceeds {limit}"
        );
    }
}

fn check_lake_chop(tick: u64, first: &Image, frame: &Image) {
    let scale = frame.width / 384;
    // Open water between the far shore and the near foam band. This patch
    // excludes silhouettes so changing crest coverage cannot raise the score.
    let xs = 176 * scale..360 * scale;
    let ys = 50 * scale..60 * scale;
    let samples = f64::from((xs.end - xs.start) * (ys.end - ys.start));
    let squared = ys
        .flat_map(|y| xs.clone().map(move |x| (x, y)))
        .map(|(x, y)| {
            let delta = f64::from(frame.get(x, y)[2]) - f64::from(first.get(x, y)[2]);
            delta * delta
        })
        .sum::<f64>();
    let rms = (squared / samples).sqrt();
    println!(
        "lake chop {}x{} tick {tick}: blue RMS change {rms:.2}",
        frame.width, frame.height
    );
    // At 2x the small waves in this patch cover enough pixels to resolve.
    // The previous sky-normal blend measured 0.07 and 0.09 at these ticks.
    if scale == 2 {
        assert!(rms > 0.35, "lake chop lost at tick {tick}");
    }
}

fn check_lamp_reflection(
    gpu: &Gpu,
    renderer: &mut Renderer,
    projection: oxel_render::Projection,
    snap: &oxel_core::Snapshot,
    image: &Image,
) {
    let (left, top) = projection.screen_crop();
    let (_, mask) = renderer.capture_debug(gpu).unwrap();
    let underside = |x, y| mask[((top + y) * projection.canvas.0 + left + x) as usize] & 8 != 0;
    let mut unshadowed = snap.clone();
    for light in &mut unshadowed.lights {
        light.shadows = false;
    }
    renderer.render(gpu, &unshadowed, &unshadowed, 1.0);
    let unshadowed = renderer.capture(gpu).unwrap();
    let mut shadowed = 0;
    for y in 0..image.height {
        for x in 0..image.width {
            if underside(x, y) {
                let pixel = image.get(x, y);
                assert_ne!(pixel[..3], [0; 3], "black hole in the ceiling");
                assert_ne!(pixel[..3], [255; 3], "saturated ceiling texel");
                shadowed += u32::from(pixel != unshadowed.get(x, y));
            }
        }
    }
    println!(
        "lake-under-lamp {}x{}: {shadowed} reflected pixels affected by point shadows",
        image.width, image.height
    );
    assert!(
        shadowed > 100,
        "the lamp must cast shadows visible in the reflection"
    );
}

fn check_underside_reflection(
    gpu: &Gpu,
    renderer: &Renderer,
    projection: oxel_render::Projection,
    image: &Image,
    name: &str,
    tick: u64,
) {
    let (left, top) = projection.screen_crop();
    let (_, mask) = renderer.capture_debug(gpu).unwrap();
    let underside = |x, y| mask[((top + y) * projection.canvas.0 + left + x) as usize] & 8 != 0;
    let scale = image.width / 384;
    let mut longest = 0;
    // A thin stripe differs in the same direction from both nearby rows.
    // Restrict all three samples to the underside to exclude the waterline.
    for d in 1..=3 * scale {
        for y in d..image.height - d {
            let mut run = [0_i32; 3];
            for x in 0..image.width {
                let wet = underside(x, y - d) && underside(x, y) && underside(x, y + d);
                let (a, b, c) = (image.get(x, y - d), image.get(x, y), image.get(x, y + d));
                for (channel, run) in run.iter_mut().enumerate() {
                    let a = i32::from(a[channel]);
                    let b = i32::from(b[channel]);
                    let c = i32::from(c[channel]);
                    let sign = if b <= a.min(c) - 6 {
                        -1
                    } else if b >= a.max(c) + 6 {
                        1
                    } else {
                        0
                    };
                    *run = if !wet || sign == 0 {
                        0
                    } else if *run * sign > 0 {
                        *run + sign
                    } else {
                        sign
                    };
                    longest = longest.max(run.unsigned_abs());
                }
            }
        }
    }
    println!(
        "{name} {}x{} tick {tick}: underside band span {longest}",
        image.width, image.height
    );
    // Before grazing-angle filtering the lamp and waterline had runs of
    // 46–49 texels at 1x and 88–102 at 2x.
    assert!(
        longest <= 32 * scale,
        "{name}: coherent underside stripe at tick {tick}"
    );
    if name == "lake-grazing" {
        check_grazing_speckle(name, image, underside);
    }
    if name == "lake-grazing" {
        // Compare the patch occluded by the swimmer with the bed visible on
        // either side. The original flat column lost more than 14 green levels.
        let mean = |a, b| {
            let sum: u32 = (10 * scale..60 * scale)
                .flat_map(|y| (a * scale..b * scale).map(move |x| u32::from(image.get(x, y)[1])))
                .sum();
            f64::from(sum) / f64::from((b - a) * 50 * scale * scale)
        };
        let loss = (mean(174, 182) + mean(211, 219)) / 2.0 - mean(185, 205);
        println!(
            "{name} {}x{}: occluded patch green loss {loss:.2}",
            image.width, image.height
        );
        assert!(loss < 10.0, "flat silhouette in the reflected bed");
    }
}

fn check_grazing_speckle(name: &str, image: &Image, underside: impl Fn(u32, u32) -> bool) {
    let (w, h) = (image.width, image.height);
    let scale = w / 384;
    // The fixed lamp camera puts the reflected figure and its striped shirt
    // here. Keep the rest of the ceiling, including the lamp-lit bed.
    let bed = |x, y| {
        underside(x, y) && (name != "lake-under-lamp" || !(166 * scale..222 * scale).contains(&x))
    };
    let mut outliers = [0; 3];
    for y in 0..h {
        for x in 0..w {
            if !bed(x, y) {
                continue;
            }
            let center = image.get(x, y);
            let neighbours = [
                (x.saturating_sub(1), y),
                ((x + 1).min(w - 1), y),
                (x, y.saturating_sub(1)),
                (x, (y + 1).min(h - 1)),
            ];
            if !neighbours.into_iter().all(|(nx, ny)| bed(nx, ny)) {
                continue;
            }
            for c in 0..3 {
                let mut differences = neighbours
                    .into_iter()
                    .filter(|&(nx, ny)| (nx, ny) != (x, y))
                    .map(|(nx, ny)| i32::from(center[c]) - i32::from(image.get(nx, ny)[c]));
                outliers[c] +=
                    u32::from(differences.clone().all(|d| d >= 7) || differences.all(|d| d <= -7));
            }
        }
    }
    println!("{name} {w}x{h}: isolated RGB outliers {outliers:?}");
    let limit = match (name, w) {
        ("lake-under-lamp", 384) => 12,
        ("lake-under-lamp", _) => 36,
        (_, 384) => 10,
        _ => 20,
    };
    assert!(
        outliers.into_iter().all(|count| count <= limit),
        "underside speckle"
    );
}

fn check_waterline(image: &Image) {
    let scale = image.width / 384;
    let span = 12 * scale..72 * scale;
    let average_step = (0..3)
        .map(|channel| {
            span.clone()
                .map(|y| {
                    let x = (140 * scale) as i32 + 4 * (y as i32 - (42 * scale) as i32) / 5;
                    let x = u32::try_from(x).unwrap();
                    i32::from(image.get(x + 2 * scale, y)[channel])
                        - i32::from(image.get(x - 2 * scale, y)[channel])
                })
                .sum::<i32>()
                .abs()
        })
        .max()
        .unwrap_or_default() as f64
        / f64::from(span.end - span.start);
    println!(
        "near waterline {}x{}: diagonal step {average_step:.2}",
        image.width, image.height
    );
    assert!(average_step < 10.0, "hard edge in the reflected ceiling");
}

fn check_water_side(
    gpu: &Gpu,
    renderer: &Renderer,
    projection: oxel_render::Projection,
    height: f64,
) {
    use oxel_core::glam::DVec2;

    let (dist, mask) = renderer.capture_debug(gpu).unwrap();
    let (left, top) = projection.screen_crop();
    let (w, h) = projection.screen;
    let mut hits = 0;
    for y in top..top + h {
        for x in left..left + w {
            let i = (y * projection.canvas.0 + x) as usize;
            if mask[i] & 4 == 0 {
                continue;
            }
            let dir = projection.canvas_dir(DVec2::new(f64::from(x) + 0.5, f64::from(y) + 0.5));
            let hit = dir.y * f64::from(dist[i]);
            assert!(
                dist[i] > 0.0 && (hit - height).abs() < 0.001,
                "water hit at {hit} m, wanted {height} m"
            );
            hits += 1;
        }
    }
    assert!(hits > w * h / 3, "too little of the surface was drawn");
}

fn check_river_seams(name: &str, tick: u64, image: &Image) {
    match name {
        "bend-downstream" | "bend-downstream-calm" => check_bend_colour_step(image),
        "bend-raised-bank" => check_bend_spokes(tick, image),
        _ => {}
    }
}

fn low_bank_seam(image: &Image, water: impl Fn(u32, u32) -> bool) -> Option<(f64, i32, i32, i32)> {
    let scale = (image.width / 384) as i32;
    let mut worst = None;
    // A straight edge has a consistent sign after subtracting the
    // broad gradient between its two flanks. Allow for the anchored crop
    // and a modest lean away from the screen vertical.
    for intercept in 153..232 {
        for slope in (-20..=20).step_by(5) {
            for start in (35..165).step_by(8) {
                let mut sum = [0_i32; 3];
                let mut count = 0;
                for y in start * scale..(start + 32) * scale {
                    let x = intercept * scale + slope * (y - 108 * scale) / 100;
                    let cols = [x - 3 * scale, x - scale, x + scale, x + 3 * scale];
                    if cols.iter().any(|&x| !water(x as u32, y as u32)) {
                        continue;
                    }
                    count += 1;
                    let [a, b, c, d] = cols.map(|x| image.get(x as u32, y as u32));
                    for channel in 0..3 {
                        sum[channel] += 3 * (i32::from(c[channel]) - i32::from(b[channel]))
                            - (i32::from(d[channel]) - i32::from(a[channel]));
                    }
                }
                if count >= 24 * scale {
                    let step = f64::from(sum.into_iter().map(i32::abs).max().unwrap())
                        / f64::from(2 * count);
                    if worst.is_none_or(|(value, _, _, _)| step > value) {
                        worst = Some((step, intercept, slope, start));
                    }
                }
            }
        }
    }
    worst
}

fn check_low_bank_seam(
    gpu: &Gpu,
    renderer: &Renderer,
    projection: oxel_render::Projection,
    image: &Image,
    name: &str,
    tick: u64,
) {
    let (left, top) = projection.screen_crop();
    let (_, mask) = renderer.capture_debug(gpu).unwrap();
    let water = |x, y| mask[((top + y) * projection.canvas.0 + left + x) as usize] & 4 != 0;
    let (step, x, slope, row) = low_bank_seam(image, water).expect("open water at the low bank");
    println!(
        "{name} {}x{} tick {tick}: view-direction step {step:.2} at x {x}, slope {slope}, row {row}",
        image.width, image.height,
    );
    assert!(step < 7.5, "{name}: coherent colour step at tick {tick}");
}

#[test]
fn low_bank_probe_detects_a_straight_step() {
    let mut image = Image::new(384, 216, [40, 40, 40, 255]);
    let water = |_, y| (48..96).contains(&y);
    assert_eq!(low_bank_seam(&image, water).unwrap().0, 0.0);
    for y in 48..96 {
        for x in 192..384 {
            image.set(x, y, [40, 52, 40, 255]);
        }
    }
    assert_eq!(low_bank_seam(&image, water).unwrap().0, 12.0);
}

fn check_bend_spokes(tick: u64, image: &Image) {
    let scale = (image.width / 384) as i32;
    let mut worst = 0.0_f64;
    // Scan across rays fanning out from the far-bank bend. The average
    // rewards a streak that stays bright over the reach, and subtracting
    // both flanks rejects a broad gradient in the water colour.
    for origin_y in 104..115 {
        for slope in -21..23 {
            for half_width in 1..=4 {
                let d = half_width * scale;
                for channel in 0..3 {
                    let contrast = (232 * scale..365 * scale)
                        .map(|x| {
                            let y = (origin_y * scale * 100 + slope * (x - 204 * scale)) / 100;
                            let sample = |y| i32::from(image.get(x as u32, y as u32)[channel]);
                            2 * sample(y) - sample(y - d) - sample(y + d)
                        })
                        .sum::<i32>();
                    worst = worst.max(f64::from(contrast.abs()) / f64::from(2 * 133 * scale));
                }
            }
        }
    }
    println!(
        "raised bank {}x{} tick {tick}: coherent spoke contrast {worst:.2}",
        image.width, image.height
    );
    assert!(worst < 6.5, "bright spoke across the bend");
}

fn check_bend_colour_step(image: &Image) {
    let scale = (image.width / 384) as i32;
    let mut worst: f64 = 0.0;
    // Average the contrast across each long diagonal in the wet reach.
    // Individual ripples and lakebed texels can have larger local contrast.
    for slope in (25..75).step_by(5) {
        for intercept in 91..133 {
            for channel in 0..3 {
                let contrast = (160 * scale..240 * scale)
                    .map(|x| {
                        let y = intercept * scale * 100 + slope * (x - 200 * scale);
                        let x = x as u32;
                        i32::from(image.get(x, (y / 100 + scale) as u32)[channel])
                            - i32::from(image.get(x, (y / 100 - scale) as u32)[channel])
                    })
                    .sum::<i32>();
                worst = worst.max(f64::from(contrast.abs()) / f64::from(80 * scale));
            }
        }
    }
    let mut vertical: f64 = 0.0;
    for slope in (-35..=35).step_by(5) {
        for intercept in 170..230 {
            for channel in 0..3 {
                let contrast = (95 * scale..145 * scale)
                    .map(|y| {
                        let x = (intercept * scale * 100 + slope * (y - 120 * scale)) / 100;
                        i32::from(image.get((x + scale) as u32, y as u32)[channel])
                            - i32::from(image.get((x - scale) as u32, y as u32)[channel])
                    })
                    .sum::<i32>();
                vertical = vertical.max(f64::from(contrast.abs()) / f64::from(50 * scale));
            }
        }
    }
    println!(
        "river bend {}x{}: largest long colour step {worst:.2} diagonal, {vertical:.2} vertical",
        image.width, image.height
    );
    assert!(
        worst < 10.5 && vertical < 5.5,
        "hard colour step across the bend"
    );
}

fn check_far_water_bands(name: &str, tick: u64, image: &Image) {
    let (x0, x1, y0, y1) = match name {
        "ocean-beach" => (8, 60, 108, 125),
        "lake-grazing-above" => (96, 288, 110, 145),
        _ => return,
    };
    let scale = image.width / 384;
    let d = 2 * scale;
    let mut worst = 0.0_f64;
    // Average each row over open water, then subtract the local gradient.
    // A broad lighting gradient cancels while a coherent glossy stripe
    // contributes the same sign across a long stretch of water.
    for y in y0 * scale + d..y1 * scale - d {
        for channel in 0..3 {
            let contrast: i32 = (x0 * scale..x1 * scale)
                .map(|x| {
                    2 * i32::from(image.get(x, y)[channel])
                        - i32::from(image.get(x, y - d)[channel])
                        - i32::from(image.get(x, y + d)[channel])
                })
                .sum();
            worst = worst.max(f64::from(contrast.abs()) / f64::from(2 * (x1 - x0) * scale));
        }
    }
    println!(
        "{name} {}x{} tick {tick}: coherent band contrast {worst:.2}",
        image.width, image.height
    );
    assert!(worst < 5.0, "long glossy band across {name}");
}

fn check_lake_underside(image: &Image) {
    let (w, h) = (image.width, image.height);
    // The upper-right patch is inside Snell's window. Measure curvature
    // along both axes so a straight boundary between texels does not count
    // as an isolated bright or dark pixel.
    let blue = |x, y| i32::from(image.get(x, y)[2]);
    let mut squared = 0;
    let mut count = 0;
    for y in h / 20..h / 4 {
        for x in 11 * w / 16..15 * w / 16 {
            let twice = 2 * blue(x, y);
            let dx = twice - blue(x - 1, y) - blue(x + 1, y);
            let dy = twice - blue(x, y - 1) - blue(x, y + 1);
            squared += dx.abs().min(dy.abs()).pow(2);
            count += 1;
        }
    }
    let noise = (f64::from(squared) / f64::from(count)).sqrt();
    // The lower-right patch is past the critical angle. Its reflected rays
    // leave the opaque view, so it should show smooth body scattering.
    let mut min = u8::MAX;
    let mut max = 0;
    for y in 3 * h / 4..15 * h / 16 {
        for x in w / 2..15 * w / 16 {
            let green = image.get(x, y)[1];
            min = min.min(green);
            max = max.max(green);
        }
    }
    println!(
        "lake underside {w}x{h}: blue noise {noise:.3}, offscreen reflection green {min}..={max}"
    );
    let limit = if w == 384 { 0.92 } else { 0.62 };
    assert!(noise <= limit, "speckle inside Snell's window");
    assert!(
        min >= 29 && max <= 31,
        "invalid reflection sampled the opaque view"
    );
}

#[test]
fn frozen_wave_rotation_stays_on_the_canvas() {
    use oxel_core::Tick;
    use oxel_demo::water_frames::{snapshot, terrain};
    let gpu = Gpu::new(&AdapterChoice::Software).expect("lavapipe");
    let assets = oxel_demo::assets::asset_set();
    for (width, height) in [(384, 216), (768, 432)] {
        let mut renderer = Renderer::new(
            &gpu,
            RenderConfig {
                width,
                height,
                ..config(false)
            },
            &assets,
        )
        .unwrap();
        renderer.set_terrain(&gpu, Some(terrain())).unwrap();
        for (shot, name) in [
            (0, "river"),
            (2, "lake"),
            (3, "ocean"),
            (4, "lake-under"),
            (20, "lake-under-oblique"),
            (21, "lake-under-lamp"),
        ] {
            if name == "lake-under-lamp" {
                renderer
                    .set_terrain(&gpu, Some(oxel_demo::water_frames::calm_terrain()))
                    .unwrap();
            }
            let mut snap = snapshot(shot).unwrap();
            snap.tick = Tick(37);
            let yaw = snap.camera.yaw;
            let mut previous: Option<CrawlFrame> = None;
            let mut total = CrawlCount::default();
            let mut rebases = 0;
            for step in 0..45 {
                snap.camera.yaw = yaw + (f64::from(step) * 0.4).to_radians();
                let current = water_crawl_frame(&gpu, &mut renderer, &snap);
                if let Some(prev) = &previous {
                    let count = crawl(prev, &current);
                    if prev.projection.anchor == current.projection.anchor {
                        assert_eq!(count.crawl, 0, "{name} {width}: crawl inside an anchor");
                    } else {
                        rebases += 1;
                    }
                    total.add(count);
                }
                previous = Some(current);
            }
            println!(
                "{name} {width}x{height}: {:.4}% crawl, {:.4}% shimmer over {} water pixels, {rebases} re-anchors",
                total.crawl_pct(),
                total.shimmer_pct(),
                total.considered
            );
            assert!(total.considered > u64::from(width * height / 2) && rebases > 0);
            // This is the medium-speed path in isolation, over the water
            // pixels only. SPEC 8.6 combines full-scene paths.
            let (crawl_limit, shimmer_limit) = if name.starts_with("lake-under") {
                (3.6, 2.6)
            } else {
                (5.6, 3.9)
            };
            assert!(total.crawl_pct() <= crawl_limit && total.shimmer_pct() <= shimmer_limit);
            if name == "ocean" {
                snap.camera.yaw = yaw;
                let x = snap.camera.pos.x;
                let tile_edge = ((x / 8.0).floor() + 0.5) * 8.0;
                let phase_edge = (x / 32.0).round() * 32.0;
                for (label, edge) in [("mesh centre", tile_edge), ("phase wrap", phase_edge)] {
                    snap.camera.pos.x = edge - 0.0001;
                    let before = water_crawl_frame(&gpu, &mut renderer, &snap);
                    snap.camera.pos.x = edge + 0.0001;
                    let after = water_crawl_frame(&gpu, &mut renderer, &snap);
                    let count = crawl(&before, &after);
                    println!(
                        "ocean {width} crossing {label}: {:.4}% crawl, {:.4}% shimmer",
                        count.crawl_pct(),
                        count.shimmer_pct()
                    );
                    assert!(count.considered > u64::from(width * height / 4));
                    assert!(count.crawl_pct() <= 1.0 && count.shimmer_pct() <= 0.25);
                }
            }
        }
    }
}

fn water_crawl_frame(gpu: &Gpu, renderer: &mut Renderer, snap: &oxel_core::Snapshot) -> CrawlFrame {
    let mut frame = full_crawl_frame(gpu, renderer, snap);
    for (d, &m) in frame.dist.iter_mut().zip(&frame.mask) {
        if m & 4 == 0 {
            *d = 0.0;
        }
    }
    frame
}

fn full_crawl_frame(gpu: &Gpu, renderer: &mut Renderer, snap: &oxel_core::Snapshot) -> CrawlFrame {
    let info = renderer.render(gpu, snap, snap, 1.0);
    let (dist, mask) = renderer.capture_debug(gpu).unwrap();
    CrawlFrame {
        projection: info.projection,
        color: renderer.capture_prefog(gpu).unwrap(),
        dist,
        mask,
        display: None,
    }
}

#[test]
#[ignore = "900-frame full-scene rotation measurement at each canvas scale"]
fn full_scene_wave_rotation() {
    full_scene_lake_rotation(true);
}

#[test]
#[ignore = "calm control for the full-scene wave rotation measurement"]
fn full_scene_calm_rotation() {
    full_scene_lake_rotation(false);
}

fn full_scene_lake_rotation(waves: bool) {
    use oxel_core::Tick;
    use oxel_demo::water_frames::{snapshot, terrain};
    use oxel_render::{Terrain, TerrainField, TerrainSamples};

    struct Calm(Arc<dyn TerrainField>);
    impl TerrainField for Calm {
        fn bounds(&self) -> ([f64; 2], [f64; 2]) {
            self.0.bounds()
        }
        fn sea_level(&self) -> Option<f64> {
            self.0.sea_level()
        }
        fn ocean_domain(&self) -> Option<oxel_render::terrain::OceanDomain> {
            self.0.ocean_domain()
        }
        fn sea_look(&self) -> oxel_core::water::WaterLook {
            oxel_core::water::WaterLook {
                waves: None,
                ..self.0.sea_look()
            }
        }
        fn water_geometry(&self) -> Option<oxel_core::water::WaterScene> {
            let mut scene = self.0.water_geometry()?;
            for look in &mut scene.looks {
                look.waves = None;
            }
            Some(scene)
        }
        fn sample(&self, origin: [f64; 2], spacing: f64, side: usize) -> TerrainSamples {
            self.0.sample(origin, spacing, side)
        }
    }

    let gpu = Gpu::new(&AdapterChoice::Software).expect("lavapipe");
    let assets = oxel_demo::assets::asset_set();
    let mut terrain = terrain();
    if !waves {
        terrain = Terrain {
            field: Arc::new(Calm(terrain.field)),
            ..terrain
        };
    }
    let label = if waves { "waves" } else { "calm" };
    for (width, height) in [(384, 216), (768, 432)] {
        let mut renderer = Renderer::new(
            &gpu,
            RenderConfig {
                width,
                height,
                ..config(false)
            },
            &assets,
        )
        .unwrap();
        renderer.set_terrain(&gpu, Some(terrain.clone())).unwrap();
        let mut combined = CrawlCount::default();
        for (path, frames, speed) in [("yaw-slow", 600, 0.05), ("yaw-medium", 300, 0.4)] {
            let mut snap = snapshot(2).unwrap();
            snap.tick = Tick(37);
            let yaw = snap.camera.yaw;
            let mut previous: Option<CrawlFrame> = None;
            let mut total = CrawlCount::default();
            let mut water = 0;
            for step in 0..frames {
                snap.camera.yaw = yaw + (f64::from(step) * speed).to_radians();
                let current = full_crawl_frame(&gpu, &mut renderer, &snap);
                if step == 0 {
                    water = current.mask.iter().filter(|&&m| m & 4 != 0).count();
                    assert!(water > 0 && current.mask.iter().any(|&m| m & 5 == 1));
                }
                if let Some(prev) = &previous {
                    let count = crawl(prev, &current);
                    if prev.projection.anchor == current.projection.anchor {
                        assert_eq!(count.crawl, 0, "{path} {width}: crawl inside an anchor");
                    }
                    total.add(count);
                }
                previous = Some(current);
            }
            println!(
                "lake shore {label} {width}x{height} {path}: {:.4}% crawl, {:.4}% shimmer over {} pixels ({water} water pixels in first canvas)",
                total.crawl_pct(),
                total.shimmer_pct(),
                total.considered,
            );
            combined.add(total);
        }
        println!(
            "lake shore {label} {width}x{height} combined: {:.4}% crawl, {:.4}% shimmer (SPEC 8.6: 1.6% / 0.25%)",
            combined.crawl_pct(),
            combined.shimmer_pct(),
        );
    }
}

#[test]
fn contact_foam_follows_the_visible_bend_and_lake_bank() {
    use oxel_core::water::{WaterLook, WaterScene};
    use oxel_demo::water_frames::{snapshot, terrain};
    use oxel_render::{TerrainField, TerrainSamples};

    struct BareWater(Arc<dyn TerrainField>);
    impl TerrainField for BareWater {
        fn bounds(&self) -> ([f64; 2], [f64; 2]) {
            self.0.bounds()
        }
        fn sea_level(&self) -> Option<f64> {
            self.0.sea_level()
        }
        fn ocean_domain(&self) -> Option<oxel_render::terrain::OceanDomain> {
            self.0.ocean_domain()
        }
        fn sea_look(&self) -> WaterLook {
            WaterLook {
                foam_strength: 0.0,
                ..self.0.sea_look()
            }
        }
        fn water_geometry(&self) -> Option<WaterScene> {
            let mut scene = self.0.water_geometry()?;
            for look in &mut scene.looks {
                look.foam_strength = 0.0;
            }
            Some(scene)
        }
        fn sample(&self, origin: [f64; 2], spacing: f64, side: usize) -> TerrainSamples {
            self.0.sample(origin, spacing, side)
        }
    }

    let gpu = Gpu::new(&AdapterChoice::Software).unwrap();
    let assets = oxel_demo::assets::asset_set();
    let wet_terrain = terrain();
    let bare_terrain = oxel_render::Terrain {
        field: Arc::new(BareWater(wet_terrain.field.clone())),
        ..wet_terrain.clone()
    };
    for (width, height) in [(384, 216), (768, 432)] {
        let cfg = RenderConfig {
            width,
            height,
            ..config(false)
        };
        let mut wet = Renderer::new(&gpu, cfg, &assets).unwrap();
        let mut bare = Renderer::new(&gpu, cfg, &assets).unwrap();
        wet.set_terrain(&gpu, Some(wet_terrain.clone())).unwrap();
        bare.set_terrain(&gpu, Some(bare_terrain.clone())).unwrap();
        for (shot, name) in [(1, "bend"), (2, "lake")] {
            let mut snap = snapshot(shot).unwrap();
            let p = wet.render(&gpu, &snap, &snap, 1.0).projection;
            let (water_d, _) = wet.capture_debug(&gpu).unwrap();
            let foam = wet.capture_canvas(&gpu).unwrap();
            bare.render(&gpu, &snap, &snap, 1.0);
            let without = bare.capture_canvas(&gpu).unwrap();
            snap.water = Some(Arc::default());
            wet.render(&gpu, &snap, &snap, 1.0);
            let (ground_d, _) = wet.capture_debug(&gpu).unwrap();
            let (left, top) = p.screen_crop();
            let index = |x: u32, y: u32| (y * p.canvas.0 + x) as usize;
            let water_at = |x, y| {
                let i = index(x, y);
                water_d[i] > 0.0 && ground_d[i] > water_d[i] + 0.001
            };
            let mut count = 0;
            let mut gap = 0;
            let mut longest_gap = 0;
            // Follow the near shoreline through the part of the canvas
            // that has both water and land. Search 4 texels into the water
            // for the contact colour to allow the snapped bank's edge.
            for x in left + width / 8..left + 7 * width / 8 {
                let Some(y) = (top + 4..top + height - 4)
                    .rev()
                    .find(|&y| water_at(x, y) && !water_at(x, y + 1))
                else {
                    gap = 0;
                    continue;
                };
                count += 1;
                let has_foam = (y - 3..=y).any(|y| {
                    water_at(x, y)
                        && foam.get(x, y)[..3]
                            .iter()
                            .zip(&without.get(x, y)[..3])
                            .any(|(&a, &b)| a.abs_diff(b) >= 2)
                });
                if has_foam {
                    gap = 0;
                } else {
                    gap += 1;
                    longest_gap = longest_gap.max(gap);
                }
            }
            println!(
                "{name} {width}x{height}: {count} shoreline columns, longest foam gap {longest_gap} texels"
            );
            assert!(count > width / 4, "{name}: visible shoreline");
            assert!(longest_gap <= 3, "{name}: contact foam gap {longest_gap}");
            if name == "lake" {
                use oxel_core::{glam::DVec2, libm};

                // Compare local changes in the isolated foam against the old
                // crossed sine pattern, at the snapped world texels.
                let sample = |x, y| {
                    if !water_at(x, y) {
                        return None;
                    }
                    let delta = f64::from(foam.get(x, y)[0]) - f64::from(without.get(x, y)[0]);
                    let ray = p.canvas_dir(DVec2::new(f64::from(x) + 0.5, f64::from(y) + 0.5));
                    let distance = f64::from(water_d[index(x, y)]);
                    let footprint = distance / (p.focal * ray.y.abs().max(0.1));
                    if delta < 4.0 || footprint > 0.25 {
                        return None;
                    }
                    let level = (libm::log2((footprint * 16.0).max(1.0)) + 0.75).floor();
                    let rho = 16.0 / libm::exp2(level);
                    let world = p.eye + ray * distance;
                    let phase = |v: f64| std::f64::consts::TAU * ((v * rho).floor() + 0.5) / rho;
                    let (u, v) = (phase(world.x), phase(world.z));
                    Some((
                        delta,
                        libm::sin(u + libm::sin(v * 0.5)) * libm::sin(v - libm::sin(u * 0.5)),
                    ))
                };
                let (mut xy, mut xx, mut yy) = (0.0, 0.0, 0.0);
                let mut pairs = 0;
                for y in top + height / 3..top + 4 * height / 5 {
                    for x in left + width / 8..left + 7 * width / 8 {
                        if let (Some((a, u)), Some((b, v))) = (sample(x, y), sample(x + 1, y)) {
                            let delta = a - b;
                            let checker = u - v;
                            xy += delta * checker;
                            xx += delta * delta;
                            yy += checker * checker;
                            pairs += 1;
                        }
                    }
                }
                let correlation: f64 = xy / (xx * yy).sqrt();
                println!(
                    "lake {width}x{height}: checker correlation {correlation:.4} over {pairs} pairs"
                );
                assert!(pairs > 1_000, "visible textured contact foam");
                assert!(
                    correlation.abs() < 0.20,
                    "regular checker in the foam modulation"
                );
            }
        }
    }
}

// A flat seabed isolates sampled sea from island land and river geometry.
struct SeaField;
impl oxel_render::TerrainField for SeaField {
    fn bounds(&self) -> ([f64; 2], [f64; 2]) {
        ([-512.0; 2], [512.0; 2])
    }
    fn sea_level(&self) -> Option<f64> {
        Some(0.0)
    }
    fn ocean_domain(&self) -> Option<oxel_render::terrain::OceanDomain> {
        None
    }
    fn sea_look(&self) -> oxel_core::water::WaterLook {
        Default::default()
    }
    fn water_geometry(&self) -> Option<oxel_core::water::WaterScene> {
        None
    }
    fn sample(&self, _: [f64; 2], _: f64, side: usize) -> oxel_render::TerrainSamples {
        let mut weights = [0; oxel_render::TERRAIN_MATERIALS];
        weights[0] = 255;
        oxel_render::TerrainSamples {
            side,
            heights: vec![-30.0; side * side],
            normals: vec![[0.0, 1.0, 0.0]; side * side],
            weights: vec![weights; side * side],
            water: vec![0.0; side * side],
        }
    }
}

#[test]
fn chunk_corner_keeps_distant_sea_and_sampled_submersion() {
    use oxel_core::glam::DVec2;
    use oxel_core::water::{Area, Pool, Water, WaterBody, WaterScene};
    let gpu = Gpu::new(&AdapterChoice::Software).unwrap();
    let mut terrain = walk::terrain(island(), 1000.0);
    terrain.field = Arc::new(SeaField);
    let assets = oxel_demo::assets::asset_set();
    let mut r = Renderer::new(&gpu, config(false), &assets).unwrap();
    r.set_terrain(&gpu, Some(terrain)).unwrap();
    let mut snap = oxel_core::Snapshot::default();
    snap.camera.pos = DVec3::new(63.9, 20.0, 63.9);
    snap.camera.pitch = -0.12;
    let resident = Arc::new(WaterScene {
        water: Water {
            bodies: vec![WaterBody::Pool(Pool {
                surface: 0.0,
                area: Area::Rect {
                    min: DVec2::splat(-64.0),
                    max: DVec2::splat(128.0),
                },
            })],
        },
        looks: vec![],
    });
    r.render(&gpu, &snap, &snap, 1.0);
    let sampled = r.capture_canvas(&gpu).unwrap();
    let (distance, _) = r.capture_debug(&gpu).unwrap();
    snap.water = Some(resident.clone());
    r.render(&gpu, &snap, &snap, 1.0);
    let exact = r.capture_canvas(&gpu).unwrap();
    let mut compared = 0;
    for (i, d) in distance.iter().enumerate() {
        if (200.0..300.0).contains(d) {
            assert_eq!(
                &sampled.rgba[i * 4..i * 4 + 4],
                &exact.rgba[i * 4..i * 4 + 4],
                "sea beyond resident columns at pixel {i}"
            );
            compared += 1;
        }
    }
    assert!(compared > 100);
    // A free camera outside exact columns still sees sampled underwater fog.
    snap.camera.pos = DVec3::new(200.0, -2.0, 63.9);
    snap.water = None;
    r.render(&gpu, &snap, &snap, 1.0);
    let submerged = r.capture_canvas(&gpu).unwrap();
    snap.water = Some(resident);
    r.render(&gpu, &snap, &snap, 1.0);
    assert!(
        submerged == r.capture_canvas(&gpu).unwrap(),
        "non-empty bodies retain sampled underwater fog outside their columns"
    );
    snap.water = Some(Arc::default());
    r.render(&gpu, &snap, &snap, 1.0);
    assert_ne!(submerged, r.capture_canvas(&gpu).unwrap());
}

/// Terrain casts into the sun cascades relative to each cascade's centre,
/// never the eye: a cascade drawn with the eye at one place and kept while
/// the eye moves gives the same frame as one drawn fresh at the new place,
/// bit for bit, as a loaded run needs (SPEC 7.5, WP-0038). The cliff shot,
/// whose terrain shadows fall in the far cascade; placing the casters
/// relative to the eye makes this fail.
#[test]
fn cached_terrain_cascades_do_not_depend_on_the_eye() {
    let gpu = Gpu::new(&AdapterChoice::Software).expect("lavapipe");
    let assets = oxel_demo::assets::asset_set();
    let spots = Spots::find(island());
    let shot = walk::shots(&spots)
        .into_iter()
        .find(|s| s.name == "cliff")
        .expect("a cliff shot");
    let before = walk::snapshot(&assets, island(), &shot);
    // A move well across the near cascades' texels but inside one of the
    // far cascade's (1.17 m), which is then kept: the first of a fixed set
    // of directions that keeps it.
    let mut kept_frame = None;
    let moves = [
        (0.45, 0.0),
        (-0.45, 0.0),
        (0.0, 0.45),
        (0.0, -0.45),
        (0.32, 0.32),
        (-0.32, 0.32),
        (0.32, -0.32),
        (-0.32, -0.32),
    ];
    for (dx, dz) in moves {
        let mut after = before.clone();
        after.camera.pos += DVec3::new(dx, 0.0, dz);
        let mut kept = renderer(&gpu, HEADLESS_VIEW, false);
        kept.render(&gpu, &before, &before, 1.0);
        let info = kept.render(&gpu, &after, &after, 1.0);
        if info.cascade_redraws < 4 {
            kept_frame = Some((after, kept.capture(&gpu).expect("capture")));
            break;
        }
    }
    let (after, kept_image) = kept_frame.expect("some move keeps the far cascade");

    let mut fresh = renderer(&gpu, HEADLESS_VIEW, false);
    let info = fresh.render(&gpu, &after, &after, 1.0);
    assert!(info.terrain_patches.1 > 0, "no terrain drawn");
    let fresh_image = fresh.capture(&gpu).expect("capture");
    let differ = kept_image
        .rgba
        .chunks(4)
        .zip(fresh_image.rgba.chunks(4))
        .filter(|(a, b)| a != b)
        .count();
    assert_eq!(differ, 0, "pixels differ between kept and fresh cascades");
}

/// Looking straight down from 250 m, every LOD ring from the finest out is
/// on screen; a crack between levels would leave a pixel no surface drew.
#[test]
fn lod_borders_have_no_cracks_from_above() {
    let gpu = Gpu::new(&AdapterChoice::Software).expect("lavapipe");
    let assets = oxel_demo::assets::asset_set();
    let spots = Spots::find(island());
    for (name, at) in [("valley", spots.valley), ("ridge", spots.ridge)] {
        let ground = walk::ground(island(), at[0], at[1]);
        let mut snap = walk::snapshot(
            &assets,
            island(),
            &Shot {
                name: "above",
                hour: walk::MORNING,
                view: View::First { at, toward: at },
            },
        );
        snap.instances.clear();
        snap.camera = CameraState {
            pos: DVec3::new(at[0], ground + 250.0, at[1]),
            yaw: 0.3,
            pitch: -89f64.to_radians(),
            ..Default::default()
        };
        // The detector sees the empty frame's holes, so it can fail.
        let mut empty = Renderer::new(&gpu, config(false), &assets).expect("renderer");
        empty.render(&gpu, &snap, &snap, 1.0);
        let (dist, _) = empty.capture_debug(&gpu).expect("capture");
        assert_eq!(holes(&dist), dist.len(), "no terrain, nothing drawn");

        let mut r = renderer(&gpu, HEADLESS_VIEW, false);
        let info = r.render(&gpu, &snap, &snap, 1.0);
        let (dist, _) = r.capture_debug(&gpu).expect("capture");
        assert_eq!(holes(&dist), 0, "{name}: cracks over the LOD borders");
        assert!(
            info.terrain_patches.1 >= 8,
            "{name}: {:?}",
            info.terrain_patches
        );
    }
}

/// Crawl on slow and medium turns at the valley and on the ridge, and
/// frame times, into `target/terrain-walk/report.txt`, with every shot.
#[test]
#[ignore = "minutes on lavapipe: run by make terrain-walk"]
fn walk_report() {
    let out = std::env::var_os("OXEL_ROTATION_OUT").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/terrain-walk"),
        std::path::PathBuf::from,
    );
    std::fs::create_dir_all(&out).expect("out dir");
    let assets = oxel_demo::assets::asset_set();
    let spots = Spots::find(island());
    let mut report = String::new();
    let mut failures = Vec::new();
    writeln!(report, "spots: {spots:?}").expect("write");
    let gpu = Gpu::new(&AdapterChoice::Software).expect("lavapipe");
    for shot in walk::shots(&spots) {
        let mut r = renderer(&gpu, HEADLESS_VIEW, false);
        let snap = walk::snapshot(&assets, island(), &shot);
        r.render(&gpu, &snap, &snap, 1.0);
        let image = r.capture(&gpu).expect("capture");
        image
            .write_png(&out.join(format!("{}.png", shot.name)))
            .expect("write");
    }
    // Valley/ridge retain the outdoor targets. The street uses only its
    // scoped SPEC 8.6 exception, also guarded independently by terrain-street.
    let street = island()
        .sites
        .iter()
        .find(|s| s.name == "Haven")
        .expect("pinned town");
    for (name, at, crawl_limit, shimmer_limit) in [
        ("valley", spots.valley, 1.6, 0.25),
        ("ridge", spots.ridge, 1.6, 0.25),
        ("street", [street.centre.0, street.centre.1], 3.49, 1.342),
    ] {
        let mut all = CrawlCount::default();
        let mut all_bands = [CrawlCount::default(); 2];
        let mut unanchored_crawl = 0;
        for (turn, frames, speed) in [("yaw-slow", 600u32, 0.05), ("yaw-medium", 300, 0.4)] {
            if name == "street" && turn == "yaw-slow" {
                continue;
            }
            let frames = if name == "street" { 120 } else { frames };
            let t = turn_crawl(&gpu, &assets, at, frames, speed);
            let c = t.total;
            unanchored_crawl += t.crawling;
            all.add(c);
            for (a, b) in all_bands.iter_mut().zip(t.bands) {
                a.add(b);
            }
            writeln!(
                report,
                "crawl {name} {turn}: crawl {:.3}% shimmer {:.3}% ({} of {} pixels), rebases {}, crawling frames without a rebase {}",
                c.crawl_pct(),
                c.shimmer_pct(),
                c.crawl,
                c.considered,
                t.rebases,
                t.crawling
            )
            .expect("write");
            std::fs::write(out.join("report.txt"), &report).expect("write partial report");
        }
        writeln!(
            report,
            "crawl {name} both turns: crawl {:.3}% shimmer {:.3}%",
            all.crawl_pct(),
            all.shimmer_pct()
        )
        .expect("write");
        for (b, (lo, hi)) in all_bands.iter().zip(BANDS) {
            writeln!(
                report,
                "crawl {name} both turns, {lo} to {hi} m: crawl {:.3}% shimmer {:.3}% of {} pixels ({} crawl, {} shimmer)",
                b.crawl_pct(),
                b.shimmer_pct(),
                b.considered,
                b.crawl,
                b.shimmer
            )
            .expect("write");
        }
        std::fs::write(out.join("report.txt"), &report).expect("write bands");
        assert_eq!(unanchored_crawl, 0, "{name}: crawl without a re-anchor");
        // Valley retains its unchanged-renderer count. The ridge ceiling is
        // re-pinned by the 2026-11-14 contract-fix scope decision. Compare
        // ratios so the guards also work if visibility changes.
        let baseline = match name {
            "valley" => Some((116_045u64, 71_938_626u64)),
            "ridge" => Some((15_748, 10_691_078)),
            _ => None,
        };
        if let Some((shimmer, considered)) = baseline {
            let near = all_bands[0];
            assert!(near.considered > 0);
            if u128::from(near.shimmer) * u128::from(considered)
                > u128::from(shimmer) * u128::from(near.considered)
            {
                failures.push(format!("{name}: near shimmer exceeds pinned baseline"));
            }
        }
        if all.crawl_pct() > crawl_limit || all.shimmer_pct() > shimmer_limit {
            failures.push(format!(
                "{name}: terrain regression: crawl {:.3}%, shimmer {:.3}%",
                all.crawl_pct(),
                all.shimmer_pct()
            ));
        }
    }
    let adapters = [
        (AdapterChoice::Software, HEADLESS_VIEW),
        (AdapterChoice::Auto, FULL_VIEW),
    ];
    for (choice, view) in adapters {
        let Ok(gpu) = Gpu::new(&choice) else {
            writeln!(report, "times {choice:?}: no adapter").expect("write");
            continue;
        };
        let name = gpu.adapter.get_info().name;
        let line = times(&gpu, &assets, &spots, view);
        writeln!(report, "times {name}, view {view} m: {line}").expect("write");
    }
    std::fs::write(out.join("report.txt"), &report).expect("write report");
    print!("{report}");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// A turn on the spot at `at` (first person, morning).
fn turn_crawl(
    gpu: &Gpu,
    assets: &oxel_asset::AssetSet,
    at: [f64; 2],
    frames: u32,
    speed: f64,
) -> Turn {
    turn_crawl_with_ssao(gpu, assets, at, frames, speed, true)
}

fn turn_crawl_with_ssao(
    gpu: &Gpu,
    assets: &oxel_asset::AssetSet,
    at: [f64; 2],
    frames: u32,
    speed: f64,
    ssao: bool,
) -> Turn {
    let mut cfg = config(false);
    if !ssao {
        cfg.look.ssao = 0.0;
    }
    let mut r = Renderer::new(gpu, cfg, assets).unwrap();
    r.set_terrain(gpu, Some(walk::terrain(island(), HEADLESS_VIEW)))
        .unwrap();
    let base = walk::snapshot(
        assets,
        island(),
        &Shot {
            name: "turn",
            hour: walk::MORNING,
            view: View::First { at, toward: at },
        },
    );
    let mut prev: Option<CrawlFrame> = None;
    let mut total = CrawlCount::default();
    let mut bands = [CrawlCount::default(); 2];
    let (mut rebases, mut crawling) = (0, 0);
    for i in 0..frames {
        let mut snap = base.clone();
        snap.camera.yaw = (-10.0 + speed * f64::from(i)).to_radians();
        snap.camera.pitch = -4f64.to_radians();
        let info = r.render(gpu, &snap, &snap, 1.0);
        let color = r.capture_prefog(gpu).expect("capture");
        let (dist, mask) = r.capture_debug(gpu).expect("capture");
        let frame = CrawlFrame {
            projection: info.projection,
            color,
            dist,
            mask,
            display: None,
        };
        if let Some(p) = &prev {
            let c = crawl(p, &frame);
            total.add(c);
            // The same frame pair with only one band's pixels considered
            // (crawl skips pixels with no distance).
            for (band, (lo, hi)) in bands.iter_mut().zip(BANDS) {
                let mut f = frame.clone();
                for d in &mut f.dist {
                    if *d < lo || *d >= hi {
                        *d = 0.0;
                    }
                }
                band.add(crawl(p, &f));
            }
            if info.rebased {
                rebases += 1;
            } else if c.crawl > 0 {
                crawling += 1;
            }
        }
        prev = Some(frame);
    }
    Turn {
        total,
        bands,
        rebases,
        crawling,
    }
}

#[test]
#[ignore = "diagnostic knockout, never acceptance"]
fn street_ssao_probe() {
    street_probe(false);
}

#[test]
#[ignore = "120-frame lavapipe regression guard: make terrain-street"]
fn street_full_probe() {
    street_probe(true);
}

fn street_probe(ssao: bool) {
    std::fs::create_dir_all(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/terrain-walk"),
    )
    .unwrap();
    let gpu = Gpu::new(&AdapterChoice::Software).unwrap();
    let assets = oxel_demo::assets::asset_set();
    let street = island().sites.iter().find(|s| s.name == "Haven").unwrap();
    let t = turn_crawl_with_ssao(
        &gpu,
        &assets,
        [street.centre.0, street.centre.1],
        120,
        0.4,
        ssao,
    );
    assert_eq!(t.crawling, 0);
    if ssao {
        assert!(t.total.considered > 0, "street guard needs visible pixels");
        assert!(
            t.total.crawl_pct() <= 3.49 && t.total.shimmer_pct() <= 1.342,
            "SPEC 8.6 street regression: {:.4}% crawl / {:.4}% shimmer",
            t.total.crawl_pct(),
            t.total.shimmer_pct()
        );
    }
    println!(
        "SSAO_{ssao} street: {:.4}/{:.4}; near {:.4}; no-rebase {}",
        t.total.crawl_pct(),
        t.total.shimmer_pct(),
        t.bands[0].shimmer_pct(),
        t.crawling
    );
}

/// Distance bands (m) the crawl is split by: near ground and far land.
const BANDS: [(f32, f32); 2] = [(0.0, 1000.0), (1000.0, f32::INFINITY)];

/// A turn's crawl: overall, per [`BANDS`] band, re-anchors, and frames
/// that crawled without one.
struct Turn {
    total: CrawlCount,
    bands: [CrawlCount; 2],
    rebases: u32,
    crawling: u32,
}

#[test]
#[ignore = "quiet host required: run by make terrain-timing"]
fn timing_report() {
    let assets = oxel_demo::assets::asset_set();
    let spots = Spots::find(island());
    for (choice, view) in [
        (AdapterChoice::Software, HEADLESS_VIEW),
        (AdapterChoice::Auto, FULL_VIEW),
    ] {
        let gpu = Gpu::new(&choice).expect("timing adapter");
        println!(
            "times {}, view {view} m: {}",
            gpu.adapter.get_info().name,
            times(&gpu, &assets, &spots, view)
        );
    }
}

/// Detailed samples for contract-cost attribution; preserves the timing path.
#[test]
#[ignore = "diagnostic only: retains shot/frame/pass samples; requires an authorized interval"]
fn timing_attribution() {
    attribution(true);
}

#[test]
#[ignore = "diagnostic only: SSAO knockout; never acceptance evidence"]
fn timing_attribution_no_ssao() {
    attribution(false);
}

fn attribution(ssao: bool) {
    let assets = oxel_demo::assets::asset_set();
    let spots = Spots::find(island());
    for (choice, view) in [
        (AdapterChoice::Software, HEADLESS_VIEW),
        (AdapterChoice::Auto, FULL_VIEW),
    ] {
        let gpu = Gpu::new(&choice).expect("timing adapter");
        let mut records = Vec::new();
        for shot in walk::shots(&spots) {
            let mut cfg = config(true);
            if !ssao {
                cfg.look.ssao = 0.0;
            }
            let mut r = Renderer::new(&gpu, cfg, &assets).expect("renderer");
            r.set_terrain(&gpu, Some(walk::terrain(island(), view)))
                .expect("terrain maps");
            let snap = walk::snapshot(&assets, island(), &shot);
            r.render(&gpu, &snap, &snap, 1.0);
            for frame in 0..20 {
                let info = r.render(&gpu, &snap, &snap, 1.0);
                let _: Image = r.capture(&gpu).expect("capture");
                let t = info.gpu.expect("timestamp queries");
                records.push((shot.name, frame, [t.shadows, t.world, t.composite]));
            }
        }
        let mut totals: Vec<_> = records
            .iter()
            .map(|(_, _, t)| (t[0] + t[1] + t[2]).as_secs_f64() * 1000.0)
            .collect();
        totals.sort_by(f64::total_cmp);
        // Emit only after sampling, so recording cannot perturb measured frames.
        println!(
            "ATTR adapter={:?} view={view} ssao={ssao} median={:.6}",
            gpu.adapter.get_info().name,
            totals[totals.len() / 2]
        );
        for (shot, frame, t) in records {
            println!(
                "SAMPLE {shot} {frame} {:.6} {:.6} {:.6}",
                t[0].as_secs_f64() * 1000.0,
                t[1].as_secs_f64() * 1000.0,
                t[2].as_secs_f64() * 1000.0
            );
        }
    }
}

/// Median and worst GPU milliseconds per frame over 20 frames of every
/// shot, after a first frame that builds the patches (its CPU time, the
/// patch builds included, is reported apart).
fn times(gpu: &Gpu, assets: &oxel_asset::AssetSet, spots: &Spots, view: f64) -> String {
    let mut all = Vec::new();
    let mut stages = [0.0; 3];
    let mut cpu = Vec::new();
    let mut first = Vec::new();
    for shot in walk::shots(spots) {
        let mut r = renderer(gpu, view, true);
        let snap = walk::snapshot(assets, island(), &shot);
        let info = r.render(gpu, &snap, &snap, 1.0);
        first.push((info.cpu.prepare + info.cpu.encode).as_secs_f64() * 1000.0);
        for _ in 0..20 {
            let info = r.render(gpu, &snap, &snap, 1.0);
            let _: Image = r.capture(gpu).expect("capture");
            let Some(t) = info.gpu else {
                return "no timestamp queries on this adapter".into();
            };
            all.push((t.shadows + t.world + t.composite).as_secs_f64() * 1000.0);
            for (sum, time) in stages.iter_mut().zip([t.shadows, t.world, t.composite]) {
                *sum += time.as_secs_f64() * 1000.0;
            }
            cpu.push((info.cpu.prepare + info.cpu.encode).as_secs_f64() * 1000.0);
        }
    }
    all.sort_by(f64::total_cmp);
    cpu.sort_by(f64::total_cmp);
    first.sort_by(f64::total_cmp);
    let samples = f64::from(u32::try_from(all.len()).expect("frame count fits u32"));
    println!(
        "stage means: shadows {:.3} ms, world {:.3} ms, composite {:.3} ms",
        stages[0] / samples,
        stages[1] / samples,
        stages[2] / samples
    );
    format!(
        "gpu median {:.2} ms, worst {:.2} ms; cpu prepare+encode median {:.2} ms; first frame (all patches built) cpu median {:.1} ms, worst {:.1} ms",
        all[all.len() / 2],
        all[all.len() - 1],
        cpu[cpu.len() / 2],
        first[first.len() / 2],
        first[first.len() - 1]
    )
}
