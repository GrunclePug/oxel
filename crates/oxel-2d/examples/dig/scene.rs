//! How it looks: the sky, the ground, the robot, chips flying off, and the bag.

use oxel_2d::glam::{DVec2, Vec2};
use oxel_2d::{Art, Frame, Hud, Pointer, Scene, Sprite, SpriteId, srgb_rgb};
use oxel_core::{Rng, Sim, libm};
use oxel_tiles::{Kind, Lamp};

use crate::game::{DigGame, Noise, SURFACE, TOOLS};

/// A bit of rubble.
struct Chip {
    pos: DVec2,
    vel: DVec2,
    ticks: u32,
    color: [f32; 4],
}

pub struct DigScene {
    robot: [SpriteId; 2],
    eyes: SpriteId,
    blink: SpriteId,
    pick: SpriteId,
    drill: [SpriteId; 2],
    laser: SpriteId,
    chunk: SpriteId,
    cracks: Vec<SpriteId>,
    /// A colour for the pieces of each kind of tile.
    colors: Vec<[f32; 4]>,
    chips: Vec<Chip>,
    rng: Rng,
    tick: u64,
    camera: [DVec2; 2],
}

/// The colour a tile's pieces have, by name.
fn color(name: &str) -> [f32; 4] {
    let [r, g, b] = match name {
        "grass" | "dirt" => [0x8a, 0x5e, 0x3a],
        "stone" => [0x8b, 0x92, 0xa0],
        "deepstone" => [0x55, 0x68, 0x8c],
        "granite" => [0x8c, 0x55, 0x66],
        "coal" => [0x3a, 0x3d, 0x49],
        "copper" => [0xf0, 0x90, 0x50],
        "iron" => [0xe6, 0xcb, 0xb6],
        "gold" => [0xff, 0xd0, 0x40],
        "crystal" => [0xc0, 0x88, 0xff],
        _ => [0xb9, 0x82, 0x46],
    };
    srgb_rgb(r, g, b)
}

impl DigScene {
    fn throw(&mut self, at: DVec2, kind: Kind, count: u32, speed: f64) {
        let color = self.colors[usize::from(kind.0)];
        for _ in 0..count {
            let mut spread = || self.rng.unit_f64() * 2.0 - 1.0;
            let way = DVec2::new(spread(), spread());
            let vel = way * speed - DVec2::new(0.0, speed * 0.5);
            let ticks = 18 + self.rng.below(22);
            self.chips.push(Chip {
                pos: at + way * 0.4,
                vel,
                ticks,
                color,
            });
        }
    }

    /// The sky by day, and rows of hills that move slower the farther they are.
    fn sky(frame: &mut Frame<'_>) {
        frame.backdrop(srgb_rgb(74, 140, 222), srgb_rgb(186, 224, 244));
        let (w, h) = (frame.view.size.0 as f32, frame.view.size.1 as f32);
        let here = frame.view.to_world(Vec2::new(w, h) / 2.0);
        let art = (frame.view.scale / 8.0) as f32;
        let noise = oxel_tiles::Noise::new(5);
        for (id, slow, height, color) in [
            (0, 0.12, 0.40, srgb_rgb(134, 178, 214)),
            (1, 0.25, 0.46, srgb_rgb(96, 148, 160)),
            (2, 0.45, 0.53, srgb_rgb(66, 118, 98)),
        ] {
            let step = art * 4.0;
            // How far this row has moved, in its own columns.
            let moved = here.x * slow * frame.view.scale / f64::from(step);
            let first = moved.floor();
            let base =
                h * height + ((f64::from(SURFACE) - here.y) * slow * frame.view.scale) as f32;
            for i in 0..=(w / step) as i32 + 1 {
                let column = first + f64::from(i);
                let hill = noise.fork(id).layered(column / 34.0, 0.5, 3);
                let top = base - ((hill as f32 - 0.5) * h * 0.34 / step).round() * step;
                let x = (column - moved) as f32 * step;
                if top < h {
                    let min = Vec2::new(x.round(), top.round());
                    let size = Vec2::new(step + 1.0, h - top.round());
                    frame.pixels(min, size, color);
                }
            }
        }
    }

