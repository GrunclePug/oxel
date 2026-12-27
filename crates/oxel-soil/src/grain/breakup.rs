//! What is left of a lump of ground after it tears off a tyre or is blown out.
//!
//! A lump that left a wheel keeps turning at the wheel's rate and nothing
//! holds it any more. The load that breaks it is therefore the tension of its
//! own rotation, not the pull that tore it off the rubber. The pieces follow
//! the fragment law measured on tilled soil.
use super::*;

oxel_systems::params! {
    /// Fragmentation parameters for soil lumps thrown from treads or blasts.
    #[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
    pub struct BreakupParams {
        /// Minimum diameter for an individual tracked clod (smaller fly as clouds), m.
        pub leader_m: f64 = 0.009, "min lone clod diameter" [0.002..=0.03, "m", 0.001];
        /// Residual aggregate tensile strength of fine soil (Wroth & Wood 1978), Pa.
        pub fines_pa: f64 = 100., "fine soil aggregate strength" [10.0..=1000.0, "Pa", 10.0];
        /// Minimum diameter of thrown gravel stones (Chu et al. 2018), m.
        pub stone_min_m: f64 = 0.002, "min thrown stone size" [0.001..=0.01, "m", 0.0005];
        /// Maximum diameter of thrown gravel stones (Chu et al. 2018), m.
        pub stone_max_m: f64 = 0.025, "max thrown stone size" [0.005..=0.06, "m", 0.001];
        /// Target gravel mass per size bin, kg.
        pub part_kg: f64 = 0.002, "stone bin mass" [5e-4..=0.02, "kg", 5e-4];
        /// Maximum stones per bin tracked individually.
        pub singles: f64 = 3., "max single stones per bin" [1.0..=10.0, "", 1.0];
        /// Representative silt grain diameter for tensile cohesion, m.
        pub silt_m: f64 = 0.000056, "silt cohesion diameter" [1e-5..=2e-4, "m", 5e-6];
        /// Surface tension of water holding wet spinning clods, N/m.
        pub gamma_n_m: f64 = 0.0728, "water surface tension" [0.03..=0.12, "N/m", 0.002];
    }
}

/// Pieces followed one by one, each with its own flight, spin and landing.
const LEADERS: usize = 6;
/// Number of fragments larger than d falls with d^-2.5. Perfect & Blevins
/// (1997) measured 2.0 to 2.6 on tilled silt loam, Gimenez & Allmaras 2.1 to 3.2.
const RANK: f64 = 1. / 2.5;
const PARTS: usize = 6;

/// One size group of a broken lump.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Shard {
    /// Part of the lump's volume.
    pub share: f64,
    /// Size with the group's ratio of volume to projected area, metres.
    pub diameter: f64,
    pub count: f64,
}

/// Break `volume` into pieces no larger than `largest` and no smaller than
/// `finest`. The k-th largest piece measures d1*k^(-1/2.5). The first
/// entries hold one piece each, the last two hold the many small ones.
pub fn shards(volume: f64, largest: f64, finest: f64) -> [Shard; LEADERS + 2] {
    shards_with(volume, largest, finest, &BreakupParams::default())
}

