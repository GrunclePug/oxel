//! Air of four planets against their measured columns.
use super::{TARGETS, table::table};
use crate::{Bench, Rig};
use oxel_sky::{
    Air, Planet, Profile, Wind,
    air::{Grey, Heat},
    gas::Mix,
    light::{COLOURS, clean_air},
};

pub const EARTH: Rig = Rig::new(
    "sky/standard-air",
    "US Standard Atmosphere 1976, tables I to III",
    |b| {
        let c = Profile::of(&Planet::earth()).expect("Earth has air");
        for (id, got) in [
            ("c-earth-p-5", c.at(5e3).pressure),
            ("c-earth-rho-11", c.at(11e3).density()),
            ("c-earth-t-71", c.at(71e3).temperature),
            ("c-earth-p-86", c.at(86e3).pressure),
            ("c-earth-rho-400", c.at(400e3).density()),
        ] {
            b.target(&TARGETS, id, got);
        }
        // The whole table, up to where the gases go apart.
        let table = table!("us76.csv");
        let lines = || table.iter().filter(|r| r.text("part") == "table");
        type Part = (&'static str, &'static str, fn(&Air) -> f64);
        let parts: [Part; 5] = [
            ("pressure", "p_Pa", |a| a.pressure),
            ("density", "rho_kg_m3", |a| a.density()),
            ("temperature", "t_K", |a| a.temperature),
            ("speed of sound", "sound_m_s", |a| a.sound()),
            ("viscosity", "viscosity_Pa_s", |a| a.viscosity),
        ];
        for (what, column, of) in parts {
            let off: Vec<[f64; 2]> = lines()
                .filter(|r| r.need("z_km") <= 86.)
                .filter_map(|r| {
                    let z = r.need("z_km");
                    let seen = r.number(column)?;
                    Some([z, 100. * (of(&c.at(z * 1e3)) / seen - 1.)])
                })
                .collect();
            let worst = off.iter().fold(0f64, |w, o| w.max(o[1].abs()));
            b.within(
                &format!("{what} up to 86 km, off by at most"),
                "%",
                worst,
                0. ..=1.,
            )
            .must();
            b.curve(&format!("{what} off"), ["km", "%"], off);
        }
    },
);

/// The data of Phoenix begin 14 km up with 227.65 Pa. That sets the ground.
pub fn phoenix() -> Profile {
    let guess = Profile::of(&Planet::mars(762., 237.)).expect("Mars has air");
    Profile::of(&Planet::mars(762. * 227.65 / guess.at(14e3).pressure, 237.)).expect("Mars has air")
}
pub fn viking_2() -> Profile {
    Profile::of(&Planet::mars(782., 226.)).expect("Mars has air")
}

pub const MARS: Rig = Rig::new(
    "sky/air-of-mars",
    "Entry profiles of Viking 1 and 2 (1976) and Phoenix (2008), Planetary Data System",
    |b| {
        let one = Profile::of(&Planet::mars(762., 237.)).expect("Mars has air");
        for (id, got) in [
            ("c-mars-rho-10", one.at(10e3).density()),
            ("c-mars-rho-60", one.at(60e3).density()),
            ("c-mars2-rho-30", viking_2().at(30e3).density()),
            ("c-mars2-rho-80", viking_2().at(80e3).density()),
            ("c-mars3-rho-40", phoenix().at(40e3).density()),
        ] {
            b.target(&TARGETS, id, got);
        }
    },
);

/// Measured temperatures of one probe.
fn read(probe: &str) -> Vec<(f64, f64)> {
    let mut n: Vec<(f64, f64)> = table!("venus.csv")
        .iter()
        .filter(|r| r.text("probe") == probe)
        .filter_map(|r| Some((r.need("z_km") * 1e3, r.number("t_K")?)))
        .collect();
    n.sort_by(|a, b| a.0.total_cmp(&b.0));
    n
}
fn made(planet: &Planet) -> &Mix {
    &planet
        .air
        .as_ref()
        .expect("only planets with air come here")
        .mix
}

pub const VENUS: Rig = Rig::new(
    "sky/air-of-venus",
    "Pioneer Venus probes (Seiff and others 1980)",
    |b| {
        let mut planet = Planet::venus();
        planet.air.as_mut().expect("Venus has air").heat = Heat::Nodes(read("sounder"));
        let v = Profile::of(&planet).expect("Venus has air");
        b.target(&TARGETS, "c-venus-p-0", v.at(0.).pressure);
        b.target(&TARGETS, "c-venus-p-60", v.at(60e3).pressure);
        b.target(&TARGETS, "c-venus-rho-80", v.at(80e3).density());
    },
);

