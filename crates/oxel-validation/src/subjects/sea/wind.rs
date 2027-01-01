//! Wind waves against the fetch and duration laws, and a shallow lake.
use super::Rows;
use oxel_hydro::sea::surf::G;
use oxel_hydro::sea::wind;
use rayon::prelude::*;
pub fn wind() -> Rows {
    let mut out: Rows = [(10., 10.), (10., 100.), (20., 20.), (20., 200.), (7., 30.)]
        .par_iter()
        .flat_map(|&(u, km)| {
            let [h, t] = wind::fetch(u, km * 1e3, 4000.);
            vec![
                (format!("wind.{u}.{km}.height"), h),
                (format!("wind.{u}.{km}.period"), t),
            ]
        })
        .collect();
    out.push(("wind.time".into(), wind::duration(15., 6. * 3600., 600.)[0]));
    out.push((
        "wind.full".into(),
        wind::duration(10., 5. * 86400., 600.)[0] * G / 100.,
    ));
    out.push(("wind.lake".into(), wind::fetch(10., 10e3, 2.)[0]));
    out.push(("swell".into(), wind::swell(15.)));
    out
}
