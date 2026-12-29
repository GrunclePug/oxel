//! The rules: a world in layers, a robot, three tools, and what falls out of the ground.

use std::collections::BTreeMap;

use anyhow::Context as _;
use oxel_core::glam::{DVec2, DVec3};
use oxel_core::{
    Action, Dump, DumpError, Game, InputFrame, Sim, Snapshot, SoundEvent, SoundId, TICK_DT,
};
use oxel_tiles::{
    Aim, Body, Cell, Dig, Digs, Grid, Kind, Legs, Shape, Steer, Stride, TilePos, TileSet, Tool,
    first_solid, in_the_way,
};
use serde::{Deserialize, Serialize};

const WIDTH: u16 = 320;
const HEIGHT: u16 = 460;
/// The row the surface rolls around.
pub const SURFACE: i32 = 60;
/// How far the robot reaches, in tiles.
const REACH: f64 = 5.5;
/// How near a drop has to be to fly to the robot, in tiles.
const PULL: f64 = 4.0;
/// The robot's size in tiles.
const SIZE: DVec2 = DVec2::new(1.25, 2.4);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Act {
    Left,
    Right,
    Up,
    Down,
    Jump,
    Dig,
    Ladder,
    Torch,
    Pick,
    Drill,
    Laser,
    Next,
    Back,
}

impl Action for Act {
    const ALL: &'static [Self] = &[
        Self::Left,
        Self::Right,
        Self::Up,
        Self::Down,
        Self::Jump,
        Self::Dig,
        Self::Ladder,
        Self::Torch,
        Self::Pick,
        Self::Drill,
        Self::Laser,
        Self::Next,
        Self::Back,
    ];

    fn index(self) -> u32 {
        self as u32
    }
}

/// The tools, weakest first.
pub const TOOLS: [(&str, Tool); 3] = [
    (
        "Pickaxe",
        Tool {
            power: 3.0,
            tier: 0,
        },
    ),
    (
        "Drill",
        Tool {
            power: 16.0,
            tier: 1,
        },
    ),
    (
        "Laser",
        Tool {
            power: 160.0,
            tier: 2,
        },
    ),
];

/// Something that happened this tick, for sounds and particles.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Event {
    pub noise: Noise,
    pub at: DVec2,
    /// The tile it happened to.
    pub kind: Kind,
}

/// Indexes the sounds in `main.rs`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Noise {
    Hit,
    Break,
    TooHard,
    Collect,
    Jump,
    Place,
}

/// A piece of a tile on its way to the robot.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Drop {
    pub kind: Kind,
    pub body: Body,
}

pub struct DigGame {
    pub tiles: TileSet,
    pub grid: Grid,
    pub digs: Digs,
    pub body: Body,
    pub stride: Stride,
    pub aim: Aim,
    /// Which way the robot faces.
    pub left: bool,
    pub tool: usize,
    /// The tile that digging would hit, if any.
    pub target: Option<TilePos>,
    pub digging: bool,
    pub drops: Vec<Drop>,
    pub bag: BTreeMap<Kind, u32>,
    pub events: Vec<Event>,
    ladder: Kind,
    torch: Kind,
}

pub fn tiles() -> anyhow::Result<TileSet> {
    let defs = ron::from_str(include_str!("tiles.ron")).context("parse tiles.ron")?;
    Ok(TileSet::new(defs)?)
}

/// The row of the topmost ground in column `x`.
fn surface(noise: oxel_tiles::Noise, x: i32) -> i32 {
    let hills = noise.fork(1).layered(f64::from(x) / 38.0, 0.5, 3);
    SURFACE + ((hills - 0.5) * 22.0).round() as i32
}

