//! Time first-hit only after a demand walk has brought the visible pages in.
use super::bounds;
use oxel_chunks::{horizon::Horizon, orbit::Orbit, surface::Pages};
use oxel_chunks_render::{Run, SurfaceBuffer};
use oxel_divide::{Divide, Scenario};
use oxel_ground::{CELL, Geology};
use oxel_planet::{
    globe::index,
    sphere::{Id, RADIUS},
    store::Globe,
};
use std::{collections::BTreeSet, io};

fn sag(r: f64) -> f64 {
    -r * r / (RADIUS + (RADIUS * RADIUS - r * r).sqrt())
}
fn site(ij: [i128; 2]) -> [f64; 2] {
    ij.map(|i| (i as f64 + 0.5) * CELL)
}

pub(super) fn surface(ij: [i128; 2], map: Option<&Divide>) -> (f32, bool) {
    let [x, y] = site(ij);
    let c = match map {
        Some(map) => map.column(ij),
        None => super::super::lake::column([x, y]),
    };
    let water = c.water_level.unwrap_or(c.height);
    (
        (c.height.max(water) + sag(x.hypot(y))) as f32,
        water > c.height,
    )
}

pub(super) fn limits(first: [i128; 2], end: [i128; 2], divide: bool) -> [f32; 2] {
    let lo = site(first);
    let hi = site(end.map(|v| v - 1));
    let [a, b] = if divide {
        bounds::divide(lo, hi)
    } else {
        bounds::lake(lo, hi)
    };
    let [x, y] = [0, 1].map(|i| lo[i].abs().max(hi[i].abs()));
    let [p, q] = [0, 1].map(|i| 0f64.clamp(lo[i], hi[i]));
    // Round outwards through f32 conversion and the low material bit.
    [
        ((a + sag(x.hypot(y))) as f32).next_down().next_down(),
        ((b + sag(p.hypot(q))) as f32).next_up().next_up(),
    ]
}

pub(super) fn camera(i: usize, w: usize, h: usize, eye: [f32; 3]) -> [f32; 8] {
    let [u, v] = uv(i, w, h);
    [
        eye[0],
        eye[1],
        eye[2],
        1.6 / w as f32,
        u,
        1.,
        -0.1 - v,
        400_000.,
    ]
}

fn uv(i: usize, w: usize, h: usize) -> [f32; 2] {
    [
        (i % w) as f32 + 0.5 - w as f32 * 0.5,
        (i / w) as f32 + 0.5 - h as f32 * 0.5,
    ]
    .map(|v| v * (1.6 / w as f32))
}

// Distance in the first-hit buffer, with separate ramps for land and water.
fn picture(label: &str, w: usize, hits: &[[u32; 8]]) {
    let Some(dir) = std::env::var_os("OXEL_RAY_OUT") else {
        return;
    };
    let dir = std::path::Path::new(&dir);
    std::fs::create_dir_all(dir).expect("picture directory");
    let [near, far]: [f32; 2] = match label {
        "Orbit" => [400_000., 2_400_000.],
        "Aircraft" => [5_000., 210_000.],
        _ => [2., 1_000.],
    };
    let img = image::RgbImage::from_fn(w as u32, (hits.len() / w) as u32, |x, y| {
        let p = hits[x as usize + y as usize * w];
        if p[0] == 0 {
            return image::Rgb([223, 235, 245]);
        }
        let t = ((f32::from_bits(p[4]) / near).ln() / (far / near).ln()).clamp(0., 1.);
        let base = if p[3] == 255 {
            [5., 55., 123.]
        } else {
            [61., 42., 19.]
        };
        image::Rgb([0, 1, 2].map(|i| (base[i] + t * ([160., 196., 211.][i] - base[i])) as u8))
    });
    img.save(dir.join(format!("{label}.png")))
        .expect("save first hits");
}