    fn robot(&self, game: &DigGame, alpha: f64, frame: &mut Frame<'_>) {
        let body = &game.body;
        let rolling = body.grounded && body.vel.x.abs() > 0.5;
        let step = if rolling { self.tick / 4 % 2 } else { 0 };
        let flip = game.left;
        let side = if flip { -1.0 } else { 1.0 };
        // The art is 20 pixels tall for a body of 19.2, so it sits a little higher.
        let mid = body.drawn(alpha) - DVec2::new(0.0, 0.05);
        let how = Sprite {
            flip,
            ..Sprite::default()
        };
        frame.sprite(self.robot[step as usize], mid, how);
        let look = game.aim.offset().normalize_or_zero();
        let eyes = if self.tick % 210 < 7 {
            self.blink
        } else {
            self.eyes
        };
        frame.sprite(
            eyes,
            mid + DVec2::new(0.19 * side + look.x * 0.08, -0.42 + look.y * 0.08),
            Sprite { lit: 0.0, ..how },
        );
        self.tool(game, alpha, frame);
    }

    /// The tool, held towards the pointer.
    fn tool(&self, game: &DigGame, alpha: f64, frame: &mut Frame<'_>) {
        let digging = game.digging;
        let hand = game.body.drawn(alpha) + DVec2::new(0.0, 0.35);
        let look = game.aim.offset().normalize_or(DVec2::X);
        let beat = self.tick as f64 + alpha;
        let mut turn = libm::atan2(look.y, look.x);
        let mut out = 1.0;
        let id = match game.tool {
            0 => {
                if digging {
                    let side = if game.left { -1.0 } else { 1.0 };
                    turn += side * (libm::sin(beat * 0.7) * 0.6 - 0.2);
                }
                self.pick
            }
            1 => {
                if digging {
                    out += libm::sin(beat * 2.4) * 0.06;
                }
                self.drill[if digging { self.tick / 2 % 2 } else { 0 } as usize]
            }
            _ => self.laser,
        };
        let way = DVec2::new(libm::cos(turn), libm::sin(turn));
        if game.tool == 2
            && digging
            && let Some(target) = game.target
        {
            let from = hand + way * 1.7;
            let flicker = 0.75 + 0.25 * libm::sin(beat * 1.9) as f32;
            let end = target.center();
            frame.line(from, end, 0.42, [0.1, 0.65, 1.0, 0.3 * flicker], 0.0);
            frame.line(from, end, 0.14, [0.75, 1.0, 1.0, flicker], 0.0);
        }
        frame.sprite(
            id,
            hand + way * out,
            Sprite {
                // Mirrored art turned the other way keeps its top up.
                flip: game.left,
                turn: if game.left {
                    turn + std::f64::consts::PI
                } else {
                    turn
                },
                ..Sprite::default()
            },
        );
    }
}

impl Scene for DigScene {
    type Game = DigGame;

    fn new(art: &Art, game: &DigGame, sim: &Sim) -> anyhow::Result<Self> {
        let cracks = (0..4).map(|i| art.sprite(&format!("crack_{i}")));
        Ok(Self {
            robot: [art.sprite("robot_a")?, art.sprite("robot_b")?],
            eyes: art.sprite("eyes")?,
            blink: art.sprite("blink")?,
            pick: art.sprite("pick")?,
            drill: [art.sprite("drill_a")?, art.sprite("drill_b")?],
            laser: art.sprite("laser")?,
            chunk: art.sprite("chunk")?,
            cracks: cracks.collect::<Result<_, _>>()?,
            colors: game.tiles.iter().map(|(_, def)| color(&def.name)).collect(),
            chips: Vec::new(),
            rng: Rng::new(sim.seed()),
            tick: 0,
            camera: [game.body.pos; 2],
        })
    }

    fn tick(&mut self, game: &DigGame, _: &Sim) {
        self.tick += 1;
        self.camera[0] = self.camera[1];
        // A little ahead of the robot, towards the pointer.
        let ahead = game.aim.offset().clamp_length_max(24.0) * 0.12;
        let to = game.body.pos + ahead;
        self.camera[1] += (to - self.camera[1]) * 0.14;
        for event in &game.events {
            match event.noise {
                Noise::Hit => self.throw(event.at, event.kind, 3, 5.0),
                Noise::Break => self.throw(event.at, event.kind, 9, 8.0),
                _ => {}
            }
        }
        for chip in &mut self.chips {
            chip.vel.y += 0.7;
            chip.pos += chip.vel / 60.0;
            chip.ticks -= 1;
        }
        self.chips.retain(|chip| chip.ticks > 0);
    }

