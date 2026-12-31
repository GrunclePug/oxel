//! Text art: the sheet format, and the atlas it packs into.

use std::collections::BTreeMap;

use oxel_asset::UiAtlas;
use oxel_asset::icon::IconEntry;
use oxel_tiles::{Kind, Noise, Shape, TilePos, TileSet};
use serde::Deserialize;

/// Ground repeats after this many tiles each way, seamlessly.
const PATCH: usize = 4;
/// One picture per combination of open sides.
const MASKS: usize = 16;
/// The atlas's width.
const ATLAS: u32 = 1024;
/// The most pixels a side of a sprite or tile may have.
const MAX_SIDE: usize = 512;

/// Open sides of a tile, as bits.
const UP: usize = 1;
const RIGHT: usize = 2;
const DOWN: usize = 4;
const LEFT: usize = 8;

/// A game's art, as RON text.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sheet {
    /// Art pixels per side of a tile.
    pub tile: u32,
    /// What each character in a sprite's rows stands for: `rrggbb`,
    /// `rrggbbaa`, or nothing for a clear pixel.
    pub colors: BTreeMap<char, String>,
    /// Sprites by name, as rows of characters.
    pub sprites: BTreeMap<String, String>,
    /// How each kind of tile looks, by its name in the [`TileSet`].
    pub tiles: BTreeMap<String, TileLook>,
}

/// How a kind of tile looks.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum TileLook {
    /// Rough ground, drawn from its colours, with an outline where it meets open space.
    Ground {
        /// The body's colours, dark to light.
        shades: Vec<String>,
        /// The outline.
        edge: String,
        /// Colours of what grows on an open top, light to dark.
        #[serde(default)]
        top: Vec<String>,
        /// Colours of the lumps in it, dark to light, such as pebbles.
        #[serde(default)]
        lumps: Vec<String>,
    },
    /// Lumps in the ground that is behind the tile, such as an ore's. So one kind of
    /// tile looks right in every kind of rock.
    Ore {
        /// Their colours, dark to light.
        lumps: Vec<String>,
        /// The tile whose ground they are in where there is none behind them.
        rock: String,
    },
    /// Courses of bricks, each a little different.
    Bricks {
        /// Their colours, dark to light.
        shades: Vec<String>,
        /// What is between them.
        mortar: String,
    },
    /// Posts and beams, for the back of the world. They join others with this look: what
    /// goes up and down is a post with a head and a foot, what goes across is a beam, and
    /// where they meet is a joint.
    Beams {
        /// Their colours, dark to light.
        shades: Vec<String>,
        /// Their outline.
        edge: String,
        /// Whether they are braces between two rails, which one can see through, and not
        /// solid.
        #[serde(default)]
        braced: bool,
    },
    /// A sprite, the same everywhere.
    Sprite(String),
}

/// Errors in a sheet.
#[derive(Debug, thiserror::Error)]
pub enum ArtError {
    /// The text isn't a sheet.
    #[error("{0}")]
    Parse(#[from] ron::error::SpannedError),
    /// A colour isn't `rrggbb` or `rrggbbaa`.
    #[error("{0:?} isn't a colour like 8a5a2b")]
    Color(String),
    /// A sprite is empty, too large, or its rows differ in length.
    #[error("sprite {0:?} needs equal rows of 1 to {MAX_SIDE} pixels")]
    Rows(String),
    /// A sprite uses a character the sheet has no colour for.
    #[error("sprite {0:?} uses {1:?}, which has no colour")]
    Unknown(String, char),
    /// The tile side isn't usable.
    #[error("tiles of {0} pixels are outside 4 to 64")]
    Tile(u32),
    /// Ground has no shades.
    #[error("tile {0:?} needs at least one shade")]
    Shades(String),
    /// An ore's rock isn't a tile with ground.
    #[error("tile {0:?} lies in no kind of ground")]
    Rock(String),
    /// A tile the game has isn't in the sheet, or uses a missing sprite.
    #[error("tile {0:?} has no picture")]
    Missing(String),
    /// The art doesn't fit an atlas.
    #[error("the art needs an atlas {0} pixels tall")]
    Full(u32),
}

/// A sprite in an [`Art`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct SpriteId(usize);

/// Where a picture is in the atlas.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Region {
    pub uv: [f32; 4],
    pub size: [u32; 2],
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum TileArt {
    Clear,
    /// The first of `PATCH * PATCH * MASKS` regions, by row, column and mask.
    Ground(usize),
    /// The same for what goes over the ground behind it, or else over that of `rock`.
    Ore {
        first: usize,
        rock: Kind,
    },
    /// The first of `PATCH * PATCH` regions, by row and column.
    Bricks(usize),
    /// The first of `MASKS` regions, by the sides where nothing joins.
    Beams(usize),
    Sprite(usize),
}

/// A game's art, packed and ready to draw.
#[derive(Clone, Debug)]
pub struct Art {
    tile: u32,
    names: BTreeMap<String, SpriteId>,
    regions: Vec<Region>,
    tiles: Vec<TileArt>,
    atlas: UiAtlas,
}

type Rgba = [u8; 4];

/// A picture on its way into the atlas.
struct Picture {
    width: usize,
    pixels: Vec<Rgba>,
}

impl Picture {
    fn height(&self) -> usize {
        self.pixels.len() / self.width
    }
}

impl Art {
    /// Reads a sheet and packs it, with a picture for every tile of `set`
    /// except those whose shape is open and have none.
    ///
    /// # Errors
    ///
    /// Returns the first problem in the sheet.
    pub fn from_ron(text: &str, set: &TileSet) -> Result<Self, ArtError> {
        Self::new(&ron::from_str(text)?, set)
    }