pub const TITAN: Rig = Rig::new(
    "sky/air-of-titan",
    "Huygens HASI, Planetary Data System 2006",
    |b| {
        let t = Profile::of(&Planet::titan()).expect("Titan has air");
        b.target(&TARGETS, "c-titan-p-0", t.at(0.).pressure);
        b.target(&TARGETS, "c-titan-t-cold", t.coldest(0., 80e3));
        b.target(&TARGETS, "c-titan-rho-100", t.at(100e3).density());
    },
);

/// Sunlight taken in and its split are those of Robinson and Catling 2012 for
/// Venus and Titan. For Earth 3 % is caught high up by ozone. Mars has thin
/// dust, summer sunlight and half the dry lapse rate. Nothing condenses in the
/// deep air of Venus, so it has the whole dry one.
pub const MADE: Rig = Rig::new(
    "sky/air-made-from-sunlight",
    "Robinson and Catling 2012, against the columns of the other rigs",
    |b| {
        let of = |like: Planet, p, t, sun, power, lapse| {
            let mix = made(&like).clone();
            let size = (like.gravity, like.radius);
            let grey = |mix: &Mix| Grey::new(mix, p, t, sun, power, lapse);
            Profile::of(&Planet::made(size, like.orbit, mix, grey)).expect("a made planet has air")
        };
        let e = of(
            Planet::earth(),
            101_325.,
            288.15,
            [(7., 90.), (233., 0.16)],
            2.,
            0.6,
        );
        b.target(&TARGETS, "c-grey-earth-5", e.at(5e3).temperature);
        b.target(&TARGETS, "c-grey-earth-cold", e.coldest(0., 20e3));
        let m = of(
            Planet::mars(762., 237.),
            762.,
            237.,
            [(0., 1.), (125., 0.)],
            1.,
            0.5,
        );
        b.target(&TARGETS, "c-grey-mars-20", m.at(18.7e3).temperature);
        let v = Profile::of(&Planet::venus()).expect("Venus has air");
        b.target(&TARGETS, "c-grey-venus-60", v.at(60e3).temperature);
        let t = of(
            Planet::titan(),
            146_600.,
            93.5,
            [(1.5, 120.), (1.1, 0.2)],
            4. / 3.,
            0.77,
        );
        b.target(&TARGETS, "c-grey-titan-cold", t.coldest(0., 80e3));
    },
);

pub const SCATTER: Rig = Rig::new(
    "sky/blue-of-the-air",
    "Bodhaine and others 1999, table 3; He and others 2021",
    |b| {
        let earth = |w: f64| clean_air(&Mix::earth(), 101_325., 288.15, w);
        for (id, w) in ["r-scatter-red", "r-scatter-green", "r-scatter-blue"]
            .into_iter()
            .zip(COLOURS)
        {
            b.target(&TARGETS, id, earth(w));
        }
        // Cross-sections of the table in cm2, for the molecules of 1 cm3.
        for (nm, listed) in [(680., 1.9035e-27), (560., 4.1908e-27)] {
            b.near(
                &format!("scattering at {nm} nm"),
                "1/Mm",
                earth(nm * 1e-9) * 1e6,
                listed * 2.546899e21 * 1e6,
                listed * 2.546899e21 * 1e4,
            );
        }
    },
);

pub const MAST: Rig = Rig::new(
    "sky/wind-on-a-mast",
    "NREL M2 mast, Colorado, January 2019",
    |b| {
        let wind = Wind {
            speed: 5.,
            towards: 0.,
            roughness: 0.01,
        };
        // Low by 0.06 at 2 m: the roughness that the mast sees up high is not
        // that of the grass at its foot.
        b.target(&TARGETS, "n-mast-2", wind.share(2.))
            .gap("known gap");
        b.target(&TARGETS, "n-mast-80", wind.share(80.));
        let seen = table!("mast.csv");
        let rows = seen
            .iter()
            .filter(|r| r.text("part") == "neutral, any direction");
        b.curve(
            "share of the wind at 10 m, law over measured",
            ["m", "1"],
            rows.map(|r| {
                [
                    r.need("z_m"),
                    wind.share(r.need("z_m")) / r.need("over_10m"),
                ]
            }),
        );
    },
);

pub fn put(b: &mut Bench, all: impl IntoIterator<Item = (&'static str, f64)>) {
    for (id, got) in all {
        b.target(&TARGETS, id, got);
    }
}