/// Fills the world from the top: dirt, stone, deepstone and granite, each with
/// its own ores, and caves throughout.
fn generate(tiles: &TileSet, seed: u64) -> anyhow::Result<Grid> {
    let noise = oxel_tiles::Noise::new(seed);
    let kind = |name: &str| {
        tiles
            .find(name)
            .with_context(|| format!("no tile {name:?}"))
    };
    let layers = [
        (0, kind("dirt")?),
        (26, kind("stone")?),
        (120, kind("deepstone")?),
        (260, kind("granite")?),
    ];
    // Each ore: its rock, how wide its veins are, and how much of the rock it takes.
    let ores = [
        (kind("coal")?, layers[1].1, 5.0, 0.735),
        (kind("copper")?, layers[1].1, 4.0, 0.755),
        (kind("iron")?, layers[2].1, 4.5, 0.74),
        (kind("gold")?, layers[2].1, 3.5, 0.79),
        (kind("crystal")?, layers[3].1, 3.5, 0.78),
    ];
    let grass = kind("grass")?;
    let tops: Vec<i32> = (0..i32::from(WIDTH)).map(|x| surface(noise, x)).collect();
    Ok(Grid::generate(WIDTH, HEIGHT, |p| {
        let depth = p.y - tops[p.x as usize];
        if depth < 0 {
            return Cell::default();
        }
        let (x, y) = (f64::from(p.x), f64::from(p.y));
        // Layers meet along a rough line.
        let rough = (noise.fork(2).layered(x / 14.0, y / 14.0, 2) - 0.5) * 16.0;
        let at = f64::from(depth) + rough;
        let rock = layers
            .iter()
            .rev()
            .find(|(from, _)| at >= f64::from(*from))
            .map_or(layers[0].1, |(_, kind)| *kind);
        let back = if depth == 0 { Kind::AIR } else { rock };
        let cave = noise.fork(3).layered(x / 26.0, y / 15.0, 3);
        if depth > 6 && (cave - 0.5).abs() < 0.028 {
            return Cell {
                front: Kind::AIR,
                back,
            };
        }
        let ore = (10..).zip(&ores).find(|(id, (_, host, size, share))| {
            *host == rock && noise.fork(*id).layered(x / size, y / size, 2) > *share
        });
        let front = match ore {
            _ if depth == 0 => grass,
            Some((_, (ore, ..))) => *ore,
            None => rock,
        };
        Cell { front, back }
    }))
}

impl DigGame {
    /// The robot's shoulder, where its tool is held.
    pub fn shoulder(&self) -> DVec2 {
        self.body.pos + DVec2::new(0.0, 0.3)
    }

    /// How deep the robot stands, in tiles below the middle of the surface.
    pub fn depth(&self) -> i32 {
        self.body.feet().y.round() as i32 - SURFACE
    }

    fn say(&mut self, noise: Noise, at: DVec2, kind: Kind) {
        self.events.push(Event { noise, at, kind });
    }

    /// The tile the pointer is on, if the robot reaches it.
    fn pointed(&self) -> Option<TilePos> {
        let to = self.body.pos + self.aim.offset();
        (to.distance(self.shoulder()) <= REACH).then(|| TilePos::at(to))
    }

    /// What digging would hit: the tile under the pointer if nothing is before
    /// it, or else whatever keeps the robot from going that way.
    fn reach(&self) -> Option<TilePos> {
        let from = self.shoulder();
        let way = (self.body.pos + self.aim.offset() - from).clamp_length_max(REACH);
        let first = first_solid(&self.grid, &self.tiles, from, from + way);
        if let Some(pos) = self.pointed()
            && let Some(cell) = self.grid.get(pos)
            && cell.front != Kind::AIR
            && (first == Some(pos) || !self.grid.solid(&self.tiles, pos))
        {
            return Some(pos);
        }
        in_the_way(&self.grid, &self.tiles, &self.body, way).or(first)
    }

    fn dig(&mut self, tick: u64) {
        let Some(pos) = self.target else {
            return;
        };
        let kind = self.grid.get(pos).map_or(Kind::AIR, |cell| cell.front);
        let tool = TOOLS[self.tool].1;
        let done = self
            .digs
            .dig(&mut self.grid, &self.tiles, pos, tool, TICK_DT, tick);
        let beat = tick.is_multiple_of(9);
        match done {
            Dig::Broke(kind) => {
                self.say(Noise::Break, pos.center(), kind);
                if kind != self.ladder && kind != self.torch {
                    let mut body = Body::standing(pos.center(), DVec2::splat(0.5));
                    // Each tile throws its piece its own way.
                    let throw = oxel_tiles::Noise::new(tick).unit(pos.x, pos.y) - 0.5;
                    body.vel = DVec2::new(throw * 8.0, -6.0);
                    self.drops.push(Drop { kind, body });
                }
            }
            Dig::Cut(_) if beat => self.say(Noise::Hit, pos.center(), kind),
            Dig::TooHard if beat => self.say(Noise::TooHard, pos.center(), kind),
            _ => {}
        }
    }

    fn place(&mut self, kind: Kind) {
        let Some(pos) = self.pointed() else {
            return;
        };
        let free = self.grid.get(pos).is_some_and(|c| c.front == Kind::AIR);
        // Things need something to hang on: a wall, or a tile beside them.
        let held = self.grid.get(pos).is_some_and(|c| c.back != Kind::AIR)
            || [(0, 1), (1, 0), (-1, 0), (0, -1)]
                .iter()
                .any(|&(dx, dy)| self.grid.shape(&self.tiles, pos.offset(dx, dy)) != Shape::Open);
        if free && held {
            self.grid.set_front(pos, kind);
            self.say(Noise::Place, pos.center(), kind);
        }
    }