    /// As [`Art::from_ron`], from a sheet already read.
    ///
    /// # Errors
    ///
    /// Returns the first problem in the sheet.
    pub fn new(sheet: &Sheet, set: &TileSet) -> Result<Self, ArtError> {
        if !(4..=64).contains(&sheet.tile) {
            return Err(ArtError::Tile(sheet.tile));
        }
        let mut colors = BTreeMap::new();
        for (&key, text) in &sheet.colors {
            let color = if text.is_empty() {
                [0; 4]
            } else {
                parse_color(text)?
            };
            colors.insert(key, color);
        }
        // Picture 0 is the white one behind plain rectangles.
        let mut pictures = vec![Picture {
            width: 3,
            pixels: vec![[255; 4]; 9],
        }];
        let mut names = BTreeMap::new();
        for (name, rows) in &sheet.sprites {
            names.insert(name.clone(), SpriteId(pictures.len()));
            pictures.push(sprite(name, rows, &colors)?);
        }
        let list = |colors: &[String]| {
            let colors = colors.iter().map(|color| parse_color(color));
            colors.collect::<Result<Vec<_>, _>>()
        };
        // Each name gets its own grain.
        let noise = |name: &str| {
            let bytes = name.bytes();
            bytes.fold(Noise::new(0), |n, b| n.fork(u64::from(b)))
        };
        let mut tiles = Vec::new();
        for (_, def) in set.iter() {
            tiles.push(match sheet.tiles.get(&def.name) {
                None if def.shape == Shape::Open => TileArt::Clear,
                None => return Err(ArtError::Missing(def.name.clone())),
                Some(TileLook::Sprite(sprite)) => {
                    let id = names.get(sprite);
                    TileArt::Sprite(id.ok_or_else(|| ArtError::Missing(def.name.clone()))?.0)
                }
                Some(TileLook::Ground {
                    shades,
                    edge,
                    top,
                    lumps,
                }) => {
                    let ground = Ground {
                        side: sheet.tile as usize,
                        shades: list(shades)?,
                        edge: parse_color(edge)?,
                        top: list(top)?,
                        lumps: list(lumps)?,
                        noise: noise(&def.name),
                    };
                    if ground.shades.is_empty() {
                        return Err(ArtError::Shades(def.name.clone()));
                    }
                    let first = pictures.len();
                    let patch = ground.patch();
                    for place in 0..PATCH * PATCH {
                        for mask in 0..MASKS {
                            pictures.push(ground.picture(&patch, place, mask));
                        }
                    }
                    TileArt::Ground(first)
                }
                Some(TileLook::Bricks { shades, mortar }) => {
                    let shades = list(shades)?;
                    if shades.is_empty() {
                        return Err(ArtError::Shades(def.name.clone()));
                    }
                    let first = pictures.len();
                    let (side, mortar) = (sheet.tile as usize, parse_color(mortar)?);
                    let patch = bricks(side, &shades, mortar, noise(&def.name));
                    pictures.extend((0..PATCH * PATCH).map(|place| cut(&patch, side, place)));
                    TileArt::Bricks(first)
                }
                Some(TileLook::Beams {
                    shades,
                    edge,
                    braced,
                }) => {
                    let shades = list(shades)?;
                    if shades.is_empty() {
                        return Err(ArtError::Shades(def.name.clone()));
                    }
                    let (first, edge) = (pictures.len(), parse_color(edge)?);
                    let side = sheet.tile as usize;
                    let masks = 0..MASKS;
                    pictures.extend(masks.map(|mask| beam(side, &shades, edge, *braced, mask)));
                    TileArt::Beams(first)
                }
                Some(TileLook::Ore { lumps, rock }) => {
                    let ground = |rock: &Kind| {
                        let look = sheet.tiles.get(&set.get(*rock).name);
                        matches!(look, Some(TileLook::Ground { .. }))
                    };
                    let rock = set.find(rock).filter(ground);
                    let rock = rock.ok_or_else(|| ArtError::Rock(def.name.clone()))?;
                    let (side, lumps) = (sheet.tile as usize, list(lumps)?);
                    if lumps.is_empty() {
                        return Err(ArtError::Shades(def.name.clone()));
                    }
                    let mut patch = vec![[0; 4]; (side * PATCH).pow(2)];
                    scatter(&mut patch, side * PATCH, &lumps, noise(&def.name));
                    let first = pictures.len();
                    for place in 0..PATCH * PATCH {
                        for mask in 0..MASKS {
                            pictures.push(ore(&patch, side, place, mask));
                        }
                    }
                    TileArt::Ore { first, rock }
                }
            });
        }
        let (mut atlas, regions) = pack(&pictures)?;
        atlas.icons = names
            .iter()
            .map(|(name, id)| {
                let Region { uv, size: [w, h] } = regions[id.0];
                let corner = |i: usize, side: u32| (uv[i] * side as f32).round() as u32;
                let rect = [corner(0, atlas.width), corner(1, atlas.height), w, h];
                (name.clone(), IconEntry { rect, uv })
            })
            .collect();
        Ok(Self {
            tile: sheet.tile,
            names,
            regions,
            tiles,
            atlas,
        })
    }

