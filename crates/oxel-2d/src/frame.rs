//! One picture of a 2D world, as a list of quads.

use bytemuck::{Pod, Zeroable};
use oxel_core::libm;
use oxel_tiles::glam::{DVec2, Vec2};
use oxel_tiles::{Digs, Grid, Kind, Lamp, LightMap, Shape, TilePos, TileSet};

use crate::art::{Art, Region, SpriteId};

/// How bright a wall is next to the ground it is made of.
pub const WALL: f32 = 0.34;
/// How bright posts and beams are, which stand before the walls.
const BEAM: f32 = 0.6;
/// How many tiles away posts and beams look for the wall behind them.
const BEHIND: i32 = 6;

/// A quad for the shader. Matches `Quad` in `quad.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub(crate) struct Quad {
    /// Its middle, in screen pixels.
    pub mid: [f32; 2],
    /// Its size, in screen pixels.
    pub size: [f32; 2],
    pub uv: [f32; 4],
    /// Linear colour along its top edge.
    pub top: [f32; 4],
    /// Linear colour along its bottom edge.
    pub bottom: [f32; 4],
    /// Cosine and sine of its turn.
    pub turn: [f32; 2],
    /// How much the world's light matters to it, 0 to 1.
    pub lit: f32,
    pub pad: f32,
}

const _: () = {
    use std::mem::offset_of;
    assert!(size_of::<Quad>() == 80);
    assert!(offset_of!(Quad, uv) == 16);
    assert!(offset_of!(Quad, top) == 32);
    assert!(offset_of!(Quad, bottom) == 48);
    assert!(offset_of!(Quad, turn) == 64);
    assert!(offset_of!(Quad, lit) == 72);
};

/// Which part of the world a picture shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    /// The picture's size in pixels.
    pub size: (u32, u32),
    /// Pixels per tile. Always a whole number.
    pub scale: f64,
    /// The picture's top left corner, in pixels from the world's. Whole numbers.
    corner: DVec2,
}

impl View {
    /// A picture of `size` pixels with `middle` (in tiles) at its centre and
    /// `scale` pixels per tile.
    pub fn new(size: (u32, u32), middle: DVec2, scale: u32) -> Self {
        let scale = f64::from(scale.max(1));
        let half = DVec2::new(f64::from(size.0), f64::from(size.1)) / 2.0;
        Self {
            size,
            scale,
            corner: (middle * scale - half).round(),
        }
    }

    /// The pixel that shows `point`, which is in tiles.
    pub fn to_screen(&self, point: DVec2) -> Vec2 {
        (point * self.scale - self.corner).as_vec2()
    }

    /// The place in the world under a pixel, in tiles.
    pub fn to_world(&self, pixel: Vec2) -> DVec2 {
        (pixel.as_dvec2() + self.corner) / self.scale
    }

    /// The first and last tiles that show.
    pub fn tiles(&self) -> (TilePos, TilePos) {
        // The far corner is the last pixel, not the one after it.
        let far = Vec2::new(self.size.0 as f32, self.size.1 as f32) - 1.0;
        (
            TilePos::at(self.to_world(Vec2::ZERO)),
            TilePos::at(self.to_world(far)),
        )
    }
}

/// How to draw a sprite. Start from `Sprite::default()`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sprite {
    /// Mirrored left to right.
    pub flip: bool,
    /// Turned clockwise, in radians.
    pub turn: f64,
    /// Linear colour it is multiplied by.
    pub tint: [f32; 4],
    /// How much the world's light matters to it: 1 fully, 0 for things that shine.
    pub lit: f32,
    /// Size against its art, 1 for the same as the tiles.
    pub scale: f64,
}

impl Default for Sprite {
    fn default() -> Self {
        Self {
            flip: false,
            turn: 0.0,
            tint: [1.0; 4],
            lit: 1.0,
            scale: 1.0,
        }
    }
}

/// A picture being drawn. Later calls draw over earlier ones.
pub struct Frame<'a> {
    /// Which part of the world it shows.
    pub view: View,
    /// Light that reaches everywhere, 0 to 1.
    pub ambient: f32,
    pub(crate) art: &'a Art,
    pub(crate) quads: Vec<Quad>,
    pub(crate) light: LightMap,
}