/// Break `volume` into size groups using caller-supplied breakup parameters.
pub fn shards_with(
    volume: f64,
    largest: f64,
    finest: f64,
    p: &BreakupParams,
) -> [Shard; LEADERS + 2] {
    let mut out = [Shard::default(); LEADERS + 2];
    if !(volume > 0. && largest > 0.) {
        return out;
    }
    let ball = |d: f64| PI / 6. * d.powi(3);
    let finest = finest.min(largest);
    if largest < finest * 1.5 {
        out[LEADERS] = Shard {
            share: 1.,
            diameter: largest,
            count: volume / ball(largest),
        };
        return out;
    }
    // Volume of one family, in units of its largest piece, up to rank n.
    let family = |n: f64| {
        let head: f64 = (1..=LEADERS).map(|k| (k as f64).powf(-3. * RANK)).sum();
        head + 5. * ((LEADERS as f64 + 0.5).powf(-0.2) - n.max(LEADERS as f64 + 0.5).powf(-0.2))
    };
    let ranks = |d1: f64| (d1 / finest).powf(2.5);
    let mut first = largest;
    for _ in 0..3 {
        first = largest.min((volume / (PI / 6. * family(ranks(first)))).cbrt());
    }
    let last = ranks(first).max(LEADERS as f64 + 1.);
    let families = (volume / (ball(first) * family(last))).max(1.);
    let mut left = 1.;
    let mut start = 0.5;
    for (k, s) in out[..LEADERS].iter_mut().enumerate() {
        let rank = ((k + 1) as f64 / families).max(1.);
        let d = first * rank.powf(-RANK);
        let share = ball(d) / volume;
        if d < p.leader_m || share > left {
            break;
        }
        *s = Shard {
            share,
            diameter: d,
            count: 1.,
        };
        left -= share;
        start = rank + 0.5;
    }
    // Two populations meet at the rank where each holds half the rest.
    let v = |k: f64| k.powf(-0.2);
    let middle = (0.5 * (v(start) + v(last))).powi(-5);
    for (s, (a, b)) in out[LEADERS..]
        .iter_mut()
        .zip([(start, middle), (middle, last)])
    {
        if b <= a {
            continue;
        }
        let share = left * 0.5;
        // Sauter mean over ranks a to b of d1*k^(-1/2.5).
        let diameter = (first * (a * b).powf(-0.2)).max(finest);
        *s = Shard {
            share,
            diameter,
            count: share * volume / ball(diameter),
        };
    }
    if out[LEADERS + 1].share == 0. {
        out[LEADERS].share = left;
    }
    out
}

/// One stone's diameter from each of `parts` of equal mass, the largest first.
/// Mass below a size grows with its root (Fuller and Thompson 1907), as gravel
/// roads are graded to pack.
fn stones(parts: usize, seed: u32, p: &BreakupParams) -> impl Iterator<Item = f64> {
    let [low, high] = [p.stone_min_m, p.stone_max_m].map(f64::sqrt);
    (0..parts).map(move |k| {
        let within = 0.5 + 0.5 * throw_of_dice(seed, 40 + k as u32);
        let rank = 1. - (k as f64 + within) / parts as f64;
        (low + (high - low) * rank).powi(2)
    })
}

/// A repeatable number in [-1, 1) for piece `k` of lump `seed`.
pub fn throw_of_dice(seed: u32, k: u32) -> f64 {
    let mut x = (u64::from(seed) << 32 | u64::from(k)).wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    (x ^ (x >> 31)) as i64 as f64 / 2_f64.powi(63)
}

/// Largest ball that survives turning at `omega`. Tension at the middle of a
/// spinning body of size d is rho*(omega*d)²/8. Water holds a lump without
/// any strength until that tension passes the capillary pressure 4*gamma/d.
pub fn largest_spinning(strength_pa: f64, wet: f64, density: f64, omega: f64) -> f64 {
    largest_spinning_with(strength_pa, wet, density, omega, &BreakupParams::default())
}

/// Largest surviving spinning ball using caller-supplied breakup parameters.
pub fn largest_spinning_with(
    strength_pa: f64,
    wet: f64,
    density: f64,
    omega: f64,
    p: &BreakupParams,
) -> f64 {
    let w2 = density * omega * omega;
    if w2 <= 0. {
        return f64::INFINITY;
    }
    let solid = (8. * strength_pa / w2).sqrt();
    let drop = (32. * p.gamma_n_m * wet.clamp(0., 1.) / w2).cbrt();
    solid.max(drop)
}

/// Tensile strength in Pa of the soil between the stones.
fn tension([_, sand, dirt, mud]: [f64; 4], moisture: f64, p: &BreakupParams) -> f64 {
    let fines = dirt + mud;
    let all = (sand + fines).max(f64::MIN_POSITIVE);
    (sand * tensile(moisture, SAND_M) + fines * tensile(moisture, p.silt_m).max(p.fines_pa)) / all
}

/// Pressure in Pa at which a clod flattens where it strikes. Soil is about
/// ten times as strong in compression as in tension.
pub fn crush_pressure(parts: [f64; 4], moisture: f64) -> f64 {
    crush_pressure_with(parts, moisture, &BreakupParams::default())
}

/// Clod crush pressure using caller-supplied breakup parameters, Pa.
pub fn crush_pressure_with(parts: [f64; 4], moisture: f64, p: &BreakupParams) -> f64 {
    if parts[0] > 0.5 * total(parts) {
        return f64::INFINITY;
    }
    10. * tension(parts, moisture, p)
}