    fn collect(&mut self) {
        let to = self.body.pos;
        let mut drops = std::mem::take(&mut self.drops);
        drops.retain_mut(|drop| {
            let way = to - drop.body.pos;
            let far = way.length();
            if far < 0.9 {
                *self.bag.entry(drop.kind).or_default() += 1;
                self.say(Noise::Collect, drop.body.pos, drop.kind);
                return false;
            }
            if far < PULL {
                // Pulled pieces fly straight through the ground.
                drop.body.vel = drop.body.vel.lerp(way / far * 22.0, 0.25);
                drop.body.prev = drop.body.pos;
                drop.body.pos += drop.body.vel * TICK_DT;
            } else {
                drop.body.vel.y = (drop.body.vel.y + 40.0 * TICK_DT).min(30.0);
                drop.body.vel.x *= if drop.body.grounded { 0.8 } else { 0.99 };
                drop.body.step(&self.grid, &self.tiles, TICK_DT, false);
            }
            true
        });
        self.drops = drops;
    }
}

impl Game for DigGame {
    type Action = Act;
    type Chunk = ();

    fn chunk_source() -> Box<dyn oxel_chunks::CubeSource<()>> {
        Box::new(oxel_chunks::Empty)
    }

    fn new(sim: &mut Sim, _: &oxel_chunks::View<'_, ()>) -> anyhow::Result<Self> {
        let tiles = tiles()?;
        let grid = generate(&tiles, sim.seed())?;
        let x = i32::from(WIDTH) / 2;
        let top = surface(oxel_tiles::Noise::new(sim.seed()), x);
        let feet = DVec2::new(f64::from(x), f64::from(top) - 3.0);
        let find = |name: &str| {
            tiles
                .find(name)
                .with_context(|| format!("no tile {name:?}"))
        };
        Ok(Self {
            ladder: find("ladder")?,
            torch: find("torch")?,
            grid,
            tiles,
            digs: Digs::default(),
            body: Body::standing(feet, SIZE),
            stride: Stride::default(),
            aim: Aim { x: 32, y: 0 },
            left: false,
            tool: 0,
            target: None,
            digging: false,
            drops: Vec::new(),
            bag: BTreeMap::new(),
            events: Vec::new(),
        })
    }

    fn tick(
        &mut self,
        sim: &mut Sim,
        _: &oxel_chunks::View<'_, ()>,
        input: &InputFrame<Act>,
    ) -> anyhow::Result<()> {
        self.events.clear();
        self.aim.turn(input.look);
        for (tool, act) in [Act::Pick, Act::Drill, Act::Laser].into_iter().enumerate() {
            if input.pressed(act) {
                self.tool = tool;
            }
        }
        if input.pressed(Act::Next) {
            self.tool = (self.tool + 1) % TOOLS.len();
        }
        if input.pressed(Act::Back) {
            self.tool = (self.tool + TOOLS.len() - 1) % TOOLS.len();
        }
        let held = |act| f64::from(u8::from(input.held(act)));
        let steer = Steer {
            x: held(Act::Right) - held(Act::Left),
            up: input.held(Act::Up),
            down: input.held(Act::Down),
            jump: input.pressed(Act::Jump),
            hold: input.held(Act::Jump),
        };
        let legs = Legs::default();
        let jumped = self.stride.walk(
            &mut self.body,
            &legs,
            steer,
            &self.grid,
            &self.tiles,
            TICK_DT,
        );
        if jumped {
            self.say(Noise::Jump, self.body.feet(), Kind::AIR);
        }
        self.left = self.aim.x < 0;
        self.target = self.reach();
        self.digging = input.held(Act::Dig) && self.target.is_some();
        if self.digging {
            self.dig(sim.tick.0);
        }
        self.digs.heal(sim.tick.0);
        if input.held(Act::Ladder) {
            self.place(self.ladder);
        }
        if input.pressed(Act::Torch) {
            self.place(self.torch);
        }
        self.collect();
        Ok(())
    }

    fn extract(&self, _: &Sim, out: &mut Snapshot) {
        // Sounds are heard from a little in front of the robot, with up as +Y.
        let place = |at: DVec2| DVec3::new(at.x, -at.y, 0.0);
        out.camera.pos = place(self.body.pos) + DVec3::Z * 4.0;
        for event in &self.events {
            let sound = SoundId(event.noise as u32);
            out.sounds.push(SoundEvent::at(sound, place(event.at)));
        }
    }

    fn dump(&self, _: &Sim, out: &mut Dump) -> Result<(), DumpError> {
        out.resource("body", &self.body)?;
        out.resource("stride", &self.stride)?;
        out.resource("aim", &self.aim)?;
        out.resource("tool", &self.tool)?;
        out.resource("bag", &self.bag)?;
        out.resource("drops", &self.drops)?;
        out.resource("digs", &self.digs)?;
        out.resource("edits", &self.grid.edits())
    }
}