/// What a post or a beam at some tile meets.
#[derive(Clone, Copy)]
struct Joints {
    up: bool,
    down: bool,
    left: bool,
    right: bool,
    /// Whether it goes up or down, and is a post.
    upright: bool,
}

impl Joints {
    fn of(art: &Art, grid: &Grid, pos: TilePos) -> Self {
        let beam = |x, y| {
            grid.get(pos.offset(x, y))
                .is_some_and(|cell| art.is_beam(cell.back))
        };
        let upright = beam(0, -1) || beam(0, 1);
        // Two posts side by side stay two.
        let across = |x| beam(x, 0) && !(upright && (beam(x, -1) || beam(x, 1)));
        Self {
            up: beam(0, -1),
            down: beam(0, 1),
            left: across(-1),
            right: across(1),
            upright,
        }
    }

    fn joins(self, dx: i32, dy: i32) -> bool {
        match (dx, dy) {
            (0, -1) => self.up,
            (0, _) => self.down,
            (-1, _) => self.left,
            _ => self.right,
        }
    }
}

impl<'a> Frame<'a> {
    pub(crate) fn new(art: &'a Art, view: View, mut quads: Vec<Quad>, light: LightMap) -> Self {
        quads.clear();
        Self {
            view,
            ambient: 0.0,
            art,
            quads,
            light,
        }
    }

    /// Lights the picture: open sky of colour `sky`, the glow of the tiles, and `lamps`.
    pub fn light(&mut self, grid: &Grid, set: &TileSet, sky: [f32; 3], lamps: &[Lamp]) {
        let (first, last) = self.view.tiles();
        let from = first.offset(-LightMap::MARGIN, -LightMap::MARGIN);
        let side = |from: i32, to: i32| {
            usize::try_from(to - from + 1 + LightMap::MARGIN).expect("a view has a size")
        };
        let (width, height) = (side(from.x, last.x), side(from.y, last.y));
        self.light
            .compute(grid, set, from, width, height, sky, lamps);
    }

    /// Fills the whole picture, unlit, from `top` to `bottom`. Linear colours.
    pub fn backdrop(&mut self, top: [f32; 4], bottom: [f32; 4]) {
        let size = [self.view.size.0 as f32, self.view.size.1 as f32];
        self.quads.push(Quad {
            mid: size.map(|s| s / 2.0),
            size,
            uv: self.art.white(),
            top,
            bottom,
            turn: [1.0, 0.0],
            lit: 0.0,
            pad: 0.0,
        });
    }

    /// A plain rectangle in screen pixels, unlit. Linear colour.
    pub fn pixels(&mut self, min: Vec2, size: Vec2, color: [f32; 4]) {
        self.quads.push(Quad {
            mid: (min + size / 2.0).to_array(),
            size: size.to_array(),
            uv: self.art.white(),
            top: color,
            bottom: color,
            turn: [1.0, 0.0],
            lit: 0.0,
            pad: 0.0,
        });
    }

    /// A plain rectangle in the world, in tiles. Linear colour.
    pub fn rect(&mut self, min: DVec2, size: DVec2, color: [f32; 4], lit: f32) {
        let from = self.view.to_screen(min).round();
        let to = self.view.to_screen(min + size).round();
        self.pixels(from, to - from, color);
        if let Some(quad) = self.quads.last_mut() {
            quad.lit = lit;
        }
    }

    /// A straight line in the world, `width` tiles thick. Linear colour.
    pub fn line(&mut self, from: DVec2, to: DVec2, width: f64, color: [f32; 4], lit: f32) {
        let way = to - from;
        let long = way.length();
        if long == 0.0 {
            return;
        }
        let size = DVec2::new(long, width) * self.view.scale;
        self.quads.push(Quad {
            mid: self.view.to_screen(from.midpoint(to)).to_array(),
            size: size.as_vec2().to_array(),
            uv: self.art.white(),
            top: color,
            bottom: color,
            turn: (way / long).as_vec2().to_array(),
            lit,
            pad: 0.0,
        });
    }

