//! What the air does to light on its way through it: colour of the sun and the
//! sky at any time of day, haze with distance, night. As plain numbers for a
//! picture that works it out by itself ([`Veil`]), and worked out ([`Paint`]).
//!
//! Each colour of sunlight above the air counts as 1. So the same numbers serve
//! light in W/m2, in lux or in the units of a drawn style.
use crate::light::COLOURS;
use std::f64::consts::PI;

pub type Colour = [f64; 3];
/// Sunlight above the air of Earth, lux.
pub const LUX: f64 = 133.1e3;
/// How bright a colour is to the eye (Rec. 709).
pub fn bright([red, green, blue]: Colour) -> f64 {
    0.2126 * red + 0.7152 * green + 0.0722 * blue
}

/// Something in the air that thins out with height.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Layer {
    /// Light that it catches at the ground of the map, 1/m.
    pub catches: Colour,
    /// Share of the caught light that goes on in another direction.
    pub keeps: Colour,
    /// How much of that goes on forwards: the mean cosine of the turn.
    pub forward: f64,
    /// Height in which it thins out by a factor e, m.
    pub thins: f64,
    /// From this height on another one, m. The cold air above the weather thins
    /// out sooner, and that is the air which glows after sunset.
    pub bends: [f64; 2],
}
/// The air over a place as light sees it. `layers` are clean air, haze, dust
/// and fog. Clean air scatters as Rayleigh says and the others as Henyey and
/// Greenstein do.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Veil {
    pub layers: [Layer; 4],
    /// Light that ozone catches where it is thickest, 1/m, that height, and how
    /// far above and below it is gone, m.
    pub ozone: Colour,
    pub ozone_at: [f64; 2],
    /// From the middle of the planet to the ground of the map, m.
    pub radius: f64,
    /// Share of the light that the ground sends back.
    pub ground: f64,
}

/// Light that a molecule of ozone catches at [`COLOURS`], m2 (Serdyuchenko and
/// others 2014), and molecules above a m2 in a layer of 3 mm.
const CATCHES: Colour = [1.209e-25, 3.5e-25, 1.582e-26];
const OZONE: f64 = 3. * 2.687e22;
/// Middle and half the thickness of the layer of ozone, m.
const OZONE_AT: [f64; 2] = [25e3, 15e3];
/// Haze over land catches short waves better, by this power (Angstrom 1929).
const FINE: f64 = 1.3;

impl Layer {
    /// Haze that catches this much green light.
    pub(crate) fn haze(catches: f64, thins: f64) -> Self {
        Self {
            catches: COLOURS.map(|w| catches * (COLOURS[1] / w).powf(FINE)),
            // Haze of a clean countryside (d'Almeida 1991: 0.89 to 0.95).
            keeps: [0.92; 3],
            forward: 0.7,
            thins,
            bends: [thins; 2],
        }
    }
    /// Dust keeps red light and swallows blue (Ockert-Bell and others 1997, Mars).
    pub(crate) fn dust(catches: f64, thins: f64) -> Self {
        Self {
            catches: [catches; 3],
            keeps: [0.97, 0.93, 0.76],
            forward: 0.7,
            thins,
            bends: [thins; 2],
        }
    }
    pub(crate) fn fog(catches: f64, thins: f64) -> Self {
        Self {
            catches: [catches; 3],
            keeps: [1.; 3],
            forward: 0.85,
            thins,
            bends: [thins; 2],
        }
    }
    /// Clean air. `thick` is its height if it was as dense as at the ground, m,
    /// and `aloft` its density at some height over that at the ground.
    pub(crate) fn clean(catches: Colour, thick: f64, [bend, aloft]: [f64; 2]) -> Self {
        let thins = bend / -aloft.clamp(1e-6, 1. - 1e-6).ln();
        let above = (thick - thins * (1. - aloft)) / aloft;
        Self {
            catches,
            keeps: [1.; 3],
            forward: 0.,
            thins,
            bends: [bend, above.clamp(0.3 * thins, 3. * thins)],
        }
    }
    fn at(&self, height: f64) -> f64 {
        if self.thins <= 0. {
            return 0.;
        }
        let [bend, above] = self.bends;
        let (low, high) = (height.clamp(0., bend), (height - bend).max(0.));
        (-low / self.thins - high / above).exp()
    }
    fn mix(&self, to: &Self, s: f64) -> Self {
        let mix = |a: f64, b: f64| a + (b - a) * s;
        let all = |a: Colour, b: Colour| std::array::from_fn(|c| mix(a[c], b[c]));
        Self {
            catches: all(self.catches, to.catches),
            keeps: all(self.keeps, to.keeps),
            forward: mix(self.forward, to.forward),
            thins: mix(self.thins, to.thins),
            bends: [0, 1].map(|k| mix(self.bends[k], to.bends[k])),
        }
    }
}

