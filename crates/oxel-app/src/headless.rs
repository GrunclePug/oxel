//! `headless`: play a script offscreen and write screenshots and dumps.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;
use std::time::Instant;

use anyhow::Context;
#[cfg(feature = "audio")]
use oxel_audio::MemoryOutput;
use oxel_core::{
    EntityKey, Game, InputFrame, InputScript, InstanceFlags, PointLight, SimRunner, Snapshot, save,
};
use oxel_render::{
    CrawlCount, CrawlFrame, DisplayConfig, FrameInfo, Gpu, RenderConfig, RenderState, Renderer,
    UiDrawList, crawl,
};

use crate::Client;
use crate::cli::HeadlessArgs;
use crate::profile::Profile;
#[cfg(feature = "audio")]
use crate::sound::Sounder;
use crate::terrain::TerrainEnv;
use crate::ui::{UiContext, UiState};

pub(crate) fn run<G: Game>(args: &HeadlessArgs, client: &Client<G::Action>) -> anyhow::Result<()> {
    let text = std::fs::read_to_string(&args.script)
        .with_context(|| format!("read {}", args.script.display()))?;
    let script = InputScript::<G::Action>::parse(&text)
        .with_context(|| format!("parse {}", args.script.display()))?;
    crate::check_scene(script.scene.as_deref(), client.scene.as_deref())?;
    let frames = script
        .compile()
        .with_context(|| format!("compile {}", args.script.display()))?;
    let ticks = args.ticks.unwrap_or(script.ticks);
    let seed = args.seed.unwrap_or(script.seed);
    args.check_schedule(ticks).map_err(anyhow::Error::msg)?;

    let gpu = Gpu::new_tier(&args.adapter, args.tier).context("open GPU")?;
    let mut config = RenderConfig {
        width: args.res.width,
        height: args.res.height,
        profile: args.profile,
        profile_world: args.profile,
        look: client.look,
        water_debug: args.water_debug,
        display: args.display.map(|d| DisplayConfig {
            width: d.width,
            height: d.height,
            sharp: false,
        }),
        ..RenderConfig::default()
    };
    config.stabilizer.enabled = args.stabilize;
    let mut renderer =
        Renderer::new(&gpu, config, &(client.assets)()).context("create renderer")?;
    // The game's terrain, before the simulation starts: it may share the
    // world the hook builds. Headless waits for it.
    if let Some(hook) = client.terrain {
        let terrain = hook(&TerrainEnv::for_game(client.name)).context("build the terrain")?;
        renderer
            .set_terrain(&gpu, Some(terrain))
            .context("draw the terrain")?;
    }

    let (mut runner, start) = if let Some(path) = &args.load {
        let text = save::read_file(path).context("load game")?;
        let (runner, section) = SimRunner::<G>::load_with_render(&text)
            .with_context(|| format!("load {}", path.display()))
            .context("load game")?;
        let start = runner.sim.tick.0;
        if start > ticks {
            anyhow::bail!("--load: save at tick {start} is past the run's {ticks} ticks");
        }
        // The renderer resumes where the saving run's left off.
        if let Some(section) = section {
            match RenderState::from_ron(&section)
                .with_context(|| format!("read the render section of {}", path.display()))?
            {
                Some(state) => renderer.resume(&state),
                None => log::warn!(
                    "{}: the render section is of another version; drawing starts afresh",
                    path.display()
                ),
            }
        }
        (runner, start)
    } else {
        (
            SimRunner::<G>::new_in_scene(seed, client.scene.as_deref()).context("start game")?,
            0,
        )
    };
    let saves = args.saves().map_err(anyhow::Error::msg)?;

    std::fs::create_dir_all(&args.out).with_context(|| format!("create {}", args.out.display()))?;
    let mut info = String::new();
    let _ = writeln!(info, "game: {} {}", client.name, client.version);
    let _ = writeln!(info, "script: {}", args.script.display());
    if let Some(load) = &args.load {
        let _ = writeln!(info, "load: {}", load.display());
    } else {
        let _ = writeln!(info, "seed: {seed}");
    }
    let _ = writeln!(info, "ticks: {ticks}");
    let _ = writeln!(info, "resolution: {}", args.res);
    let _ = writeln!(info, "adapter: {}", gpu.describe());
    let _ = writeln!(
        info,
        "stabilize: {}",
        if args.stabilize { "on" } else { "off" }
    );
    let _ = writeln!(info, "subframes: {}", args.subframes);
    write(&args.out.join("run.txt"), &info)?;

    let mut profile = Profile::default();
    if let Some(d) = args.display {
        profile.offscreen_display(d.to_string());
    }
    #[cfg(feature = "audio")]
    let mut sounder = if args.audio {
        let bank = (client.sounds)().context("build the sound bank")?;
        Some(Sounder::new(bank, MemoryOutput::default()))
    } else {
        None
    };
    let mut crawler = args.crawl.then(Crawler::default);
    let idle = InputFrame::default();
    // One UI context for the run, so state the game keeps in it lasts.
    let mut ui_ctx = UiContext::new();
    ui_ctx.set_theme(client.ui_theme);
    for t in start..=ticks {
        let mut ticked = std::time::Duration::ZERO;
        if t > start {
            let i = usize::try_from(t - 1).context("tick index")?;
            let frame = frames.get(i).unwrap_or(&idle);
            let start = now();
            runner
                .step(frame)
                .with_context(|| format!("tick {}", t - 1))?;
            ticked = now() - start;
            profile.tick(ticked);
            // One tick of frames per tick stepped, read from the snapshot.
            #[cfg(feature = "audio")]
            if let Some(s) = &mut sounder {
                s.tick(runner.curr());
            }
        }
        // Every tick is rendered, so render-side state evolves as it would in
        // play. The start tick has nothing to interpolate from, so it renders once.
        let k = if t == start { 1 } else { args.subframes };
        for j in 1..=k {
            let alpha = f64::from(j) / f64::from(k);
            let start = now();
            if let Some(d) = args.display {
                let screen_size = (d.width, d.height);
                let scale = UiContext::recommend_scale(screen_size.1);
                ui_ctx.begin_frame(screen_size, scale);
                let font = renderer.ui_font();
                let icons = renderer.ui_icons();
                let mut ui_list = UiDrawList::with_white_uv(font.white_uv());
                // No real frames to time: report the tick rate, marked as fixed.
                let ui_state = UiState {
                    snapshot: runner.curr(),
                    world: &runner.sim.world,
                    font,
                    icons,
                    fps: 60.0,
                    frame_time_ms: 1000.0 / 60.0,
                    measured: false,
                    screen_size,
                };
                if let Some(ui_fn) = client.ui {
                    ui_fn(&ui_state, &mut ui_ctx, &mut ui_list);
                }
                ui_ctx.end_frame();
                renderer.set_ui(Some(ui_list));
            }
            let before_render = now();
            let info = match &mut crawler {
                Some(c) => {
                    let (prev, curr) = (c.steady(runner.prev()), c.steady(runner.curr()));
                    let info = renderer.render(&gpu, &prev, &curr, alpha);
                    // Without the stabilizer every frame "re-anchors"; count none.
                    c.measure(&gpu, &renderer, &info, args.stabilize)?;
                    info
                }
                None => renderer.render(&gpu, runner.prev(), runner.curr(), alpha),
            };
            profile.frame(&info);
            if args.profile {
                profile.headless_costs(&info, before_render - start + ticked);
            }
            // The tick's time counts toward the first frame after it, as in play.
            profile.cpu_frame(now() - start + std::mem::take(&mut ticked));
        }
        if args.shot_at(t) {
            let path = args.out.join(format!("shot-{t:06}.png"));
            let image = renderer.capture(&gpu).context("capture")?;
            image
                .write_png(&path)
                .with_context(|| format!("write {}", path.display()))?;
            if let Some(display) = renderer.capture_display(&gpu).context("capture display")? {
                let path = args.out.join(format!("display-{t:06}.png"));
                display
                    .write_png(&path)
                    .with_context(|| format!("write {}", path.display()))?;
            }
        }
        if args.dump_at(t) {
            let dump = runner.dump().with_context(|| format!("dump at tick {t}"))?;
            write(&args.out.join(format!("state-{t:06}.ron")), &dump)?;
        }
        for (save_tick, path) in &saves {
            if *save_tick == t {
                // The simulation, then the render state this tick's frame
                // left, so a load draws the frames this run does.
                let result = (|| -> anyhow::Result<()> {
                    let render = renderer.state().to_ron()?;
                    let text = runner.save_with(Some(&render), None)?;
                    save::write_atomic(path, &text)?;
                    Ok(())
                })();
                result.with_context(|| format!("save tick {t} to {}", path.display()))?;
            }
        }
    }
    if let Some(c) = &crawler {
        write(&args.out.join("crawl.txt"), &c.report(&gpu.describe()))?;
    }
    #[cfg(feature = "audio")]
    if let Some(s) = sounder {
        let samples = s.into_output().samples;
        let path = args.out.join("audio.wav");
        oxel_audio::wav::write(&path, &samples)
            .with_context(|| format!("write {}", path.display()))?;
        let _ = writeln!(
            info,
            "audio: {} frames, checksum {:016x}",
            samples.len() / oxel_audio::CHANNELS,
            oxel_audio::checksum(&samples)
        );
        write(&args.out.join("run.txt"), &info)?;
    }
    if args.profile {
        let header = format!(
            "{} {} headless, {} ticks, {}: {}",
            client.name,
            client.version,
            ticks,
            args.res,
            gpu.describe()
        );
        write(&args.out.join("profile.txt"), &profile.report(&header))?;
    }
    Ok(())
}