    /// Art pixels per side of a tile.
    pub fn tile(&self) -> u32 {
        self.tile
    }

    /// The sprite called `name`.
    ///
    /// # Errors
    ///
    /// Returns [`ArtError::Missing`] if the sheet doesn't have it.
    pub fn sprite(&self, name: &str) -> Result<SpriteId, ArtError> {
        let id = self.names.get(name).copied();
        id.ok_or_else(|| ArtError::Missing(name.into()))
    }

    /// A sprite's size in art pixels.
    pub fn size(&self, sprite: SpriteId) -> [u32; 2] {
        self.regions[sprite.0].size
    }

    /// The packed art. The interface draws sprites from it by name.
    pub fn atlas(&self) -> &UiAtlas {
        &self.atlas
    }

    pub(crate) fn region(&self, sprite: SpriteId) -> Region {
        self.regions[sprite.0]
    }

    pub(crate) fn white(&self) -> [f32; 4] {
        let [u0, v0, u1, v1] = self.regions[0].uv;
        let (u, v) = ((u0 + u1) / 2.0, (v0 + v1) / 2.0);
        [u, v, u, v]
    }

    /// Whether a kind of tile is a post or a beam.
    pub(crate) fn is_beam(&self, kind: Kind) -> bool {
        let art = self.tiles.get(usize::from(kind.0));
        matches!(art, Some(TileArt::Beams(_)))
    }

    /// The pictures for a tile with these neighbours, one over the other. `back` is what
    /// is behind it, and `open` says whether the tile `(dx, dy)` away leaves this side
    /// bare. For a beam that is where nothing joins it.
    pub(crate) fn tile_regions(
        &self,
        (kind, back): (Kind, Kind),
        pos: TilePos,
        open: impl Fn(i32, i32) -> bool,
    ) -> [Option<Region>; 2] {
        let art = |kind: Kind| self.tiles.get(usize::from(kind.0)).copied();
        let mask = || {
            [(0, -1, UP), (1, 0, RIGHT), (0, 1, DOWN), (-1, 0, LEFT)]
                .into_iter()
                .filter(|&(dx, dy, _)| open(dx, dy))
                .fold(0, |mask, (_, _, bit)| mask | bit)
        };
        // Below PATCH and not negative, so the casts are exact.
        let part = |i: i32| i.rem_euclid(PATCH as i32) as usize;
        let place = part(pos.y) * PATCH + part(pos.x);
        let cut = |first: usize| first + place * MASKS + mask();
        let ground = |kind: Kind| match art(kind) {
            Some(TileArt::Ground(first)) => Some(cut(first)),
            _ => None,
        };
        let indices = match art(kind) {
            None | Some(TileArt::Clear) => [None, None],
            Some(TileArt::Sprite(i)) => [Some(i), None],
            Some(TileArt::Ground(first)) => [Some(cut(first)), None],
            Some(TileArt::Bricks(first)) => [Some(first + place), None],
            Some(TileArt::Beams(first)) => [Some(first + mask()), None],
            Some(TileArt::Ore { first, rock }) => {
                [ground(back).or_else(|| ground(rock)), Some(cut(first))]
            }
        };
        indices.map(|index| index.map(|index| self.regions[index]))
    }
}

fn parse_color(text: &str) -> Result<Rgba, ArtError> {
    let bad = || ArtError::Color(text.into());
    if !matches!(text.len(), 6 | 8) || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(bad());
    }
    let byte = |i: usize| match text.get(i..i + 2) {
        Some(pair) => u8::from_str_radix(pair, 16).map_err(|_| bad()),
        None => Ok(255),
    };
    Ok([byte(0)?, byte(2)?, byte(4)?, byte(6)?])
}