impl Veil {
    /// With an ozone layer like that of Earth, or without one.
    pub(crate) fn new(layers: [Layer; 4], ozone: bool, radius: f64, ground: f64) -> Self {
        let most = OZONE / OZONE_AT[1];
        Self {
            layers,
            ozone: if ozone {
                CATCHES.map(|k| k * most)
            } else {
                [0.; 3]
            },
            ozone_at: OZONE_AT,
            radius,
            ground,
        }
    }
    /// Light that is caught on each metre near the ground. After `d` metres,
    /// `exp(-d * haze)` of the light of a thing is left, and the rest of what
    /// arrives has the colour of the sky low over the horizon that way.
    pub fn haze(&self) -> Colour {
        std::array::from_fn(|c| self.layers.iter().map(|l| l.catches[c]).sum())
    }
    pub(crate) fn mix(&self, to: &Self, s: f64) -> Self {
        Self {
            layers: std::array::from_fn(|i| self.layers[i].mix(&to.layers[i], s)),
            ground: self.ground + (to.ground - self.ground) * s,
            ..*to
        }
    }
    /// Height above which there is as good as nothing, m.
    fn top(&self) -> f64 {
        let thick = self.layers.iter().map(|l| l.thins);
        let ozone = if self.ozone[1] > 0. { 60e3 } else { 0. };
        thick.fold(ozone, |top, h| f64::max(top, 11. * h)).max(1.)
    }
    /// Light caught on a metre at a height, and what each layer scatters of it.
    fn air(&self, height: f64) -> (Colour, [Colour; 4]) {
        let thick = self.layers.map(|l| l.at(height));
        let far = (height - self.ozone_at[0]).abs() / self.ozone_at[1].max(1.);
        let ozone = (1. - far).max(0.);
        let layers = |c: usize| {
            self.layers
                .iter()
                .zip(thick)
                .map(move |(l, t)| l.catches[c] * t)
        };
        let catches = |c: usize| layers(c).sum::<f64>() + self.ozone[c] * ozone;
        let keeps =
            |i: usize, c: usize| self.layers[i].catches[c] * thick[i] * self.layers[i].keeps[c];
        (
            std::array::from_fn(catches),
            std::array::from_fn(|i| std::array::from_fn(|c| keeps(i, c))),
        )
    }
}

/// Distance from `r` metres off the middle of a sphere to its shell of radius
/// `shell`, for a ray that climbs with a sine of `up`.
fn out(r: f64, up: f64, shell: f64) -> f64 {
    let in_view = shell * shell - r * r * (1. - up * up);
    -r * up + in_view.max(0.).sqrt()
}
/// The same down to a shell inside, if the ray meets it.
fn down(r: f64, up: f64, shell: f64) -> Option<f64> {
    let in_view = shell * shell - r * r * (1. - up * up);
    (up < 0. && in_view >= 0.).then(|| -r * up - in_view.sqrt())
}

