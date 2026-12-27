use oxel_hydro::{Column, Forcing, Immersion, WaterDomain, WheelMemory, advance_column, immerse};
use oxel_systems::STANDARD_GRAVITY as G;

const PITCH: f64 = 9. / 64.;
const SIDE: usize = 16;

struct Tank(Vec<Column>);

impl WaterDomain for Tank {
    fn water_lattice(&self) -> Option<[f64; 3]> {
        Some([PITCH * 0.5, PITCH * 0.5, PITCH])
    }

    fn water_cell(&mut self, x: f64, z: f64) -> Option<(&mut Column, f64)> {
        let index = |v: f64| {
            let i = (v / PITCH).floor() as isize + (SIDE / 2) as isize;
            (0..SIDE as isize).contains(&i).then_some(i as usize)
        };
        Some((&mut self.0[index(z)? * SIDE + index(x)?], PITCH * PITCH))
    }

    fn eject(&mut self, _: oxel_hydro::Spray) -> bool {
        false
    }
}

#[test]
fn a_suspended_spinner_scours_only_through_the_resulting_current() {
    let mut bed = Column::default();
    bed.water.depth = 0.42;
    bed.soil[1] = 0.15;
    bed.pore_water = bed.pore_capacity();
    let mut pool = Tank(vec![bed; SIDE * SIDE]);
    let request = Immersion {
        wheel: Some(0),
        position: [0., 0.55, 0.],
        axle: [1., 0., 0.],
        up: [0., 1., 0.],
        forward: [0., 0., 1.],
        radius: 0.44,
        width: 0.34,
        lug_height: 0.025,
        lug_front: 0.13,
        void_fraction: 0.6,
        omega: 36.,
        dt: 1. / 240.,
        ..Default::default()
    };
    let mut memory = WheelMemory::default();
    for _ in 0..12 {
        for c in &mut pool.0 {
            c.begin_contact();
        }
        let r = immerse(request, &mut memory, &mut pool);
        assert!(r.tread_ns > 0.);
    }
    let mut gain = 0.;
    for mut c in pool.0 {
        // A second tank initialized with the same current has identical
        // bed shear. Both rims clear the sand by 110 mm.
        let mut flow = bed;
        flow.water = c.water;
        let step = |c: &mut Column| advance_column(c, Forcing::default(), 1. / 60.);
        let truth = step(&mut flow);
        let got = step(&mut c);
        assert_eq!(got.bed_impulse_ns_m2, truth.bed_impulse_ns_m2);
        assert_eq!(got.soil_to_water_m, truth.soil_to_water_m);
        gain += got.soil_to_water_m[1];
        assert!((c.soil[1] + c.water.cargo[7..10].iter().sum::<f64>() - bed.soil[1]).abs() < 1e-15);
    }
    assert!(gain > 0.);
}

#[test]
fn rolling_sand_needs_shear_and_follows_the_current() {
    let mut bed = Column::default();
    bed.soil[1] = 1.;
    bed.water.depth = 0.02;
    let grain = 0.00086;
    assert_eq!(bed.bed_load(0, 0.2, grain, G), 0.);
    bed.water.vx = 0.1;
    assert_eq!(bed.bed_load(0, 0.2, grain, G), 0.);
    bed.water.vx = 1.;
    for invalid in [0., -grain, f64::NAN, f64::INFINITY] {
        assert_eq!(bed.bed_load(0, 0.15, invalid, G), 0.);
    }
    let down = bed.bed_load(0, 0.15, grain, G);
    // The same current rolls more where the grains weigh less.
    assert!(bed.bed_load(0, 0.15, grain, 1.62) > down);
    assert!(down > bed.bed_load(0, 0., grain, G));
    assert!(down <= bed.water.depth * bed.water.vx);
    assert_eq!(bed.bed_load(1, 0.15, grain, G), 0.);
    bed.water.vx = -1.;
    assert_eq!(bed.bed_load(0, -0.15, grain, G), -down);
    bed.snow_depth = 0.1;
    assert_eq!(bed.bed_load(0, -0.15, grain, G), 0.);
}
