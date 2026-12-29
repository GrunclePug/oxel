//! How bright a picture is taken, by the light that falls where the eye is.
//!
//! It goes by that light and not by what is in the picture, as with a meter that a
//! photographer holds into the light. So snow stays white and asphalt black, and a car that
//! drives past changes nothing.
use super::{
    column,
    daylight::{Conditions, luma},
    skylight::ease,
};
use crate::picture::Finish;
use glam::{DVec3, Vec3};
use std::f64::consts::FRAC_PI_2;

/// Light on level ground on a fair day, with the sun at 33 degrees. There a picture has the
/// exposure that is set.
const FAIR: f64 = 2.;

/// What the picture multiplies each colour of light by. So much of the sunlight gets past
/// the clouds to the land around the eye.
pub(crate) fn gains(light: &Conditions, open: f32, finish: &Finish) -> Vec3 {
    let [sun, sky] = [light.level, light.veiled].map(Vec3::as_dvec3);
    let far = sun * f64::from(light.clear) + sky;
    let here = sun * f64::from(open) + sky;
    // In powers, as an eye has it: half as dark counts as much as twice as bright.
    let seen = luma(far).powf(1. - finish.shade) * luma(here).powf(finish.shade);
    let gain = finish.exposure * (FAIR / seen).powf(finish.adapts) / f64::from(light.gained);
    // Only what makes shade another colour than land in the sun. A whole evening stays red.
    let sunny = sun * f64::from(light.clear.max(open)) + sky;
    let tint = (here / luma(here) / (sunny / luma(sunny))).powf(-finish.balance);
    (tint / luma(tint * here / luma(here)) * gain).as_vec3()
}
/// Clear daylight on level ground under a local sun sine, as in `globe_daylight`.
fn clear_daylight(radius: f64, sun: f64) -> DVec3 {
    let beam = column::beam(radius, 0., sun) * sun.max(0.);
    let sky = column::above()
        * DVec3::new(0.045, 0.062, 0.105)
        * (FRAC_PI_2 * ease(sun, [-0.12, 0.35]) * (0.35 + 0.65 * sun.clamp(0., 1.)));
    beam + sky
}