const RAYS: [usize; 2] = [24, 96];
const MANY: [usize; 2] = [12, 32];
/// Steps along a line of sight, and to the sun.
const STEPS: usize = 32;

/// The sky of a [`Veil`], ready to say how bright it is in any direction with
/// the sun anywhere. Making one takes 50 ms and asking it for a direction 20 us, so
/// fill a table with it beside the frames.
///
/// Light that was scattered more than once is as in Hillaire 2020 ("A Scalable
/// and Production Ready Sky and Atmosphere Rendering Technique"): it counts as
/// coming from all sides. Air bends no light here, so the sun sets 2 minutes
/// early. Holds until the sun is 8 degrees below the horizon.
#[derive(Clone, Debug)]
pub struct Paint {
    veil: Veil,
    top: f64,
    /// Sunlight left on the way from above the air, by height and direction.
    left: Vec<Colour>,
    /// Logarithm of the light that comes from all sides after its second turn, by
    /// height and sun: after sunset it gets ten times darker in 2 degrees.
    many: Vec<Colour>,
}

impl Paint {
    pub fn new(veil: &Veil) -> Self {
        let mut paint = Self {
            veil: *veil,
            top: veil.top(),
            left: Vec::new(),
            many: Vec::new(),
        };
        paint.left = (0..RAYS[0] * RAYS[1])
            .map(|i| {
                let h = paint.height(i / RAYS[1], RAYS[0]);
                let up = paint.ray(h, (i % RAYS[1]) as f64 / (RAYS[1] - 1) as f64);
                paint.passes(h, up)
            })
            .collect();
        paint.many = (0..MANY[0] * MANY[1])
            .map(|i| {
                let x = (i % MANY[1]) as f64 / (MANY[1] - 1) as f64;
                let light = paint.turns(paint.height(i / MANY[1], MANY[0]), sine(x));
                light.map(|k| k.max(1e-30).ln())
            })
            .collect();
        paint
    }
    pub fn veil(&self) -> &Veil {
        &self.veil
    }
    /// Heights of the rows, closer together near the ground.
    fn height(&self, row: usize, of: usize) -> f64 {
        let x = row as f64 / (of - 1) as f64;
        self.top * x * x
    }
    /// Rays from a height that miss the ground, from the lowest to straight up,
    /// evenly spread in length (Bruneton 2008).
    fn ray(&self, h: f64, x: f64) -> f64 {
        let (r, top) = (self.veil.radius + h, self.veil.radius + self.top);
        let (short, long) = self.lengths(h);
        let d = short + x * (long - short);
        if d <= 0. {
            return 1.;
        }
        ((top * top - r * r - d * d) / (2. * r * d)).clamp(-1., 1.)
    }
    /// The shortest and the longest way out from a height.
    fn lengths(&self, h: f64) -> (f64, f64) {
        let (ground, top) = (self.veil.radius, self.veil.radius + self.top);
        let r = ground + h;
        let edge = (r * r - ground * ground).max(0.).sqrt();
        (top - r, edge + (top * top - ground * ground).sqrt())
    }
    /// What the air leaves of light from above it.
    fn passes(&self, h: f64, up: f64) -> Colour {
        let r = self.veil.radius + h;
        let all = out(r, up, self.veil.radius + self.top);
        let mut depth = [0.; 3];
        let mut before = 0.;
        for i in 0..64 {
            // Short steps where the ray is low.
            let x = f64::from(i + 1) / 64.;
            let to = all * x * x;
            let d = 0.5 * (before + to);
            let height = (r * r + d * d + 2. * r * up * d).sqrt() - self.veil.radius;
            let (catches, _) = self.veil.air(height);
            for c in 0..3 {
                depth[c] += catches[c] * (to - before);
            }
            before = to;
        }
        depth.map(|d| (-d).exp())
    }
    /// Share of the sunlight above the air that comes straight to a height over
    /// the ground of the map, where the sine of the height of the sun is `up`.
    pub fn sun(&self, h: f64, up: f64) -> Colour {
        let h = h.clamp(0., self.top);
        let r = self.veil.radius + h;
        // The sun is half a degree wide and sets bit by bit.
        let edge = -(1. - (self.veil.radius / r).powi(2)).max(0.).sqrt();
        let seen = ((up - edge) / 0.0093 + 0.5).clamp(0., 1.);
        if seen <= 0. {
            return [0.; 3];
        }
        let (short, long) = self.lengths(h);
        let d = out(r, up.max(edge), self.veil.radius + self.top);
        let x = ((d - short) / (long - short).max(1e-9)).clamp(0., 1.);
        read(&self.left, RAYS, (h / self.top).sqrt(), x).map(|k| k * seen)
    }
    fn scattered(&self, h: f64, up: f64) -> Colour {
        read(
            &self.many,
            MANY,
            (h / self.top).clamp(0., 1.).sqrt(),
            share(up),
        )
        .map(f64::exp)
    }