fn stats(
    label: &str,
    w: usize,
    rays: &[[f32; 8]],
    run: Run,
    mut cpu: impl FnMut([f32; 8]) -> [u32; 8],
) {
    let mut times = run.samples_ms;
    times.sort_by(f64::total_cmp);
    let hits = run.results.iter().filter(|r| r[0] > 0).count();
    assert!(
        hits > 0 && hits < rays.len(),
        "{label} should meet land and sky"
    );
    let mut steps = vec![];
    let mut samples = 0u64;
    let mut nodes = 0u64;
    let mut strides = BTreeSet::new();
    let mut faces = BTreeSet::new();
    let mut mismatches = 0;
    let mut tiles = vec![(0u64, 0u64); w.div_ceil(16) * (rays.len() / w).div_ceil(16)];
    for (i, out) in run.results.iter().enumerate() {
        let n = out[7] >> 16;
        let k = out[7] & 65535;
        nodes += u64::from(n);
        samples += u64::from(k);
        steps.push(n + k);
        let tile = &mut tiles[(i / w / 16) * w.div_ceil(16) + i % w / 16];
        tile.0 += u64::from(n + k);
        tile.1 += 1;
        if out[0] != 0 {
            strides.insert(out[5]);
            if label == "Orbit" {
                faces.insert(out[0] - 1);
            }
        }
        if i % 997 == 0 {
            let check = cpu(rays[i]);
            if out[..4] != check[..4] || out[5..7] != check[5..7] {
                if mismatches < 4 {
                    println!("{label} pixel {i} GPU {out:?} CPU {check:?}");
                }
                mismatches += 1;
            }
        }
    }
    assert_eq!(mismatches, 0, "{label} sampled parity");
    assert!(
        run.results.iter().all(|out| out[6] == 0),
        "missing visible page"
    );
    if label == "Orbit" {
        assert!(faces.len() >= 2);
    }
    if !label.ends_with("-analytical") {
        picture(label, w, &run.results);
    }
    let count = rays.len() as f64;
    steps.sort_unstable();
    let mut means = tiles
        .iter()
        .map(|(sum, n)| *sum as f64 / *n as f64)
        .collect::<Vec<_>>();
    means.sort_by(f64::total_cmp);
    println!(
        "{} {label} {w}x{} {hits}/{} hits levels {strides:?} faces {faces:?}, per ray {:.3} nodes {:.3} samples, steps median {} max {} tile16 mean median {:.2} max {:.2}",
        run.adapter,
        rays.len() / w,
        rays.len(),
        nodes as f64 / count,
        samples as f64 / count,
        steps[steps.len() / 2],
        steps[steps.len() - 1],
        means[means.len() / 2],
        means[means.len() - 1],
    );
    if !times.is_empty() {
        println!(
            "{label} {} passes min {:.3} median {:.3} p95 {:.3} ms",
            times.len(),
            times[0],
            times[times.len() / 2],
            times[(times.len() * 95).div_ceil(100) - 1]
        );
    }
}

