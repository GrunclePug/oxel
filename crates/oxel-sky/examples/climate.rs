//! The climate of the weather model, for whoever tunes it.
//! `cargo run --release --example climate -p oxel-sky -- [years] [name=value]...`
//! lets a season settle and prints for each year what came in and went out and
//! the target numbers checked by the rigs, and means around latitudes for the last. A
//! name is a field of `Climate`, with `.0` or `.1` for a pair. `step=seconds`
//! sets the length of a step, `n=cells` those along a face, and `save=file`
//! keeps the state every few minutes and goes on from there when run again.
use oxel_sky::{
    Planet, Weather,
    weather::{Climate, LAYERS, earth},
};
use std::time::Instant;

#[path = "../../oxel-validation/src/rigs/subjects/sky/weather/year.rs"]
mod year;
use year::{WINTER, Year, latitude};

fn set(climate: &mut Climate, name: &str, value: f64) {
    let field = match name {
        "vapour.0" => &mut climate.vapour[0],
        "vapour.1" => &mut climate.vapour[1],
        "vapour.2" => &mut climate.vapour[2],
        "window.0" => &mut climate.window[0],
        "window.1" => &mut climate.window[1],
        "window.2" => &mut climate.window[2],
        "window.3" => &mut climate.window[3],
        "carbon.0" => &mut climate.carbon[0],
        "carbon.1" => &mut climate.carbon[1],
        "ozone" => &mut climate.ozone,
        "sun_absorbed" => &mut climate.sun_absorbed,
        "sun_scattered" => &mut climate.sun_scattered,
        "cloud_from" => &mut climate.cloud_from,
        "cloud_water" => &mut climate.cloud_water,
        "rise_time" => &mut climate.rise_time,
        "rise_humidity" => &mut climate.rise_humidity,
        "waves.0" => &mut climate.waves[0],
        "waves.1" => &mut climate.waves[1],
        "sea_depth" => &mut climate.sea_depth,
        "currents" => &mut climate.currents,
        "sea_mixing" => &mut climate.sea_mixing,
        "start.0" => &mut climate.start[0],
        "start.1" => &mut climate.start[1],
        other => panic!("no field {other}"),
    };
    *field = value;
}

fn table(title: &str, year: &Year, columns: &[(&str, &[usize], usize)]) {
    println!(
        "\n{title}\n lat {}",
        columns
            .iter()
            .map(|c| format!("{:>8}", c.0))
            .collect::<String>()
    );
    let columns: Vec<_> = columns.iter().map(|c| year.mean(c.1, c.2)).collect();
    for row in (0..73).step_by(4) {
        let cells: String = columns.iter().map(|c| format!("{:8.2}", c[row])).collect();
        println!("{:4.0} {cells}", latitude(row));
    }
}

/// The first of October, s.
const AUTUMN: f64 = 273. * 86_400.;

fn main() {
    let (mut climate, mut years, mut n, mut dt) = (Climate::earth(), 2, 24, 1800.);
    let mut file = None;
    for word in std::env::args().skip(1) {
        match word.split_once('=') {
            Some(("n", v)) => n = v.parse().expect("cells along a face"),
            Some(("step", v)) => dt = v.parse().expect("seconds"),
            Some(("save", v)) => file = Some(v.to_owned()),
            Some((name, v)) => set(&mut climate, name, v.parse().expect("a number")),
            None => years = word.parse().expect("years"),
        }
    }
    let day = (86_400. / dt) as usize;
    let weather = Weather::new(&Planet::earth(), climate, n, earth()).expect("Earth has air");
    let mut weather = weather.starting(AUTUMN);
    let start = Instant::now();
    if let Some(bytes) = file.as_ref().and_then(|f| std::fs::read(f).ok()) {
        let numbers = bytes.as_chunks::<8>().0;
        let state: Vec<f64> = numbers.iter().map(|b| f64::from_le_bytes(*b)).collect();
        assert!(weather.go_on(&state), "a save of the same cells");
        println!("goes on from day {:.1}", weather.time() / 86_400.);
    } else {
        (0..92 * day).for_each(|_| weather.step(dt));
    }
    let mut saved = Instant::now();
    let mut save = |weather: &mut Weather| {
        if let Some(file) = file.as_ref().filter(|_| saved.elapsed().as_secs() > 180) {
            let state = weather.state();
            let bytes: Vec<u8> = state.iter().flat_map(|x| x.to_le_bytes()).collect();
            std::fs::write(file, bytes).expect("a file to save to");
            saved = Instant::now();
        }
    };
    let mut year = None;
    for y in 1..=years {
        let (before, mut vapour) = (weather.books(), 0.);
        let seen = Year::watch(&mut weather, 365, dt, |w| {
            vapour += w.books().vapour / 365.;
            save(w);
        });
        let after = weather.books();
        println!(
            "year {y}: {:.2} K, kept {:.2}, sent {:.2}, {:.3} W/m2 gained, vapour {vapour:.1} kg/m2, \
             books of air {:.0e}, of water {:.0e}, {:.0} s",
            seen.planet(0),
            seen.planet(7),
            seen.planet(8),
            (after.heat - before.heat) / (365. * 86_400.),
            after.air / before.air - 1.,
            (after.water - before.water) / vapour,
            start.elapsed().as_secs_f64(),
        );
        for (id, value) in seen.numbers() {
            print!("{} {value:.2}  ", id.trim_start_matches("w-"));
        }
        println!();
        year = Some(seen);
    }
    let Some(year) = year else { return };
    let (w, y, july) = (
        &WINTER[..],
        &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11][..],
        &[5, 6, 7][..],
    );
    table(
        "Year, December to February, and June to August",
        &year,
        &[
            ("T 2 m", y, 0),
            ("rain", y, 3),
            ("cover", y, 4),
            ("u 10 m", y, 2),
            ("kept", y, 7),
            ("sent", y, 8),
            ("T winter", w, 0),
            ("u200", w, 1),
            ("u200 jul", july, 1),
            ("T850 jul", july, 5),
            ("T500 jul", july, 6),
        ],
    );
    for (title, from, months) in [
        ("Wind to the east", 9, w),
        ("Temperature", 10, w),
        ("Relative humidity", 11, y),
        ("Cover", 12, y),
    ] {
        let names = ["lowest", "2", "3", "4", "5", "6", "7", "8", "9"];
        let columns: Vec<_> = (0..LAYERS)
            .map(|i| (names[i], months, from + 4 * i))
            .collect();
        table(title, &year, &columns);
    }
}