    /// A sprite with its middle at `mid`, in tiles.
    pub fn sprite(&mut self, id: SpriteId, mid: DVec2, how: Sprite) {
        let Region { uv, size } = self.art.region(id);
        let pixel = self.view.scale / f64::from(self.art.tile()) * how.scale;
        let size = Vec2::new(size[0] as f32, size[1] as f32) * pixel as f32;
        let mut at = self.view.to_screen(mid);
        if how.turn == 0.0 {
            // Unturned art lands on whole pixels, so all of its pixels are equal.
            at = (at - size / 2.0).round() + size / 2.0;
        }
        let [u0, v0, u1, v1] = uv;
        let (sin, cos) = (libm::sin(how.turn), libm::cos(how.turn));
        self.quads.push(Quad {
            mid: at.to_array(),
            size: size.to_array(),
            uv: if how.flip { [u1, v0, u0, v1] } else { uv },
            top: how.tint,
            bottom: how.tint,
            turn: [cos as f32, sin as f32],
            lit: how.lit,
            pad: 0.0,
        });
    }

    /// Every visible tile and the walls behind them.
    pub fn tiles(&mut self, grid: &Grid, set: &TileSet) {
        let (first, last) = self.view.tiles();
        let bare = |pos: TilePos| !grid.solid(set, pos);
        for y in first.y..=last.y {
            for x in first.x..=last.x {
                let pos = TilePos::new(x, y);
                let Some(cell) = grid.get(pos) else {
                    continue;
                };
                let open = |dx, dy| bare(pos.offset(dx, dy));
                let solid = set.get(cell.front).shape == Shape::Solid;
                let hidden = solid && !(open(0, -1) || open(1, 0) || open(0, 1) || open(-1, 0));
                if self.art.is_beam(cell.back) && !hidden {
                    self.behind(grid, pos);
                    self.beam(grid, pos, cell.back, [BEAM, BEAM, BEAM, 1.0], 1.0);
                } else if cell.back != Kind::AIR && !hidden {
                    let wall = (cell.back, Kind::AIR);
                    let regions = self.art.tile_regions(wall, pos, |_, _| false);
                    for region in regions.into_iter().flatten() {
                        self.tile(pos, region, [WALL, WALL, WALL, 1.0], 1.0);
                    }
                }
                let regions = self.art.tile_regions((cell.front, cell.back), pos, open);
                for region in regions.into_iter().flatten() {
                    self.tile(pos, region, [1.0; 4], 1.0);
                }
            }
        }
    }

