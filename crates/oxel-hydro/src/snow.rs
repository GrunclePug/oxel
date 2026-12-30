//! The snow of a column under loads and over time. The laws are in `oxel-soil`.
use crate::{Column, Exchange, Forcing, WATER_DENSITY, column::HEAT_ICE};
use oxel_soil::snow::{self, GRAIN_M, Press, Snow, SnowAgeParams, SnowBondParams, SnowPressParams};

const FUSION: f64 = 334_000.;
/// Latent heat of fusion per cubic metre of water, J/m³.
pub const MELT_J_M3: f64 = WATER_DENSITY * FUSION;
/// Water by volume that snow keeps when it has drained for hours. Snow of 235, 400 and
/// 580 kg/m³ kept 11.9, 6.7 and 5.5 % of its mass (Coleou and Lesaffre 1998, table 1,
/// https://doi.org/10.3189/1998AoG26-1-64-68). This gives 11.3, 7.0 and 4.9.
const HOLDS_WATER: f64 = 0.03;

/// Resting snow is brought up to date after this long, s. Nothing about it changes by a
/// hundredth in that time.
const BOOKED_S: f64 = 60.;

/// Temperature in °C of dry snow of `swe` m of water after some seconds in this weather,
/// from which it takes the sun and the warmth of the air. The pack is as warm throughout.
/// It nears the air exponentially, so any number of steps gives the same as one. Without
/// melting: it stops at zero.
pub fn dry_snow_temperature(swe: f64, celsius: f64, f: Forcing, seconds: f64) -> f64 {
    let capacity = swe * WATER_DENSITY * HEAT_ICE;
    let carries = f.heat_transfer_wm2k.max(0.);
    if carries == 0. {
        return (celsius + seconds * f.solar_wm2 / capacity).min(0.);
    }
    let rests = f.air_temp_c + f.solar_wm2 / carries;
    let nears = -(-seconds * carries / capacity).exp_m1();
    (celsius + (rests - celsius) * nears).min(0.)
}

impl Column {
    /// The snow as it is at a time in s, without the bed. It ages while nobody looks, so
    /// nothing has to tick for it, and by a minute at least.
    pub fn snow(&self, now_s: f64) -> Snow {
        self.snow_with(now_s, &SnowAgeParams::default(), &SnowBondParams::default())
    }

    /// The snow at a time in s aged with caller-supplied ageing and bond parameters.
    pub fn snow_with(&self, now_s: f64, age: &SnowAgeParams, bonds: &SnowBondParams) -> Snow {
        let mut snow = Snow {
            bed: 0.,
            depth: self.snow_depth,
            swe: self.snow_swe,
            liquid: self.snow_liquid,
            temperature: self.snow_temp_c,
            velocity: self.snow_velocity,
            pressed: self.snow_pressed_m,
            bond: self.snow_bond,
            grain: self.snow_grain_m,
        };
        if self.snow_due(now_s) {
            snow.rest_with(now_s - self.snow_rested_s, age, bonds);
        }
        snow
    }
    fn book_snow(&mut self, snow: &Snow, now_s: f64) {
        self.water.bed += snow.depth - self.snow_depth;
        self.snow_depth = snow.depth;
        self.snow_pressed_m = snow.pressed;
        self.snow_bond = snow.bond;
        self.snow_grain_m = snow.grain;
        if self.snow_due(now_s) {
            self.snow_rested_s = now_s;
        }
    }
    /// Whether it rested long enough since it was last brought up to date.
    fn snow_due(&self, now_s: f64) -> bool {
        now_s - self.snow_rested_s > BOOKED_S
    }

    /// Let it age in place once that is worth the work. It costs more than all the rest
    /// that a tick does to a cell with snow.
    fn age_snow_with(&mut self, now_s: f64, age: &SnowAgeParams, bonds: &SnowBondParams) {
        if self.snow_due(now_s) {
            self.book_snow(&self.snow_with(now_s, age, bonds), now_s);
        }
    }

    /// Load the snow at a time in s. Returns how much shorter it got in m.
    pub fn press_snow(&mut self, load: Press, now_s: f64) -> f64 {
        self.press_snow_with(
            load,
            now_s,
            &SnowPressParams::default(),
            &SnowBondParams::default(),
            &SnowAgeParams::default(),
        )
    }

