//! What wood, leaves, snow and soil look like: a page of pictures, and the colours that dye it.
use super::{
    mesh::Vertex,
    pictures::{BARK, Card, LEAVES},
    stand::smooth,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Surface {
    /// Bark of stems and limbs. `uv` is metres around and along.
    Bark,
    /// Thin wood, `uv` as for bark.
    Twig,
    /// Leaves and needles, seen from both sides. `uv` is a place on the page.
    Leaf,
    /// Bare twigs, `uv` as for leaves.
    Twigs,
    /// Lying snow.
    Snow,
    /// Torn wood, `uv` as for bark.
    Wood,
    /// Year rings of a sawn end, which show the whole of their page once.
    Rings,
    /// Soil that clings to roots, `uv` as for bark.
    Soil,
}

/// Colours are linear. With a page they multiply what that shows, else they are the light that
/// the surface sends back.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Material {
    pub surface: Surface,
    /// Bark and twigs turn from one to the other between two heights (m).
    /// Everything else has a colour between them by its `tone`.
    pub low: [f32; 3],
    pub high: [f32; 3],
    pub turns: [f32; 2],
    /// Pages of [`BARK`] below the first height and above the second, or that of
    /// [`LEAVES`](super::pictures::LEAVES) twice.
    pub pages: Option<[u8; 2]>,
    /// Share of the foot of a stem that moss covers.
    pub moss: f32,
    /// Brightness of a leaf deep inside the crown over one outside.
    pub shade: f32,
    pub roughness: f32,
    /// Light that passes through a leaf over light it sends back.
    pub through: f32,
}
impl Material {
    pub(super) const fn plain(surface: Surface, low: [f32; 3], high: [f32; 3]) -> Self {
        Self {
            surface,
            low,
            high,
            turns: [0., 0.],
            pages: None,
            moss: 0.,
            shade: 1.,
            roughness: 0.95,
            through: 0.,
        }
    }
    /// Colour at a vertex or between vertices, without its page. A shader does the same.
    pub fn colour(&self, at: &Vertex) -> [f32; 3] {
        let mix = |a: [f32; 3], b: [f32; 3], t: f32| {
            let t = t.clamp(0., 1.);
            [0, 1, 2].map(|k| a[k] + (b[k] - a[k]) * t)
        };
        match self.surface {
            Surface::Bark | Surface::Twig => {
                let [from, to] = self.turns;
                mix(
                    self.low,
                    self.high,
                    (at.position[1] - from) / (to - from).max(0.01),
                )
            }
            Surface::Leaf => {
                let lit = self.shade + (1. - self.shade) * at.open.clamp(0., 1.);
                mix(self.low, self.high, at.tone).map(|c| c * lit)
            }
            Surface::Twigs | Surface::Snow | Surface::Wood | Surface::Rings | Surface::Soil => {
                mix(self.low, self.high, at.tone)
            }
        }
    }
}

/// The number of a page of [`BARK`].
fn page(name: &str) -> u8 {
    BARK.iter()
        .position(|p| p.name == name)
        .unwrap_or_else(|| panic!("no bark is called {name}")) as u8
}
/// The number of a page of [`LEAVES`](super::pictures::LEAVES).
fn leaves(shape: &str) -> u8 {
    LEAVES
        .iter()
        .position(|p| p.0.name == shape)
        .unwrap_or_else(|| panic!("no leaves are called {shape}")) as u8
}

