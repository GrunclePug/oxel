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
