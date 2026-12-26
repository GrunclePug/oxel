//! The board beside an experiment: its curve over the measured one, and what
//! the player can do with it.
use super::*;
use oxel_validation_scenes::scene::{Graph, Seen};

/// A few round numbers from one end to the other.
fn marks([low, high]: [f64; 2]) -> impl Iterator<Item = (f64, usize)> {
    let rough = (high - low) / 4.;
    let power = 10_f64.powf(rough.log10().floor());
    let step = [1., 2., 5., 10.]
        .into_iter()
        .map(|f| f * power)
        .find(|s| *s >= rough)
        .unwrap_or(rough);
    let digits = (-step.log10().floor()).max(0.) as usize;
    let first = (low / step - 1e-9).ceil() as i64;
    (first..)
        .map(move |k| (k as f64 * step, digits))
        .take_while(move |(v, _)| *v <= high + 1e-9 * step)
}
/// The range of all points along one axis, with zero in it. Before anything has
/// happened it is a hundredth, or the marks would not fit beside the graph.
fn span(graph: &Graph, axis: usize) -> [f64; 2] {
    let points = graph.measured.iter().flatten().chain(&graph.ours);
    let [low, high] = points.fold([0_f64; 2], |[a, b], p| [a.min(p[axis]), b.max(p[axis])]);
    let high = high.max(low + 0.01);
    let room = 0.06 * (high - low);
    [if low < 0. { low - room } else { 0. }, high + room]
}