/// Above the terrain the eye sees many sunlit and shaded places at
/// once. Meter the incident daylight without the shadow at the pilot.
/// From space a single local sun angle no longer describes the view.
pub(crate) fn aloft(
    near: Vec3,
    light: &Conditions,
    sun: Option<DVec3>,
    radius: f64,
    share: f32,
    height: f64,
    finish: &Finish,
) -> Vec3 {
    let gained = light.gained;
    let (sine, incident) = match sun {
        Some(local) => (local.y, luma(clear_daylight(radius, local.y))),
        None => (
            f64::from(light.solar.y),
            luma((light.level + light.veiled).as_dvec3()),
        ),
    };
    let day = ease(sine, [0., 0.12]) * (1. - ease(sine, [0.3, 0.55]));
    let local = 1. - ease(height, [80e3, 240e3]);
    // Limit adaptation to two stops, even if the ground is in deep
    // shade. A single gain preserves the colour of the evening sun.
    let ratio = FAIR / incident.clamp(FAIR * 0.25, FAIR);
    let far = finish.exposure * ratio.powf(finish.adapts * day * local);
    let whole = (near * gained).lerp(Vec3::splat(far as f32), share);
    whole / (gained * (1. - share) + share)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        daylight::{Sun, Survey, conditions},
        deck::Over,
    };

    /// Light that new snow sends to the eye after the exposure, in the sun or not.
    fn snow(elevation: f32, open: f32, sunny: bool) -> Vec3 {
        let survey = Survey::new(Sun {
            azimuth: 58.,
            elevation,
        });
        let light = conditions(
            &survey,
            Over {
                cover: 0.25,
                lit: f64::from(open),
                ..Over::default()
            },
        );
        let down = light.veiled + light.level * f32::from(u8::from(sunny));
        0.92 * std::f32::consts::FRAC_1_PI * down * gains(&light, open, &Finish::default())
    }
    fn bright(rgb: Vec3) -> f64 {
        luma(rgb.as_dvec3())
    }

    /// Snow on a winter morning came out at half the light of snow at noon in summer, and that
    /// in the shade of a cloud at an eighth.
    #[test]
    fn snow_is_white_at_every_hour_and_in_the_shade() {
        for elevation in [12_f32, 21., 27., 33., 55., 70.] {
            let sun = bright(snow(elevation, 1., true));
            let shade = bright(snow(elevation, 0., false));
            // 222 to 233 of 255 on the screen, and 190 to 210.
            assert!((1.85..2.75).contains(&sun), "{elevation}: {sun}");
            assert!(
                (0.85..1.35).contains(&shade),
                "{elevation}: {shade} in the shade"
            );
            assert!(shade < 0.7 * sun, "{elevation}: a cloud makes no shade");
        }
    }
    /// The light of the sky alone is blue. Snow in it keeps a part of that.
    #[test]
    fn snow_in_the_shade_is_cool_and_not_blue() {
        let shade = snow(21., 0., false);
        let cool = shade.z / shade.x;
        assert!((1.1..1.4).contains(&cool), "{shade}");
    }
    /// An evening in the sun keeps its red, also between many clouds.
    #[test]
    fn sunlight_keeps_its_colour() {
        let survey = Survey::new(Sun {
            azimuth: 58.,
            elevation: 6.,
        });
        for cover in [0., 0.25, 0.7, 0.85] {
            let light = conditions(
                &survey,
                Over {
                    cover,
                    ..Over::default()
                },
            );
            let gain = gains(&light, 1., &Finish::default());
            let off = (gain / gain.y - 1.).abs().max_element();
            assert!(off < 1e-3, "{cover}: {gain}");
        }
    }
    /// A climb out of a dark night goes from its light to that of space, and nothing on the
    /// way is brighter than both, however little the eye gets used to the dark.
    #[test]
    fn a_climb_at_night_has_no_flash() {
        for adapts in [0., 0.5, 0.86] {
            let finish = Finish {
                adapts,
                ..Finish::default()
            };
            let (light, gained) = (5.8e-8_f32, 2.36e6_f32);
            let near = finish.exposure as f32 * (2. / light).powf(adapts as f32) / gained;
            let mut night = conditions(&Survey::new(Sun::default()), Over::default());
            night.solar = -Vec3::Y;
            night.gained = gained;
            let shown = |share: f32| {
                let gain = aloft(
                    Vec3::splat(near),
                    &night,
                    None,
                    6.37e6,
                    share,
                    20e3,
                    &finish,
                )
                .y;
                light * (gained * (1. - share) + share) * gain
            };
            let most = 1.001 * shown(0.).max(shown(1.));
            for k in 0..=20 {
                let share = k as f32 / 20.;
                assert!(
                    shown(share) <= most,
                    "{adapts}: {} at {share}",
                    shown(share)
                );
            }
        }
    }
    /// An aircraft sees the same low daylight as the terrain below.
    /// Keep its hue and let the gain return gradually to that of space.
    #[test]
    fn the_eye_still_adapts_over_a_dim_coast() {
        let daylight = |elevation| {
            conditions(
                &Survey::new(Sun {
                    azimuth: 58.,
                    elevation,
                }),
                Over::none(0.),
            )
        };
        let gain = |light: &Conditions, sun, height, adapts| {
            let finish = Finish {
                adapts,
                ..Finish::default()
            };
            let near = gains(light, 1., &finish);
            let image = aloft(near, light, sun, 6.37e6, 1., height, &finish);
            assert_eq!(image, Vec3::splat(image.y));
            image.y / finish.exposure as f32
        };
        let dir = |elevation: f64| {
            let (y, h) = elevation.to_radians().sin_cos();
            DVec3::new(0., y, h)
        };
        let morning = daylight(10.);
        let noon = daylight(50.);
        let mut night = daylight(10.);
        let (sy, sh) = (-20_f32).to_radians().sin_cos();
        night.solar = Vec3::new(0., sy, sh);
        night.level = Vec3::ZERO;
        night.veiled = Vec3::splat(1e-6);
        night.gained = 2.36e6;
        let low = gain(&morning, None, 20e3, 0.86);
        assert!((1.5..=4.).contains(&low), "low sun gain {low}");
        assert_eq!(gain(&morning, None, 20e3, 0.), 1.);
        assert_eq!(gain(&noon, None, 20e3, 0.86), 1.);
        assert_eq!(gain(&night, None, 20e3, 0.86), 1.);
        assert_eq!(gain(&morning, None, 500e3, 0.86), 1.);
        // A ship uses the sun where it flies, not the sun at launch.
        assert_eq!(gain(&morning, Some(dir(50.)), 20e3, 0.86), 1.);
        assert_eq!(gain(&morning, Some(dir(-20.)), 20e3, 0.86), 1.);
        let from_noon = gain(&noon, Some(dir(10.)), 20e3, 0.86);
        let from_night = gain(&night, Some(dir(10.)), 20e3, 0.86);
        assert!(
            (1.5..=4.).contains(&from_noon),
            "ship from noon {from_noon}"
        );
        assert!(
            (1.5..=4.).contains(&from_night),
            "ship from night {from_night}"
        );
        assert_eq!(gain(&noon, Some(dir(10.)), 20e3, 0.), 1.);
        assert_eq!(gain(&noon, Some(dir(10.)), 500e3, 0.86), 1.);
        let mut last = low;
        for km in 21..=250 {
            let now = gain(&morning, None, f64::from(km) * 1000., 0.86);
            assert!(
                (1.0..=last).contains(&now) && now >= 0.97 * last,
                "{km} km: {last} to {now}"
            );
            last = now;
        }
    }
    /// What is already in the light of the frame is not counted twice.
    #[test]
    fn a_gain_that_the_light_has_changes_no_picture() {
        let mut light = conditions(&Survey::new(Sun::default()), Over::default());
        let before = gains(&light, 1., &Finish::default());
        light.gained = 8.;
        let after = gains(&light, 1., &Finish::default());
        assert!((after * 8. - before).abs().max_element() < 1e-5);
    }
}