fn sprite(name: &str, rows: &str, colors: &BTreeMap<char, Rgba>) -> Result<Picture, ArtError> {
    let rows: Vec<Vec<char>> = rows
        .lines()
        .map(|row| row.trim().chars().collect())
        .filter(|row: &Vec<char>| !row.is_empty())
        .collect();
    let width = rows.first().map_or(0, Vec::len);
    if width == 0
        || width > MAX_SIDE
        || rows.len() > MAX_SIDE
        || rows.iter().any(|row| row.len() != width)
    {
        return Err(ArtError::Rows(name.into()));
    }
    let pixels = rows
        .iter()
        .flatten()
        .map(|c| {
            let color = colors.get(c).copied();
            color.ok_or_else(|| ArtError::Unknown(name.into(), *c))
        })
        .collect::<Result<_, _>>()?;
    Ok(Picture { width, pixels })
}

/// The pixel `i` along a side and `d` in from it, given the last row or column.
type Inward = fn(i: usize, d: usize, last: usize) -> (usize, usize);

/// Draws rough ground from its colours.
struct Ground {
    side: usize,
    shades: Vec<Rgba>,
    edge: Rgba,
    top: Vec<Rgba>,
    lumps: Vec<Rgba>,
    noise: Noise,
}

impl Ground {
    /// The bare ground of a whole patch, whose opposite edges match.
    fn patch(&self) -> Vec<Rgba> {
        let n = self.side * PATCH;
        let mut pixels = Vec::with_capacity(n * n);
        for y in 0..n {
            for x in 0..n {
                // Two sizes of grain, wider than they are tall like settled earth.
                let grain = self.wrapped(0, x, y, n, 5, 3) * 0.5
                    + self.wrapped(1, x, y, n, 2, 2) * 0.25
                    + self.noise.fork(2).unit(x as i32, y as i32) * 0.25;
                // Noise bunches around a half; spread it over all the shades.
                let spread = ((grain - 0.5) * 1.7 + 0.5).clamp(0.0, 1.0);
                pixels.push(self.shades[pick(spread, self.shades.len())]);
            }
        }
        scatter(&mut pixels, n, &self.lumps, self.noise);
        pixels
    }

    /// Smooth noise in cells of about `wide` by `tall` pixels that repeats every `n` pixels.
    fn wrapped(&self, id: u64, x: usize, y: usize, n: usize, wide: usize, tall: usize) -> f64 {
        let noise = self.noise.fork(id);
        let along = |i: usize, cell: usize| {
            let cells = (n / cell).max(1);
            let at = i as f64 * cells as f64 / n as f64;
            let t = at.fract();
            // At most `n` cells, so the casts are exact.
            let first = at as usize;
            let second = (first + 1) % cells;
            (first as i32, second as i32, t * t * (3.0 - 2.0 * t))
        };
        let (x0, x1, tx) = along(x, wide);
        let (y0, y1, ty) = along(y, tall);
        let mix = |a: f64, b: f64, t: f64| a + (b - a) * t;
        let above = mix(noise.unit(x0, y0), noise.unit(x1, y0), tx);
        let below = mix(noise.unit(x0, y1), noise.unit(x1, y1), tx);
        mix(above, below, ty)
    }

