//! The measurements in `data/`, and the two published polynomials.

pub fn rows(text: &str) -> Vec<Vec<&str>> {
    text.lines()
        .skip(1)
        .filter(|l| !l.is_empty())
        .map(|l| l.split(',').collect())
        .collect()
}
pub fn numbers(text: &str) -> Vec<Vec<f64>> {
    rows(text)
        .iter()
        .map(|r| r.iter().map(|x| x.parse().unwrap_or(f64::NAN)).collect())
        .collect()
}

/// KT and KQ of the Wageningen B-series (Oosterveld and van Oossanen 1975).
pub fn bseries(blades: f64, area: f64, pitch: f64, j: f64) -> [f64; 2] {
    [
        include_str!("../data/bseries_kt.csv"),
        include_str!("../data/bseries_kq.csv"),
    ]
    .map(|text| {
        numbers(text)
            .iter()
            .map(|t| t[0] * j.powf(t[1]) * pitch.powf(t[2]) * area.powf(t[3]) * blades.powf(t[4]))
            .sum()
    })
}
