//! Engine parameters exposed to the debug menu (`oxel_systems::params!`).
//!
//! Defaults match the calibrated models in [`crate::burn::piston`] and [`crate::burn::makes`].
use crate::burn::engine::{Design, Pump};
use crate::burn::piston::Make;
use crate::burn::table::Table;
use oxel_systems::{params, params::unit};
use std::sync::Arc;

params! {
    /// What all piston engines share: cooling threshold, cold oil drag and starter grip.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Pistons {
        /// Temperature at which the thermostat opens to the radiator.
        pub warm: f64 = 363., "thermostat opens at" [313.15..=383.15, "K", 1.];
        /// How much more cold oil resists turning the crank.
        pub oil: f64 = 0.24, "cold oil drags" [0.0..=1., "", 0.02];
        /// Scale on starter torque as it engages the crank.
        pub starter: f64 = 1., "starter grips" [0.0..=5., "×", 0.1];
    }
}

impl Pistons {
    /// Scales starter grip on a piston [`Make`].
    pub fn apply(&self, like: &Make) -> Make {
        let mut out = like.clone();
        out.starter[0] *= self.starter;
        out
    }
}

params! {
    /// Tunable parameters of a liquid rocket engine.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Rocket {
        /// Rated thrust in a vacuum.
        pub thrust: f64 = 250e3, "thrust" [1e3..=5e6, unit::KILONEWTON, 1e3];
        /// Chamber pressure at full thrust.
        pub pc: f64 = 220e5, "chamber pressure" [2e5..=350e5, unit::BAR, 1e5];
        /// Oxidizer-to-fuel mass ratio.
        pub ratio: f64 = 3.6, "mixture ratio" [1.5..=7., "", 0.1];
        /// Nozzle exit-to-throat area ratio.
        pub area: f64 = 50., "nozzle area ratio" [2.0..=200., "", 1.];
        /// Smallest throttle share the engine can hold.
        pub floor: f64 = 0.3, "lowest throttle" [0.05..=1., unit::PERCENT, 0.01];
        /// Seconds to throttle from zero to full.
        pub throttles: f64 = 1., "throttles up in" [0.05..=5., "s", 0.05];
        /// Seconds for the main propellant valves to open.
        pub valve: f64 = 0.2, "valves open in" [0.01..=1., "s", 0.01];
        /// Seconds from command until valves begin moving.
        pub lag: f64 = 0.1, "valves wait" [0.0..=0.5, "s", 0.01];
        /// Whether turbopumps pressurize the injectors instead of tank pressure.
        pub pumped: bool = true, "turbopump fed";
        /// Seconds for turbopumps to spin up under full torque.
        pub pump: f64 = 0.25, "pump spins up in" [0.05..=2., "s", 0.05];
        /// Share of full pump speed given by the start bottle.
        pub bottle: f64 = 0.3, "start bottle speed" [0.05..=0.8, unit::PERCENT, 0.01];
        /// Tank feed pressure ahead of the turbopumps.
        pub feed: f64 = 3e5, "tank feed pressure" [1e5..=30e5, unit::BAR, 1e5];
    }
}

impl Rocket {
    /// Builds a [`Design`] from these parameters and a propellant table.
    pub fn design(&self, table: Arc<Table>) -> Design {
        let mut d = Design::liquid(table, self.thrust, self.pc, self.ratio, self.area);
        if self.pumped {
            let pump = Pump {
                inertia: self.pump,
                bottle: self.bottle,
            };
            d = d.pumped(pump, self.feed);
        }
        Design {
            floor: self.floor,
            rate: 1. / self.throttles.max(1e-2),
            valve: self.valve,
            lag: [self.lag; 2],
            ..d
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::burn::{
        engine::Engine,
        gas::{Gas, METHANE, OXYGEN},
        piston::{Motor, Pedal, rpm},
        tank::{Fluid, Tank},
    };
    use oxel_systems::{
        Air,
        params::{Board, Kind, Order, Tuned, Value},
    };

    /// Every parameter default stays inside its declared range, and turning any knob
    /// to either end of its range keeps both piston and rocket engines well-behaved.
    #[test]
    fn no_parameter_breaks_it() {
        let gas = Gas::nasa();
        let table = Arc::new(Table::pair(&gas, METHANE, OXYGEN));
        let base_make = Make::v6(&gas);

        let mut pistons = Tuned::new(Pistons::default());
        let mut board = Board::default();
        board.read(&mut pistons);
        assert!(board.rows.len() == 3 && board.astray().next().is_none());
        let air = Air::default();
        for row in &board.rows {
            for end in row.spec.range.map(Value::Number) {
                assert!(
                    Order::Set(row.path.clone(), end)
                        .obey(&mut pistons)
                        .is_empty()
                );
                let make = pistons.apply(&base_make);
                let mut motor = Motor::running(air);
                let made = motor.step(
                    &make,
                    Pedal {
                        gas: 0.5,
                        on: true,
                        starter: true,
                    },
                    air,
                    rpm(1200.),
                    1. / 60.,
                );
                assert!(made.torque.is_finite() && made.exhaust.is_finite());
            }
            assert!(Order::Reset(row.path.clone()).obey(&mut pistons).is_empty());
        }

        let mut rocket = Tuned::new(Rocket::default());
        let mut board = Board::default();
        board.read(&mut rocket);
        assert!(board.rows.len() >= 12 && board.astray().next().is_none());
        for row in &board.rows {
            let ends: Vec<Value<String>> = match (row.now, row.kind) {
                (_, Kind::Choice(names)) => {
                    names.iter().map(|n| Value::Choice(n.to_string())).collect()
                }
                (Value::Switch(on), _) => vec![Value::Switch(!on)],
                _ => row.spec.range.map(Value::Number).into(),
            };
            for end in ends {
                assert!(
                    Order::Set(row.path.clone(), end)
                        .obey(&mut rocket)
                        .is_empty()
                );
                let design = rocket.design(table.clone());
                let mut tanks = [
                    Tank::new(Fluid::oxygen(), 95., 5000., 1.1, design.feed),
                    Tank::new(Fluid::methane(), 112., 2000., 1.1, design.feed),
                ];
                let mut engine = Engine::default();
                let mut total_push = 0.;
                for _ in 0..30 {
                    let ran = engine.step(&design, &mut tanks, [0, 1], 1., air.pressure, 1. / 60.);
                    assert!(ran.push.is_finite() && ran.kg.is_finite());
                    total_push += ran.push;
                }
                assert!(total_push >= 0. && engine.pc.is_finite());
            }
            assert!(Order::Reset(row.path.clone()).obey(&mut rocket).is_empty());
        }
    }
}
