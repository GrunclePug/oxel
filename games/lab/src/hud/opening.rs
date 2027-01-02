//! What the window shows until the first world is there: where the player goes, and what is
//! being made for it.
use super::*;
use crate::making::{Job, Land, Place, Step, Steps};
use oxel_space::terrain::{places::making, store::Step as Planet};
use std::time::Duration;

/// Shaders that the driver has seen before are there sooner. After this time the player reads
/// what takes so long.
const KNOWN: Duration = Duration::from_millis(1500);

/// The line for a player who waits for new ground.
pub(super) fn ground(map: &Map, land: &Land) -> (String, f32) {
    let (job, part) = land.now();
    let task = match job {
        Job::Ground => {
            let (step, share) = making();
            if map.key == "planet" && ![Planet::Idle, Planet::Done].contains(&step) {
                return (
                    format!("{} · {:.0} %", step.words(), 100. * share),
                    share * Land::SHARE,
                );
            }
            return (format!("Making the ground of {}", map.label), part);
        }
        Job::Trees => "Planting trees",
        Job::Props => "Placing landmarks",
        Job::Craft => "Preparing vehicles",
        Job::Tick => "Starting the simulation",
        Job::Mesh => "Drawing terrain",
        Job::Woods => "Finishing the landscape",
    };
    (format!("{} · {task}", map.label), part)
}

/// The share of the start in the two steps that wait for the shaders. It goes on from one to
/// the other without a jump.
fn through(step: Step, share: f32, compiled: f32) -> f32 {
    let begun = if step == Step::Crafts { 1. } else { 0. };
    share + Step::SHARE * (2. * compiled - begun)
}
/// `compiled` says how many shaders of how many the driver is done with, and since when.
pub fn opening(
    ui: &Ui,
    (map, site): Place,
    steps: &Steps,
    (done, asked, since): (u32, u32, Duration),
) {
    let (p, r) = (ui.painter(), ui.max_rect());
    // Its soft edge lies outside.
    p.rect_filled(r.expand(4.), 0, INK);
    let middle = r.center() - Vec2::Y * 18.;
    emblem(p, map, middle - Vec2::Y * 62.);
    bold(p, middle, A::CENTER_CENTER, map.label, 32., PAPER);
    let below = |y: f32| middle + Vec2::Y * y;
    text(p, below(30.), A::CENTER_CENTER, site.label, 14., DIM);
    let (step, mut share) = steps.now();
    let compiles = matches!(step, Step::Light | Step::Crafts) && asked > 0;
    let caption = match step {
        Step::Ground => {
            let (line, part) = ground(map, &steps.land);
            share += Step::SHARE * part;
            line
        }
        _ if compiles && since > KNOWN => {
            let once = "The driver can reuse these shaders next time";
            text(p, below(106.), A::CENTER_CENTER, once, 12., DIM);
            format!("Compiling shaders for your graphics card · {done} of {asked}")
        }
        Step::Light => "Preparing the light".into(),
        Step::Crafts => "Preparing vehicles".into(),
        Step::Picture => "Drawing the first picture".into(),
    };
    if compiles {
        share = through(step, share, done as f32 / asked as f32);
    }
    let share = ui
        .ctx()
        .animate_value_with_time(ui.scope_id().with("made"), share, 0.35);
    let line = Rect::from_center_size(below(64.), vec2(240., 3.));
    p.rect_filled(line, 1.5, LINE);
    let made = Rect::from_min_size(line.min, vec2(line.width() * share, line.height()));
    p.rect_filled(made, 1.5, map.colour);
    text(p, below(86.), A::CENTER_CENTER, caption, 13., DIM);
}