    /// One tile cut out of the patch, with its open sides outlined.
    fn picture(&self, patch: &[Rgba], place: usize, mask: usize) -> Picture {
        let n = self.side;
        let noise = self.noise.fork(4 + place as u64);
        let unit = |salt: u64, x: usize, y: usize| noise.fork(salt).unit(x as i32, y as i32);
        let (left, top) = (place % PATCH * n, place / PATCH * n);
        let mut pixels: Vec<Rgba> = (0..n)
            .flat_map(|y| {
                let from = (top + y) * n * PATCH + left;
                patch[from..from + n].iter().copied()
            })
            .collect();
        let mut set = |x: usize, y: usize, color: Rgba| pixels[y * n + x] = color;
        let last = n - 1;
        // Rows and columns from each open side inwards.
        let sides: [(usize, Inward); 4] = [
            (DOWN, |i, d, last| (i, last - d)),
            (LEFT, |i, d, _| (d, i)),
            (RIGHT, |i, d, last| (last - d, i)),
            (UP, |i, d, _| (i, d)),
        ];
        let light = self.shades[self.shades.len() - 1];
        for (bit, at) in sides {
            if mask & bit == 0 {
                continue;
            }
            for i in 0..n {
                // Some of the outline is a pixel further in, which roughens the edge.
                let dent = usize::from(unit(3 + bit as u64, i, 0) < 0.3);
                if dent == 1 {
                    let (x, y) = at(i, 0, last);
                    set(x, y, [0; 4]);
                }
                let (x, y) = at(i, dent, last);
                set(x, y, self.edge);
                if bit == UP {
                    let (x, y) = at(i, dent + 1, last);
                    set(x, y, light);
                    for (d, &color) in self.top.iter().enumerate() {
                        let (x, y) = at(i, dent + d, last);
                        if y < n && (d + 1 < self.top.len() || unit(9, i, 0) < 0.55) {
                            set(x, y, color);
                        }
                    }
                }
            }
        }
        // Rounded outer corners.
        for (a, b, x, y) in [
            (UP, LEFT, 0, 0),
            (UP, RIGHT, last, 0),
            (DOWN, LEFT, 0, last),
            (DOWN, RIGHT, last, last),
        ] {
            if mask & a != 0 && mask & b != 0 {
                set(x, y, [0; 4]);
            }
        }
        Picture { width: n, pixels }
    }
}

/// Puts lumps of these colours, dark to light, all over a patch `n` pixels wide.
fn scatter(pixels: &mut [Rgba], n: usize, lumps: &[Rgba], noise: Noise) {
    let Some(last) = lumps.len().checked_sub(1) else {
        return;
    };
    for i in 0..n * n / 21 {
        let unit = |axis| noise.fork(3).unit(i as i32, axis);
        let (x, y) = (pick(unit(0), n), pick(unit(1), n));
        let wide = 1 + pick(unit(2), 2);
        for dy in 0..=1 {
            for dx in 0..=wide {
                let tone = match (dx, dy) {
                    (0, 0) => last,
                    (_, 0) => last / 2,
                    (d, _) if d < wide => last / 2,
                    _ => 0,
                };
                pixels[(y + dy) % n * n + (x + dx) % n] = lumps[tone];
            }
        }
    }
}

/// One tile cut out of a patch of lumps. They keep off its open sides, where the ground
/// below has its outline.
fn ore(patch: &[Rgba], side: usize, place: usize, mask: usize) -> Picture {
    let (left, top) = (place % PATCH * side, place / PATCH * side);
    let last = side - 1;
    let pixels = (0..side * side).map(|i| {
        let (x, y) = (i % side, i / side);
        let edge = mask & UP != 0 && y < 2
            || mask & DOWN != 0 && y == last
            || mask & LEFT != 0 && x == 0
            || mask & RIGHT != 0 && x == last;
        if edge {
            [0; 4]
        } else {
            patch[(top + y) * side * PATCH + left + x]
        }
    });
    Picture {
        width: side,
        pixels: pixels.collect(),
    }
}

/// A patch of bricks, whose opposite edges match. Each is as wide as a tile and half as
/// tall, with the mortar to its right and below, and every other course begins in the
/// middle of one.
fn bricks(side: usize, shades: &[Rgba], mortar: Rgba, noise: Noise) -> Vec<Rgba> {
    let n = side * PATCH;
    let tall = side / 2;
    let last = shades.len() - 1;
    (0..n * n)
        .map(|i| {
            let (x, y) = (i % n, i / n);
            let course = y / tall;
            let from = x + course % 2 * tall;
            let (brick, along, down) = (from / side % PATCH, from % side, y % tall);
            if along + 1 == side || down + 1 == tall {
                return mortar;
            }
            // Below n, so the casts are exact.
            let tone = noise.unit(brick as i32, course as i32);
            let grain = noise.fork(1).unit(x as i32, y as i32);
            let body = last / 2 + usize::from(tone > 0.75 && last > 2);
            shades[if down == 0 {
                last
            } else if along + 2 == side || grain < 0.07 {
                0
            } else {
                body
            }]
        })
        .collect()
}

/// One tile cut out of a patch as it is.
fn cut(patch: &[Rgba], side: usize, place: usize) -> Picture {
    let (left, top) = (place % PATCH * side, place / PATCH * side);
    let row = |y: usize| {
        let from = (top + y) * side * PATCH + left;
        patch[from..from + side].iter().copied()
    };
    Picture {
        width: side,
        pixels: (0..side).flat_map(row).collect(),
    }
}