/// Pressure in Pa at which the ground lets in a body of `size` metres:
/// Terzaghi's terms for cohesion and for the ground's own weight. Between
/// stones there is no way in.
pub fn bearing_pressure(parts: [f64; 4], moisture: f64, size: f64) -> f64 {
    bearing_pressure_with(parts, moisture, size, &BreakupParams::default())
}

/// Ground bearing pressure for clod impacts using caller-supplied breakup parameters, Pa.
pub fn bearing_pressure_with(parts: [f64; 4], moisture: f64, size: f64, p: &BreakupParams) -> f64 {
    crush_pressure_with(parts, moisture, p) + 20. * 1700. * G * size
}

impl Grain {
    /// Tear the lump into stones, clods and crumbs. Volume, linear momentum
    /// and centre of mass stay those of the whole.
    ///
    /// `area` is the ground or rubber the lump covered in m², which with its
    /// volume gives the thickness of the slab it was. Pieces let go one by
    /// one, so they scatter with `loose` times the launch speed in every
    /// direction.
    pub fn shatter(self, tread: TreadRelease, area: f64, loose: f64, seed: u32) -> Vec<Grain> {
        self.shatter_with(tread, area, loose, seed, &BreakupParams::default())
    }

    /// Tear the lump into stones, clods and crumbs using caller-supplied breakup parameters.
    pub fn shatter_with(
        self,
        tread: TreadRelease,
        area: f64,
        loose: f64,
        seed: u32,
        p: &BreakupParams,
    ) -> Vec<Grain> {
        let whole = self.volume();
        let mass = self.mass();
        let [length, width] = tread.extent;
        let usable = mass > 0. && area > 0. && length > 0. && width > 0. && tread.omega.is_finite();
        if !usable {
            let mut g = self;
            g.resolve_residue();
            return vec![g];
        }
        let slab = length.min(width).min(2. * whole / area);
        let mut out = Vec::with_capacity(2 * PARTS + LEADERS + 2);
        let [gravel, sand, dirt, mud] = self.volumes;
        let mut numbers = (0..).map(|k: u32| seed.wrapping_add(k * 97));
        if gravel > 0. {
            let parts = ((gravel * BULK_DENSITY[0] / p.part_kg) as usize).clamp(1, PARTS);
            for diameter in stones(parts, seed, p) {
                let volume = gravel / parts as f64;
                let count =
                    volume * BULK_DENSITY[0] / one_grain(diameter, measured::QUARTZ_DENSITY);
                // The lump holds this many on average. Less than one flies
                // as that share of a whole stone.
                let singles = if count <= p.singles { count.ceil() } else { 1. };
                for key in numbers.by_ref().take(singles as usize) {
                    let mut g = Self {
                        volumes: [volume / singles, 0., 0., 0.],
                        ..self
                    };
                    g.crumble(diameter, measured::QUARTZ_DENSITY);
                    out.push((g, (count <= p.singles).then_some(key)));
                }
            }
        }
        let volumes = [0., sand, dirt, mud];
        let volume = total(volumes);
        if volume > 0. {
            let density = weighted(volumes, BULK_DENSITY) / volume;
            let strength = tension(volumes, self.moisture, p);
            // Damp fines stay on the crumbs, dry ones come loose as dust,
            // which the wheel raises on its own account.
            let primary = if sand > dirt + mud {
                SAND_M
            } else {
                0.5 * SAND_M
            };
            let largest =
                largest_spinning_with(strength, self.moisture / 0.2, density, tread.omega, p)
                    .min(slab)
                    .max(primary);
            let pieces = shards_with(volume, largest, primary, p);
            for (s, key) in pieces.into_iter().zip(numbers) {
                if s.share <= 0. {
                    continue;
                }
                let mut g = Self {
                    volumes: volumes.map(|v| v * s.share),
                    ..self
                };
                g.packet = Packet::default();
                let alone = s.count <= 1.5 && g.mass() * 1.5 >= one_grain(s.diameter, density);
                if !alone {
                    g.crumble(s.diameter, density);
                }
                out.push((g, alone.then_some(key)));
            }
        }
        // Each lone piece sat somewhere on the slab and moves as that spot
        // of the turning wheel did.
        let strip = mul(tread.axle, width);
        let arc = mul(tread.tangent, length);
        let turn = |r: [f64; 3]| mul(cross(tread.axle, r), tread.omega);
        let scatter = loose * dot3(self.velocity, self.velocity).sqrt();
        let mut first = [0.; 3];
        let mut push = [0.; 3];
        for (g, lone) in &mut out {
            if let Some(key) = *lone {
                let at = add(
                    mul(strip, 0.5 * throw_of_dice(key, 0)),
                    mul(arc, 0.5 * throw_of_dice(key, 1)),
                );
                g.position = add(g.position, at);
                // An even spread over ±sqrt(3) has a deviation of one.
                let own = std::array::from_fn(|i| {
                    3_f64.sqrt() * scatter * throw_of_dice(key, 6 + i as u32)
                });
                g.velocity = add(g.velocity, add(turn(at), own));
                g.spin = add(g.spin, mul(tread.axle, tread.omega));
                g.orientation = random_pose(key);
                first = add(first, mul(at, g.mass()));
                push = add(push, mul(own, g.mass()));
            } else {
                g.packet.strip = strip;
                g.packet.arc = arc;
                g.packet.sigma_speed = turn(mul(arc, 1. / 12_f64.sqrt()));
                g.packet.scatter[0] = scatter;
            }
        }
        // A trace of soil too light to divide by has no lone pieces either.
        let level = |sum: [f64; 3]| {
            if sum == [0.; 3] {
                sum
            } else {
                mul(sum, -1. / mass)
            }
        };
        let (shift, recoil) = (level(first), level(push));
        for (g, _) in &mut out {
            g.position = add(g.position, shift);
            g.velocity = add(g.velocity, add(turn(shift), recoil));
        }
        out.into_iter().map(|(g, _)| g).collect()
    }