    fn camera(&self, _: &DigGame, _: &Sim, alpha: f64) -> DVec2 {
        self.camera[0].lerp(self.camera[1], alpha)
    }

    fn pointer(&self, game: &DigGame, _: &Sim) -> Option<Pointer> {
        Some(Pointer {
            from: game.body.pos,
            aim: game.aim,
        })
    }

    fn draw(&mut self, game: &DigGame, _: &Sim, alpha: f64, frame: &mut Frame<'_>) {
        let (grid, tiles) = (&game.grid, &game.tiles);
        let mut lamps = vec![Lamp {
            pos: game.body.drawn(alpha) - DVec2::new(0.0, 0.5),
            // Past daylight, so that it stays bright for a few tiles.
            color: [2.1, 1.9, 1.55],
        }];
        if let (2, true, Some(target)) = (game.tool, game.digging, game.target) {
            lamps.push(Lamp {
                pos: target.center(),
                color: [0.8, 1.6, 1.9],
            });
        }
        frame.ambient = 0.004;
        frame.light(grid, tiles, [1.0, 0.98, 0.94], &lamps);
        Self::sky(frame);
        frame.tiles(grid, tiles);
        frame.cracks(&game.digs, grid, tiles, &self.cracks);
        if let Some(target) = game.target {
            let min = target.center() - 0.5;
            let color = [1.0, 0.9, 0.5, 0.55];
            let thin = 0.125;
            for (at, size) in [
                ((0.0, 0.0), (1.0, thin)),
                ((0.0, 1.0 - thin), (1.0, thin)),
                ((0.0, thin), (thin, 1.0 - 2.0 * thin)),
                ((1.0 - thin, thin), (thin, 1.0 - 2.0 * thin)),
            ] {
                frame.rect(min + DVec2::from(at), DVec2::from(size), color, 0.0);
            }
        }
        for drop in &game.drops {
            let how = Sprite {
                tint: self.colors[usize::from(drop.kind.0)],
                ..Sprite::default()
            };
            frame.sprite(self.chunk, drop.body.drawn(alpha), how);
        }
        self.robot(game, alpha, frame);
        for chip in &self.chips {
            let at = chip.pos + chip.vel / 60.0 * alpha;
            frame.rect(at, DVec2::splat(0.125), chip.color, 1.0);
        }
    }

    fn hud(&mut self, game: &DigGame, _: &Sim, hud: &mut Hud<'_>) {
        let s = hud.ui.scale() as f32;
        let line = 18.0 * s;
        let height = line * (game.bag.len() as f32 + 2.0) + 14.0 * s;
        hud.ui.panel(
            hud.list,
            hud.font,
            [8.0 * s, 8.0 * s, 170.0 * s, height],
            None,
        );
        let (x, mut y) = (16.0 * s, 14.0 * s);
        let white = [0.95, 0.95, 0.95, 1.0];
        let mut row = |text: &str, inset: f32| {
            hud.ui
                .label(hud.list, hud.font, [x + inset, y], text, white);
            y += line;
            y - line
        };
        row(&format!("Depth  {} m", game.depth().max(0)), 0.0);
        row(&format!("{}. {}", game.tool + 1, TOOLS[game.tool].0), 0.0);
        let mut icons = Vec::new();
        for (&kind, count) in &game.bag {
            let name = &game.tiles.get(kind).name;
            icons.push((row(&format!("{name}  {count}"), 20.0 * s), kind));
        }
        let uv = hud.art.atlas().uv("chunk").unwrap_or_default();
        for (y, kind) in icons {
            let rect = [x, y + 3.0 * s, 12.0 * s, 10.0 * s];
            hud.list
                .push_icon(rect, uv, self.colors[usize::from(kind.0)]);
        }
        for (up, help) in [
            (
                40.0,
                "A D move   Space jump   Left click dig   Right click ladder",
            ),
            (22.0, "F torch   1 2 3 tool   - = zoom   Esc pause"),
        ] {
            let at = [12.0 * s, hud.view.size.1 as f32 - up * s];
            hud.ui
                .label(hud.list, hud.font, at, help, [1.0, 1.0, 1.0, 0.55]);
        }
    }
}
