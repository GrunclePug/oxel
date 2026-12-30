//! The same flight every time, for pictures and times without a window.
use crate::{
    game::{Game, Input},
    picture::{Gpu, Picture},
};
use anyhow::Result;
use std::{path::Path, time::Instant};
use wgpu::{TextureFormat, TextureUsages};

const DT: f64 = 1. / 60.;

struct Tour<'a> {
    game: Game,
    picture: Picture,
    target: wgpu::Texture,
    folder: &'a Path,
}

pub fn fly(game: Game, size: [u32; 2], folder: &Path) -> Result<()> {
    std::fs::create_dir_all(folder)?;
    let gpu = Gpu::new(&wgpu::Instance::default(), None)?;
    println!("{}, {} x {}", gpu.adapter.get_info().name, size[0], size[1]);
    let target = target(&gpu, size);
    let picture = Picture::new(gpu, TextureFormat::Rgba8Unorm);
    let mut t = Tour {
        game,
        picture,
        target,
        folder,
    };
    let still = Input::default();
    let ahead = Input {
        go: [0., 1., 0.],
        ..still
    };
    let drill = Input {
        drill: true,
        ..ahead
    };

    t.go("start", 60, still)?;
    t.calm()?;
    t.game.marks = true;
    t.go("chunks", 10, still)?;
    t.game.marks = false;
    t.game.pitch = -0.6;
    t.go("drill down", 420, drill)?;
    t.game.pitch = 0.05;
    t.game.yaw += 1.2;
    t.game.radius = 3.;
    t.go("cave", 300, drill)?;
    t.game.yaw += std::f64::consts::PI;
    t.go("look back", 30, still)?;
    t.game.marks = true;
    t.go("look back chunks", 10, still)?;
    t.game.ghost = true;
    t.game.speed = 60.;
    t.go(
        "inside the rock",
        40,
        Input {
            go: [1., 0., 0.],
            ..still
        },
    )?;
    t.game.marks = false;
    t.game.jump([0, 0, 4]);
    t.game.at = [0., 0., 0.];
    t.game.yaw = 0.6;
    t.game.pitch = -1.;
    t.go("hole from above", 60, still)?;
    for (name, speed) in [
        ("300 m per s", 300.),
        ("3 km per s", 3000.),
        ("30 km per s", 30000.),
    ] {
        t.game.jump([0, 0, 5]);
        t.game.pitch = 0.;
        t.go("settle", 60, still)?;
        t.game.speed = speed;
        t.go(name, 180, ahead)?;
    }
    t.game.jump([1 << 110, 0, 0]);
    t.game.at = [2., 2., 3.];
    t.game.pitch = -0.25;
    t.go("far away", 60, still)?;
    t.game.pitch = -0.6;
    t.game.speed = 10.;
    t.go("drill far away", 180, drill)?;
    t.game.jump([0, 0, 500]);
    t.game.pitch = -0.35;
    t.go("from 2 km up", 60, still)?;
    t.game.close()
}

pub fn target(gpu: &Gpu, size: [u32; 2]) -> wgpu::Texture {
    gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("picture"),
        size: wgpu::Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: TextureFormat::Rgba8Unorm,
        usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
        view_formats: &[],
    })
}