impl Hud {
    pub(super) fn board(ui: &Ui, d: &mut Desk, seen: &Seen, x: f32, bottom: f32, compact: bool) {
        let (w, h) = if compact { (208., 190.) } else { (372., 336.) };
        let r = bounds(x, bottom - h, w, h);
        panel(ui, r, "board");
        let p = ui.painter();
        let left = x + 15.;
        bold(
            p,
            pos2(left, r.top() + 19.),
            A::LEFT_CENTER,
            d.site.label,
            if compact { 13. } else { 16. },
            PAPER,
        );
        let over = seen.time >= seen.lasts - 0.01;
        let clock = if over {
            "over".into()
        } else {
            format!("{:.2} s", seen.time)
        };
        bold(
            p,
            pos2(r.right() - 15., r.top() + 19.),
            A::RIGHT_CENTER,
            clock,
            13.,
            AMBER,
        );
        // How far it has come, if anybody knows how far it goes.
        if seen.lasts.is_finite() {
            let track = bounds(left, r.top() + 33., w - 30., 2.);
            p.rect_filled(track, 1, LINE);
            let share = (seen.time / seen.lasts).clamp(0., 1.) as f32;
            p.rect_filled(
                Rect::from_min_size(track.min, vec2(track.width() * share, 2.)),
                1,
                AMBER,
            );
        } else {
            p.text(
                pos2(r.right() - 15., r.top() + 35.),
                A::RIGHT_CENTER,
                "until all lies still",
                FontId::proportional(11.),
                DIM,
            );
        }
        let low = if compact { 36. } else { 98. };
        let plot = Rect::from_min_max(
            pos2(left + 30., r.top() + 60.),
            pos2(r.right() - 15., r.bottom() - low - 30.),
        );
        Self::graph(p, &seen.graph, plot, compact);
        if !compact {
            let lines = p.layout(seen.what.into(), FontId::proportional(12.), DIM, w - 30.);
            p.galley(pos2(left, r.bottom() - 93.), lines, DIM);
        }
        let buttons = if compact { 5. } else { 6. };
        let wide = (w - 26.) / buttons;
        let button =
            |i: f32, n: f32| bounds(x + 13. + i * wide, r.bottom() - 34., n * wide - 4., 25.);
        if chip(ui, button(0., 1.), "before", "‹", false) {
            d.step_aside(-1);
        }
        if chip(ui, button(1., 1.), "after", "›", false) {
            d.step_aside(1);
        }
        if chip(ui, button(2., 1.), "again", "Again", over) {
            d.rescue = true;
        }
        if compact {
            if chip(ui, button(3., 2.), "speed", SPEEDS[d.pace].1, d.pace > 0) {
                d.pace = (d.pace + 1) % SPEEDS.len();
            }
            return;
        }
        for (i, (_, label)) in SPEEDS.iter().enumerate() {
            if chip(
                ui,
                button(3. + i as f32, 1.),
                ("speed", i),
                label,
                d.pace == i,
            ) {
                d.pace = i;
            }
        }
    }
    fn graph(p: &Painter, graph: &Graph, r: Rect, compact: bool) {
        let [across, up] = [0, 1].map(|axis| span(graph, axis));
        let at = |v: [f64; 2]| {
            let share = |v: f64, [low, high]: [f64; 2]| ((v - low) / (high - low)) as f32;
            pos2(
                r.left() + r.width() * share(v[0], across),
                r.bottom() - r.height() * share(v[1], up),
            )
        };
        for (v, digits) in marks(up) {
            let y = at([across[0], v]).y;
            p.hline(r.x_range(), y, Stroke::new(1., LINE));
            text(
                p,
                pos2(r.left() - 6., y),
                A::RIGHT_CENTER,
                format!("{v:.digits$}"),
                10.,
                DIM,
            );
        }
        for (v, digits) in marks(across) {
            let x = at([v, up[0]]).x;
            p.vline(x, r.bottom()..=r.bottom() + 3., Stroke::new(1., DIM));
            text(
                p,
                pos2(x, r.bottom() + 11.),
                A::CENTER_CENTER,
                format!("{v:.digits$}"),
                10.,
                DIM,
            );
        }
        let [below, beside] = graph.axes;
        let size = if compact { 10. } else { 11. };
        text(
            p,
            pos2(r.left() - 30., r.top() - 13.),
            A::LEFT_CENTER,
            beside,
            size,
            DIM,
        );
        text(
            p,
            pos2(r.right(), r.bottom() + 24.),
            A::RIGHT_CENTER,
            below,
            size,
            DIM,
        );
        if !compact {
            for (right, name, colour) in [(0., "simulated", MINT), (74., "measured", AMBER)] {
                let end = pos2(r.right() - right, r.top() - 13.);
                let word = p.text(
                    end,
                    A::RIGHT_CENTER,
                    name,
                    FontId::proportional(10.),
                    colour,
                );
                p.hline(
                    word.left() - 13. ..=word.left() - 4.,
                    end.y,
                    Stroke::new(2., colour),
                );
            }
        }
        let p = &p.with_clip_rect(r.expand(5.));
        for line in &graph.measured {
            let points: Vec<_> = line.iter().map(|v| at(*v)).collect();
            if points.len() < 12 {
                points.iter().for_each(|c| {
                    p.circle_filled(*c, 3.5, AMBER);
                });
            }
            p.line(points, Stroke::new(2., AMBER));
        }
        p.line(
            graph.ours.iter().map(|v| at(*v)).collect(),
            Stroke::new(2., MINT),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_fit_before_anything_has_happened() {
        let graph = Graph {
            axes: [""; 2],
            measured: vec![],
            ours: vec![[0., 0.], [1e-7, -1e-6]],
        };
        assert!(
            marks(span(&graph, 0))
                .chain(marks(span(&graph, 1)))
                .all(|(_, digits)| digits < 4)
        );
    }
    #[test]
    fn marks_are_round_and_reach_from_end_to_end() {
        let all: Vec<_> = marks([0., 0.55]).map(|m| m.0).collect();
        assert_eq!(all.len(), 3, "{all:?}");
        assert!((all[2] - 0.4).abs() < 1e-12, "{all:?}");
        assert_eq!(marks([-0.1, 0.2]).count(), 4);
        assert_eq!(marks([0., 436.]).next(), Some((0., 0)));
    }
}
