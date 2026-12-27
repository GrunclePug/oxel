//! A balance relative to the unmodified site. Subtract the initial condition
//! *on each patch* before summation. Extending the world adds no apparent mass.
use crate::{Domain, ground::GroundCell};
use oxel_soil::BULK_DENSITY;

#[derive(Clone, Copy, Debug, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub struct Inventory {
    /// Signed free, frozen, pore and retained-liquid differences, m³ water.
    pub water_m3: f64,
    pub snow_swe_m3: f64,
    pub pore_m3: f64,
    pub snow_liquid_m3: f64,
    pub spray_m3: f64,
    pub airborne_snow_m3: f64,
    pub tyre_snow_m3: f64,
    /// Mist that dried in flight and left the ground's budget.
    pub vapour_m3: f64,
    /// Water that this ground gave to the sky, less what it got, since it was
    /// first touched.
    pub sky_m3: f64,
    /// Total mineral balance including bed, sediment, particles and tyres.
    pub minerals_m3: [f64; 4],
    /// Suspended loose volumes only. Already included in minerals_m3.
    pub sediment_m3: [f64; 4],
    pub tyre_m3: [f64; 4],
}
impl Inventory {
    pub fn water_equivalent_m3(&self) -> f64 {
        self.water_m3
            + self.snow_swe_m3
            + self.pore_m3
            + self.snow_liquid_m3
            + self.spray_m3
            + self.airborne_snow_m3
            + self.tyre_snow_m3
            + self.vapour_m3
            + self.sky_m3
    }
    pub(crate) fn offset_bed(&mut self, other: &Self, scale: f64) {
        self.water_m3 += scale * other.water_m3;
        self.snow_swe_m3 += scale * other.snow_swe_m3;
        self.snow_liquid_m3 += scale * other.snow_liquid_m3;
        self.pore_m3 += scale * other.pore_m3;
        for i in 0..4 {
            self.minerals_m3[i] += scale * other.minerals_m3[i];
            self.sediment_m3[i] += scale * other.sediment_m3[i];
        }
    }
    pub(crate) fn from_cells(cells: &[GroundCell], area: f64) -> Self {
        let mut inv = Self::default();
        for c in cells {
            let w = &c.env.water;
            inv.water_m3 += w.depth * area;
            inv.snow_swe_m3 += c.env.snow_swe * area;
            inv.pore_m3 += c.env.pore_water * area;
            inv.snow_liquid_m3 += c.env.snow_liquid * area;
            for (j, lane) in w.cargo[4..].as_chunks::<3>().0.iter().enumerate() {
                let suspended = lane.iter().sum::<f64>() * area;
                inv.minerals_m3[j] += c.layer.soil[j] * area + suspended;
                inv.sediment_m3[j] += suspended;
            }
        }
        inv
    }
}
impl Domain {
    /// Diagnostic, O(all altered cells). Includes retained off-screen deposits
    /// and suspended material. Excludes vehicle displacement of the fluid.
    pub fn inventory(&self) -> Inventory {
        let mut inv = Inventory::default();
        for t in &self.bed.map.patches {
            if !t.altered {
                continue;
            }
            let mut a = Inventory::from_cells(&t.data, t.area());
            a.offset_bed(&t.baseline, -1.);
            inv.offset_bed(&a, 1.);
            inv.sky_m3 -= t.sky.as_ref().map_or(0., |s| s.gave);
        }
        for key in self.bed.map.sleeping_keys() {
            let Some(t) = self.bed.map.archived(key) else {
                continue;
            };
            inv.offset_bed(&t.difference(), 1.);
            inv.sky_m3 -= t.sky.as_ref().map_or(0., |s| s.gave);
        }
        inv.sky_m3 -= self.bed.map.weather.as_ref().map_or(0., |w| w.lost);
        let debris = &self.bed.debris;
        inv.spray_m3 = debris.water();
        inv.airborne_snow_m3 = debris.airborne_snow();
        inv.vapour_m3 = debris.haze.vapour_m3;
        for (v, x) in inv.minerals_m3.iter_mut().zip(debris.minerals()) {
            *v += x;
        }
        for (v, x) in inv.minerals_m3.iter_mut().zip(self.bed.murk.minerals()) {
            *v += x;
        }
        for w in &self.truck.wheels {
            let cargo = w.inventory();
            inv.tyre_snow_m3 += cargo.snow_kg * 0.001;
            for (j, rho) in BULK_DENSITY.iter().enumerate() {
                let v = cargo.mineral_kg[j] / rho;
                inv.tyre_m3[j] += v;
                inv.minerals_m3[j] += v;
            }
        }
        inv
    }
}