    /// Load the snow using caller-supplied compaction, bond and ageing parameters.
    pub fn press_snow_with(
        &mut self,
        load: Press,
        now_s: f64,
        press: &SnowPressParams,
        bonds: &SnowBondParams,
        age: &SnowAgeParams,
    ) -> f64 {
        let mut snow = self.snow_with(now_s, age, bonds);
        let sinks = snow.press_with(load, press, bonds);
        if sinks > 0. {
            self.book_snow(&snow, now_s);
        }
        sinks
    }

    /// Something sinks into a share of this column, see [`Snow::sink`].
    pub fn sink_in_snow(&mut self, way: f64, covered: f64, now_s: f64) -> f64 {
        self.sink_in_snow_with(
            way,
            covered,
            now_s,
            &SnowBondParams::default(),
            &SnowAgeParams::default(),
        )
    }

    /// Something sinks into a share of this column using caller-supplied bond and ageing parameters.
    pub fn sink_in_snow_with(
        &mut self,
        way: f64,
        covered: f64,
        now_s: f64,
        bonds: &SnowBondParams,
        age: &SnowAgeParams,
    ) -> f64 {
        let mut snow = self.snow_with(now_s, age, bonds);
        let sinks = snow.sink_with(way, covered, bonds);
        if sinks > 0. {
            self.book_snow(&snow, now_s);
        }
        sinks
    }
    /// Let go of the snow that a rolling load squeezes out from under it. Returns that ice
    /// in m of water and its density in kg/m³.
    pub fn squeeze_snow(&mut self, load: Press, now_s: f64) -> [f64; 2] {
        self.squeeze_snow_with(
            load,
            now_s,
            &SnowPressParams::default(),
            &SnowBondParams::default(),
            &SnowAgeParams::default(),
        )
    }

    /// Squeeze snow out from under a rolling load using caller-supplied parameters.
    pub fn squeeze_snow_with(
        &mut self,
        load: Press,
        now_s: f64,
        press: &SnowPressParams,
        bonds: &SnowBondParams,
        age: &SnowAgeParams,
    ) -> [f64; 2] {
        let mut snow = self.snow_with(now_s, age, bonds);
        let [ice, density] = snow.squeeze_with(load, press, bonds);
        if ice > 0. {
            self.book_snow(&snow, now_s);
            self.snow_swe = snow.swe;
        }
        [ice, density]
    }
    /// Snow that was pushed in from the side takes no room until all is as dense in kg/m³
    /// as what came. Level snow 12 cm beside a rut stayed level within 5 mm (Richmond
    /// 1995, fig. B3).
    pub fn squeeze_into(&mut self, depth_before: f64, density: f64) {
        let depth = depth_before.max(self.snow_swe * WATER_DENSITY / density);
        let less = self.snow_depth - depth;
        if less > 0. {
            self.snow_depth = depth;
            self.snow_pressed_m += less;
            self.water.bed -= less;
        }
    }

    /// More snow comes to lie on this and becomes one with it. Only what it is made of
    /// counts here: ice, depth, bonds and grains. The caller lifts the surface.
    pub fn cover_with(&mut self, more: &Snow, now_s: f64) {
        self.cover_with_params(
            more,
            now_s,
            &SnowAgeParams::default(),
            &SnowBondParams::default(),
        );
    }

    /// Add snow to this column after ageing the existing pack with caller-supplied parameters.
    pub fn cover_with_params(
        &mut self,
        more: &Snow,
        now_s: f64,
        age: &SnowAgeParams,
        bonds: &SnowBondParams,
    ) {
        if more.swe <= 0. {
            return;
        }
        self.age_snow_with(now_s, age, bonds);
        let share = more.swe / (self.snow_swe + more.swe);
        let mix = |old: f64, new: f64| old + share * (new - old);
        self.snow_bond = mix(self.snow_bond, more.bond);
        self.snow_grain_m = mix(self.snow_grain_m.max(GRAIN_M), more.grain.max(GRAIN_M));
        self.snow_depth += more.depth;
        self.snow_pressed_m += more.pressed;
        self.snow_swe += more.swe;
        self.water.bed += more.depth;
    }

