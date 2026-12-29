//! The relief of a tyre, as it prints.
use oxel_vehicle::{Tread, TyreKind, build::TreadDesign};

/// The fitted size stays constant while the loaded rolling radius changes.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq)]
pub(super) struct Mould {
    pub source: (TreadDesign, TyreKind, bool),
    pub size_mm: [u16; 2],
}

impl Mould {
    fn fitted(t: &Tread) -> Self {
        Self {
            source: t.source,
            size_mm: [t.radius, t.width].map(|v| (v * 1000.).round() as u16),
        }
    }
}

/// The unrolled ring of one wheel: open groove depth below the lug crest.
#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct Pattern {
    // A tyre can lift and leave its last print after the mould is gone.
    // A later allocation at the same address need not have the same cuts.
    #[serde(skip)]
    pub(super) source: Option<Mould>,
    pub around: usize,
    pub across: usize,
    pub full: Relief,
}

/// One value for each cell of a tread, and what they come to.
#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct Relief {
    pub pitch: f64,
    around: usize,
    across: usize,
    #[serde(skip)]
    pub gap: Vec<f32>,
    /// The same as wide as the texels need it. They are longer than a row, and a picture
    /// goes straight from one to the next: a narrower groove looks like a row of beads.
    seen: Vec<f32>,
    /// Shallowest groove of each lateral column around the whole ring.
    ring: Vec<f32>,
    pub mean: f64,
}

impl Pattern {
    /// Bring what a slot holds up to date with a tyre.
    pub fn keep(slot: &mut Option<Self>, t: &Tread) {
        let key = Some(Mould::fitted(t));
        if slot.as_ref().is_none_or(|p| p.source != key) {
            *slot = Some(Self::new(t));
        }
    }
    pub fn new(t: &Tread) -> Self {
        let each = t.across;
        let gap: Vec<f32> = t.cells.iter().map(|c| c.recess_m.max(0.)).collect();
        let mean = gap.iter().map(|&g| f64::from(g)).sum::<f64>() / gap.len() as f64;
        let mut ring = vec![f32::INFINITY; each];
        for row in gap.chunks_exact(each) {
            for (r, &g) in ring.iter_mut().zip(row) {
                *r = r.min(g);
            }
        }
        let mut full = Relief {
            pitch: t.pitch_rows,
            around: t.around,
            across: each,
            gap,
            seen: vec![0.; t.cells.len()],
            ring,
            mean,
        };
        let mut line = vec![];
        full.blend(&mut line);
        Self {
            source: Some(Mould::fitted(t)),
            around: t.around,
            across: each,
            full,
        }
    }
}

impl Relief {
    /// Spread across the whole ring by 6 mm each way.
    fn blend(&mut self, line: &mut Vec<f32>) {
        const ALONG: [f32; 3] = [0.375, 0.25, 0.0625];
        const ASIDE: f32 = 0.12;
        let (around, across) = (self.around, self.across);
        line.clear();
        line.resize(across + 2, 0.);
        for j in around..2 * around {
            let row = |j: usize| &self.gap[j % around * across..][..across];
            let (a, b, c, d, e) = (row(j - 2), row(j - 1), row(j), row(j + 1), row(j + 2));
            for (i, v) in line[1..=across].iter_mut().enumerate() {
                *v = ALONG[0] * c[i] + ALONG[1] * (b[i] + d[i]) + ALONG[2] * (a[i] + e[i]);
            }
            (line[0], line[across + 1]) = (line[1], line[across]);
            for (seen, v) in self.seen[j % around * across..][..across]
                .iter_mut()
                .zip(line.windows(3))
            {
                *seen = (1. - 2. * ASIDE) * v[1] + ASIDE * (v[0] + v[2]);
            }
        }
    }
    /// `v` lies on the ring.
    #[inline(always)]
    fn at(&self, u: f64, v: f64) -> f64 {
        let (i, j) = ((u as u32 as usize).min(self.across - 2), v as u32 as usize);
        let (s, t) = (u - i as f64, v - j as f64);
        let mix = |row: usize| {
            let gap = &self.seen[row * self.across + i..][..2];
            f64::from(gap[0]) * (1. - s) + f64::from(gap[1]) * s
        };
        mix(j) * (1. - t) + mix(if j + 1 == self.around { 0 } else { j + 1 }) * t
    }
    /// The same anywhere. Beside the tread it is as at its edge.
    #[inline(always)]
    fn on(&self, u: f64, v: f64) -> f64 {
        let turn = self.around as f64;
        let v = if (0. ..turn).contains(&v) {
            v
        } else {
            v.rem_euclid(turn)
        };
        self.at(
            u.clamp(0., (self.across - 1) as f64),
            if v < turn { v } else { 0. },
        )
    }
    /// Shallowest groove met by a ground point while the tread slides
    /// past it by (du, dv) bins, centred on (u, v).
    pub fn envelope(&self, u: f64, v: f64, du: f64, dv: f64, soft: [f64; 2]) -> f64 {
        if dv.abs() >= 1.5 * self.pitch {
            let lo = (u - 0.5 * du.abs()).clamp(0., (self.across - 1) as f64);
            let hi = (u + 0.5 * du.abs()).clamp(0., (self.across - 1) as f64);
            if hi - lo < 1. {
                let i = lo as usize;
                let i1 = (i + 1).min(self.across - 1);
                let s = lo - i as f64;
                return f64::from(self.ring[i]) * (1. - s) + f64::from(self.ring[i1]) * s;
            }
            return self.ring[lo as usize..=hi.ceil() as usize]
                .iter()
                .fold(f64::INFINITY, |m, &g| m.min(f64::from(g)));
        }
        // Quicker than a remainder. What is less than a turn off comes back below.
        let turn = self.around as f64;
        let v = v - turn * (v / turn) as i64 as f64;
        let n = (du.abs().max(dv.abs())).ceil().clamp(1., 24.) as usize;
        if n == 1 {
            if soft == [0.; 2] {
                return self.on(u, v);
            }
            let [su, sv] = soft;
            return 0.5 * self.on(u, v)
                + 0.125
                    * (self.on(u - su, v)
                        + self.on(u + su, v)
                        + self.on(u, v - sv)
                        + self.on(u, v + sv));
        }
        let mut least = f64::INFINITY;
        let each = 1. / (n - 1) as f64;
        for k in 0..n {
            let f = k as f64 * each - 0.5;
            least = least.min(self.on(u + f * du, v + f * dv));
            // The crest of a lug went over it.
            if least <= 0. {
                break;
            }
        }
        least
    }
}