    /// Light along a ray from a height until it leaves the air or meets the
    /// ground. `glows` gets a height, the sine of the height of the sun there, the
    /// length of the step and [`Veil::air`], and gives what each metre adds. Also
    /// what the ray leaves of what lies behind, and the sun over the ground there.
    fn along(
        &self,
        h: f64,
        [up, sun, cos]: [f64; 3],
        steps: usize,
        mut glows: impl FnMut(f64, f64, f64, &(Colour, [Colour; 4])) -> Colour,
    ) -> (Colour, Colour, Option<f64>) {
        let r = self.veil.radius + h;
        let ground = down(r, up, self.veil.radius);
        let all = ground.unwrap_or_else(|| out(r, up, self.veil.radius + self.top));
        let (mut light, mut left, mut before) = ([0.; 3], [1.; 3], 0.);
        for i in 0..steps {
            let x = (i + 1) as f64 / steps as f64;
            let to = all * x * x;
            let (d, length) = (0.5 * (before + to), to - before);
            let far = (r * r + d * d + 2. * r * up * d).sqrt();
            let air = self.veil.air(far - self.veil.radius);
            // The sun stands elsewhere over there.
            let sun = (r * sun + d * cos) / far;
            let glow = glows(far - self.veil.radius, sun, length, &air);
            let catches = air.0;
            for c in 0..3 {
                let passes = (-catches[c] * length).exp();
                let inside = if catches[c] * length > 1e-9 {
                    (1. - passes) / catches[c]
                } else {
                    length
                };
                light[c] += left[c] * glow[c] * inside;
                left[c] *= passes;
            }
            before = to;
        }
        let at = ground.map(|d| (r * sun + d * cos) / self.veil.radius);
        (light, left, at)
    }
    /// Light at a height that has turned at least twice, for one sun.
    fn turns(&self, h: f64, sun: f64) -> Colour {
        let side = (1. - sun * sun).max(0.).sqrt();
        let (mut twice, mut again) = ([0.; 3], [0.; 3]);
        const N: [usize; 2] = [8, 6];
        for i in 0..N[0] * N[1] {
            let up = 1. - 2. * ((i / N[1]) as f64 + 0.5) / N[0] as f64;
            let turn = PI * ((i % N[1]) as f64 + 0.5) / N[1] as f64;
            let cos = up * sun + (1. - up * up).sqrt() * side * turn.cos();
            // What it would be if light came from all sides goes along.
            let (mut all, mut left_of) = ([0.; 3], [1.; 3]);
            let (light, left, ground) = self.along(h, [up, sun, cos], 12, |h, sun, metres, air| {
                let sun = self.sun(h, sun);
                let turned = |c: usize| (0..4).map(|l| air.1[l][c]).sum::<f64>();
                for c in 0..3 {
                    let passes = (-air.0[c] * metres).exp();
                    all[c] += left_of[c] * turned(c) * (1. - passes) / air.0[c].max(1e-30);
                    left_of[c] *= passes;
                }
                std::array::from_fn(|c| turned(c) * sun[c] / (4. * PI))
            });
            let below = ground.map_or([0.; 3], |up| self.sun(0., up).map(|k| k * up.max(0.)));
            for c in 0..3 {
                let bounced = left[c] * below[c] * self.veil.ground / PI;
                twice[c] += (light[c] + bounced) / (N[0] * N[1]) as f64;
                again[c] += all[c] / (N[0] * N[1]) as f64;
            }
        }
        std::array::from_fn(|c| twice[c] / (1. - again[c].min(0.99)))
    }

