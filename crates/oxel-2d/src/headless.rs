//! Plays a script without a window.

use std::path::PathBuf;
use std::time::Duration;

use anyhow::Context as _;
use oxel_app::Session;
use oxel_core::{Game, InputScript};
use oxel_render::{Gpu, Image};

use crate::cli::HeadlessArgs;
use crate::options::Options;
use crate::painter::Painter;
use crate::scene::{Client, Scene, Stage};

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

/// Just over one tick, so that every call to `advance` runs at least one.
/// The remainder it leaves is far below a tick for any script's length.
const TICK: Duration = Duration::from_nanos(16_666_667);

/// Plays `script` and writes the screenshots and the final state. Returns the
/// screenshots' paths.
pub(crate) fn run<S: Scene>(
    args: &HeadlessArgs,
    script: &InputScript<<S::Game as Game>::Action>,
    client: &Client<<S::Game as Game>::Action>,
) -> anyhow::Result<Vec<PathBuf>> {
    if let Some(late) = args.shots.iter().find(|&&t| t > script.ticks) {
        anyhow::bail!("shot {late} is after the script's {} ticks", script.ticks);
    }
    std::fs::create_dir_all(&args.out).with_context(|| format!("create {}", args.out.display()))?;
    let art = client.art().context("read the sheet")?;
    let size = (args.size.width, args.size.height);
    let zoom = args.zoom.unwrap_or_else(|| client.zoom(size.1, &art));
    let mut session = Session::<S::Game>::replay(script)?;
    session.set_sounds((client.sounds)().context("build the sound bank")?);
    let mut stage = Stage::<S>::new(client, art, &session)?;
    let keys = Options::default().table(&client.bindings);
    stage.scene.set_options(&S::Options::default(), &keys);
    let mut studio = None;
    let mut paths = Vec::new();
    loop {
        let tick = session.ticks();
        if args.shots.contains(&tick) {
            if studio.is_none() {
                studio = Some(Studio::new(args, &stage, size)?);
            }
            let studio = studio.as_mut().expect("made just above");
            let view = stage.view(&session, 1.0, size, zoom);
            stage.draw(
                &session,
                1.0,
                view,
                |_, _, _, _| {},
                |frame, ui| studio.painter.paint(&studio.gpu, &studio.view, frame, ui),
            );
            let path = args.out.join(format!("shot-{tick:06}.png"));
            studio.image()?.write_png(&path)?;
            paths.push(path);
        }
        if session.finished() {
            break;
        }
        session.advance(TICK)?;
        if session.ticks() != tick {
            let runner = session.runner();
            stage.scene.tick(&runner.game, &runner.sim);
        }
    }
    crate::write(&args.out.join("dump.ron"), &session.runner().dump()?)?;
    Ok(paths)
}

/// A GPU and a texture to draw on.
struct Studio {
    gpu: Gpu,
    painter: Painter,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
}