    /// Crumbs that come from all over a patch with these two sides in m, and
    /// that move apart at random with a deviation of `scatter` m/s.
    pub fn over(mut self, strip: [f64; 3], arc: [f64; 3], scatter: f64) -> Self {
        self.packet.strip = strip;
        self.packet.arc = arc;
        self.packet.scatter[0] = scatter;
        self
    }

    /// Turn the volume into equal crumbs of one diameter.
    pub fn crumble(&mut self, diameter: f64, bulk: f64) {
        self.packet = Packet::default();
        let one = one_grain(diameter, bulk);
        self.packet.radius = 0.5 * diameter;
        self.packet.count = self.mass() / one;
        let v = self.volume();
        self.packet.mineral_area = self.volumes.map(|x| if v > 0. { x / v } else { 0. });
    }
}

/// Mass in kg of one crumb. A single mineral grain has no pores, a crumb of
/// many grains has those of the soil it came from.
fn one_grain(diameter: f64, bulk: f64) -> f64 {
    let share = (SAND_M / diameter).min(1.);
    let density = bulk + (measured::QUARTZ_DENSITY - bulk) * share;
    density * PI / 6. * diameter.powi(3)
}

fn random_pose(key: u32) -> [f64; 4] {
    let q: [f64; 4] = std::array::from_fn(|i| throw_of_dice(key, 2 + i as u32));
    let n = q.iter().map(|x| x * x).sum::<f64>().sqrt();
    if n > 1e-3 {
        q.map(|x| x / n)
    } else {
        [0., 0., 0., 1.]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pieces_add_up_and_the_big_ones_come_first() {
        for (volume, largest, finest) in [
            (5e-4, 0.05, 0.0005),
            (2e-3, 0.03, 0.0005),
            (1e-6, 0.05, 0.0005),
            (5e-4, 0.00085, 0.00085),
            (1e-12, 0.02, 0.0005),
        ] {
            let s = shards(volume, largest, finest);
            let sum: f64 = s.iter().map(|s| s.share).sum();
            assert!((sum - 1.).abs() < 1e-9, "{volume} {largest}: {sum}");
            let sizes: Vec<_> = s
                .iter()
                .filter(|s| s.share > 0.)
                .map(|s| s.diameter)
                .collect();
            assert!(sizes.windows(2).all(|p| p[0] >= p[1]), "{sizes:?}");
            assert!(sizes[0] <= largest && *sizes.last().unwrap() >= finest * 0.999);
        }
    }

    fn lump(moisture: f64, omega: f64) -> (Grain, TreadRelease) {
        // A mud sector as the tread releases it: 0.7 kg on 0.1 by 0.34 m.
        let mut g = Grain::new([0., 1., 0.], [0., 8., -12.], [0., 0., 1e-4, 4.4e-4]);
        g.moisture = moisture;
        let tread = TreadRelease {
            omega,
            radius: 0.44,
            extent: [0.1, 0.34],
            axle: [1., 0., 0.],
            tangent: [0., 0.6, -0.8],
            stress_pa: 0.,
        };
        (g, tread)
    }

    #[test]
    fn mud_leaves_a_spinning_wheel_in_lumps_of_centimetres() {
        for moisture in [0.35, 0.9, 1.] {
            let (g, tread) = lump(moisture, 40.);
            let out = g.shatter(tread, 0.034, 0.06, 7);
            let mass = |r: &dyn Fn(&Grain) -> bool| -> f64 {
                out.iter().filter(|g| r(g)).map(Grain::mass).sum()
            };
            let coarse = mass(&|g| g.solid_radius() > 0.004) / g.mass();
            assert!(
                coarse > 0.3,
                "only {coarse:.2} of the mass at moisture {moisture} is lumps"
            );
            assert!(out.iter().all(|g| g.solid_radius() < 0.03));
        }
    }

    #[test]
    fn stones_leave_a_wheel_in_the_sizes_of_a_gravel_road() {
        // All of them used to be 47 mm wide, so that a lump held a fifth of
        // one stone and nobody ever saw it.
        let (mut mass, mut fine, mut whole) = (0., 0., 0.);
        for seed in 0..400 {
            let (mut g, tread) = lump(0.1, 40.);
            g.volumes = [1.2e-5, 0., 0., 0.];
            for s in g.shatter(tread, 0.034, 0.15, seed) {
                let d = 2. * s.solid_radius();
                assert!((0.002..=0.025).contains(&d), "{d} m");
                let one = one_grain(d, measured::QUARTZ_DENSITY);
                assert!((s.solid_count() * one / s.mass() - 1.).abs() < 1e-9);
                mass += s.mass();
                fine += s.mass() * f64::from(u8::from(d < 0.01));
                whole += s.solid_count();
            }
        }
        // Fuller: (root 10 - root 2) / (root 25 - root 2).
        assert!((fine / mass - 0.488).abs() < 0.02, "{}", fine / mass);
        assert!(whole / 400. > 20., "{} stones in 20 g", whole / 400.);
    }

    #[test]
    fn one_sector_does_not_fly_as_a_flat_sheet() {
        // The turning tyre spreads the pieces across their path only. What
        // spreads them along it is letting go at different moments.
        let (g, tread) = lump(0.35, 40.);
        let speed = dot3(g.velocity, g.velocity).sqrt();
        let ahead = mul(g.velocity, 1. / speed);
        let out: Vec<_> = (0..40)
            .flat_map(|seed| g.shatter(tread, 0.034, 0.15, seed))
            .filter(|g| g.solid_count() <= 1.)
            .map(|g| dot3(g.velocity, ahead) - speed)
            .collect();
        let sigma = (out.iter().map(|v| v * v).sum::<f64>() / out.len() as f64).sqrt();
        assert!(
            (0.1..0.2).contains(&(sigma / speed)),
            "{sigma} of {speed} m/s"
        );
    }

    #[test]
    fn breaking_moves_neither_mass_momentum_nor_the_centre() {
        for (moisture, gravel) in [(0.35, 0.), (0.9, 1e-4), (0., 5e-5)] {
            let (mut g, tread) = lump(moisture, 40.);
            g.volumes[0] = gravel;
            let out = g.shatter(tread, 0.034, 0.06, 3);
            let sum = |f: &dyn Fn(&Grain) -> f64| out.iter().map(f).sum::<f64>();
            let m = g.mass();
            assert!((sum(&Grain::mass) / m - 1.).abs() < 1e-9);
            for k in 0..3 {
                assert!((sum(&|g| g.mass() * g.velocity[k]) / m - g.velocity[k]).abs() < 1e-9);
                assert!((sum(&|g| g.mass() * g.position[k]) / m - g.position[k]).abs() < 1e-9);
            }
            for i in 0..4 {
                assert!((sum(&|g| g.volumes[i]) - g.volumes[i]).abs() < 1e-15);
            }
        }
    }
}
