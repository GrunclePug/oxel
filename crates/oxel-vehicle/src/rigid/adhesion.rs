//! Rubber pull-off stress from Yuan et al. (2025), Tables 1–2 and Fig. 6.
//! The four calibration coupons share a 3.225 kPa preload and 30 s contact.
//! Inputs are dry-mass fractions, including the JTG <5 um fraction.
//! Rolling pickup kinetics are tested separately in tread::stock.
struct Coupon {
    clay: f64,
    plastic: f64,
    liquid: f64,
    // Water mass per dry mass, normal tensile stress in Pa.
    curve: [(f64, f64); 6],
}

// Calibration knots read from Yuan et al. (2025), Tables 1–2 and Fig. 6.
const DATA: [Coupon; 4] = [
    Coupon {
        clay: 0.1587,
        plastic: 0.1961,
        liquid: 0.2904,
        curve: [
            (0.1963, 2620.),
            (0.2431, 10150.),
            (0.2721, 12830.),
            (0.2865, 14830.),
            (0.3005, 18240.),
            (0.3405, 10810.),
        ],
    },
    Coupon {
        clay: 0.3181,
        plastic: 0.2521,
        liquid: 0.3537,
        curve: [
            (0.1903, 880.),
            (0.2693, 3030.),
            (0.3025, 4930.),
            (0.3312, 14910.),
            (0.3524, 23490.),
            (0.3761, 15310.),
        ],
    },
    Coupon {
        clay: 0.3679,
        plastic: 0.2433,
        liquid: 0.3695,
        curve: [
            (0.1945, 3120.),
            (0.2718, 8980.),
            (0.3185, 12740.),
            (0.3556, 19310.),
            (0.3756, 26410.),
            (0.3951, 12740.),
        ],
    },
    Coupon {
        clay: 0.4952,
        plastic: 0.2258,
        liquid: 0.4148,
        curve: [
            (0.1943, 2440.),
            (0.3027, 9420.),
            (0.3416, 14600.),
            (0.3617, 20490.),
            (0.4069, 34490.),
            (0.4178, 17800.),
        ],
    },
];

impl Coupon {
    fn stress(&self, water: f64) -> f64 {
        let (w, p) = self.curve[0];
        if water < w {
            // Model closure below the first measured point. Both sides
            // of a potential bridge must be wetted for it to transmit pull.
            return p * (water.max(0.) / w).powi(2);
        }
        for i in 1..self.curve.len() {
            let (b, pb) = self.curve[i];
            if water <= b || i == self.curve.len() - 1 {
                let (a, pa) = self.curve[i - 1];
                return (pa + (water - a) * (pb - pa) / (b - a)).max(0.);
            }
        }
        unreachable!()
    }
}

fn interval(clay: f64) -> (&'static Coupon, &'static Coupon, f64) {
    let hi = if clay <= DATA[1].clay {
        1
    } else if clay <= DATA[2].clay {
        2
    } else {
        3
    };
    let (a, b) = (&DATA[hi - 1], &DATA[hi]);
    (a, b, ((clay - a.clay) / (b.clay - a.clay)).clamp(0., 1.))
}

/// Static normal pull-off stress in Pa. Supply measured plastic and liquid
/// limits as gravimetric fractions. Clay interpolation holds the end soils
/// outside their measured range. Dry and invalid samples give zero.
pub fn pull_off_pa(clay: f64, plastic: f64, liquid: f64, water: f64) -> f64 {
    if water <= 0.
        || liquid <= plastic
        || ![clay, plastic, liquid, water].iter().all(|x| x.is_finite())
    {
        return 0.;
    }
    let (a, b, f) = interval(clay);
    let li = (water - plastic) / (liquid - plastic);
    let stress = |s: &Coupon| s.stress(s.plastic + li * (s.liquid - s.plastic));
    let pa = stress(a);
    pa + f * (stress(b) - pa)
}

/// No Atterberg tests exist for the game's fine end members. Assign silt
/// and clay proxies I and VI and interpolate limits between adjacent soils.
/// This is a material mapping assumption, separate from the coupon score.
pub(super) fn fines_pa(mud_share: f64, water: f64) -> f64 {
    let clay = DATA[0].clay + (DATA[3].clay - DATA[0].clay) * mud_share;
    let (a, b, f) = interval(clay);
    let wp = a.plastic + (b.plastic - a.plastic) * f;
    let wl = a.liquid + (b.liquid - a.liquid) * f;
    pull_off_pa(clay, wp, wl, water)
}