/// One tile of a post or a beam, where `mask` has the sides that nothing joins. It is
/// drawn 8 pixels wide and scaled to the tile.
fn beam(side: usize, shades: &[Rgba], edge: Rgba, braced: bool, mask: usize) -> Picture {
    let joins = |bit| mask & bit == 0;
    let upright = joins(UP) || joins(DOWN) || !(joins(LEFT) || joins(RIGHT));
    let across = joins(LEFT) || joins(RIGHT);
    // Through a post or a beam from one side to the other: 0 is dark, 2 is light, 3 the
    // outline and 4 nothing.
    let shaft = |along: usize, over: usize| match (braced, over) {
        (false, 0 | 7) => 4,
        (false, 1 | 6) | (true, 0 | 7) => 3,
        (false, 2) | (true, 1) => 2,
        (false, 5) => 0,
        (true, 6) => 1,
        (false, _) => 1,
        // One brace goes over, and the next comes back.
        (true, over) if over == 2 + along.min(7 - along) => 1,
        (true, _) => 4,
    };
    // Its head and foot, counted from the end.
    let cap = |end: usize, over: usize| match (end, over) {
        (0 | 1, 0 | 7) | (2, 1..7) => 3,
        (2, _) => 4,
        (_, 6) => 0,
        (0, 1..4) => 2,
        (1, 5) => 0,
        _ => 1,
    };
    let tone = |x: usize, y: usize| {
        if upright && across {
            // The plate that they meet at. Outside it goes on whatever comes from there.
            let sides = [
                (y == 0, UP, x),
                (y == 7, DOWN, x),
                (x == 0, LEFT, y),
                (x == 7, RIGHT, y),
            ];
            let mut from = sides
                .into_iter()
                .filter(|&(at, bit, _)| at && joins(bit) && !braced);
            return match (x, y) {
                (6, 1) | (1, 6) => 1,
                (1..6, 1) | (1, 1..6) => 2,
                (2..7, 6) | (6, 2..7) => 0,
                (1..7, 1..7) => 1,
                _ => from.next().map_or(3, |(_, _, over)| shaft(0, over)),
            };
        }
        let (along, over, first, second) = if upright {
            (y, x, joins(UP), joins(DOWN))
        } else {
            (x, y, joins(LEFT), joins(RIGHT))
        };
        match along {
            0..3 if !first => cap(along, over),
            5..8 if !second => cap(7 - along, over),
            _ => shaft(along, over),
        }
    };
    let last = shades.len() - 1;
    let pixels = (0..side * side).map(|i| match tone(i % side * 8 / side, i / side * 8 / side) {
        0 => shades[0],
        1 => shades[last / 2],
        2 => shades[last],
        3 => edge,
        _ => [0; 4],
    });
    Picture {
        width: side,
        pixels: pixels.collect(),
    }
}

/// The part of `count` that `unit`, from 0 to 1, falls into.
fn pick(unit: f64, count: usize) -> usize {
    // Small and not negative, so the casts are exact.
    ((unit * count as f64) as usize).min(count - 1)
}

