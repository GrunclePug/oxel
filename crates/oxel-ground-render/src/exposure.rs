//! How bright a picture is taken, by the light that falls where the eye is.
//!
//! It goes by that light and not by what is in the picture, as with a meter that a
//! photographer holds into the light. So snow stays white and asphalt black, and a car that
//! drives past changes nothing.
use super::daylight::{Conditions, luma};
use crate::picture::Finish;
use glam::Vec3;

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
/// The same for an eye that has left a `share` of the air below it. Up there everything
/// stands in the light of a fair day, and nothing has a gain in it.
pub(crate) fn aloft(near: Vec3, gained: f32, share: f32, finish: &Finish) -> Vec3 {
    let whole = (near * gained).lerp(Vec3::splat(finish.exposure as f32), share);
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
            let shown = |share: f32| {
                let gain = aloft(Vec3::splat(near), gained, share, &finish).y;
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
