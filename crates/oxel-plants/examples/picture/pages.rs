//! What the pages of pictures show at a place, as the shader of the game has it.
use super::V;
use image::RgbImage;
use oxel_plants::shape::{
    Material, Surface, Vertex,
    pictures::{BARK, LEAVES, Page},
};
use std::sync::OnceLock;

struct Read {
    colour: RgbImage,
    relief: RgbImage,
    metres: f32,
}
fn read(page: &Page) -> Read {
    let picture = |bytes| {
        image::load_from_memory(bytes)
            .expect("an embedded picture")
            .into_rgb8()
    };
    Read {
        colour: picture(page.colour),
        relief: picture(page.relief),
        metres: page.metres,
    }
}
fn pages() -> &'static [Vec<Read>; 2] {
    static READ: OnceLock<[Vec<Read>; 2]> = OnceLock::new();
    READ.get_or_init(|| {
        [
            BARK.iter().map(read).collect(),
            LEAVES.iter().map(|(page, _)| read(page)).collect(),
        ]
    })
}
/// Linear colour, and height or cover.
fn texel(page: &Read, u: f32, v: f32) -> (V, f32) {
    let side = page.colour.width();
    let at = |t: f32| ((t.rem_euclid(1.) * side as f32) as u32).min(side - 1);
    let (x, y) = (at(u), at(v));
    let light = |v: u8| (f32::from(v) / 255.).powf(2.2);
    (
        page.colour.get_pixel(x, y).0.map(light),
        f32::from(page.relief.get_pixel(x, y).0[2]) / 255.,
    )
}
/// Whether something is there on a cut-out.
pub fn covers(m: &Material, uv: [f32; 2]) -> bool {
    let cut = matches!(m.surface, Surface::Leaf | Surface::Twigs);
    m.pages
        .filter(|_| cut)
        .is_none_or(|[page, _]| texel(&pages()[1][usize::from(page)], uv[0], uv[1]).1 > 0.5)
}
/// The colour there with that of the material.
pub fn colour(m: &Material, v: &Vertex) -> V {
    let dye = m.colour(v);
    let Some(two) = m.pages else { return dye };
    let shown = if matches!(m.surface, Surface::Leaf | Surface::Twigs) {
        texel(&pages()[1][usize::from(two[0])], v.uv[0], v.uv[1]).0
    } else {
        let [foot, stem] = two.map(|n| {
            let page = &pages()[0][usize::from(n)];
            texel(page, v.uv[0] / page.metres, -v.uv[1] / page.metres)
        });
        let [from, to] = m.turns;
        let turned = ((v.position[1] - from) / (to - from).max(0.01)).clamp(0., 1.);
        let lead = (stem.1 - foot.1 + 3. * turned - 1.5) / 0.5 + 0.5;
        let t = match turned {
            0. => 0.,
            1. => 1.,
            _ => lead.clamp(0., 1.),
        };
        [0, 1, 2].map(|k| foot.0[k] + t * (stem.0[k] - foot.0[k]))
    };
    [0, 1, 2].map(|k| dye[k] * shown[k])
}
