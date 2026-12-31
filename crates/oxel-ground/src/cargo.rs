//! The tyre requests specific masses. Only material actually removed from a
//! column can leave on a lug. A rejected return remains in the tread.
use crate::{contact::Coupling, ground::GroundCell};
use oxel_soil::{
    BULK_DENSITY, Grain, TreadRelease,
    snow::{ICE, Snow},
};
use oxel_systems::GRAVITY;
use oxel_vehicle::Cargo;

/// Snow lands at a time in s. Its bonds broke when it was torn off.
pub fn deposit_snow(
    cell: &mut GroundCell,
    cargo: &Cargo,
    area: f64,
    travel: [f64; 2],
    now: f64,
    soil: &oxel_soil::SoilParams,
) {
    let snow = &mut cell.env;
    let added = cargo.snow_kg / (1000. * area);
    if added <= 0. {
        return;
    }
    let fraction = added / (snow.snow_swe + added);
    let mass_fraction = added / (snow.snow_swe + snow.snow_liquid + added);
    for (axis, v) in snow.snow_velocity.iter_mut().enumerate() {
        *v += (cargo.velocity[2 * axis] - *v) * mass_fraction;
    }
    let depth = 1000. * added / cargo.snow_density.clamp(50., ICE);
    snow.cover_with_params(
        &Snow {
            swe: added,
            depth,
            grain: cargo.snow_grain,
            ..Default::default()
        },
        now,
        &soil.snow_age,
        &soil.snow_bonds,
    );
    snow.snow_temp_c += fraction * (cargo.snow_temperature.min(0.) - snow.snow_temp_c);
    for (s, x) in cell.snow_drift.iter_mut().zip(travel) {
        *s += fraction * (x - *s);
    }
    cell.sync();
}
impl Coupling {
    pub fn cargo(&mut self, r: Cargo) -> Cargo {
        let at = self.origin.translated(r.point);
        let Some(spot) = self.map.open(at) else {
            return Default::default();
        };
        let out = self.cargo_at(r, at, spot);
        self.map.close(spot.sheet);
        out
    }
    /// Exchange with an already opened cell. The caller closes its sheet.
    pub(crate) fn cargo_at(
        &mut self,
        r: Cargo,
        at: crate::Location,
        spot: crate::atlas::leaf::Spot,
    ) -> Cargo {
        if r.take || r.contact {
            if self.wave_log.is_some() {
                let mut local_trace = crate::Diagnostics::default();
                let out = cargo_contact(&mut self.map, &mut local_trace, &self.soil, r, at, spot);
                if local_trace.cargo_impulse_ns != [0.; 3]
                    && let Some(log) = &mut self.wave_log
                {
                    log.record_cargo(local_trace.cargo_impulse_ns);
                }
                return out;
            }
            return cargo_contact(&mut self.map, &mut self.trace, &self.soil, r, at, spot);
        }
        let (serial, now, i) = (self.map.serial, self.map.now, spot.cell);
        let mut lies = None;
        let mut asleep = false;
        let tile = self.map.sheet_mut(spot.sheet);
        let area = tile.area();
        let receiver = tile.point(i).relative_to(at);
        let cell = &mut tile.data[i];
        let out = r;
        let layer = &mut cell.layer;
        let minerals = std::array::from_fn(|j| r.mineral_kg[j] / BULK_DENSITY[j]);
        // The tread supplies the actual contact state. On an inclined
        // cell a touching lug can lie above the cell's mean height.
        // What cannot rise a lug's height above the ground falls off the
        // tyre and does not fly.
        let top = r.point[1] + r.velocity[1].max(0.).powi(2) / (2. * GRAVITY);
        let airborne = !r.contact && top > cell.env.water.bed + 0.02;
        if minerals != [0.; 4] {
            if airborne {
                let mut g = Grain::new(r.point, r.velocity, minerals);
                g.moisture = r.moisture;
                self.debris.tear(
                    self.origin,
                    g,
                    TreadRelease {
                        omega: r.source_omega,
                        radius: r.source_radius,
                        extent: r.source_extent,
                        axle: r.source_axle,
                        tangent: r.source_tangent,
                        stress_pa: r.source_stress_pa,
                    },
                    r.source_area,
                );
            } else {
                let was = layer.depth();
                layer.deposit_moist(
                    minerals,
                    area,
                    [r.velocity[0], r.velocity[2]],
                    [receiver[0], 0., receiver[2]],
                    r.moisture,
                );
                lies = Some((layer.height(), layer.depth() - was));
            }
        }
        if r.snow_kg > 0. {
            if airborne {
                self.debris.shed_snow(self.origin, r);
            } else {
                deposit_snow(cell, &r, area, [receiver[0], receiver[2]], now, &self.soil);
            }
        }
        if out.snow_kg > 0. || out.mineral_kg != [0.; 4] {
            let mass = out.mineral_kg.iter().sum::<f64>() + out.snow_kg;
            let dm = mass;
            let delta = out.velocity.map(|v| dm * v);
            if let Some(log) = &mut self.wave_log {
                log.record_cargo(delta);
            } else {
                for (j, v) in self.trace.cargo_impulse_ns.iter_mut().zip(delta) {
                    *j += v;
                }
            }
            cell.sync();
            if let Some((high, rose)) = lies {
                tile.rubble.breaks(i, high, rose);
            }
            tile.touch_cell(serial, i);
            if out.mineral_kg != [0.; 4] {
                tile.disturb(i);
            }
            if out.snow_kg > 0. {
                asleep |= !tile.snow_active;
                tile.disturb_snow(i);
            }
            asleep |= tile.awake <= 0.;
            tile.awake = 1.;
        }
        self.map.replan |= asleep;
        out
    }
}