    /// Light that comes to an eye so many metres over the ground of the map from
    /// a direction, for each sr. Both directions have length one, their second
    /// part is up. Below the horizon it is that of the air before the ground.
    pub fn sky(&self, height: f64, look: [f64; 3], sun: [f64; 3]) -> Colour {
        let h = height.clamp(1., self.top);
        let cos = (0..3).map(|k| look[k] * sun[k]).sum::<f64>().clamp(-1., 1.);
        let clean = 3. / (16. * PI) * (1. + cos * cos);
        let phase = self.veil.layers.map(|l| {
            let g = l.forward;
            (1. - g * g) / (4. * PI * (1. + g * g - 2. * g * cos).powf(1.5))
        });
        let phase = [clean, phase[1], phase[2], phase[3]];
        let (light, _, _) =
            self.along(h, [look[1], sun[1], cos], STEPS, |h, sun, _, (_, keeps)| {
                let (straight, many) = (self.sun(h, sun), self.scattered(h, sun));
                std::array::from_fn(|c| {
                    (0..4)
                        .map(|l| keeps[l][c] * (phase[l] * straight[c] + many[c]))
                        .sum()
                })
            });
        light
    }
    /// Light of the whole sky on level ground.
    pub fn level(&self, up: f64) -> Colour {
        const N: [usize; 2] = [12, 16];
        let sun = [0., up, (1. - up * up).max(0.).sqrt()];
        let mut sum = [0.; 3];
        for i in 0..N[0] * N[1] {
            // Even steps of the angle, as the sky changes most near the horizon.
            let high = 0.5 * PI * ((i / N[1]) as f64 + 0.5) / N[0] as f64;
            let turn = PI * ((i % N[1]) as f64 + 0.5) / N[1] as f64;
            let ((s, c), (x, z)) = (high.sin_cos(), turn.sin_cos());
            let light = self.sky(0., [c * x, s, c * z], sun);
            let share = 2. * PI / N[1] as f64 * 0.5 * PI / N[0] as f64 * s * c;
            for c in 0..3 {
                sum[c] += light[c] * share;
            }
        }
        sum
    }
}

/// Columns of a table by the sine of the height of the sun: half of them within
/// 15 degrees of the horizon.
fn sine(x: f64) -> f64 {
    let y = 2. * x - 1.;
    y * y.abs()
}
fn share(up: f64) -> f64 {
    0.5 + 0.5 * up.signum() * up.abs().sqrt().min(1.)
}
/// Between the four nearest numbers of a table.
fn read(table: &[Colour], [rows, columns]: [usize; 2], y: f64, x: f64) -> Colour {
    let (y, x) = (y * (rows - 1) as f64, x * (columns - 1) as f64);
    let (i, j) = ((y as usize).min(rows - 2), (x as usize).min(columns - 2));
    let (s, t) = (y - i as f64, x - j as f64);
    let at = |i: usize, j: usize| table[i * columns + j];
    std::array::from_fn(|c| {
        let low = at(i, j)[c] + (at(i, j + 1)[c] - at(i, j)[c]) * t;
        let high = at(i + 1, j)[c] + (at(i + 1, j + 1)[c] - at(i + 1, j)[c]) * t;
        low + (high - low) * s
    })
}