/// A single line during play. The last step is the driver's first complete draw.
pub(super) fn detail(ui: &Ui, y: f32, done: u32, asked: u32) {
    let line = if asked == 0 {
        "Preparing shadows and reflections".into()
    } else if done < asked {
        format!("Shadows and reflections  ·  {done} of {asked}")
    } else {
        "Finishing shadows and reflections".into()
    };
    let top = pos2(ui.max_rect().center().x, y + 14.);
    let strip = Rect::from_center_size(top, vec2(286., 26.));
    let painter = ui.painter();
    painter.rect_filled(strip, 6., glass());
    text(painter, top, A::CENTER_CENTER, line, 13., PAPER);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{making::Making, maps};
    use std::sync::{Arc, mpsc::channel};

    fn reads(ctx: &Context, place: Place, steps: &Steps) -> Vec<String> {
        reads_at(ctx, place, steps, (3, 21, Duration::ZERO))
    }
    fn reads_at(
        ctx: &Context,
        place: Place,
        steps: &Steps,
        compiled: (u32, u32, Duration),
    ) -> Vec<String> {
        let input = egui::RawInput {
            screen_rect: Some(bounds(0., 0., 640., 400.)),
            ..Default::default()
        };
        let out = ctx.run_ui(input, |ui| opening(ui, place, steps, compiled));
        let read = |s: &egui::epaint::ClippedShape| match &s.shape {
            egui::Shape::Text(line) => {
                assert!(s.clip_rect.contains_rect(line.visual_bounding_rect()));
                Some(line.galley.text().to_owned())
            }
            _ => None,
        };
        let all = out.shapes.iter().filter_map(read).collect();
        out.drop_without_applying_deltas();
        all
    }

    /// The window was blank for as long as the world was made on its thread.
    #[test]
    fn the_window_names_the_place_before_the_world_is_there() {
        let ctx = Context::default();
        Hud::new(&ctx);
        let lake = maps::find("lake").unwrap();
        let place = (lake, &lake.sites[0]);
        let steps = Arc::<Steps>::default();
        let (go, wait) = channel::<()>();
        let world = Making::start("test", {
            let steps = steps.clone();
            move || {
                wait.recv().unwrap();
                steps.done(Step::Ground);
            }
        });
        for _ in 0..3 {
            let seen = reads(&ctx, place, &steps);
            assert_eq!(
                seen,
                ["Lake", "Boat at the quay", "Making the ground of Lake"]
            );
        }
        assert!(!world.is_there());
        go.send(()).unwrap();
        world.take().unwrap();
        assert_eq!(reads(&ctx, place, &steps)[2], "Preparing the light");
    }
    #[test]
    fn the_caption_and_bar_follow_only_the_destination_in_view() {
        let map = maps::find("lake").unwrap();
        let previous = Land::default();
        let land = Land::default();
        land.begin(Job::Props);
        previous.begin(Job::Woods);
        let (what, placed) = ground(map, &land);
        assert_eq!(what, "Lake · Placing landmarks");
        land.begin(Job::Mesh);
        let (what, drawing) = ground(map, &land);
        assert_eq!(what, "Lake · Drawing terrain");
        assert!(placed > 0. && drawing > placed && drawing < 1.);
    }

    #[test]
    fn the_bar_does_not_jump_between_the_light_and_the_crafts() {
        let steps = Steps::default();
        steps.done(Step::Ground);
        let (light, before) = steps.now();
        steps.done(Step::Light);
        let (crafts, after) = steps.now();
        for part in [0.6, 0.8, 1.] {
            let [a, b] = [(light, before), (crafts, after)].map(|(s, at)| through(s, at, part));
            assert!((a - b).abs() < 1e-6 && b <= 0.75, "{a} {b}");
        }
    }
    /// It said "Preparing the light" for up to two minutes, with a bar that stood still.
    #[test]
    fn a_first_start_says_that_it_compiles_and_how_far_it_is() {
        let ctx = Context::default();
        Hud::new(&ctx);
        let lake = maps::find("lake").unwrap();
        let place = (lake, &lake.sites[0]);
        let steps = Steps::default();
        let late = (7, 21, 2 * KNOWN);
        assert!(
            !reads_at(&ctx, place, &steps, late)
                .concat()
                .contains("shaders")
        );
        steps.done(Step::Ground);
        let words = reads_at(&ctx, place, &steps, late);
        let line = "Compiling shaders for your graphics card · 7 of 21";
        assert!(words.iter().any(|w| w == line), "{words:?}");
    }
}
