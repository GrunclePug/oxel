//! Drive a short route with a turn and write the fine prints as grey-scale
//! images: heights (mid-grey is the smooth surface) and marks.
//! `cargo run --release -p oxel-ground --example imprint_map [out_dir] [scenario]`
use oxel_ground::divide::{Scenario, open};
use oxel_ground::{Controls, IMPRINT_TEXELS, Texel, TyreKind};

const EDGE: usize = 16 * IMPRINT_TEXELS;

fn main() -> std::io::Result<()> {
    let mut args = std::env::args().skip(1);
    let out = std::path::PathBuf::from(args.next().unwrap_or_else(|| ".".into()));
    let scenario = match args.next().as_deref() {
        Some("mud") => Scenario::MudBog,
        Some("sand") => Scenario::SandcastleCoast,
        Some("quarry") => Scenario::QuarryDig,
        _ => Scenario::ProvingGround,
    };
    let mut d = open(scenario, 42);
    let drive = |throttle, steer| Controls {
        throttle,
        steer,
        tyre: TyreKind::OffRoad,
        ..Default::default()
    };
    // Settle, roll straight, turn, straighten out and stop. Ground under a
    // rolling tyre is printed when the tyre leaves it, or once it stands.
    let stop = Controls {
        brake: true,
        ..drive(0., 0.)
    };
    let route = [
        (60, drive(0., 0.)),
        (150, drive(0.35, 0.)),
        (150, drive(0.3, 0.7)),
        (90, drive(0.3, 0.)),
        (60, stop),
    ];
    let start = std::time::Instant::now();
    let mut steps = 0;
    for (n, c) in route {
        for _ in 0..n {
            d.step(1. / 60., c);
            steps += 1;
        }
    }
    let elapsed = start.elapsed();
    let imprints = d.imprints();
    let mut keys: Vec<[i128; 2]> = imprints
        .changed_since(0)
        .filter(|k| imprints.stamp(*k).is_some())
        .collect();
    keys.sort();
    let (x0, x1) = (
        keys.iter()
            .map(|k| k[0])
            .min()
            .expect("the drive left prints"),
        keys.iter()
            .map(|k| k[0])
            .max()
            .expect("the drive left prints"),
    );
    let (z0, z1) = (
        keys.iter()
            .map(|k| k[1])
            .min()
            .expect("the drive left prints"),
        keys.iter()
            .map(|k| k[1])
            .max()
            .expect("the drive left prints"),
    );
    let w = (x1 - x0 + 1) as usize * EDGE;
    let h = (z1 - z0 + 1) as usize * EDGE;
    let mut height = vec![128u8; w * h];
    let mut mark = vec![0u8; w * h];
    let mut tile = vec![Texel::default(); EDGE * EDGE];
    for k in &keys {
        imprints.read(*k, &mut tile);
        let ox = (k[0] - x0) as usize * EDGE;
        let oz = (k[1] - z0) as usize * EDGE;
        for (i, t) in tile.iter().enumerate() {
            let p = (oz + i / EDGE) * w + ox + i % EDGE;
            height[p] = (128. + 8000. * t.height()).clamp(0., 255.) as u8;
            mark[p] = (255. * t.mark()) as u8;
        }
    }
    // Crop to the marked texels.
    let marked = |p: usize| mark[p] != 0 || height[p] != 128;
    let rows: Vec<usize> = (0..h)
        .filter(|&r| (0..w).any(|c| marked(r * w + c)))
        .collect();
    let cols: Vec<usize> = (0..w)
        .filter(|&c| rows.iter().any(|&r| marked(r * w + c)))
        .collect();
    let (r0, r1) = (rows[0], *rows.last().expect("some texel is marked"));
    let (c0, c1) = (cols[0], *cols.last().expect("some texel is marked"));
    let write = |name: &str, data: &[u8]| -> std::io::Result<std::path::PathBuf> {
        let (cw, ch) = (c1 - c0 + 1, r1 - r0 + 1);
        let mut bytes = format!("P5\n{cw} {ch}\n255\n").into_bytes();
        for r in r0..=r1 {
            bytes.extend_from_slice(&data[r * w + c0..=r * w + c1]);
        }
        let path = out.join(name);
        std::fs::write(&path, bytes)?;
        Ok(path)
    };
    let a = write("imprint_height.pgm", &height)?;
    let b = write("imprint_mark.pgm", &mark)?;
    println!(
        "{} steps in {:.2?} ({:.3} ms/step), {} tiles, revision {}",
        steps,
        elapsed,
        elapsed.as_secs_f64() * 1e3 / steps as f64,
        imprints.len(),
        imprints.revision()
    );
    println!("{}\n{}", a.display(), b.display());
    Ok(())
}