#[test]
#[ignore = "explicit world first-hit probe"]
fn first_hit() -> io::Result<()> {
    let small = std::env::var_os("OXEL_RAY_SMALL").is_some();
    let (w, h, repeat) = if small {
        (160usize, 90usize, 3)
    } else {
        (2560, 1440, 40)
    };
    let repeat = if std::env::var_os("OXEL_RAY_ONCE").is_some() {
        0
    } else {
        repeat
    };
    let cone = 1.6 / w as f32;
    let map = Divide::new(Scenario::ProvingGround, 42);
    for name in ["Lake", "Divide", "Aircraft"] {
        let divide = name == "Divide";
        let terrain = |ij| surface(ij, divide.then_some(&map));
        let z = if name == "Aircraft" {
            3000.
        } else {
            terrain([0, -50]).0 + 1.65
        };
        let eye = [(CELL / 2.) as f32, (-49.5 * CELL) as f32, z];
        let rays = (0..w * h).map(|i| camera(i, w, h, eye)).collect::<Vec<_>>();
        let mut view = Horizon::new(
            [0; 2],
            CELL as f32,
            22,
            eye,
            cone,
            |first, end| limits(first, end, divide),
            |lo, hi| {
                let depth = hi[1] - eye[1];
                depth > 0.
                    && lo[1] - eye[1] < 400_000.
                    && lo[0] - eye[0] < 0.8 * depth
                    && hi[0] - eye[0] > -0.8 * depth
            },
        );
        let ids = view.tiles().len();
        let slots = ids.min(match name {
            "Lake" => 48_000,
            "Divide" => 12_000,
            _ => 110_000,
        });
        println!(
            "{name} {ids} tiles {} nodes, eye {eye:?}",
            view.nodes().len()
        );
        let mut pages = Pages::with_limit(slots, ids);
        let mut loaded = 0;
        let mut loose = 0u64;
        let mut answers = Vec::with_capacity(w * h);
        for (index, &ray) in rays.iter().enumerate() {
            if !small && index % (w * 120) == 0 {
                println!("{name} row {} loaded {loaded}", index / w);
            }
            loop {
                let out = view.walk(&pages, ray);
                if out[6] == 0 {
                    loose += u64::from((out[7] & 65535) + (out[7] >> 16));
                    answers.push(out);
                    break;
                }
                let id = out[6] - 1;
                let page = view.tiles()[id as usize].generate(terrain);
                pages
                    .install(id, &page)
                    .expect("visible pages exceed fixed arena");
                loaded += 1;
            }
        }
        let mut gpu = SurfaceBuffer::for_view(&view, slots)?;
        assert_eq!(gpu.upload(&mut pages), loaded * 1028);
        assert_eq!(gpu.upload(&mut pages), 0);
        stats(
            &format!("{name}-analytical"),
            w,
            &rays,
            gpu.first_hit(&rays, repeat)?,
            |r| view.walk(&pages, r),
        );
        let (count, slack) = gpu.tighten(&mut view, &pages);
        assert_eq!(count, loaded);
        let mut exact = 0u64;
        for (&r, out) in rays.iter().zip(answers) {
            let hit = view.walk(&pages, r);
            assert_eq!(hit[..7], out[..7], "{name} bounds changed a hit {r:?}");
            exact += u64::from((hit[7] & 65535) + (hit[7] >> 16));
        }
        let bytes = size_of_val(view.nodes()) + size_of_val(pages.words());
        println!(
            "{name} {loaded}/{slots} slots, {bytes} GPU scene B + {} ray/result B, mean excess {:.3} m, analytical {:.3} vs tight {:.3} steps/ray",
            w * h * 64,
            slack,
            loose as f64 / (w * h) as f64,
            exact as f64 / (w * h) as f64
        );
        stats(name, w, &rays, gpu.first_hit(&rays, repeat)?, |r| {
            view.walk(&pages, r)
        });
    }
    let globe = Globe::new(42, 8);
    let world = Orbit::new(RADIUS as f32, globe.level, |face, i, j| {
        let height = globe.mean(index(Id {
            face,
            level: globe.level,
            i: i as i32,
            j: j as i32,
        }));
        height.max(0.).to_bits() & !1 | u32::from(height < 0.)
    });
    // Look along the shared edge of +X and +Y, then down 20 degrees.
    let k = std::f32::consts::FRAC_1_SQRT_2;
    let eye = (RADIUS as f32 + 400_000.) * k;
    let rays = (0..w * h)
        .map(|i| {
            let [u, v] = uv(i, w, h);
            let down = 0.34202015 + v * 0.9396926;
            [
                eye,
                eye,
                0.,
                cone,
                (-down - u) * k,
                (-down + u) * k,
                0.9396926 - v * 0.34202015,
                5_000_000.,
            ]
        })
        .collect::<Vec<_>>();
    println!(
        "Orbit {} GPU scene B + {} ray/result B",
        size_of_val(world.nodes()) + size_of_val(world.words()),
        w * h * 64
    );
    stats(
        "Orbit",
        w,
        &rays,
        oxel_chunks_render::orbit(&world, &rays, repeat)?,
        |r| world.walk(r),
    );
    Ok(())
}
