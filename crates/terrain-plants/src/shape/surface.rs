//! Surfaces as plain numbers. No picture is needed to draw them.
use super::mesh::Vertex;
use super::stand::dice;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Surface {
    /// Bark of stems and limbs. `uv` is metres around and along.
    Bark,
    /// Thin wood, `uv` as for bark.
    Twig,
    /// Leaves and needles, seen from both sides. `uv` is a dice from 0 to 1
    /// and how far out in the crown it hangs, 0 deep inside to 1.
    Leaf,
    /// Lying snow.
    Snow,
    /// Torn wood, `uv` as for bark.
    Wood,
    /// Soil that clings to roots. `uv` is a dice and nothing.
    Soil,
}

/// Dark or light patches: a cell of a grid over `uv` has one or none.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Marks {
    pub colour: [f32; 3],
    /// Of the cells that are marked.
    pub share: f32,
    /// Of a cell, m around and along.
    pub size: [f32; 2],
}

/// Colours are linear, the light a surface sends back.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Material {
    pub surface: Surface,
    /// Bark and twigs turn from one to the other between two heights (m).
    /// Everything else has a colour between them by the dice in `uv`.
    pub low: [f32; 3],
    pub high: [f32; 3],
    pub turns: [f32; 2],
    pub marks: Option<Marks>,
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
            marks: None,
            shade: 1.,
            roughness: 0.95,
            through: 0.,
        }
    }
    /// Colour at a vertex or between vertices. A shader does the same.
    pub fn colour(&self, at: &Vertex) -> [f32; 3] {
        let mix = |a: [f32; 3], b: [f32; 3], t: f32| {
            let t = t.clamp(0., 1.);
            [0, 1, 2].map(|k| a[k] + (b[k] - a[k]) * t)
        };
        match self.surface {
            Surface::Bark | Surface::Twig => {
                let [from, to] = self.turns;
                let y = at.position[1];
                let bare = mix(self.low, self.high, (y - from) / (to - from).max(0.01));
                let Some(m) = self.marks else { return bare };
                let along = (at.uv[1] / m.size[1]).floor();
                // Every row is shifted, or the marks would stand in columns.
                let around =
                    (at.uv[0] / m.size[0] + 7.3 * dice(1, along as i32 as u32) as f32).floor();
                if dice(along as i32 as u32, around as i32 as u32) < m.share as f64 {
                    m.colour
                } else {
                    bare
                }
            }
            Surface::Leaf => {
                let lit = self.shade + (1. - self.shade) * at.uv[1].clamp(0., 1.);
                mix(self.low, self.high, at.uv[0]).map(|c| c * lit)
            }
            Surface::Snow | Surface::Wood | Surface::Soil => mix(self.low, self.high, at.uv[0]),
        }
    }
}

const fn marks(colour: [f32; 3], share: f32, size: [f32; 2]) -> Option<Marks> {
    Some(Marks {
        colour,
        share,
        size,
    })
}