    /// The wall that goes on behind a post or a beam, as far as there is one beside it.
    fn behind(&mut self, grid: &Grid, pos: TilePos) {
        let art = self.art;
        let back = |pos| grid.get(pos).map_or(Kind::AIR, |cell| cell.back);
        let wall = |dx: i32, dy: i32| {
            let kinds = (1..=BEHIND).map(|i| back(pos.offset(dx * i, dy * i)));
            let mut kinds = kinds.skip_while(|&kind| art.is_beam(kind));
            kinds.next().filter(|&kind| kind != Kind::AIR)
        };
        let joints = Joints::of(art, grid, pos);
        for (x, y) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            let (beside, above) = (wall(2 * i32::from(x) - 1, 0), wall(0, 2 * i32::from(y) - 1));
            let kind = match (joints.upright, joints.left || joints.right) {
                (true, false) => beside,
                (false, true) => above,
                _ => beside.and(above),
            };
            let Some(kind) = kind else { continue };
            let regions = art.tile_regions((kind, Kind::AIR), pos, |_, _| false);
            for region in regions.into_iter().flatten() {
                self.quarter(pos, region, (x, y));
            }
        }
    }

    /// A post or a beam, which joins others beside it.
    fn beam(&mut self, grid: &Grid, pos: TilePos, kind: Kind, tint: [f32; 4], lit: f32) {
        let joints = Joints::of(self.art, grid, pos);
        let bare = |dx, dy| !joints.joins(dx, dy);
        let regions = self.art.tile_regions((kind, Kind::AIR), pos, bare);
        for region in regions.into_iter().flatten() {
            self.tile(pos, region, tint, lit);
        }
    }

    /// What a tile of `kind` would look like at `pos`, unlit and multiplied by the
    /// linear colour `tint`, to show where a block in hand goes.
    pub fn preview(
        &mut self,
        grid: &Grid,
        set: &TileSet,
        pos: TilePos,
        kind: Kind,
        tint: [f32; 4],
    ) {
        if self.art.is_beam(kind) {
            return self.beam(grid, pos, kind, tint, 0.0);
        }
        let open = |dx, dy| !grid.solid(set, pos.offset(dx, dy));
        let back = grid.get(pos).map_or(Kind::AIR, |cell| cell.back);
        let regions = self.art.tile_regions((kind, back), pos, open);
        for region in regions.into_iter().flatten() {
            self.tile(pos, region, tint, 0.0);
        }
    }

    /// Cracks over the half-dug tiles, from the first of `stages` to the last.
    pub fn cracks(&mut self, digs: &Digs, grid: &Grid, set: &TileSet, stages: &[SpriteId]) {
        let (first, last) = self.view.tiles();
        for (pos, done) in digs.iter(grid, set) {
            let seen = (first.x..=last.x).contains(&pos.x) && (first.y..=last.y).contains(&pos.y);
            // Small and not negative, so the casts are exact.
            let stage = (done * stages.len() as f64) as usize;
            if seen && let Some(&id) = stages.get(stage.min(stages.len().saturating_sub(1))) {
                self.sprite(id, pos.center(), Sprite::default());
            }
        }
    }

    /// A quarter of a wall's tile, on the right if `x` is 1 and below if `y` is.
    fn quarter(&mut self, pos: TilePos, region: Region, (x, y): (u8, u8)) {
        let [u0, v0, u1, v1] = region.uv;
        let half = |from: f32, to: f32, second: u8| {
            let middle = (from + to) / 2.0;
            if second == 1 {
                [middle, to]
            } else {
                [from, middle]
            }
        };
        let ([u0, u1], [v0, v1]) = (half(u0, u1, x), half(v0, v1, y));
        self.tile(pos, region, [WALL, WALL, WALL, 1.0], 1.0);
        if let Some(quad) = self.quads.last_mut() {
            quad.uv = [u0, v0, u1, v1];
            quad.size = quad.size.map(|side| side / 2.0);
            quad.mid[0] += quad.size[0] * (f32::from(x) - 0.5);
            quad.mid[1] += quad.size[1] * (f32::from(y) - 0.5);
        }
    }

    /// One tile's picture. Sprites taller or shorter than a tile hang from its top.
    fn tile(&mut self, pos: TilePos, region: Region, tint: [f32; 4], lit: f32) {
        let corner = DVec2::new(f64::from(pos.x), f64::from(pos.y));
        let pixel = (self.view.scale / f64::from(self.art.tile())) as f32;
        let size = Vec2::new(region.size[0] as f32, region.size[1] as f32) * pixel;
        self.quads.push(Quad {
            mid: (self.view.to_screen(corner) + size / 2.0).to_array(),
            size: size.to_array(),
            uv: region.uv,
            top: tint,
            bottom: tint,
            turn: [1.0, 0.0],
            lit,
            pad: 0.0,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::art::tests::{SHEET, set};
    use oxel_tiles::Cell;

    #[test]
    fn a_view_maps_pixels_and_tiles_both_ways() {
        let view = View::new((320, 180), DVec2::new(100.3, 50.7), 24);
        let middle = view.to_world(Vec2::new(160.0, 90.0));
        assert!(middle.distance(DVec2::new(100.3, 50.7)) < 0.05);
        let tile = view.to_screen(DVec2::new(101.0, 51.0));
        assert_eq!(tile, tile.round(), "tiles start on whole pixels");
        assert_eq!(view.to_world(tile), DVec2::new(101.0, 51.0));
        let (first, last) = view.tiles();
        // 13.3 by 7.5 tiles, starting partway into one.
        assert_eq!((last.x - first.x, last.y - first.y), (13, 8));
    }

    #[test]
    fn buried_walls_are_skipped() {
        let (set, art) = (set(), Art::from_ron(SHEET, &set()).unwrap());
        let grid = Grid::generate(9, 9, |p| Cell {
            front: Kind(u16::from(p != TilePos::new(4, 4))),
            back: Kind(1),
        });
        let view = View::new((72, 72), DVec2::splat(4.5), 8);
        let mut frame = Frame::new(&art, view, Vec::new(), LightMap::default());
        frame.tiles(&grid, &set);
        // 80 tiles, the hole's wall, the walls behind its four neighbours and
        // those behind the top row, which is open to the sky.
        assert_eq!(frame.quads.len(), 80 + 1 + 4 + 9);
    }

    #[test]
    fn posts_join_up_and_have_the_wall_behind_them() {
        let kinds = r#"[(name: "air", shape: Open), (name: "dirt"), (name: "gold"),
            (name: "ladder", shape: Ladder), (name: "ore"), (name: "post", shape: Open)]"#;
        let set = TileSet::new(ron::from_str(kinds).unwrap()).unwrap();
        let post = r#"tiles: { "post": Beams(shades: ["003000"], edge: "001000"),"#;
        let art = Art::from_ron(&SHEET.replace("tiles: {", post), &set).unwrap();
        // `#` is a wall and `|` a post or a beam.
        let rows = [
            "...........",
            ".|||||.||..",
            ".|###|.||..",
            ".|###|.||..",
            "...........",
        ];
        let grid = Grid::generate(11, 5, |p| Cell {
            front: Kind::AIR,
            back: match rows[p.y as usize].as_bytes()[p.x as usize] {
                b'#' => Kind(1),
                b'|' => Kind(5),
                _ => Kind::AIR,
            },
        });
        let joints = |x, y| {
            let joints = Joints::of(&art, &grid, TilePos::new(x, y));
            [joints.up, joints.right, joints.down, joints.left]
        };
        assert_eq!(joints(1, 1), [false, true, true, false], "a corner");
        assert_eq!(joints(3, 1), [false, true, false, true], "a beam");
        assert_eq!(joints(5, 2), [true, false, true, false], "a post");
        assert_eq!(joints(7, 2), [true, false, true, false], "two side by side");
        let view = View::new((88, 40), DVec2::new(5.5, 2.5), 8);
        let quads = |x: i32, y: i32| {
            let mut frame = Frame::new(&art, view, Vec::new(), LightMap::default());
            frame.tiles(&grid, &set);
            let from = Vec2::new((8 * x) as f32, (8 * y) as f32);
            let inside = |quad: &&Quad| {
                let away = Vec2::from(quad.mid) - from;
                away.min_element() > 0.0 && away.max_element() < 8.0
            };
            let inside = frame.quads.iter().filter(inside);
            inside.map(|quad| quad.size[0]).collect::<Vec<_>>()
        };
        assert_eq!(quads(3, 2), [8.0], "a wall");
        assert_eq!(quads(1, 2), [4.0, 4.0, 8.0], "half a wall behind the post");
        assert_eq!(quads(3, 1), [4.0, 4.0, 8.0], "and below the beam");
        assert_eq!(quads(7, 2), [8.0], "and none in the open");
    }

    #[test]
    fn a_preview_looks_like_the_tile_that_comes() {
        let (set, art) = (set(), Art::from_ron(SHEET, &set()).unwrap());
        let mut grid = Grid::generate(9, 9, |p| Cell {
            front: Kind(u16::from(p.y > 4)),
            back: Kind::AIR,
        });
        let view = View::new((72, 72), DVec2::splat(4.5), 8);
        let pos = TilePos::new(4, 4);
        let mut frame = Frame::new(&art, view, Vec::new(), LightMap::default());
        frame.preview(&grid, &set, pos, Kind(1), [1.0, 1.0, 1.0, 0.5]);
        frame.preview(&grid, &set, pos, Kind::AIR, [1.0; 4]);
        assert_eq!(frame.quads.len(), 1, "air has no picture");
        let shown = frame.quads[0];
        assert_eq!((shown.top[3], shown.lit), (0.5, 0.0));
        grid.set_front(pos, Kind(1));
        frame.tiles(&grid, &set);
        let there = |quad: &&Quad| (quad.mid, quad.uv) == (shown.mid, shown.uv);
        assert_eq!(frame.quads[1..].iter().filter(there).count(), 1);
    }
}