#[expect(
    clippy::disallowed_methods,
    reason = "stage timings for --profile; they're reported, never fed back into the simulation"
)]
fn now() -> Instant {
    Instant::now()
}

/// The crawl metric between consecutive rendered frames.
///
/// The metric covers static geometry under static lights, so the frames it
/// measures hold every light at the position, colour and radius it first had
/// (no flicker, and a carried light stays where it started), and only static
/// instances cast shadows.
#[derive(Default)]
struct Crawler {
    lights: BTreeMap<EntityKey, PointLight>,
    prev: Option<CrawlFrame>,
    frames: Vec<(CrawlCount, bool)>,
}

impl Crawler {
    fn steady(&mut self, snapshot: &Snapshot) -> Snapshot {
        let mut s = snapshot.clone();
        for light in &mut s.lights {
            let first = self.lights.entry(light.key).or_insert(*light);
            light.pos = first.pos;
            light.color = first.color;
            light.radius = first.radius;
        }
        let models = s.instances.iter_mut().map(|inst| &mut inst.flags);
        let lines = s.lines.iter_mut().map(|line| &mut line.flags);
        for flags in models.chain(lines) {
            if !flags.contains(InstanceFlags::STATIC) {
                flags.0 &= !InstanceFlags::CASTS_SHADOW.0;
            }
        }
        s
    }

