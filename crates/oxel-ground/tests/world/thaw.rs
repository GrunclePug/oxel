//! A warm day after snow, on ground that somebody drives over.
use oxel_ground::Controls;
use oxel_ground::divide::{Scenario, open};
use oxel_ground::sky::{Planet, Site, Sky, Spell};

/// The water in the snow was a last bit less than nothing there. The world stopped at a
/// finer cell that got a share of it.
#[test]
fn a_warm_wind_after_snow_melts_it() {
    let mut w = open(Scenario::ProvingGround, 42);
    let snows = Spell {
        rain: 6. / 3600.,
        cloud: 1.,
        ..Spell::fair(0., -3.)
    };
    w.set_sky(
        Sky::new(Planet::earth(), Site::default(), 15.4 * 86_400., snows),
        60.,
    );
    for tick in 0..900 {
        if tick == 500 {
            w.set_spell(Spell {
                wind: [9., 0.],
                ..Spell::fair(0., 14.)
            });
        }
        let steer = [0.3, -0.4, 0.1][tick / 60 % 3];
        w.step(
            1. / 60.,
            Controls {
                throttle: 0.8,
                steer,
                ..Controls::default()
            },
        );
    }
}
