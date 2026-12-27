//! The relief of a tyre, as it prints.
use super::PITCH_ROWS;
use oxel_vehicle::Tread;

/// The unrolled ring of one wheel: open groove depth below the lug crest.
#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct Pattern {
    // If a tyre lifts on the next tick its last relief still prints. As soon as we
    // see its tread again, rebuild the sector cache from the new allocation.
    #[serde(skip)]
    source: (usize, u64),
    /// Tread revision of each lug sector when it was last read.
    #[serde(skip)]
    sectors: Vec<u64>,
    pub around: usize,
    pub across: usize,
    pub full: Relief,
    /// The same without the snow that sticks between the lugs.
    pub no_snow: Relief,
}

/// One value for each cell of a tread, and what they come to.
#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct Relief {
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
    #[serde(skip)]
    sums: Vec<f64>,
    #[serde(skip)]
    minima: Vec<f32>,
}

impl Pattern {
    /// Bring what a slot holds up to date with a tyre.
    pub fn keep(slot: &mut Option<Self>, t: &Tread) {
        match slot {
            Some(p) if p.source == Self::source(t) => {}
            Some(p) if p.source.0 == Self::source(t).0 && p.full.gap.len() == t.cells.len() => {
                p.refresh(t)
            }
            _ => *slot = Some(Self::new(t)),
        }
    }
    pub fn new(t: &Tread) -> Self {
        let n = t.sector_revision.len().max(1);
        let relief = || Relief {
            around: t.around,
            across: t.across,
            gap: vec![0.; t.cells.len()],
            seen: vec![0.; t.cells.len()],
            ring: vec![0.; t.across],
            mean: 0.,
            sums: vec![0.; n],
            minima: vec![0.; n * t.across],
        };
        let mut p = Self {
            source: (0, 0),
            sectors: vec![u64::MAX; n],
            around: t.around,
            across: t.across,
            full: relief(),
            no_snow: relief(),
        };
        p.refresh(t);
        p
    }
    fn source(t: &Tread) -> (usize, u64) {
        (t.cells.as_ptr() as usize, t.revision)
    }
    /// Re-read only the lug sectors the tread has edited since.
    fn refresh(&mut self, t: &Tread) {
        self.source = Self::source(t);
        let n = self.sectors.len();
        let all = t.sector_revision.len() != n;
        let mut edited = vec![false; n];
        for s in 0..n {
            let r = t.sector_revision.get(s).copied().unwrap_or(0);
            if !all && self.sectors[s] == r {
                continue;
            }
            self.sectors[s] = r;
            edited[s] = true;
            let each = t.across;
            let mut sums = [0.; 2];
            let [full, clear] = [&mut self.full, &mut self.no_snow].map(|r| {
                let least = &mut r.minima[s * each..][..each];
                least.fill(f32::INFINITY);
                (&mut r.gap, least)
            });
            let area = t.bin_area();
            // A cell of a tread is large, so go over them once.
            for row in s * t.around / n..(s + 1) * t.around / n {
                let cells = &t.cells[row * each..][..each];
                let (a, b) = (
                    &mut full.0[row * each..][..each],
                    &mut clear.0[row * each..][..each],
                );
                for (i, c) in cells.iter().enumerate() {
                    let snow = if c.snow_kg > 0. {
                        c.snow_kg / (f64::from(c.snow_density) * area)
                    } else {
                        0.
                    };
                    let open = [
                        (c.recess_m - c.depth_m).max(0.),
                        (c.recess_m - (c.depth_m - snow as f32).max(0.)).max(0.),
                    ];
                    (a[i], b[i]) = (open[0], open[1]);
                    (full.1[i], clear.1[i]) = (full.1[i].min(open[0]), clear.1[i].min(open[1]));
                    sums = [sums[0] + f64::from(open[0]), sums[1] + f64::from(open[1])];
                }
            }
            (self.full.sums[s], self.no_snow.sums[s]) = (sums[0], sums[1]);
        }
        let mut line = vec![];
        for r in [&mut self.full, &mut self.no_snow] {
            for (s, &changed) in edited.iter().enumerate() {
                if changed {
                    r.blend(s, n, &mut line);
                }
            }
            r.sum_up();
        }
    }
}

impl Relief {
    /// Spread sector `s` of `n`, and the rows beside it that see it, by 6 mm each way.
    fn blend(&mut self, s: usize, n: usize, line: &mut Vec<f32>) {
        const ALONG: [f32; 3] = [0.375, 0.25, 0.0625];
        const ASIDE: f32 = 0.12;
        let (around, across) = (self.around, self.across);
        line.clear();
        line.resize(across + 2, 0.);
        for j in s * around / n + around - 2..(s + 1) * around / n + around + 2 {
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
    fn sum_up(&mut self) {
        self.mean = self.sums.iter().sum::<f64>() / self.gap.len() as f64;
        self.ring.fill(f32::INFINITY);
        for least in self.minima.chunks_exact(self.across) {
            for (r, m) in self.ring.iter_mut().zip(least) {
                *r = r.min(*m);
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
        if dv.abs() >= 1.5 * PITCH_ROWS {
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
