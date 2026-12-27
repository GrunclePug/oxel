//! Fix all six coordinates in a towing tank. The balance reads reactions at
//! the transom keel. No thrust, feedback controller or propeller forces.
//! See data/SOURCES.md for the measured rows and their draught convention.
use glam::{DQuat, DVec3};
use oxel_boat::{
    body::Sea,
    data::numbers,
    designs::FIRST,
    foil::{G, NU, RHO, friction},
    hull::{Hull, Section},
    tow::Tank,
};
use std::f64::consts::PI;

#[derive(Clone, Copy)]
struct Test {
    beam: f64,
    beta: f64,
    trim: f64,
    speed: f64,
    draft: f64,
}

#[derive(Default)]
struct Balance {
    lift: f64,
    drag: f64,
    cp: f64,
    keel: f64,
    chine: f64,
    buoyancy: f64,
    skin: f64,
}

impl Test {
    fn prism(self, lengths: f64, count: usize) -> Hull {
        let half = self.beam / 2.;
        Hull::new(lengths * self.beam, count, true, |_| Section {
            side: vec![
                [0., 0.],
                [half, half * self.beta.to_radians().tan()],
                [half, self.beam],
            ],
            chine: 1,
        })
    }
    fn cv2(self) -> f64 {
        self.speed.powi(2) / (G * self.beam)
    }
    fn balance(self, hull: Hull, waves: bool) -> Balance {
        let mut tank = Tank {
            hull,
            mass: RHO * self.beam.powi(3),
            centre: DVec3::ZERO,
            gyration: [self.beam; 2],
            step: 1. / 120.,
            sea: Sea::default(),
            patch: waves.then_some(128),
        };
        let mut body = tank.body();
        body.at.y = -self.draft;
        body.turn = DQuat::from_rotation_x(-self.trim.to_radians());
        body.free = [0.; 6];
        // Without waves the second step has all its carried momentum.
        let h = tank.step;
        let time = if waves { 6. } else { 2. * h };
        let scale = 0.5 * RHO * (self.speed * self.beam).powi(2);
        let mut r = Balance::default();
        let (mut normal, mut moment, mut count) = (0., 0., 0.);
        tank.run(self.speed, time, &body, |t, b, wet, _| {
            if t + 0.5 * h < 0.75 * time {
                return;
            }
            let [_, lift, back, pitch, _, _] = wet.impulse;
            let up = b.turn * DVec3::Y;
            normal += lift * up.y + back * up.z;
            moment -= pitch;
            count += 1.;
            r.lift += lift / (scale * h);
            r.drag -= back / (scale * h);
            r.skin -= wet.rubbed.z / (scale * h);
            r.buoyancy += wet.loads.iter().map(|(_, _, f)| f[1]).sum::<f64>() / scale;
            r.keel += wet.keel / self.beam;
            r.chine += wet.chine / self.beam;
        });
        r.cp = moment / (normal * self.beam);
        for field in [
            &mut r.lift,
            &mut r.drag,
            &mut r.keel,
            &mut r.chine,
            &mut r.skin,
            &mut r.buoyancy,
        ] {
            *field /= count;
        }
        r
    }
    // Savitsky (1964), Eqs. 3–4, lift curves and Eq. 28. Draft is at the
    // transom. Angles in the empirical lift law are in degrees.
    fn reference(self) -> Balance {
        let (t, b) = (self.trim.to_radians(), self.beta.to_radians());
        let keel = self.draft / (self.beam * t.sin());
        let chine = keel - b.tan() / (PI * t.tan());
        let mean = 0.5 * (keel + chine);
        let lift = |flat: f64| flat - 0.0065 * self.beta * flat.powf(0.6);
        let dynamic = self.trim.powf(1.1) * 0.012 * mean.sqrt();
        let total = lift(dynamic + self.trim.powf(1.1) * 0.0055 * mean.powf(2.5) / self.cv2());
        let cp = mean * (0.75 - 1. / (5.21 * self.cv2() / mean.powi(2) + 2.39));
        // ITTC-57 on the principal area at tow speed, excluding spray.
        let skin = friction(self.speed * self.beam * mean / NU) * mean / b.cos();
        Balance {
            lift: total,
            drag: total * t.tan() + skin / t.cos(),
            cp,
            keel,
            chine,
            buoyancy: total - lift(dynamic),
            skin,
        }
    }
    fn print(self, name: &str, r: Balance) {
        let Self {
            beam,
            beta,
            trim,
            speed,
            draft,
        } = self;
        let Balance {
            lift,
            drag,
            cp,
            keel,
            chine,
            buoyancy,
            skin,
        } = r;
        let cv = self.cv2().sqrt();
        let kmh = 3.6 * speed;
        println!(
            "{name},{beam},{beta},{trim},{kmh:.6},{cv:.6},{draft:.7},{lift:.7},{drag:.7},{cp:.6},{keel:.6},{chine:.6},{buoyancy:.7},{skin:.7}"
        );
    }
}

fn main() {
    let waves = std::env::args().any(|s| s == "--waves");
    println!("run,beam,beta,trim,kmh,cv,draft,cl,cd,cp_b,keel_b,chine_b,static_cl,skin_cd");
    for trim in [2_f64, 4., 6.] {
        for draft in [0.25, 0.31, 0.37] {
            for kmh in (40..=110).step_by(10) {
                let t = Test {
                    beam: FIRST.beam,
                    beta: 13.,
                    trim,
                    speed: f64::from(kmh) / 3.6,
                    draft,
                };
                t.print("Savitsky", t.reference());
                t.print("prism", t.balance(t.prism(5., 240), false));
                t.print("boat", t.balance(FIRST.hull(24).painted(), false));
                if waves && draft == 0.31 {
                    t.print("wake", t.balance(FIRST.hull(24).painted(), true));
                }
            }
        }
    }
    let beam: f64 = 0.1016;
    for row in numbers(include_str!("../data/naca_2876.csv")) {
        let [trim, cv, chine, _, keel, cp, lift, drag] = row[..] else {
            panic!("TN 2876 table I")
        };
        let t = Test {
            beam,
            beta: 20.,
            trim,
            speed: cv * (G * beam).sqrt(),
            draft: keel * beam * trim.to_radians().sin(),
        };
        t.print(
            "NACA",
            Balance {
                lift,
                drag,
                cp,
                keel,
                chine,
                buoyancy: f64::NAN,
                skin: f64::NAN,
            },
        );
        t.print("model", t.balance(t.prism(9., 432), false));
        t.print("fit", t.reference());
    }
}