/// Direct contact exchange on an opened cell without touching airborne debris.
pub(crate) fn cargo_contact(
    map: &mut crate::atlas::Atlas,
    trace: &mut crate::Diagnostics,
    soil: &oxel_soil::SoilParams,
    r: Cargo,
    at: crate::Location,
    spot: crate::atlas::leaf::Spot,
) -> Cargo {
    debug_assert!(r.take || r.contact);
    let (serial, now, i) = (map.serial, map.now, spot.cell);
    let mut lies = None;
    let mut asleep = false;
    let tile = map.sheet_mut(spot.sheet);
    let area = tile.area();
    let receiver = tile.point(i).relative_to(at);
    let cell = &mut tile.data[i];
    let mut out = r;
    let layer = &mut cell.layer;
    if r.take {
        out.velocity = [layer.velocity[0], 0., layer.velocity[1]];
        out.moisture = layer.moisture;
        let y = layer.height();
        for (n, &density) in BULK_DENSITY.iter().enumerate() {
            let mass = area * density * layer.soil[n];
            let moved = r.mineral_kg[n].max(0.).min(mass);
            out.mineral_kg[n] = moved;
            if moved > 0. {
                layer.soil[n] = (mass - moved) / (area * density);
            }
        }
        layer.travel[1] += layer.height() - y;
        out.snow_density = cell.density();
        let e = &mut cell.env;
        out.snow_temperature = e.snow_temp_c;
        out.snow_grain = e.snow_grain_m;
        let total = e.snow_swe * 1000. * area;
        out.snow_kg = r.snow_kg.max(0.).min(total);
        if out.snow_kg > 0. {
            let mineral = out.mineral_kg.iter().sum::<f64>();
            let ratio = out.snow_kg / (mineral + out.snow_kg);
            let velocity = e.snow_velocity;
            for (axis, v) in velocity.into_iter().enumerate() {
                out.velocity[2 * axis] += (v - out.velocity[2 * axis]) * ratio;
            }
            let share = out.snow_kg / total;
            cell.lift_snow(share);
            let e = &mut cell.env;
            // The wet film is not counted as ice on the wheel.
            let liquid = e.snow_liquid * share;
            e.snow_liquid -= liquid;
            let w = &mut e.water;
            if liquid > 0. {
                let fraction = w.depth / (w.depth + liquid);
                w.vx += (velocity[0] - w.vx) * (1. - fraction);
                w.vz += (velocity[1] - w.vz) * (1. - fraction);
                w.depth += liquid;
                tile.wet = true;
            }
        }
    } else {
        let minerals = std::array::from_fn(|j| r.mineral_kg[j] / BULK_DENSITY[j]);
        if minerals != [0.; 4] {
            let was = layer.depth();
            layer.deposit_moist(
                minerals,
                area,
                [r.velocity[0], r.velocity[2]],
                [receiver[0], 0., receiver[2]],
                r.moisture,
            );
            lies = Some((layer.height(), layer.depth() - was));
        }
        if r.snow_kg > 0. {
            deposit_snow(cell, &r, area, [receiver[0], receiver[2]], now, soil);
        }
    }
    if out.snow_kg > 0. || out.mineral_kg != [0.; 4] {
        let mass = out.mineral_kg.iter().sum::<f64>() + out.snow_kg;
        let dm = if out.take { -mass } else { mass };
        for (j, v) in trace.cargo_impulse_ns.iter_mut().zip(out.velocity) {
            *j += dm * v;
        }
        cell.sync();
        if let Some((high, rose)) = lies {
            tile.rubble.breaks(i, high, rose);
        }
        tile.touch_cell(serial, i);
        if out.mineral_kg != [0.; 4] {
            tile.disturb(i);
        }
        if out.snow_kg > 0. {
            asleep |= !tile.snow_active;
            tile.disturb_snow(i);
        }
        asleep |= tile.awake <= 0.;
        tile.awake = 1.;
    }
    map.replan |= asleep;
    out
}