    /// Rain, melt, frost and time change the snow of this column.
    pub(crate) fn weather_snow_with(
        &mut self,
        f: Forcing,
        dt: f64,
        e: &mut Exchange,
        age: &SnowAgeParams,
        bonds: &SnowBondParams,
    ) {
        let fall = f.snowfall_mps.max(0.) * dt;
        let ice0 = self.snow_swe;
        let cold = (ice0 * self.snow_temp_c.min(0.) + fall * f.air_temp_c.min(0.))
            * WATER_DENSITY
            * HEAT_ICE;
        if fall > 0. {
            let depth = fall * WATER_DENSITY / snow::new_density(f.air_temp_c, f.wind_mps);
            self.cover_with_params(
                &Snow {
                    swe: fall,
                    depth,
                    ..Snow::default()
                },
                f.time_s,
                age,
                bonds,
            );
            let fraction = (ice0 + self.snow_liquid) / (self.snow_swe + self.snow_liquid);
            self.snow_velocity = self.snow_velocity.map(|u| u * fraction);
        }
        if self.snow_swe <= 0. {
            self.snow_drain(self.snow_liquid);
            self.snow_depth = 0.;
            self.snow_temp_c = 0.;
            return;
        }
        // Rain soaks in before it stands on the snow.
        let room = (self.snow_holds() - self.snow_liquid).clamp(0., self.water.depth);
        if room > 0. {
            self.snow_takes(room);
            self.water.depth -= room;
            self.snow_liquid += room;
        }
        let convection = f.heat_transfer_wm2k.max(0.);
        // The phase-changing pack is at zero Celsius, so its heat flux cannot
        // tend to zero with the ice mass.
        e.heat_j_m2 = dt * (f.solar_wm2 + convection * f.air_temp_c);
        let mut q = cold + e.heat_j_m2;
        // At the warmth it had until now.
        self.age_snow_with(f.time_s, age, bonds);
        // As long as there is water in it, it is at the melting point.
        let mut celsius = 0.;
        if q < 0. {
            let ice = (-q / MELT_J_M3).min(self.snow_liquid + self.water.depth);
            let from_pool = (ice - self.snow_liquid).clamp(0., self.water.depth);
            if from_pool > 0. {
                self.snow_takes(from_pool);
            }
            self.snow_liquid = (self.snow_liquid - ice).max(0.);
            self.water.depth = (self.water.depth - from_pool).max(0.);
            self.snow_swe += ice;
            q += ice * WATER_DENSITY * FUSION;
            let heat_capacity = self.snow_swe * WATER_DENSITY * HEAT_ICE;
            let cold = q.min(0.);
            // The heat above is what a pack at zero Celsius gets. A colder one gets
            // more, by the difference to the air at each moment. It cannot get colder
            // before all of its water is ice, which takes a part of the time.
            let gains = f.solar_wm2 + convection * f.air_temp_c;
            let before = q - e.heat_j_m2;
            let (from, time) = match before > 0. {
                true if cold < 0. => (0., cold / gains),
                true => (0., 0.),
                // Not a bit of a pack as cold as the air may change.
                false if ice == 0. && fall == 0. => (self.snow_temp_c.min(0.), dt),
                false => (before / heat_capacity, dt),
            };
            celsius = dry_snow_temperature(self.snow_swe, from, f, time);
            q = celsius * heat_capacity;
            e.heat_j_m2 += q - cold;
            e.refreeze_m = ice;
        } else {
            let melted = (q / MELT_J_M3).min(self.snow_swe);
            self.snow_swe -= melted;
            self.snow_liquid += melted;
            // Liquid and ice coexist at zero Celsius. Subtracting two
            // nearly equal heats can otherwise make the last ULP of
            // ice hundreds of degrees colder than the melting point.
            q = (q - melted * WATER_DENSITY * FUSION).max(0.);
            e.melt_m = melted;
        }
        self.snow_temp_c = celsius;
        if self.snow_swe <= 0. {
            e.unused_heat_j_m2 = q;
        }
        let depth = self.snow_depth;
        if e.melt_m > 0. {
            self.shrink(e.melt_m);
        }
        if e.refreeze_m > 0. {
            // Water sits and freezes where grains touch. Nobody measured how strong a
            // crust gets, so a pack that was full of water is as strong as an old one.
            let share = e.refreeze_m / (HOLDS_WATER * depth);
            self.snow_bond += (1. - self.snow_bond) * share.min(1.);
            self.snow_depth = depth.max(self.snow_swe * WATER_DENSITY / snow::ICE);
        }
        self.water.bed += self.snow_depth - depth;
        let drain = (self.snow_liquid - self.snow_holds()).max(0.);
        self.snow_drain(drain);
    }

