//! Display-resolution draw commands for the UI pass.

use bytemuck::{Pod, Zeroable};
use oxel_asset::texture::srgb_to_linear;
use oxel_asset::{AnimId, BodyId, FontData, ModelId};
use oxel_core::Garments;

/// A static model attached to a named bone of a [`PortraitSubject`].
#[derive(Clone, Debug, PartialEq)]
pub struct PortraitAttachment {
    /// Static model to render on the bone.
    pub model: ModelId,
    /// Target bone name on the portrait body (e.g. `"pelvis"`, `"hand_r"`).
    pub bone: String,
    /// Local offset from the bone origin, in metres.
    pub pos: [f32; 3],
    /// Local rotation quaternion `[x, y, z, w]` relative to the bone.
    pub rot: [f32; 4],
    /// Uniform scale multiplier.
    pub scale: f32,
}

/// Describes the skinned character to render into the cached offscreen studio portrait texture.
#[derive(Clone, Debug, PartialEq)]
pub struct PortraitSubject {
    /// Skinned body asset to render.
    pub body: BodyId,
    /// Optional idle animation clip (sampled at tick 0); `None` draws rest pose.
    pub anim: Option<AnimId>,
    /// Garment bitmask (`None` uses the body's default outfit).
    pub garments: Option<Garments>,
    /// Whether the right arm holds an item in the studio pose.
    pub hold: bool,
    /// Static models attached to bones (satchel, carried weapon/tool, etc.).
    pub attachments: Vec<PortraitAttachment>,
}

/// Converts an 8-bit sRGB color `(r, g, b, a)` into linear RGBA for [`UiDrawList`].
///
/// The UI pass renders into an sRGB target, so passing sRGB bytes through this
/// helper preserves exact authored colors.
pub fn srgb_rgba(r: u8, g: u8, b: u8, a: u8) -> [f32; 4] {
    [
        srgb_to_linear(r) as f32,
        srgb_to_linear(g) as f32,
        srgb_to_linear(b) as f32,
        f32::from(a) / 255.0,
    ]
}

/// Converts an opaque 8-bit sRGB color `(r, g, b)` into linear RGBA with alpha `1.0`.
pub fn srgb_rgb(r: u8, g: u8, b: u8) -> [f32; 4] {
    srgb_rgba(r, g, b, 255)
}

/// A single 2D UI vertex.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable, PartialEq)]
pub struct UiVertex {
    /// Screen position `[x, y]` in display pixels from top-left (0, 0).
    pub pos: [f32; 2],
    /// Normalized UV coordinates `[u, v]` in the selected texture atlas.
    pub uv: [f32; 2],
    /// Linear RGBA color `[r, g, b, a]`.
    pub color: [f32; 4],
    /// Texture selector: `0` = font/solid atlas, `1` = UI icon atlas, `2` = live portrait.
    pub tex: u32,
}

/// A contiguous index range sharing one scissor clip rectangle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UiBatch {
    /// First index in [`UiDrawList::indices`].
    pub index_start: u32,
    /// Number of indices in this draw call.
    pub index_count: u32,
    /// Optional scissor rectangle `[x, y, width, height]` in display pixels.
    pub clip: Option<[u32; 4]>,
}

/// An immediate-mode draw list accumulating 2D vertices, indices, and scissor batches.
#[derive(Clone, Debug, PartialEq)]
pub struct UiDrawList {
    /// Vertices to draw.
    pub vertices: Vec<UiVertex>,
    /// Triangle indices into `vertices`.
    pub indices: Vec<u32>,
    /// Batches sharing scissor rectangles, covering `indices` in order.
    pub batches: Vec<UiBatch>,
    /// UV coordinates of the solid white pixel in the font atlas.
    pub white_uv: [f32; 4],
    /// Active scissor stack as `[x0, y0, x1, y1]` in display pixels.
    clip_stack: Vec<[i32; 4]>,
    /// Optional 3D studio portrait subject to render and cache before this UI pass.
    pub portrait: Option<PortraitSubject>,
}

impl Default for UiDrawList {
    fn default() -> Self {
        Self {
            vertices: Vec::new(),
            indices: Vec::new(),
            batches: Vec::new(),
            // Block 0 in built-in 128x128 atlas: pixel (2, 2) is pure white
            white_uv: [2.0 / 128.0, 2.0 / 128.0, 3.0 / 128.0, 3.0 / 128.0],
            clip_stack: Vec::new(),
            portrait: None,
        }
    }
}

