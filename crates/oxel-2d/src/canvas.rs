//! An interface drawn like the rest of the picture: in whole art pixels.

use oxel_asset::FontData;
use oxel_tiles::glam::Vec2;
use oxel_ui::UiDrawList;

use crate::art::{Art, Region, SpriteId};
use crate::scene::Hud;

/// Draws in art pixels of its own size, counted from the top left. Later
/// things cover earlier ones. Colours are linear.
///
/// Get one from [`Hud::canvas`].
pub struct Canvas<'a> {
    list: &'a mut UiDrawList,
    font: &'a FontData,
    art: &'a Art,
    scale: i32,
    size: [i32; 2],
}

impl Hud<'_> {
    /// A canvas with `scale` screen pixels to each of its own.
    pub fn canvas(&mut self, scale: u32) -> Canvas<'_> {
        let scale = scale.clamp(1, 64);
        let side = |pixels: u32| (pixels / scale).min(1 << 16) as i32;
        Canvas {
            size: [side(self.view.size.0), side(self.view.size.1)],
            scale: scale as i32,
            list: self.list,
            font: self.font,
            art: self.art,
        }
    }
}

impl Canvas<'_> {
    /// The largest scale at which a picture of `size` pixels still has room
    /// for `least` art pixels, or 1 if none has.
    pub fn fit(size: (u32, u32), least: [u32; 2]) -> u32 {
        let across = size.0 / least[0].max(1);
        across.min(size.1 / least[1].max(1)).max(1)
    }

    /// How many art pixels fit across and down.
    pub fn size(&self) -> [i32; 2] {
        self.size
    }

    /// The art pixel at a point on the screen, such as one from
    /// [`crate::View::to_screen`].
    pub fn at(&self, screen: Vec2) -> [i32; 2] {
        let to = (screen / self.scale as f32).floor();
        [to.x as i32, to.y as i32]
    }

    /// Fills `[x, y, width, height]`. Nothing shows if a side is 0 or less.
    pub fn rect(&mut self, rect: [i32; 4], color: [f32; 4]) {
        // The atlas's white, so that it needs no other texture than sprites do.
        let white = self.art.white();
        self.quad(rect, white, color);
    }

    /// Draws a sprite with its top left corner at `at`, multiplied by `tint`.
    pub fn sprite(&mut self, sprite: SpriteId, at: [i32; 2], tint: [f32; 4]) {
        let Region { uv, size: [w, h] } = self.art.region(sprite);
        self.quad([at[0], at[1], w as i32, h as i32], uv, tint);
    }

    /// Covers `rect` with copies of a sprite, starting `from` pixels into it.
    pub fn tiled(&mut self, sprite: SpriteId, rect: [i32; 4], from: [i32; 2], tint: [f32; 4]) {
        let Region { uv, size } = self.art.region(sprite);
        let [w, h] = size.map(|side| side as i32);
        let [x, y, width, height] = rect;
        let texel = [(uv[2] - uv[0]) / w as f32, (uv[3] - uv[1]) / h as f32];
        let mut down = 0;
        while down < height {
            let v = (from[1] + down).rem_euclid(h);
            let tall = (h - v).min(height - down);
            let mut across = 0;
            while across < width {
                let u = (from[0] + across).rem_euclid(w);
                let wide = (w - u).min(width - across);
                let part = [
                    uv[0] + u as f32 * texel[0],
                    uv[1] + v as f32 * texel[1],
                    uv[0] + (u + wide) as f32 * texel[0],
                    uv[1] + (v + tall) as f32 * texel[1],
                ];
                self.quad([x + across, y + down, wide, tall], part, tint);
                across += wide;
            }
            down += tall;
        }
    }

    /// Writes one or more lines with the top of the first at `at`.
    pub fn text(&mut self, at: [i32; 2], text: &str, color: [f32; 4]) {
        let at = at.map(|side| (side * self.scale) as f32);
        self.list
            .push_text(self.font, text, at, self.scale as f32, color, None);
    }

    /// How wide `text` is.
    pub fn width(&self, text: &str) -> i32 {
        self.font.measure(text, 1.0)[0].round() as i32
    }

    fn quad(&mut self, [x, y, w, h]: [i32; 4], uv: [f32; 4], tint: [f32; 4]) {
        if w > 0 && h > 0 {
            let rect = [x, y, w, h].map(|side| (side * self.scale) as f32);
            self.list.push_icon(rect, uv, tint);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::art::tests::{SHEET, set};
    use crate::frame::View;
    use oxel_tiles::glam::DVec2;
    use oxel_ui::UiContext;

    #[test]
    fn it_takes_the_largest_whole_scale_that_fits() {
        for (size, want) in [
            ((640, 360), 1),
            ((1279, 720), 1),
            ((1280, 720), 2),
            ((1920, 1080), 3),
            ((1000, 2000), 1),
            ((3440, 1440), 4),
            ((320, 200), 1),
        ] {
            assert_eq!(Canvas::fit(size, [640, 360]), want, "{size:?}");
        }
    }

    #[test]
    fn copies_of_a_sprite_cover_a_rectangle_exactly() {
        let art = Art::from_ron(SHEET, &set()).unwrap();
        let (name, id) = (0..)
            .zip(art.atlas().icons.keys())
            .map(|(_, name)| (name.clone(), art.sprite(name).unwrap()))
            .next()
            .unwrap();
        let [w, h] = art.size(id).map(|side| side as i32);
        let mut list = UiDrawList::new();
        let mut hud = Hud {
            ui: &mut UiContext::new(),
            list: &mut list,
            font: &FontData::default_font(),
            art: &art,
            view: View::new((400, 300), DVec2::ZERO, 8),
        };
        let mut canvas = hud.canvas(2);
        assert_eq!(canvas.size(), [200, 150]);
        assert_eq!(canvas.at(Vec2::new(7.0, -1.0)), [3, -1]);
        // One whole copy, and part of one on every side.
        let rect = [10, 20, 2 * w, 2 * h];
        canvas.tiled(id, rect, [1, 1 - h], [1.0; 4]);
        let area: f32 = list
            .vertices
            .chunks(4)
            .map(|q| (q[2].pos[0] - q[0].pos[0]) * (q[2].pos[1] - q[0].pos[1]))
            .sum();
        assert_eq!(area, (2 * w * 2 * h * 4) as f32, "{name}");
        let whole = art.region(id).uv;
        for vertex in &list.vertices {
            assert!((20.0..=(20 + 4 * w) as f32).contains(&vertex.pos[0]));
            assert!((40.0..=(40 + 4 * h) as f32).contains(&vertex.pos[1]));
            assert!((whole[0]..=whole[2]).contains(&vertex.uv[0]));
            assert!((whole[1]..=whole[3]).contains(&vertex.uv[1]));
        }
    }
}
