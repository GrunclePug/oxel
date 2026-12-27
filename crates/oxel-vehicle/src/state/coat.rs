//! The common case is one mineral, at the same moisture across the wheel.
//! Keep like quantities together. Store the five visible dimensions only
//! where the mould and material cannot reproduce their exact bits.
use crate::rigid::{Mould, Tread, TreadCell};
use oxel_systems::state::invalid;
use serde::{Deserialize, Serialize};
use std::io;

#[derive(Serialize, Deserialize)]
pub(super) struct Coat {
    mineral: [Vec<f64>; 4],
    snow: Vec<f64>,
    water: Vec<f64>,
    moisture: Vec<f32>,
    gravel: Vec<f32>,
    density: Vec<f32>,
    temperature: Vec<f32>,
    exceptions: Vec<(usize, [f32; 5])>,
}

// A one-element column broadcasts one bit pattern, including signed zero.
fn column<T: Copy, U: Eq>(
    cells: &[TreadCell],
    value: impl Fn(&TreadCell) -> T,
    bits: impl Fn(T) -> U,
) -> Vec<T> {
    let first = value(&cells[0]);
    if cells.iter().all(|c| bits(value(c)) == bits(first)) {
        vec![first]
    } else {
        cells.iter().map(value).collect()
    }
}

fn at<T: Copy>(v: &[T], i: usize) -> T {
    if v.len() == 1 { v[0] } else { v[i] }
}

impl Coat {
    pub fn take(t: &mut Tread, m: &Mould, right: bool) -> Self {
        let mut exceptions = vec![];
        let cells = std::mem::take(&mut t.cells);
        for (i, &c) in cells.iter().enumerate() {
            let actual = [c.relief_m, c.recess_m, c.depth_m, c.film_m, c.coverage];
            if actual.map(f32::to_bits) != t.surface(m, right, i, c).map(f32::to_bits) {
                exceptions.push((i, actual));
            }
        }
        Self {
            mineral: std::array::from_fn(|j| column(&cells, |c| c.mineral_kg[j], f64::to_bits)),
            snow: column(&cells, |c| c.snow_kg, f64::to_bits),
            water: column(&cells, |c| c.water_kg, f64::to_bits),
            moisture: column(&cells, |c| c.moisture, f32::to_bits),
            gravel: column(&cells, |c| c.gravel_d50_m, f32::to_bits),
            density: column(&cells, |c| c.snow_density, f32::to_bits),
            temperature: column(&cells, |c| c.snow_temperature, f32::to_bits),
            exceptions,
        }
    }

    pub fn restore(self, t: &mut Tread, m: &Mould, right: bool) -> io::Result<()> {
        let n = 448 * 32;
        if !t.cells.is_empty()
            || (t.around, t.across) != (448, 32)
            || self.mineral.iter().any(|v| v.len() != 1 && v.len() != n)
            || [
                self.snow.len(),
                self.water.len(),
                self.moisture.len(),
                self.gravel.len(),
                self.density.len(),
                self.temperature.len(),
            ]
            .into_iter()
            .any(|len| len != 1 && len != n)
        {
            return Err(invalid("wrong tread dimensions"));
        }
        let mut exceptions = self.exceptions.into_iter().peekable();
        let mut cells = Vec::with_capacity(n);
        for i in 0..n {
            let mut c = TreadCell {
                relief_m: 0.,
                recess_m: 0.,
                depth_m: 0.,
                film_m: 0.,
                coverage: 0.,
                mineral_kg: std::array::from_fn(|j| at(&self.mineral[j], i)),
                snow_kg: at(&self.snow, i),
                water_kg: at(&self.water, i),
                moisture: at(&self.moisture, i),
                gravel_d50_m: at(&self.gravel, i),
                snow_density: at(&self.density, i),
                snow_temperature: at(&self.temperature, i),
            };
            [c.relief_m, c.recess_m, c.depth_m, c.film_m, c.coverage] =
                if let Some((_, dims)) = exceptions.next_if(|&(k, _)| k == i) {
                    dims
                } else {
                    t.surface(m, right, i, c)
                };
            cells.push(c);
        }
        if exceptions.next().is_some() {
            return Err(invalid("invalid tread index"));
        }
        t.cells = cells.into_boxed_slice();
        Ok(())
    }
}