impl Studio {
    fn new<S>(args: &HeadlessArgs, stage: &Stage<S>, size: (u32, u32)) -> anyhow::Result<Self> {
        let gpu = Gpu::new(&args.adapter).context("open GPU")?;
        log::info!("adapter: {}", gpu.describe());
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("2d picture"),
            size: wgpu::Extent3d {
                width: size.0,
                height: size.1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        Ok(Self {
            painter: Painter::new(&gpu, &stage.art, &stage.font, FORMAT),
            view: texture.create_view(&wgpu::TextureViewDescriptor::default()),
            texture,
            gpu,
        })
    }

    fn image(&self) -> anyhow::Result<Image> {
        let rgba = oxel_render::read_texture(&self.gpu, &self.texture, 4)?;
        Ok(Image {
            width: self.texture.width(),
            height: self.texture.height(),
            rgba,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::art::Art;
    use crate::art::tests::{SHEET, set};
    use crate::cli::Size;
    use crate::frame::Frame;
    use crate::scene::Hud;
    use oxel_chunks::{CubeSource, Empty};
    use oxel_core::{Action, Dump, DumpError, InputFrame, Sim};
    use oxel_render::AdapterChoice;
    use oxel_tiles::glam::DVec2;
    use oxel_tiles::{Body, Cell, Grid, Kind, Legs, Steer, Stride, TileSet};
    use serde::{Deserialize, Serialize};

    #[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
    enum Act {
        Right,
    }

    impl Action for Act {
        const ALL: &[Self] = &[Self::Right];

        fn index(self) -> u32 {
            self as u32
        }
    }

    /// A box that rolls over a floor with its top at row 8.
    struct Walk {
        set: TileSet,
        grid: Grid,
        body: Body,
        stride: Stride,
    }

    impl Game for Walk {
        type Action = Act;
        type Chunk = ();

        fn chunk_source() -> Box<dyn CubeSource<()>> {
            Box::new(Empty)
        }

        fn new(_: &mut Sim, _: &oxel_chunks::View<'_, ()>) -> anyhow::Result<Self> {
            Ok(Self {
                set: set(),
                grid: Grid::generate(40, 40, |p| {
                    let kind = Kind(u16::from(p.y >= 8));
                    Cell {
                        front: kind,
                        back: kind,
                    }
                }),
                body: Body::standing(DVec2::new(7.5, 8.0), DVec2::new(1.0, 2.0)),
                stride: Stride::default(),
            })
        }

        fn tick(
            &mut self,
            _: &mut Sim,
            _: &oxel_chunks::View<'_, ()>,
            input: &InputFrame<Act>,
        ) -> anyhow::Result<()> {
            let steer = Steer {
                x: f64::from(u8::from(input.held(Act::Right))),
                ..Steer::default()
            };
            let (legs, dt) = (Legs::default(), oxel_core::TICK_DT);
            self.stride
                .walk(&mut self.body, &legs, steer, &self.grid, &self.set, dt);
            Ok(())
        }

        fn dump(&self, _: &Sim, out: &mut Dump) -> Result<(), DumpError> {
            out.resource("body", &self.body)
        }
    }

    struct Plain;

    impl Scene for Plain {
        type Game = Walk;
        type Options = ();

        fn new(_: &Art, _: &Walk, _: &Sim) -> anyhow::Result<Self> {
            Ok(Self)
        }

        fn camera(&self, _: &Walk, _: &Sim, _: f64) -> DVec2 {
            DVec2::new(10.0, 10.0)
        }

        fn draw(&mut self, game: &Walk, _: &Sim, alpha: f64, frame: &mut Frame<'_>) {
            frame.light(&game.grid, &game.set, [1.0; 3], &[]);
            frame.backdrop([0.0, 0.0, 1.0, 1.0], [0.0, 0.0, 1.0, 1.0]);
            frame.tiles(&game.grid, &game.set);
            let body = &game.body;
            let min = body.drawn(alpha) - body.half;
            frame.rect(min, body.half * 2.0, [1.0, 0.0, 0.0, 1.0], 0.0);
        }

        fn hud(&mut self, _: &Walk, _: &Sim, hud: &mut Hud<'_>) {
            hud.list
                .push_rect([0.0, 0.0, 4.0, 4.0], [0.0, 1.0, 0.0, 1.0]);
        }
    }

    fn client() -> Client<Act> {
        Client::new("walk", "0", SHEET, set())
    }

    fn args(out: &std::path::Path, shots: &[u64]) -> HeadlessArgs {
        HeadlessArgs {
            script: PathBuf::new(),
            out: out.to_path_buf(),
            shots: shots.to_vec(),
            size: Size {
                width: 160,
                height: 160,
            },
            zoom: Some(1),
            adapter: AdapterChoice::Software,
        }
    }

    fn script() -> InputScript<Act> {
        InputScript::parse(
            "InputScript(seed: 1, ticks: 60, segments: [(from: 0, to: 59, hold: [Right])])",
        )
        .unwrap()
    }

    #[test]
    fn a_script_draws_the_world_and_ends_the_same_every_time() {
        let out = tempfile::tempdir().unwrap();
        let (one, two) = (out.path().join("one"), out.path().join("two"));
        let shots = run::<Plain>(&args(&one, &[0, 60]), &script(), &client()).unwrap();
        run::<Plain>(&args(&two, &[]), &script(), &client()).unwrap();
        let read = |dir: &std::path::Path| std::fs::read(dir.join("dump.ron")).unwrap();
        assert_eq!(read(&one), read(&two), "drawing changes nothing");

        let [start, end] = shots.as_slice() else {
            panic!("wrote {shots:?}");
        };
        let (start, end) = (
            Image::read_png(start).unwrap(),
            Image::read_png(end).unwrap(),
        );
        // The middle of a tile: 8 pixels each, with the world's corner at the
        // picture's, since the camera is 10 tiles into a view of 20.
        let at = |image: &Image, x: usize, y: usize| {
            let i = ((y * 8 + 4) * 160 + x * 8 + 4) * 4;
            <[u8; 4]>::try_from(&image.rgba[i..i + 4]).unwrap()
        };
        assert_eq!(start.rgba[..4], [0, 255, 0, 255], "the interface is on top");
        assert_eq!(at(&start, 15, 3), [0, 0, 255, 255], "open sky");
        assert_eq!(at(&start, 7, 7), [255, 0, 0, 255], "the box");
        assert_eq!(at(&end, 7, 7), [0, 0, 255, 255], "it has rolled away");
        let light = |y| {
            at(&start, 3, y)[..3]
                .iter()
                .map(|&c| u32::from(c))
                .sum::<u32>()
        };
        assert!(light(8) > 2 * light(12), "{} and {}", light(8), light(12));
        assert!(light(18) < 8, "deep ground is dark: {}", light(18));
    }

    #[test]
    fn a_shot_after_the_end_is_an_error() {
        let out = tempfile::tempdir().unwrap();
        let e = run::<Plain>(&args(out.path(), &[61]), &script(), &client()).unwrap_err();
        assert!(e.to_string().contains("shot 61"), "{e}");
    }
}
