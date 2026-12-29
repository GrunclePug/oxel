//! A box that walks, jumps and digs through hills of tiles.
use std::process::ExitCode;

use oxel_2d::glam::DVec2;
use oxel_2d::{Art, Client, Frame, Input, KeyCode, MouseButton, Pointer, Scene};
use oxel_chunks::{CubeSource, Empty, View};
use oxel_core::{Action, Dump, DumpError, Game, InputFrame, Sim, TICK_DT};
use oxel_tiles::{
    Aim, Body, Cell, Digs, Grid, Kind, Lamp, Legs, Noise, Shape, Steer, Stride, TileDef, TilePos,
    TileSet, Tool, in_the_way,
};
use serde::{Deserialize, Serialize};

const TURF: Kind = Kind(1);
const SOIL: Kind = Kind(2);
const CLAY: Kind = Kind(3);

const SHEET: &str = r#"Sheet(
    tile: 8,
    colors: {},
    sprites: {},
    tiles: {
        "turf": Ground(shades: ["6b5a45", "7a6750", "88745b"], edge: "40352a", top: ["8fbf5f", "6a9a48"]),
        "soil": Ground(shades: ["6b5a45", "7a6750", "88745b"], edge: "40352a"),
        "clay": Ground(shades: ["7d6a72", "8b7780", "99858e"], edge: "4a3d43"),
    },
)"#;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
enum Act {
    Left,
    Right,
    Jump,
    Dig,
}

impl Action for Act {
    const ALL: &[Self] = &[Self::Left, Self::Right, Self::Jump, Self::Dig];

    fn index(self) -> u32 {
        self as u32
    }
}

const BINDINGS: &[(Input, Act)] = &[
    (Input::Key(KeyCode::KeyA), Act::Left),
    (Input::Key(KeyCode::KeyD), Act::Right),
    (Input::Key(KeyCode::Space), Act::Jump),
    (Input::Mouse(MouseButton::Left), Act::Dig),
];

/// The kinds of tile, in the order of their [`Kind`]s. Clay takes longer.
fn tiles() -> TileSet {
    let def = |name: &str, shape, hardness| TileDef {
        name: name.into(),
        shape,
        hardness,
        tier: 0,
        glow: [0.0; 3],
    };
    TileSet::new(vec![
        def("air", Shape::Open, 1.0),
        def("turf", Shape::Solid, 0.15),
        def("soil", Shape::Solid, 0.15),
        def("clay", Shape::Solid, 0.4),
    ])
    .expect("four different names, air first")
}

struct Digger {
    tiles: TileSet,
    grid: Grid,
    digs: Digs,
    body: Body,
    stride: Stride,
    aim: Aim,
}

impl Digger {
    /// The next tile to dig for a tunnel that way that the box fits through.
    fn target(&self) -> Option<TilePos> {
        in_the_way(&self.grid, &self.tiles, &self.body, self.aim.offset())
    }
}

impl Game for Digger {
    type Action = Act;
    type Chunk = ();

    fn chunk_source() -> Box<dyn CubeSource<()>> {
        Box::new(Empty)
    }

    fn new(sim: &mut Sim, _: &View<'_, ()>) -> anyhow::Result<Self> {
        let noise = Noise::new(sim.seed());
        let grid = Grid::generate(200, 120, |p| {
            let (x, y) = (f64::from(p.x), f64::from(p.y));
            let top = 40.0 + 14.0 * (noise.layered(x / 24.0, 0.5, 3) - 0.5);
            let kind = match y - top {
                d if d < 0.0 => Kind::AIR,
                d if d < 1.0 => TURF,
                d if d < 9.0 => SOIL,
                _ => CLAY,
            };
            // Caves open the front and leave the wall behind.
            let cave = y > top + 5.0 && noise.fork(1).layered(x / 14.0, y / 8.0, 2) > 0.62;
            Cell {
                front: if cave { Kind::AIR } else { kind },
                back: kind,
            }
        });
        Ok(Self {
            tiles: tiles(),
            grid,
            digs: Digs::default(),
            body: Body::standing(DVec2::new(100.0, 25.0), DVec2::new(1.5, 1.75)),
            stride: Stride::default(),
            aim: Aim { x: 48, y: 48 },
        })
    }

    fn tick(
        &mut self,
        sim: &mut Sim,
        _: &View<'_, ()>,
        input: &InputFrame<Act>,
    ) -> anyhow::Result<()> {
        let held = |act| f64::from(u8::from(input.held(act)));
        let steer = Steer {
            x: held(Act::Right) - held(Act::Left),
            jump: input.pressed(Act::Jump),
            hold: input.held(Act::Jump),
            ..Steer::default()
        };
        let (legs, dt) = (Legs::default(), TICK_DT);
        self.stride
            .walk(&mut self.body, &legs, steer, &self.grid, &self.tiles, dt);
        self.aim.turn(input.look);
        if input.held(Act::Dig)
            && let Some(at) = self.target()
        {
            let tool = Tool {
                power: 1.0,
                tier: 0,
                weak: 0.0,
            };
            let tick = sim.tick.0;
            self.digs
                .dig(&mut self.grid, &self.tiles, at, tool, dt, tick);
        }
        Ok(())
    }

    fn dump(&self, _: &Sim, out: &mut Dump) -> Result<(), DumpError> {
        out.resource("body", &self.body)?;
        out.resource("aim", &self.aim)?;
        out.resource("digs", &self.digs)?;
        out.resource("edits", &self.grid.edits())
    }
}

struct Picture;

impl Scene for Picture {
    type Game = Digger;
    type Options = ();

    fn new(_: &Art, _: &Digger, _: &Sim) -> anyhow::Result<Self> {
        Ok(Self)
    }

    fn camera(&self, game: &Digger, _: &Sim, alpha: f64) -> DVec2 {
        game.body.drawn(alpha)
    }

    fn pointer(&self, game: &Digger, _: &Sim) -> Option<Pointer> {
        Some(Pointer {
            from: game.body.pos,
            aim: game.aim,
        })
    }

    fn draw(&mut self, game: &Digger, _: &Sim, alpha: f64, frame: &mut Frame<'_>) {
        let (at, half) = (game.body.drawn(alpha), game.body.half);
        let lamp = Lamp {
            pos: at,
            color: [1.6, 1.4, 1.1],
        };
        frame.light(&game.grid, &game.tiles, [1.0; 3], &[lamp]);
        frame.backdrop([0.3, 0.5, 0.75, 1.0], [0.75, 0.85, 0.9, 1.0]);
        frame.tiles(&game.grid, &game.tiles);
        if let Some(target) = game.target() {
            let corner = target.center() - 0.5;
            frame.rect(corner, DVec2::ONE, [1.0, 1.0, 1.0, 0.25], 0.0);
        }
        frame.rect(at - half, half * 2.0, [0.05, 0.35, 0.45, 1.0], 0.0);
        frame.rect(at - half * 0.7, half * 1.4, [0.2, 0.75, 0.8, 1.0], 0.0);
    }
}

fn main() -> ExitCode {
    let client = Client::new("tiles", env!("CARGO_PKG_VERSION"), SHEET, tiles()).bindings(BINDINGS);
    oxel_2d::run::<Picture>(&client)
}