/// Packs pictures into rows of an atlas, tallest first, a clear pixel apart.
fn pack(pictures: &[Picture]) -> Result<(UiAtlas, Vec<Region>), ArtError> {
    let mut order: Vec<usize> = (0..pictures.len()).collect();
    order.sort_by_key(|&i| (std::cmp::Reverse(pictures[i].height()), i));
    let width = ATLAS as usize;
    let mut places = vec![(0, 0); pictures.len()];
    let (mut x, mut y, mut row) = (1, 1, 0);
    for i in order {
        let picture = &pictures[i];
        if x + picture.width + 1 > width {
            (x, y, row) = (1, y + row + 1, 0);
        }
        places[i] = (x, y);
        x += picture.width + 1;
        row = row.max(picture.height());
    }
    let height = u32::try_from((y + row + 1).next_power_of_two()).unwrap_or(u32::MAX);
    if height > 8192 {
        return Err(ArtError::Full(height));
    }
    let mut data = vec![0; width * height as usize * 4];
    let mut regions = Vec::with_capacity(pictures.len());
    for (picture, &(left, top)) in pictures.iter().zip(&places) {
        for (dy, line) in picture.pixels.chunks_exact(picture.width).enumerate() {
            let at = ((top + dy) * width + left) * 4;
            data[at..at + line.len() * 4].copy_from_slice(line.as_flattened());
        }
        let (w, h) = (picture.width, picture.height());
        let (aw, ah) = (ATLAS as f32, height as f32);
        regions.push(Region {
            uv: [
                left as f32 / aw,
                top as f32 / ah,
                (left + w) as f32 / aw,
                (top + h) as f32 / ah,
            ],
            // Sides are at most MAX_SIDE.
            size: [w as u32, h as u32],
        });
    }
    let atlas = UiAtlas {
        width: ATLAS,
        height,
        data,
        icons: BTreeMap::new(),
    };
    Ok((atlas, regions))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub const SHEET: &str = r#"Sheet(
        tile: 8,
        colors: {'.': "", '#': "ff0000", 'o': "00ff0080"},
        sprites: {"arrow": "
            #..
            ##.
            #o.
        ", "ladder": "
            #......#
            ########
        "},
        tiles: {
            "dirt": Ground(shades: ["604020", "705030"], edge: "201008", top: ["40c040"]),
            "gold": Ground(shades: ["606060"], edge: "202020", lumps: ["a08000", "ffe000"]),
            "ladder": Sprite("ladder"),
            "ore": Ore(lumps: ["0000ff"], rock: "gold"),
        },
    )"#;

    pub fn set() -> TileSet {
        TileSet::new(
            ron::from_str(
                r#"[(name: "air", shape: Open), (name: "dirt"), (name: "gold"),
                    (name: "ladder", shape: Ladder), (name: "ore")]"#,
            )
            .unwrap(),
        )
        .unwrap()
    }

    fn pixel(art: &Art, region: Region, x: u32, y: u32) -> [u8; 4] {
        let atlas = art.atlas();
        let left = (region.uv[0] * atlas.width as f32).round() as u32;
        let top = (region.uv[1] * atlas.height as f32).round() as u32;
        let i = (((top + y) * atlas.width + left + x) * 4) as usize;
        atlas.data[i..i + 4].try_into().unwrap()
    }

    #[test]
    fn sprites_keep_their_pixels() {
        let art = Art::from_ron(SHEET, &set()).unwrap();
        let arrow = art.sprite("arrow").unwrap();
        assert_eq!(art.size(arrow), [3, 3]);
        let region = art.region(arrow);
        assert_eq!(pixel(&art, region, 0, 0), [255, 0, 0, 255]);
        assert_eq!(pixel(&art, region, 1, 0), [0; 4]);
        assert_eq!(pixel(&art, region, 1, 2), [0, 255, 0, 128]);
        assert_eq!(art.atlas().size("arrow"), Some([3, 3]));
        assert!(matches!(art.sprite("bow"), Err(ArtError::Missing(_))));
    }

    #[test]
    fn ground_is_outlined_only_where_it_is_open() {
        let art = Art::from_ron(SHEET, &set()).unwrap();
        let at = |x, open: bool| {
            let kinds = (Kind(1), Kind::AIR);
            let [region, over] = art.tile_regions(kinds, TilePos::new(x, 0), |_, _| open);
            assert_eq!(over, None);
            region.unwrap()
        };
        for x in 0..20 {
            for y in 0..8 {
                for px in 0..8 {
                    let inside = pixel(&art, at(x, false), px, y);
                    assert!(matches!(inside, [0x60 | 0x70, ..]), "{inside:?}");
                }
            }
            assert_eq!(pixel(&art, at(x, true), 0, 0), [0; 4], "rounded corner");
        }
        assert_eq!(
            art.tile_regions((Kind::AIR, Kind(1)), TilePos::new(0, 0), |_, _| true),
            [None, None]
        );
        assert_eq!(at(1, false), at(1 + PATCH as i32, false));
        assert_ne!(at(1, false), at(2, false));
    }

    #[test]
    fn ore_lies_in_the_ground_behind_it() {
        let art = Art::from_ron(SHEET, &set()).unwrap();
        let (dirt, gold, ore) = (Kind(1), Kind(2), Kind(4));
        let look = |kinds, open: bool| art.tile_regions(kinds, TilePos::new(1, 0), |_, _| open);
        for open in [false, true] {
            let ground = |kind| look((kind, Kind::AIR), open)[0];
            let [below, over] = look((ore, dirt), open);
            assert_eq!(below, ground(dirt));
            assert_eq!(look((ore, gold), open), [ground(gold), over]);
            assert_eq!(
                look((ore, Kind::AIR), open)[0],
                ground(gold),
                "its own rock"
            );
            assert_eq!(
                look((ore, Kind(3)), open)[0],
                ground(gold),
                "a ladder is none"
            );
            // Only lumps, and none on the outline.
            let mut lumps = 0;
            for x in 0..PATCH as i32 {
                let [_, over] = art.tile_regions((ore, dirt), TilePos::new(x, 0), |_, _| open);
                for i in 0..64 {
                    let color = pixel(&art, over.unwrap(), i % 8, i / 8);
                    assert!([[0; 4], [0, 0, 0xff, 255]].contains(&color), "{color:?}");
                    lumps += usize::from(color[3] > 0);
                    assert!(!open || i >= 8 || color[3] == 0);
                }
            }
            assert!((10..200).contains(&lumps), "{lumps}");
        }
    }

    /// The sheet with bricks and posts, and what is in their pictures.
    #[test]
    fn bricks_and_beams_are_drawn_from_their_colours() {
        let extra = r#"
            "wall": Bricks(shades: ["300000", "600000", "900000"], mortar: "100000"),
            "post": Beams(shades: ["003000", "006000", "009000"], edge: "001000"),
            "truss": Beams(shades: ["003000", "009000"], edge: "001000", braced: true),
        },
    )"#;
        let sheet = SHEET.replace("        },\n    )", extra);
        let kinds = r#"[(name: "air", shape: Open), (name: "dirt"), (name: "gold"),
            (name: "ladder", shape: Ladder), (name: "ore"), (name: "wall"),
            (name: "post", shape: Open), (name: "truss", shape: Open)]"#;
        let set = TileSet::new(ron::from_str(kinds).unwrap()).unwrap();
        let art = Art::from_ron(&sheet, &set).unwrap();
        let look = |kind: u16, x, bare: &dyn Fn(i32, i32) -> bool| {
            let kinds = (Kind(kind), Kind::AIR);
            art.tile_regions(kinds, TilePos::new(x, 0), bare)[0].unwrap()
        };
        let rows = |region| {
            let row = |y| {
                (0..8)
                    .map(|x| pixel(&art, region, x, y)[..2].to_vec())
                    .collect()
            };
            (0..8).map(row).collect::<Vec<Vec<_>>>()
        };
        // Bricks have no outline, repeat with the patch, and have mortar below each course.
        let bricks = rows(look(5, 1, &|_, _| true));
        assert_eq!(bricks, rows(look(5, 1 + PATCH as i32, &|_, _| false)));
        for y in [3, 7] {
            assert!(bricks[y].iter().all(|pixel| pixel[0] == 0x10), "{y}");
        }
        assert!(bricks[0][..7].iter().all(|pixel| pixel[0] == 0x90));
        assert!(!art.is_beam(Kind(5)) && art.is_beam(Kind(6)) && art.is_beam(Kind(7)));
        // A post fits onto the next one, and a beam onto the one beside it.
        for kind in [6, 7] {
            let post = rows(look(kind, 0, &|dx, _| dx != 0));
            assert_eq!(post[0], post[7], "{kind}");
            let beam = rows(look(kind, 0, &|_, dy| dy != 0));
            assert!((0..8).all(|y| beam[y][0] == beam[y][7]), "{kind}");
            assert_eq!(
                post[0],
                (0..8).map(|y| beam[y][0].clone()).collect::<Vec<_>>()
            );
            // One can see through a truss and past a post, but not through their ends.
            let clear = |rows: &[Vec<Vec<u8>>]| rows.iter().flatten().filter(|p| p[1] == 0).count();
            assert!(clear(&post) >= 16, "{kind}");
            let foot = rows(look(kind, 0, &|dx, dy| dx != 0 || dy == 1));
            assert_eq!(foot[0], post[0]);
            assert_eq!(clear(&foot[6..]), 0, "{kind}");
        }
    }

    #[test]
    fn mistakes_are_named() {
        for (from, to, want) in [
            ("tile: 8", "tile: 2", "tiles of 2 pixels"),
            ("ff0000", "ff00", "\"ff00\" isn't a colour"),
            ("ff0000", "ffé00", "isn't a colour"),
            ("##.", "##", "sprite \"arrow\" needs equal rows"),
            ("##.", "#?.", "sprite \"arrow\" uses '?'"),
            ("\"dirt\":", "\"mud\":", "tile \"dirt\" has no picture"),
            ("Sprite(\"ladder\")", "Sprite(\"rope\")", "tile \"ladder\""),
            ("[\"606060\"]", "[]", "\"gold\" needs at least one shade"),
            (
                "rock: \"gold\"",
                "rock: \"ladder\"",
                "tile \"ore\" lies in no",
            ),
            ("rock: \"gold\"", "rock: \"mud\"", "tile \"ore\" lies in no"),
            ("[\"0000ff\"]", "[]", "\"ore\" needs at least one shade"),
            ("tiles:", "tile_set:", "Unexpected field"),
        ] {
            let text = SHEET.replacen(from, to, 1);
            let error = Art::from_ron(&text, &set()).unwrap_err().to_string();
            assert!(error.contains(want), "{to}: {error}");
        }
    }
}