/// Bark of the stem, bark of thin wood and leaves of a shape. Dead wood is
/// grey.
pub(super) fn of(shape: &str, height: f64, dead: bool) -> [Material; 3] {
    use Surface::*;
    let h = height as f32;
    let plain = Material::plain;
    let bark = match shape {
        "spruce" => Material {
            marks: marks([0.06, 0.045, 0.035], 0.4, [0.03, 0.04]),
            ..plain(Bark, [0.105, 0.078, 0.06], [0.13, 0.085, 0.06])
        },
        // Grey plates below, orange paper above.
        "pine" => Material {
            turns: [0.25 * h, 0.55 * h],
            marks: marks([0.07, 0.045, 0.034], 0.3, [0.035, 0.12]),
            ..plain(Bark, [0.12, 0.085, 0.065], [0.42, 0.17, 0.07])
        },
        // Dark and cracked at the foot, white above.
        "birch" => Material {
            turns: [0.01 * h, 0.06 * h],
            marks: marks([0.04, 0.036, 0.034], 0.13, [0.11, 0.035]),
            ..plain(Bark, [0.09, 0.08, 0.075], [0.74, 0.72, 0.67])
        },
        "oak" => Material {
            marks: marks([0.065, 0.053, 0.042], 0.4, [0.03, 0.14]),
            ..plain(Bark, [0.125, 0.105, 0.083], [0.15, 0.12, 0.095])
        },
        // Rings where fronds fell.
        "palm" => Material {
            marks: marks([0.15, 0.13, 0.108], 0.4, [9., 0.07]),
            ..plain(Bark, [0.21, 0.18, 0.15], [0.26, 0.225, 0.185])
        },
        _ => Material {
            marks: marks([0.2, 0.16, 0.12], 0.15, [0.03, 0.015]),
            ..plain(Bark, [0.14, 0.1, 0.07], [0.16, 0.115, 0.08])
        },
    };
    let twig = match shape {
        "spruce" => plain(Twig, [0.09, 0.062, 0.045], [0.12, 0.07, 0.042]),
        "pine" => plain(Twig, [0.2, 0.1, 0.055], [0.33, 0.145, 0.065]),
        "birch" => plain(Twig, [0.075, 0.052, 0.045], [0.075, 0.048, 0.04]),
        "oak" => plain(Twig, [0.11, 0.09, 0.07], [0.12, 0.095, 0.07]),
        "palm" => plain(Twig, [0.2, 0.2, 0.06], [0.2, 0.2, 0.06]),
        _ => plain(Twig, [0.13, 0.092, 0.062], [0.15, 0.105, 0.07]),
    };
    let leaf = |low, high, shade, through, roughness| Material {
        shade,
        through,
        roughness,
        ..plain(Leaf, low, high)
    };
    let leaf = match shape {
        "spruce" => leaf([0.028, 0.062, 0.026], [0.055, 0.108, 0.038], 0.4, 0.1, 0.7),
        "pine" => leaf(
            [0.045, 0.085, 0.045],
            [0.085, 0.145, 0.072],
            0.45,
            0.15,
            0.65,
        ),
        "birch" => leaf([0.075, 0.15, 0.028], [0.15, 0.25, 0.05], 0.5, 0.8, 0.55),
        "oak" => leaf([0.038, 0.085, 0.017], [0.085, 0.155, 0.032], 0.4, 0.5, 0.5),
        // From old and yellow to young.
        "palm" => leaf([0.16, 0.14, 0.035], [0.055, 0.125, 0.025], 0.55, 0.5, 0.4),
        _ => leaf([0.055, 0.12, 0.024], [0.11, 0.2, 0.04], 0.45, 0.7, 0.6),
    };
    if !dead {
        return [bark, twig, leaf];
    }
    let grey = |m: Material, bright: f32| {
        let grey = |c: [f32; 3]| {
            let mean = (c[0] + c[1] + c[2]) / 3.;
            c.map(|v| 0.25 * v + 0.75 * (0.5 * mean + 0.5 * bright))
        };
        Material {
            low: grey(m.low),
            high: grey(m.high),
            ..m
        }
    };
    [grey(bark, 0.3), grey(twig, 0.26), leaf]
}

pub(super) const SNOW: Material = Material {
    roughness: 0.9,
    through: 0.3,
    ..Material::plain(Surface::Snow, [0.84, 0.87, 0.91], [0.9, 0.92, 0.95])
};
pub(super) const TORN: Material = Material {
    marks: None,
    ..Material::plain(Surface::Wood, [0.5, 0.33, 0.17], [0.72, 0.55, 0.34])
};
pub(super) const SOIL: Material =
    Material::plain(Surface::Soil, [0.055, 0.036, 0.023], [0.12, 0.082, 0.052]);
pub(super) const ROOT: Material = Material {
    marks: marks([0.1, 0.066, 0.043], 0.3, [0.02, 0.07]),
    ..Material::plain(Surface::Bark, [0.17, 0.115, 0.075], [0.2, 0.14, 0.095])
};