impl UiDrawList {
    /// Creates a new empty draw list using default white UVs.
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a new draw list with specific white UV coordinates.
    pub fn with_white_uv(white_uv: [f32; 4]) -> Self {
        Self {
            vertices: Vec::new(),
            indices: Vec::new(),
            batches: Vec::new(),
            white_uv,
            clip_stack: Vec::new(),
            portrait: None,
        }
    }

    /// Clears all vertices, indices, batches, clip state, and portrait request.
    pub fn clear(&mut self) {
        self.vertices.clear();
        self.indices.clear();
        self.batches.clear();
        self.clip_stack.clear();
        self.portrait = None;
    }

    /// Requests the renderer to prepare (or reuse cached) studio portrait texture for `subject`.
    pub fn set_portrait(&mut self, subject: Option<PortraitSubject>) {
        self.portrait = subject;
    }

    /// Whether any geometry has been recorded.
    pub fn is_empty(&self) -> bool {
        self.indices.is_empty()
    }

    /// The number of triangle indices queued.
    pub fn len(&self) -> usize {
        self.indices.len()
    }

    /// Pushes a scissor clip rectangle `[x, y, width, height]`, intersected with
    /// any outer active clip rectangle.
    pub fn push_clip(&mut self, rect: [f32; 4]) {
        let x0 = rect[0].floor() as i32;
        let y0 = rect[1].floor() as i32;
        let x1 = (rect[0] + rect[2]).ceil() as i32;
        let y1 = (rect[1] + rect[3]).ceil() as i32;
        let clipped = if let Some(&[px0, py0, px1, py1]) = self.clip_stack.last() {
            [x0.max(px0), y0.max(py0), x1.min(px1), y1.min(py1)]
        } else {
            [x0, y0, x1, y1]
        };
        self.clip_stack.push(clipped);
    }

    /// Pops the most recent scissor clip rectangle.
    pub fn pop_clip(&mut self) {
        self.clip_stack.pop();
    }

    /// Returns the active scissor clip rectangle as `[x, y, width, height]`, if any.
    pub fn current_clip(&self) -> Option<[f32; 4]> {
        self.clip_stack.last().map(|&[x0, y0, x1, y1]| {
            [
                x0 as f32,
                y0 as f32,
                (x1 - x0).max(0) as f32,
                (y1 - y0).max(0) as f32,
            ]
        })
    }

    /// Returns the active scissor rect, or `Err(())` when the active clip is empty.
    fn active_clip(&self) -> Result<Option<[u32; 4]>, ()> {
        let Some(&[x0, y0, x1, y1]) = self.clip_stack.last() else {
            return Ok(None);
        };
        let cx0 = x0.max(0);
        let cy0 = y0.max(0);
        if x1 <= cx0 || y1 <= cy0 {
            return Err(());
        }
        Ok(Some([
            u32::try_from(cx0).unwrap_or(0),
            u32::try_from(cy0).unwrap_or(0),
            u32::try_from(x1 - cx0).unwrap_or(0),
            u32::try_from(y1 - cy0).unwrap_or(0),
        ]))
    }

    fn push_quad_raw(&mut self, rect: [f32; 4], uv: [f32; 4], colors: [[f32; 4]; 4], tex: u32) {
        let Ok(clip) = self.active_clip() else {
            return;
        };
        let (x, y) = (rect[0].round(), rect[1].round());
        let (w, h) = (
            (rect[0] + rect[2]).round() - x,
            (rect[1] + rect[3]).round() - y,
        );
        let [u0, v0, u1, v1] = uv;
        let base = u32::try_from(self.vertices.len()).expect("fits in u32");
        let index_start = u32::try_from(self.indices.len()).expect("fits in u32");

        self.vertices.extend_from_slice(&[
            UiVertex {
                pos: [x, y],
                uv: [u0, v0],
                color: colors[0],
                tex,
            },
            UiVertex {
                pos: [x + w, y],
                uv: [u1, v0],
                color: colors[1],
                tex,
            },
            UiVertex {
                pos: [x + w, y + h],
                uv: [u1, v1],
                color: colors[2],
                tex,
            },
            UiVertex {
                pos: [x, y + h],
                uv: [u0, v1],
                color: colors[3],
                tex,
            },
        ]);

        self.indices
            .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);