/// Bark of the stem, bark of thin wood and leaves of a shape. Dead wood has lost its bark.
pub(super) fn of(shape: &str, height: f64, dead: bool) -> [Material; 3] {
    use Surface::*;
    const PLAIN: [f32; 3] = [1.; 3];
    let h = height as f32;
    let wears = |surface, [foot, stem]: [&str; 2]| Material {
        pages: Some([foot, stem].map(page)),
        ..Material::plain(surface, PLAIN, PLAIN)
    };
    if dead {
        return [
            Material {
                moss: 0.3,
                ..wears(Bark, ["dead"; 2])
            },
            wears(Twig, ["dead"; 2]),
            Material::plain(Leaf, PLAIN, PLAIN),
        ];
    }
    let bark = match shape {
        "spruce" => Material {
            moss: 0.3,
            ..wears(Bark, ["spruce"; 2])
        },
        // Grey plates below, orange paper above.
        "pine" => Material {
            turns: [0.25 * h, 0.55 * h],
            moss: 0.15,
            ..wears(Bark, ["pine-foot", "pine-stem"])
        },
        // Dark and cracked at the foot, white above, the later the older it is.
        "birch" => Material {
            turns: [-0.02, 2.5 * smooth(7., 20., height) as f32],
            moss: 0.22,
            ..wears(Bark, ["birch-foot", "birch-stem"])
        },
        "oak" => Material {
            moss: 0.35,
            ..wears(Bark, ["oak"; 2])
        },
        "palm" => wears(Bark, ["palm"; 2]),
        _ => Material {
            moss: 0.2,
            ..wears(Bark, ["hazel"; 2])
        },
    };
    // Thin wood has a smooth bark of its own colour.
    let twig = |low, high| Material {
        low,
        high,
        ..wears(Twig, ["hazel"; 2])
    };
    let twig = match shape {
        "spruce" => twig([0.75, 0.5, 0.38], [0.95, 0.58, 0.38]),
        "pine" => wears(Twig, ["pine-stem"; 2]),
        "birch" => twig([0.55, 0.36, 0.32], [0.55, 0.34, 0.29]),
        "oak" => twig([0.72, 0.72, 0.70], [0.76, 0.75, 0.70]),
        "palm" => Material::plain(Twig, [0.2, 0.2, 0.06], [0.2, 0.2, 0.06]),
        _ => twig(PLAIN, PLAIN),
    };
    // No two trees and no two twigs of one are of the same green.
    let leaf = |low, high, shade, through, roughness| Material {
        shade,
        through,
        roughness,
        pages: Some([leaves(shape); 2]),
        ..Material::plain(Leaf, low, high)
    };
    let leaf = match shape {
        "spruce" => leaf([0.8, 0.86, 0.82], [1.12, 1.1, 0.95], 0.45, 0.12, 0.6),
        "pine" => leaf([0.85, 0.9, 0.95], [1.15, 1.1, 0.95], 0.5, 0.18, 0.55),
        "birch" => leaf([0.8, 0.86, 0.75], [1.25, 1.12, 0.9], 0.55, 0.8, 0.5),
        "oak" => leaf([0.8, 0.86, 0.8], [1.2, 1.12, 0.9], 0.45, 0.55, 0.45),
        "palm" => leaf([1.2, 1., 0.7], [0.95, 1., 0.95], 0.6, 0.5, 0.4),
        _ => leaf([0.8, 0.86, 0.8], [1.2, 1.12, 0.9], 0.5, 0.75, 0.6),
    };
    [bark, twig, leaf]
}

/// Branches that died in the shade of a live crown, grey and without bark.
pub(super) fn dry() -> Material {
    Material {
        low: [0.62, 0.57, 0.52],
        high: [0.8, 0.76, 0.7],
        turns: [0., 12.],
        pages: Some([page("dead"); 2]),
        ..Material::plain(Surface::Twig, [1.; 3], [1.; 3])
    }
}
/// Radius below which wood has the bark of twigs, m. The limbs of birch are white soon.
pub(super) fn thin(shape: &str) -> f64 {
    match shape {
        "birch" => 0.013,
        _ => 0.02,
    }
}
/// What is cut out of the page of a shape.
pub(super) fn cards(shape: &str) -> &'static [Card] {
    LEAVES[usize::from(leaves(shape))].1
}
/// The twigs on it that have no leaves.
pub(super) fn twigs(shape: &str) -> Material {
    Material {
        pages: Some([leaves(shape); 2]),
        shade: 0.6,
        ..Material::plain(Surface::Twigs, [0.85; 3], [1.1; 3])
    }
}
/// Year rings, torn fibres, soil and the bark of roots.
pub(super) fn bare(surface: Surface, name: &str) -> Material {
    Material {
        pages: Some([page(name); 2]),
        ..Material::plain(surface, [0.85; 3], [1.1; 3])
    }
}

pub(super) const SNOW: Material = Material {
    roughness: 0.9,
    through: 0.3,
    ..Material::plain(Surface::Snow, [0.84, 0.87, 0.91], [0.9, 0.92, 0.95])
};