    /// Heats or cools the snow for `dt` seconds with something other than the
    /// weather, such as the exhaust of an engine: `carries` W/(m² K) from gas of
    /// `celsius`. The exchange has the heat and the melt.
    pub fn warm_snow(&mut self, celsius: f64, carries: f64, now_s: f64, dt: f64) -> Exchange {
        self.warm_snow_with(
            celsius,
            carries,
            now_s,
            dt,
            &SnowAgeParams::default(),
            &SnowBondParams::default(),
        )
    }

    /// Heats or cools the snow using caller-supplied ageing and bond parameters.
    pub fn warm_snow_with(
        &mut self,
        celsius: f64,
        carries: f64,
        now_s: f64,
        dt: f64,
        age: &SnowAgeParams,
        bonds: &SnowBondParams,
    ) -> Exchange {
        let mut e = Exchange::default();
        if self.snow_swe > 0. {
            let gas = Forcing {
                air_temp_c: celsius,
                heat_transfer_wm2k: carries,
                time_s: now_s,
                ..Forcing::default()
            };
            self.weather_snow_with(gas, dt, &mut e, age, bonds);
        }
        e
    }

    /// Water in m that the snow keeps from running off.
    fn snow_holds(&self) -> f64 {
        let void = (self.snow_depth - self.snow_swe * WATER_DENSITY / snow::ICE).max(0.);
        void.min(HOLDS_WATER * self.snow_depth)
    }
    /// Additional melt [m of water] before the first drop leaves the pack,
    /// at constant density. Both the pore space and the capillary capacity
    /// shrink in proportion to the remaining ice. Solve
    /// liquid + melt = capacity * (1 - melt / ice).
    pub fn melt_room(&self) -> f64 {
        let holds = self.snow_holds();
        if self.snow_swe <= 0. || holds <= self.snow_liquid {
            return 0.;
        }
        (holds - self.snow_liquid) / (1. + holds / self.snow_swe)
    }
    /// Last instant [s] before ageing can change the volume holding liquid.
    pub fn snow_age_limit(&self) -> f64 {
        self.snow_rested_s + BOOKED_S
    }
    /// Exchange only ice for retained liquid at the melting point. The
    /// caller ends the interval before compaction, drainage or a new load.
    pub fn retain_melt(&mut self, metres: f64) {
        if metres == 0. {
            return;
        }
        // The integrated heat and the capacity calculation can round to
        // opposite sides of the first drip. Keep the full transfer.
        debug_assert!(metres >= 0. && metres <= self.melt_room() * (1. + 1e-12));
        let depth = self.snow_depth;
        self.snow_swe -= metres;
        self.snow_liquid += metres;
        self.shrink(metres);
        self.water.bed += self.snow_depth - depth;
    }
    fn shrink(&mut self, melted: f64) {
        let remaining = self.snow_swe / (self.snow_swe + melted);
        self.snow_depth *= remaining;
        self.snow_pressed_m *= remaining;
    }
    /// Give the snow the momentum of some water that it takes up.
    fn snow_takes(&mut self, water: f64) {
        let pack = self.snow_swe + self.snow_liquid;
        let part = water / (pack + water);
        for (u, v) in self
            .snow_velocity
            .iter_mut()
            .zip([self.water.vx, self.water.vz])
        {
            *u += (v - *u) * part;
        }
    }
    fn snow_drain(&mut self, drain: f64) {
        if drain > 0. {
            let [x, z] = self.snow_velocity;
            self.snow_liquid -= drain;
            self.water_input(drain);
            let w = &mut self.water;
            let part = drain / w.depth;
            w.vx += part * x;
            w.vz += part * z;
        }
    }
}