    fn measure(
        &mut self,
        gpu: &Gpu,
        renderer: &Renderer,
        info: &FrameInfo,
        stabilized: bool,
    ) -> anyhow::Result<()> {
        let color = renderer.capture_prefog(gpu).context("capture pre-fog")?;
        let (dist, mask) = renderer.capture_debug(gpu).context("capture distances")?;
        let frame = CrawlFrame {
            projection: info.projection,
            color,
            dist,
            mask,
            display: None,
        };
        if let Some(prev) = &self.prev {
            self.frames
                .push((crawl(prev, &frame), stabilized && info.rebased));
        }
        self.prev = Some(frame);
        Ok(())
    }

    /// A summary line, then one line per frame pair.
    fn report(&self, adapter: &str) -> String {
        let mut total = CrawlCount::default();
        let mut rebases = 0;
        let mut crawling = 0;
        for &(c, rebased) in &self.frames {
            total.add(c);
            rebases += u32::from(rebased);
            crawling += u32::from(c.crawl > 0);
        }
        let mut out = String::new();
        let _ = writeln!(out, "# crawl: {adapter}");
        let _ = writeln!(
            out,
            "summary frames {} considered {} crawl {:.4} shimmer {:.4} rebases {rebases} crawling-frames {crawling}",
            self.frames.len(),
            total.considered,
            total.crawl_pct(),
            total.shimmer_pct()
        );
        let _ = writeln!(out, "frame considered crawl shimmer rebased");
        for (i, (c, rebased)) in self.frames.iter().enumerate() {
            let _ = writeln!(
                out,
                "{} {} {} {} {}",
                i + 1,
                c.considered,
                c.crawl,
                c.shimmer,
                u8::from(*rebased)
            );
        }
        out
    }
}

fn write(path: &Path, text: &str) -> anyhow::Result<()> {
    std::fs::write(path, text).with_context(|| format!("write {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxel_asset::ModelId;
    use oxel_core::{Line, glam::DVec3};

    #[test]
    fn crawl_keeps_only_static_line_shadows() {
        let moving = Line {
            key: EntityKey(1),
            serial: 1,
            from: DVec3::ZERO,
            to: DVec3::X,
            model: ModelId(0),
            end_model: None,
            flags: InstanceFlags::CASTS_SHADOW,
        };
        let fixed = Line {
            serial: 2,
            flags: moving.flags | InstanceFlags::STATIC,
            ..moving
        };
        let snapshot = Snapshot {
            lines: vec![moving, fixed],
            ..Snapshot::default()
        };
        let steady = Crawler::default().steady(&snapshot);
        assert!(!steady.lines[0].flags.contains(InstanceFlags::CASTS_SHADOW));
        assert_eq!(steady.lines[1], fixed);
        assert_eq!(snapshot.lines[0], moving);
    }
}
