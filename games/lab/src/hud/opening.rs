//! What the window shows until the first world is there: where the player goes, and what is
//! being made for it.
use super::*;
use crate::making::{Place, Step, Steps};
use oxel_planet::{places::making, store::Step as Planet};

/// The line for a player who waits for new ground.
pub(super) fn ground(map: &Map) -> String {
    let (step, share) = making();
    if map.key == "planet" && ![Planet::Idle, Planet::Done].contains(&step) {
        return format!("{} · {:.0} %", step.words(), 100. * share);
    }
    format!("Making the ground of {}", map.label)
}

pub fn opening(ui: &Ui, (map, site): Place, steps: &Steps) {
    let (p, r) = (ui.painter(), ui.max_rect());
    // Its soft edge lies outside.
    p.rect_filled(r.expand(4.), 0, INK);
    let middle = r.center() - Vec2::Y * 18.;
    emblem(p, map, middle - Vec2::Y * 62.);
    bold(p, middle, A::CENTER_CENTER, map.label, 32., PAPER);
    let below = |y: f32| middle + Vec2::Y * y;
    text(p, below(30.), A::CENTER_CENTER, site.label, 14., DIM);
    let (step, share) = steps.now();
    let share = ui
        .ctx()
        .animate_value_with_time(ui.scope_id().with("made"), share, 0.35);
    let line = Rect::from_center_size(below(64.), vec2(240., 3.));
    p.rect_filled(line, 1.5, LINE);
    let made = Rect::from_min_size(line.min, vec2(line.width() * share, line.height()));
    p.rect_filled(made, 1.5, map.colour);
    let caption = match step {
        Step::Ground => ground(map),
        Step::Light => "Preparing the light".into(),
        Step::Crafts => "Getting the pickup ready".into(),
        Step::Picture => "Drawing the first picture".into(),
    };
    text(p, below(86.), A::CENTER_CENTER, caption, 13., DIM);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{making::Making, maps};
    use std::sync::{Arc, mpsc::channel};

    fn reads(ctx: &Context, place: Place, steps: &Steps) -> Vec<String> {
        let input = egui::RawInput {
            screen_rect: Some(bounds(0., 0., 640., 400.)),
            ..Default::default()
        };
        let out = ctx.run_ui(input, |ui| opening(ui, place, steps));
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
}