        if let Some(last) = self.batches.last_mut()
            && last.clip == clip
            && last.index_start + last.index_count == index_start
        {
            last.index_count += 6;
        } else {
            self.batches.push(UiBatch {
                index_start,
                index_count: 6,
                clip,
            });
        }
    }

    /// Pushes a textured rectangle `rect: [x, y, width, height]` with `uv: [u0, v0, u1, v1]`
    /// sampled from the font/solid atlas.
    /// Edges snap to whole display pixels, so a glyph's texels map onto
    /// pixels evenly wherever the layout put it.
    pub fn push_quad(&mut self, rect: [f32; 4], uv: [f32; 4], color: [f32; 4]) {
        self.push_quad_raw(rect, uv, [color; 4], 0);
    }

    /// Pushes an icon rectangle `rect: [x, y, width, height]` with `uv: [u0, v0, u1, v1]`
    /// sampled from the UI icon atlas and multiplied by `tint`.
    pub fn push_icon(&mut self, rect: [f32; 4], uv: [f32; 4], tint: [f32; 4]) {
        self.push_quad_raw(rect, uv, [tint; 4], 1);
    }

    /// Pushes a rectangle sampling the cached offscreen studio portrait texture (`uv: [u0, v0, u1, v1]`).
    pub fn push_portrait(&mut self, rect: [f32; 4], uv: [f32; 4], tint: [f32; 4]) {
        self.push_quad_raw(rect, uv, [tint; 4], 2);
    }

    /// Pushes a solid colored rectangle `rect: [x, y, width, height]`.
    pub fn push_rect(&mut self, rect: [f32; 4], color: [f32; 4]) {
        self.push_quad(rect, self.white_uv, color);
    }

    /// Pushes a horizontal linear gradient rectangle from `left` to `right`.
    pub fn push_gradient_h(&mut self, rect: [f32; 4], left: [f32; 4], right: [f32; 4]) {
        self.push_quad_raw(rect, self.white_uv, [left, right, right, left], 0);
    }

    /// Pushes a vertical linear gradient rectangle from `top` to `bottom`.
    pub fn push_gradient_v(&mut self, rect: [f32; 4], top: [f32; 4], bottom: [f32; 4]) {
        self.push_quad_raw(rect, self.white_uv, [top, top, bottom, bottom], 0);
    }

    /// Pushes a 1px or thicker rectangle outline.
    pub fn push_rect_outline(&mut self, rect: [f32; 4], thickness: f32, color: [f32; 4]) {
        let [x, y, w, h] = rect;
        let t = thickness;
        // Top
        self.push_rect([x, y, w, t], color);
        // Bottom
        self.push_rect([x, y + h - t, w, t], color);
        // Left
        self.push_rect([x, y + t, t, (h - 2.0 * t).max(0.0)], color);
        // Right
        self.push_rect([x + w - t, y + t, t, (h - 2.0 * t).max(0.0)], color);
    }

    /// Pushes a 9-patch frame dividing `rect` into 9 slices.
    ///
    /// `patch_uv`: `[u0, v0, u1, v1]` of the patch in the atlas.
    /// `border_px`: `[left, top, right, bottom]` border thicknesses in atlas pixels.
    /// `atlas_size`: `[atlas_w, atlas_h]` total atlas dimensions.
    pub fn push_nine_patch(
        &mut self,
        rect: [f32; 4],
        patch_uv: [f32; 4],
        border_px: [f32; 4],
        atlas_size: [f32; 2],
        color: [f32; 4],
    ) {
        let [x, y, w, h] = rect;
        let [u0, v0, u1, v1] = patch_uv;
        let [bl, bt, br, bb] = border_px;
        let [aw, ah] = atlas_size;

        let du_left = bl / aw;
        let dv_top = bt / ah;
        let du_right = br / aw;
        let dv_bottom = bb / ah;

        let xs = [x, x + bl, (x + w - br).max(x + bl), x + w];
        let ys = [y, y + bt, (y + h - bb).max(y + bt), y + h];

        let us = [u0, u0 + du_left, (u1 - du_right).max(u0 + du_left), u1];
        let vs = [v0, v0 + dv_top, (v1 - dv_bottom).max(v0 + dv_top), v1];

        for r in 0..3 {
            for c in 0..3 {
                let qw = xs[c + 1] - xs[c];
                let qh = ys[r + 1] - ys[r];
                if qw > 0.0 && qh > 0.0 {
                    self.push_quad(
                        [xs[c], ys[r], qw, qh],
                        [us[c], vs[r], us[c + 1], vs[r + 1]],
                        color,
                    );
                }
            }
        }
    }

    /// Pushes rendered text using `font` at `pos: [x, y]` with `scale`.
    pub fn push_text(
        &mut self,
        font: &FontData,
        text: &str,
        pos: [f32; 2],
        scale: f32,
        color: [f32; 4],
        max_width: Option<f32>,
    ) {
        let layout = font.layout(text, scale, max_width);
        for g in layout.glyphs {
            self.push_quad(
                [pos[0] + g.rect[0], pos[1] + g.rect[1], g.rect[2], g.rect[3]],
                g.uv,
                color,
            );
        }
    }

    /// Pushes text with a 1px drop shadow behind it (useful for badges over icons).
    #[expect(clippy::too_many_arguments, reason = "explicit text parameters")]
    pub fn push_text_shadow(
        &mut self,
        font: &FontData,
        text: &str,
        pos: [f32; 2],
        scale: f32,
        color: [f32; 4],
        shadow: [f32; 4],
        max_width: Option<f32>,
    ) {
        let layout = font.layout(text, scale, max_width);
        for g in &layout.glyphs {
            self.push_quad(
                [
                    pos[0] + g.rect[0] + 1.0,
                    pos[1] + g.rect[1] + 1.0,
                    g.rect[2],
                    g.rect[3],
                ],
                g.uv,
                shadow,
            );
        }
        for g in layout.glyphs {
            self.push_quad(
                [pos[0] + g.rect[0], pos[1] + g.rect[1], g.rect[2], g.rect[3]],
                g.uv,
                color,
            );
        }
    }

    /// Pushes a progress / status bar (e.g. health or stamina).
    pub fn push_progress_bar(
        &mut self,
        rect: [f32; 4],
        progress: f32,
        bg_color: [f32; 4],
        fill_color: [f32; 4],
        border_color: [f32; 4],
    ) {
        let [x, y, w, h] = rect;
        // Background
        self.push_rect(rect, bg_color);
        // Fill
        let pad = 1.0;
        let inner_w = (w - pad * 2.0).max(0.0) * progress.clamp(0.0, 1.0);
        let inner_h = (h - pad * 2.0).max(0.0);
        if inner_w > 0.0 && inner_h > 0.0 {
            self.push_rect([x + pad, y + pad, inner_w, inner_h], fill_color);
        }
        // Border
        self.push_rect_outline(rect, 1.0, border_color);
    }

    /// Pushes a clean centered HUD crosshair with arms and a center gap.
    pub fn push_crosshair(
        &mut self,
        center: [f32; 2],
        radius: f32,
        thickness: f32,
        gap: f32,
        color: [f32; 4],
    ) {
        let [cx, cy] = center;
        let half_t = thickness * 0.5;
        let arm_len = (radius - gap).max(0.0);
        if arm_len <= 0.0 {
            return;
        }

        // Left arm
        self.push_rect([cx - radius, cy - half_t, arm_len, thickness], color);
        // Right arm
        self.push_rect([cx + gap, cy - half_t, arm_len, thickness], color);
        // Top arm
        self.push_rect([cx - half_t, cy - radius, thickness, arm_len], color);
        // Bottom arm
        self.push_rect([cx - half_t, cy + gap, thickness, arm_len], color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draw_list_quad_and_rect() {
        let mut list = UiDrawList::new();
        assert!(list.is_empty());
        list.push_rect([10.0, 20.0, 100.0, 50.0], [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(list.vertices.len(), 4);
        assert_eq!(list.indices.len(), 6);
        assert_eq!(list.vertices[0].pos, [10.0, 20.0]);
        assert_eq!(list.vertices[2].pos, [110.0, 70.0]);
    }

    #[test]
    fn draw_list_nine_patch() {
        let mut list = UiDrawList::new();
        list.push_nine_patch(
            [0.0, 0.0, 100.0, 100.0],
            [0.0, 0.0, 1.0, 1.0],
            [10.0, 10.0, 10.0, 10.0],
            [128.0, 128.0],
            [1.0, 1.0, 1.0, 1.0],
        );
        // 9 quads = 36 vertices, 54 indices
        assert_eq!(list.vertices.len(), 36);
        assert_eq!(list.indices.len(), 54);
    }

    #[test]
    fn draw_list_progress_bar_and_crosshair() {
        let mut list = UiDrawList::new();
        list.push_progress_bar(
            [0.0, 0.0, 100.0, 10.0],
            0.5,
            [0.1, 0.1, 0.1, 1.0],
            [0.0, 1.0, 0.0, 1.0],
            [1.0, 1.0, 1.0, 1.0],
        );
        assert!(!list.is_empty());

        let mut ch_list = UiDrawList::new();
        ch_list.push_crosshair([100.0, 100.0], 8.0, 2.0, 3.0, [1.0, 1.0, 1.0, 1.0]);
        // 4 arms = 4 quads = 16 vertices, 24 indices
        assert_eq!(ch_list.vertices.len(), 16);
        assert_eq!(ch_list.indices.len(), 24);
    }

    #[test]
    fn draw_list_text() {
        let font = FontData::default_font();
        let mut list = UiDrawList::new();
        list.push_text(&font, "TEST", [10.0, 10.0], 1.0, [1.0, 1.0, 1.0, 1.0], None);
        // 4 chars = 4 quads = 16 vertices, 24 indices
        assert_eq!(list.vertices.len(), 16);
        assert_eq!(list.indices.len(), 24);
    }

    #[test]
    fn quads_snap_to_whole_pixels() {
        let font = FontData::default_font();
        let mut list = UiDrawList::new();
        // A centred origin on half a pixel, as an odd window width gives.
        list.push_text(&font, "AB", [10.5, 20.5], 2.0, [1.0; 4], None);
        for v in &list.vertices {
            assert_eq!(v.pos[0].fract(), 0.0, "{:?}", v.pos);
            assert_eq!(v.pos[1].fract(), 0.0, "{:?}", v.pos);
        }
        // Every glyph keeps its exact 16x32 size at scale 2.
        assert_eq!(list.vertices[2].pos[0] - list.vertices[0].pos[0], 16.0);
        assert_eq!(list.vertices[2].pos[1] - list.vertices[0].pos[1], 32.0);
        assert_eq!(list.vertices[4].pos[0] - list.vertices[0].pos[0], 16.0);
    }

    #[test]
    fn clip_batches_and_gradients_and_icons() {
        let mut list = UiDrawList::new();
        list.push_gradient_h(
            [0.0, 0.0, 100.0, 20.0],
            [0.2, 0.1, 0.05, 1.0],
            [0.5, 0.3, 0.2, 1.0],
        );
        assert_eq!(list.batches.len(), 1);
        assert_eq!(list.batches[0].clip, None);
        assert_eq!(list.vertices[0].color, [0.2, 0.1, 0.05, 1.0]);
        assert_eq!(list.vertices[1].color, [0.5, 0.3, 0.2, 1.0]);
        assert_eq!(list.vertices[0].tex, 0);

        list.push_clip([10.0, 20.0, 80.0, 60.0]);
        list.push_icon([15.0, 25.0, 32.0, 32.0], [0.0, 0.0, 0.5, 0.5], [1.0; 4]);
        assert_eq!(list.batches.len(), 2);
        assert_eq!(list.batches[1].clip, Some([10, 20, 80, 60]));
        assert_eq!(list.vertices[4].tex, 1);

        // Nested clip intersects outer clip.
        list.push_clip([50.0, 40.0, 100.0, 100.0]);
        list.push_rect([50.0, 40.0, 10.0, 10.0], [1.0; 4]);
        assert_eq!(list.batches.len(), 3);
        assert_eq!(list.batches[2].clip, Some([50, 40, 40, 40]));

        // Disjoint nested clip drops geometry cleanly.
        let before = list.indices.len();
        list.push_clip([200.0, 200.0, 10.0, 10.0]);
        list.push_rect([200.0, 200.0, 10.0, 10.0], [1.0; 4]);
        assert_eq!(list.indices.len(), before);
        list.pop_clip();
        list.pop_clip();
        list.pop_clip();
    }
}