impl Tour<'_> {
    fn shot(&mut self) -> Result<Vec<u8>> {
        let picture = &mut self.picture;
        self.game.stream(|level, part| picture.upload(level, part));
        self.picture.draw(&self.game, &self.target);
        let shot = self.picture.gpu.screenshot(&self.target)?;
        Ok(image::DynamicImage::from(shot).into_luma8().into_raw())
    }

    /// Holes out to 500 m, seen from above. Crawl so slowly that hardly
    /// anything moves by a pixel, then stand on both sides of the line where
    /// the nearest box moves on. What changes strongly is flicker.
    fn calm(&mut self) -> Result<()> {
        self.game.help = false;
        self.game.cube = [3, 2, 8];
        self.game.pitch = -0.2;
        let mut seed = 5_u32;
        let mut next = |wide: f64| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            f64::from(seed >> 8) / f64::from(1 << 24) * wide
        };
        for _ in 0..2500 {
            let at = [next(1000.) - 500., next(1000.) - 500., -33. + next(1.)];
            self.game.dig(at, 1.5 + next(3.));
        }
        let settle = |t: &mut Self, at: f64| -> Result<Vec<u8>> {
            t.game.at = [at, 1., 1.];
            loop {
                t.shot()?;
                if t.game.levels.settled() {
                    break;
                }
            }
            for _ in 0..40 {
                t.shot()?;
            }
            t.shot()
        };
        let report = |name: &str, a: &[u8], b: &[u8]| {
            let over = |n: u8| {
                let count = a
                    .iter()
                    .zip(b)
                    .filter(|(a, b)| a.abs_diff(**b) >= n)
                    .count();
                100. * count as f64 / a.len() as f64
            };
            println!(
                "flicker, {name}: {:.3} % of pixels by 8 of 255, {:.4} % by 24",
                over(8),
                over(24)
            );
        };
        let left = settle(self, 3.9995)?;
        let file = self.folder.join("calm.png");
        self.picture.gpu.screenshot(&self.target)?.save(file)?;
        for _ in 0..7 {
            self.shot()?;
        }
        let again = self.shot()?;
        report("standing still", &left, &again);
        self.game.cube[0] = 4;
        let right = settle(self, 0.0005)?;
        report("box moves on", &left, &right);
        // Two millimetres a picture.
        let mut worst = (vec![], vec![], 0);
        let mut before = settle(self, 1.)?;
        for n in 1..=25 {
            self.game.at[0] = 1. + 0.002 * f64::from(n);
            let now = self.shot()?;
            let sum = now
                .iter()
                .zip(&before)
                .map(|(a, b)| u64::from(a.abs_diff(*b)))
                .sum();
            if sum > worst.2 {
                worst = (before, now.clone(), sum);
            }
            before = now;
        }
        report("crawling, worst picture", &worst.0, &worst.1);
        self.game.help = true;
        self.game.cube = [0; 3];
        (self.game.at, self.game.yaw, self.game.pitch) = crate::game::START;
        Ok(())
    }

    /// Fly at 60 pictures a second. Report what the game itself took, what
    /// the card took, and how coarse the finest box around the eye was.
    #[expect(clippy::disallowed_methods, reason = "measures its own pictures")]
    fn go(&mut self, name: &str, pictures: u32, input: Input) -> Result<()> {
        let (mut own, mut card, mut coarse) = (vec![], vec![], vec![]);
        let mut worst = [0.; 4];
        for _ in 0..pictures {
            let start = Instant::now();
            self.game.step(input, DT);
            let stepped = start.elapsed().as_secs_f64() * 1e3;
            let picture = &mut self.picture;
            self.game.stream(|level, part| picture.upload(level, part));
            let streamed = start.elapsed().as_secs_f64() * 1e3;
            coarse.push(
                self.game
                    .levels
                    .around(self.game.cube)
                    .next()
                    .map_or(99, |(l, _)| l),
            );
            self.picture.draw(&self.game, &self.target);
            let all = start.elapsed().as_secs_f64() * 1e3;
            if all > worst[0] {
                worst = [all, stepped, streamed - stepped, all - streamed];
            }
            own.push(all);
            let sent = Instant::now();
            self.picture.gpu.wait()?;
            card.push(sent.elapsed().as_secs_f64() * 1e3);
            std::thread::sleep(
                std::time::Duration::from_secs_f64(DT).saturating_sub(start.elapsed()),
            );
        }
        let of = |v: &mut Vec<f64>| {
            v.sort_by(f64::total_cmp);
            format!("{:5.2} usual {:6.2} worst", v[v.len() / 2], v[v.len() - 1])
        };
        let [_, step, upload, draw] = worst;
        println!("{name:18} worst: step {step:.2}, boxes {upload:.2}, draw {draw:.2} ms");
        coarse.sort_unstable();
        let sum = |f: fn(&crate::levels::Stats) -> usize| {
            self.game.levels.stats().map(|s| f(&s)).sum::<usize>()
        };
        println!(
            "{name:18} own ms {} | card ms {} | finest box {} usual {} worst | {:5} chunks {:6.1} MB | builds {}",
            of(&mut own),
            of(&mut card),
            coarse[coarse.len() / 2],
            coarse[coarse.len() - 1],
            sum(|s| s.cubes),
            sum(|s| s.bytes) as f64 / 1e6,
            self.game
                .levels
                .stats()
                .map(|s| format!("{:.1}", s.build_ms))
                .collect::<Vec<_>>()
                .join(" "),
        );
        if name != "settle" {
            let file = self.folder.join(format!("{}.png", name.replace(' ', "-")));
            self.picture.gpu.screenshot(&self.target)?.save(file)?;
        }
        Ok(())
    }
}
