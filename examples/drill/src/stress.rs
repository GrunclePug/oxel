//! A place full of holes, to see what one more costs.
use crate::{
    game::{Game, Input},
    levels::Stats,
    picture::{Gpu, Picture},
    tour,
};
use anyhow::Result;
use std::{
    path::Path,
    time::{Duration, Instant},
};

const DT: f64 = 1. / 60.;

fn row(name: &str, mut v: Vec<f64>) {
    v.sort_by(f64::total_cmp);
    let at = |p: f64| v[((v.len() - 1) as f64 * p) as usize];
    println!(
        "{name:34} usual {:8.2}  p95 {:8.2}  worst {:8.2}",
        at(0.5),
        at(0.95),
        at(1.)
    );
}

fn ms(since: Instant) -> f64 {
    since.elapsed().as_secs_f64() * 1e3
}

struct Rig {
    game: Game,
    picture: Picture,
    target: wgpu::Texture,
}
impl Rig {
    /// One picture. Returns what the game and the card took.
    #[expect(clippy::disallowed_methods, reason = "measures its own pictures")]
    fn picture(&mut self, input: Input) -> Result<[f64; 2]> {
        let start = Instant::now();
        self.game.step(input, DT);
        let picture = &mut self.picture;
        self.game.stream(|level, part| picture.upload(level, part));
        self.picture.draw(&self.game, &self.target);
        let own = ms(start);
        let sent = Instant::now();
        self.picture.gpu.wait()?;
        let card = ms(sent);
        std::thread::sleep(Duration::from_secs_f64(DT).saturating_sub(start.elapsed()));
        Ok([own, card])
    }
    fn settle(&mut self) -> Result<u32> {
        for n in 1.. {
            self.picture(Input::default())?;
            if self.game.levels.settled() {
                return Ok(n);
            }
        }
        unreachable!()
    }
    fn sum(&self, f: fn(&Stats) -> usize) -> usize {
        self.game.levels.stats().map(|s| f(&s)).sum()
    }
}

#[expect(clippy::disallowed_methods, reason = "measures itself")]
pub fn run(file: Option<&Path>, holes: u32) -> Result<()> {
    let mut game = Game::new(file)?;
    // The same scattered places every time, 80 m wide and 60 m deep.
    let mut seed = 7_u32;
    let mut next = |wide: f64| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        f64::from(seed >> 8) / f64::from(1 << 24) * wide
    };
    let start = Instant::now();
    for _ in 0..holes {
        let at = [next(80.) - 40., next(80.) - 40., -next(60.)];
        game.dig(at, 1.5);
    }
    println!(
        "{holes} holes, {} drilled chunks, dug in {:.0} ms",
        game.edits.len(),
        ms(start)
    );

    let gpu = Gpu::new(&wgpu::Instance::default(), None)?;
    let target = tour::target(&gpu, [1920, 1080]);
    let picture = Picture::new(gpu, target.format());
    let mut rig = Rig {
        game,
        picture,
        target,
    };
    rig.game.at = [2., 2., 2.];
    rig.game.cube = [0, 0, -6];
    rig.game.ghost = true;
    let first = Instant::now();
    rig.settle()?;
    println!("all boxes ready after {:.0} ms", ms(first));
    println!(
        "{} chunks, {:.1} MB",
        rig.sum(|s| s.cubes),
        rig.sum(|s| s.bytes) as f64 / 1e6
    );

    let (mut own, mut card, mut builds, mut late) = (vec![], vec![], vec![], vec![]);
    let (mut waited, mut sent) = (0., vec![]);
    let holding = Input {
        drill: true,
        go: [0., 0.4, 0.],
        ..Input::default()
    };
    for n in 0..300 {
        rig.game.turn(0.03, if n % 40 < 20 { 0.02 } else { -0.02 });
        let [a, b] = rig.picture(holding)?;
        own.push(a);
        card.push(b);
        builds.push(rig.game.levels.stats().next().map_or(0., |s| s.build_ms));
        sent.push(rig.game.levels.stats().map(|s| s.sent).sum::<usize>() as f64 / 1e6);
        if !rig.game.levels.shown() {
            waited += 1.;
        } else if waited > 0. {
            late.push(waited);
            waited = 0.;
        }
    }
    row("drilling: game, ms", own);
    row("drilling: card, ms", card);
    row("drilling: nearest box, ms", builds);
    row("drilling: sent, all boxes, MB", sent);
    if late.is_empty() {
        println!("the nearest box never caught up");
    } else {
        row("drilling: pictures until shown", late);
    }

    let mut back = vec![];
    for _ in 0..5 {
        rig.game.jump([200, 0, -6]);
        rig.settle()?;
        rig.game.jump([0, 0, -6]);
        let start = Instant::now();
        rig.settle()?;
        back.push(ms(start));
    }
    row("coming back: all boxes, ms", back);
    let mut own = vec![];
    rig.game.speed = 60.;
    for n in 0..240 {
        let way = if n % 120 < 60 { 1. } else { -1. };
        own.push(
            rig.picture(Input {
                go: [way, 0., 0.],
                ..Input::default()
            })?[0],
        );
    }
    row("flying through: game, ms", own);

    let edits = rig.game.edits.clone();
    let start = Instant::now();
    rig.game.close()?;
    println!("closing took {:.0} ms", ms(start));
    if let Some(file) = file {
        let start = Instant::now();
        let again = Game::new(Some(file))?;
        println!(
            "opening again took {:.0} ms, {:.1} MB",
            ms(start),
            std::fs::metadata(file)?.len() as f64 / 1e6
        );
        anyhow::ensure!(again.edits == edits, "a hole is lost");
    }
    Ok(())
}
