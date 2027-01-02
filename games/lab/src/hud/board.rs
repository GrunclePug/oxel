//! The board beside an experiment: its curve over the measured one, and what
//! the player can do with it.
use super::*;
use crate::drive::SPEEDS;
use oxel_ground::systems::params::Value;
use oxel_validation::scenes::scene::{Graph, Seen};

/// A few round numbers from one end to the other.
fn marks([low, high]: [f64; 2]) -> Vec<(f64, usize)> {
    if !low.is_finite() || !high.is_finite() || high <= low {
        return vec![];
    }
    let rough = (high - low) / f64::from(4_u8);
    if !rough.is_finite() || rough <= 0. {
        return vec![];
    }
    let power = 10_f64.powf(rough.log10().floor());
    let step = [1., 2., f64::from(5_u8), 10.]
        .into_iter()
        .map(|f| f * power)
        .find(|s| *s >= rough)
        .unwrap_or(rough);
    if !step.is_finite() || step <= 0. || (low / step).abs() > 1e12 || (high / step).abs() > 1e12 {
        return vec![];
    }
    let digits = ((-step.log10().floor()).max(0.) as usize).min(6);
    let first = (low / step - 1e-9).ceil() as i64;
    (first..)
        .take(12)
        .map(|k| (k as f64 * step, digits))
        .take_while(|(v, _)| *v <= high + 1e-9 * step)
        .collect()
}
/// The range of all finite points along one axis, with zero in it and honoring
/// any fixed scene bounds. Before anything has happened it is a hundredth, or
/// the marks would not fit beside the graph.
fn span(graph: &Graph, axis: usize, fixed: [Option<f64>; 2], lasts: f64) -> [f64; 2] {
    let points = graph
        .measured
        .iter()
        .flatten()
        .chain(&graph.ours)
        .filter(|p| p[axis].is_finite());
    let [mut low, mut high] = points.fold([0_f64; 2], |[a, b], p| [a.min(p[axis]), b.max(p[axis])]);
    if axis == 0 && graph.axes[0] == "seconds" && lasts.is_finite() && lasts > 0. {
        high = high.max(lasts);
    }
    if let Some(lo) = fixed[0].filter(|v| v.is_finite()) {
        low = low.min(lo);
    }
    if let Some(hi) = fixed[1].filter(|v| v.is_finite()) {
        high = high.max(hi);
    }
    if !low.is_finite() || !high.is_finite() {
        return [0., 0.01];
    }
    let high = high.max(low + 0.01);
    let room = 0.06 * (high - low);
    let lo = if fixed[0].is_some() {
        low
    } else if low < 0. {
        low - room
    } else {
        0.
    };
    let hi = if fixed[1].is_some() {
        high
    } else {
        high + room
    };
    if lo.is_finite() && hi.is_finite() && hi > lo {
        [lo, hi]
    } else {
        [low, high]
    }
}
/// Whether a 2-point reference segment is a flat horizontal or vertical limit
/// bar rather than discrete experimental measurements.
fn is_limit_bar(line: &[[f64; 2]]) -> bool {
    if line.len() != 2 {
        return false;
    }
    let dx = (line[1][0] - line[0][0]).abs();
    let dy = (line[1][1] - line[0][1]).abs();
    dx <= 1e-12 || dy <= 1e-12
}
/// Format a live numeric readout compactly.
fn readout(v: f64) -> String {
    if !v.is_finite() {
        return String::new();
    }
    let a = v.abs();
    if a < 0.000005 {
        "0".into()
    } else if a < 0.001 {
        format!("{v:.5}")
    } else if a >= 100. || v.fract() == 0. {
        format!("{v:.0}")
    } else if a >= 10. {
        format!("{v:.1}")
    } else if a >= 1. {
        format!("{v:.2}")
    } else {
        format!("{v:.3}")
    }
}

impl Hud {
    pub(super) fn board(ui: &Ui, d: &mut Desk, seen: &Seen, x: f32, bottom: f32, compact: bool) {
        let screen = ui.max_rect();
        // Keep clear of the bottom-right camera card (180 px wide) and the
        // top-left Fixture Hall header (~68 px tall); the brush bar is hidden
        // at exhibits.
        let (mut w, mut h) = if compact {
            (f32::from(208_u16), f32::from(196_u16))
        } else {
            (f32::from(372_u16), f32::from(344_u16))
        };
        if !compact {
            let clear = (screen.width() - f32::from(216_u16) - x).floor();
            if clear < w {
                w = clear.max(f32::from(240_u16));
            }
        }
        let max_h = (bottom - f32::from(72_u16)).max(f32::from(148_u16));
        h = h.min(max_h);
        let narrow = compact || w < f32::from(290_u16);
        let r = bounds(x, bottom - h, w, h);
        panel(ui, r, "board");
        let p = ui.painter();
        let left = x + f32::from(15_u8);
        let over = seen.time >= seen.lasts - 0.01;
        let clock = if over {
            "over".into()
        } else {
            format!("{:.2} s", seen.time)
        };
        let clock_rect = p.text(
            pos2(r.right() - f32::from(15_u8), r.top() + f32::from(19_u8)),
            A::RIGHT_CENTER,
            clock,
            FontId::new(f32::from(13_u8), FontFamily::Name("bold".into())),
            AMBER,
        );
        // Clip the title so it never collides with the clock in narrow/compact panels.
        let title_clip = Rect::from_min_max(
            pos2(left, r.top() + f32::from(6_u8)),
            pos2(
                (clock_rect.left() - f32::from(8_u8)).max(left),
                r.top() + f32::from(32_u8),
            ),
        );
        bold(
            &p.with_clip_rect(title_clip),
            pos2(left, r.top() + f32::from(19_u8)),
            A::LEFT_CENTER,
            d.site.label,
            if narrow {
                f32::from(13_u8)
            } else {
                f32::from(16_u8)
            },
            PAPER,
        );
        // How far it has come, if anybody knows how far it goes.
        let mut plot_top = r.top() + f32::from(60_u8);
        if seen.lasts.is_finite() {
            let track = bounds(left, r.top() + f32::from(33_u8), w - f32::from(30_u8), 2.);
            p.rect_filled(track, 1, LINE);
            let share = (seen.time / seen.lasts).clamp(0., 1.) as f32;
            p.rect_filled(
                Rect::from_min_size(track.min, vec2(track.width() * share, 2.)),
                1,
                AMBER,
            );
        } else {
            p.text(
                pos2(r.right() - f32::from(15_u8), r.top() + f32::from(34_u8)),
                A::RIGHT_CENTER,
                "until all lies still",
                FontId::proportional(f32::from(10_u8)),
                DIM,
            );
            plot_top += f32::from(8_u8);
        }
        let desc_space = if compact {
            f32::from(42_u8)
        } else if narrow {
            f32::from(126_u8)
        } else if seen.cite.is_empty() {
            f32::from(98_u8)
        } else {
            f32::from(110_u8)
        };
        let plot = Rect::from_min_max(
            pos2(left + f32::from(30_u8), plot_top),
            pos2(
                r.right() - f32::from(15_u8),
                (r.bottom() - desc_space - f32::from(28_u8)).max(plot_top + f32::from(32_u8)),
            ),
        );
        Self::graph(p, seen, plot, narrow);
        if !compact {
            let text_top = r.bottom() - desc_space + f32::from(5_u8);
            let lines = p.layout(
                seen.what.into(),
                FontId::proportional(if narrow {
                    f32::from(11_u8)
                } else {
                    f32::from(12_u8)
                }),
                DIM,
                w - f32::from(30_u8),
            );
            let desc_bottom = text_top + lines.size().y;
            let text_clip = Rect::from_min_max(
                pos2(left, text_top),
                pos2(r.right() - f32::from(15_u8), r.bottom() - f32::from(38_u8)),
            );
            p.with_clip_rect(text_clip)
                .galley(pos2(left, text_top), lines, DIM);
            if !seen.cite.is_empty()
                && desc_bottom + f32::from(12_u8) < r.bottom() - f32::from(36_u8)
            {
                text(
                    p,
                    pos2(left, desc_bottom + f32::from(7_u8)),
                    A::LEFT_CENTER,
                    seen.cite,
                    f32::from(10_u8),
                    DIM,
                );
            }
        }
        if narrow {
            // Weighted slots: `<` (3), `>` (3), `Again` (7), speed (7) -> sum 20.
            let total = w - f32::from(26_u8);
            let unit = total / f32::from(20_u8);
            let slot = |start: u8, span: u8| {
                bounds(
                    x + f32::from(13_u8) + f32::from(start) * unit,
                    r.bottom() - f32::from(34_u8),
                    f32::from(span) * unit - f32::from(4_u8),
                    f32::from(25_u8),
                )
            };
            if chip(ui, slot(0, 3), "before", "‹", false) {
                d.step_aside(-1);
            }
            if chip(ui, slot(3, 3), "after", "›", false) {
                d.step_aside(1);
            }
            if chip(ui, slot(6, 7), "again", "Again", over) {
                d.rescue = true;
            }
            if chip(ui, slot(13, 7), "speed", &d.pace(), d.speed() < 1.) {
                d.key(Key::M, false);
            }
            return;
        }
        let buttons = f32::from(6_u8);
        let wide = (w - f32::from(26_u8)) / buttons;
        let button = |i: f32, n: f32| {
            bounds(
                x + f32::from(13_u8) + i * wide,
                r.bottom() - f32::from(34_u8),
                n * wide - f32::from(4_u8),
                f32::from(25_u8),
            )
        };
        if chip(ui, button(0., 1.), "before", "‹", false) {
            d.step_aside(-1);
        }
        if chip(ui, button(1., 1.), "after", "›", false) {
            d.step_aside(1);
        }
        if chip(ui, button(2., 1.), "again", "Again", over) {
            d.rescue = true;
        }
        for (i, (speed, label)) in SPEEDS.into_iter().enumerate() {
            if chip(
                ui,
                button(f32::from(3_u8) + i as f32, 1.),
                ("speed", i),
                label,
                d.speed() == speed,
            ) {
                d.set("time/slow motion", Value::Number(speed));
            }
        }
    }
    fn graph(p: &Painter, seen: &Seen, r: Rect, narrow: bool) {
        let graph = &seen.graph;
        let across = span(graph, 0, seen.bounds[0], seen.lasts);
        let up = span(graph, 1, seen.bounds[1], seen.lasts);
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
                pos2(r.left() - f32::from(6_u8), y),
                A::RIGHT_CENTER,
                format!("{v:.digits$}"),
                f32::from(10_u8),
                DIM,
            );
        }
        for (v, digits) in marks(across) {
            let x = at([v, up[0]]).x;
            p.vline(
                x,
                r.bottom()..=r.bottom() + f32::from(3_u8),
                Stroke::new(1., DIM),
            );
            text(
                p,
                pos2(x, r.bottom() + f32::from(11_u8)),
                A::CENTER_CENTER,
                format!("{v:.digits$}"),
                f32::from(10_u8),
                DIM,
            );
        }
        let [below, beside] = graph.axes;
        let size = if narrow {
            f32::from(10_u8)
        } else {
            f32::from(11_u8)
        };
        let label_y = r.top() - f32::from(13_u8);
        let legend_left = if !narrow {
            let [ref_name, sim_name] = seen.legend;
            let ref_label = if ref_name.is_empty() {
                "measured"
            } else {
                ref_name
            };
            let sim_label = if sim_name.is_empty() {
                "simulated"
            } else {
                sim_name
            };
            let mut cursor = r.right();
            for (name, colour) in [(sim_label, MINT), (ref_label, AMBER)] {
                let word = p.text(
                    pos2(cursor, label_y),
                    A::RIGHT_CENTER,
                    name,
                    FontId::proportional(f32::from(10_u8)),
                    colour,
                );
                let line_left = word.left() - f32::from(13_u8);
                p.hline(
                    line_left..=word.left() - f32::from(4_u8),
                    label_y,
                    Stroke::new(2., colour),
                );
                cursor = line_left - f32::from(10_u8);
            }
            cursor
        } else {
            // Compact colour swatches so curves stay identifiable without text clutter.
            let mut cursor = r.right() - f32::from(4_u8);
            for colour in [MINT, AMBER] {
                p.circle_filled(pos2(cursor, label_y), f32::from(3_u8), colour);
                cursor -= f32::from(10_u8);
            }
            cursor
        };
        let y_label_clip = Rect::from_min_max(
            pos2(r.left() - f32::from(30_u8), label_y - f32::from(8_u8)),
            pos2(legend_left.max(r.left()), label_y + f32::from(8_u8)),
        );
        text(
            &p.with_clip_rect(y_label_clip),
            pos2(r.left() - f32::from(30_u8), label_y),
            A::LEFT_CENTER,
            beside,
            size,
            DIM,
        );
        let x_axis_y = r.bottom() + f32::from(23_u8);
        let x_unit_rect = p.text(
            pos2(r.right(), x_axis_y),
            A::RIGHT_CENTER,
            below,
            FontId::proportional(size),
            DIM,
        );
        let clip = &p.with_clip_rect(r.expand(f32::from(5_u8)));
        for line in &graph.measured {
            let points: Vec<_> = line
                .iter()
                .filter(|v| v[0].is_finite() && v[1].is_finite())
                .map(|v| at(*v))
                .collect();
            if !points.is_empty() && points.len() < 12 && !is_limit_bar(line) {
                points.iter().for_each(|c| {
                    clip.circle_filled(*c, 3.5, AMBER);
                });
            }
            clip.line(points, Stroke::new(2., AMBER));
        }
        let ours: Vec<_> = graph
            .ours
            .iter()
            .filter(|v| v[0].is_finite() && v[1].is_finite())
            .map(|v| at(*v))
            .collect();
        let last_point = ours.last().copied();
        clip.line(ours, Stroke::new(2., MINT));
        if let Some(tip) = last_point {
            clip.circle_filled(tip, f32::from(3_u8), MINT);
        }
        if !narrow && let Some(val) = graph.ours.last().filter(|v| v[1].is_finite()) {
            let dot_x = r.left() - f32::from(26_u8);
            let value_clip = Rect::from_min_max(
                pos2(dot_x - f32::from(4_u8), x_axis_y - f32::from(8_u8)),
                pos2(
                    (x_unit_rect.left() - f32::from(8_u8)).max(dot_x),
                    x_axis_y + f32::from(8_u8),
                ),
            );
            let vp = p.with_clip_rect(value_clip);
            vp.circle_filled(pos2(dot_x, x_axis_y), f32::from(3_u8), MINT);
            let mut cursor = dot_x + f32::from(7_u8);
            let mut reading = |label: String, colour| {
                let word = vp.text(
                    pos2(cursor, x_axis_y),
                    A::LEFT_CENTER,
                    label,
                    FontId::proportional(10.),
                    colour,
                );
                cursor = word.right() + 10.;
            };
            reading(readout(val[1]), MINT);
            if let Some(gauges) = seen.gauges {
                for (value, unit) in gauges {
                    reading(format!("{} {unit}", readout(value)), PAPER);
                }
            } else if let Some(reference) = graph.reference_at(val[0]) {
                reading(format!("ref {}", readout(reference)), AMBER);
                let gap = val[1] - reference;
                let delta = readout(gap.abs());
                let sign = if delta == "0" {
                    ""
                } else if gap < 0. {
                    "−"
                } else {
                    "+"
                };
                reading(format!("gap {sign}{delta}"), PAPER);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eyelet_counts_read_as_whole_numbers() {
        for n in 0..=14 {
            assert_eq!(readout(f64::from(n)), n.to_string());
        }
    }

    #[test]
    fn the_last_heave_sample_is_distinct_from_zero() {
        assert_eq!(readout(-0.0001511), "-0.00015");
        assert_eq!(readout(-0.), "0");
        assert_eq!(readout(-1e-12), "0");
    }

    #[test]
    fn marks_fit_before_anything_has_happened() {
        let graph = Graph {
            axes: [""; 2],
            measured: vec![],
            ours: vec![[0., 0.], [1e-7, -1e-6]],
        };
        assert!(
            marks(span(&graph, 0, [None; 2], f64::INFINITY))
                .into_iter()
                .chain(marks(span(&graph, 1, [None; 2], f64::INFINITY)))
                .all(|(_, digits)| digits < 4)
        );
    }
    #[test]
    fn marks_are_round_and_reach_from_end_to_end() {
        let all: Vec<_> = marks([0., 0.55]).into_iter().map(|m| m.0).collect();
        assert_eq!(all.len(), 3, "{all:?}");
        assert!((all[2] - 0.4).abs() < 1e-12, "{all:?}");
        assert_eq!(marks([-0.1, 0.2]).len(), 4);
        assert_eq!(marks([0., 436.]).first().copied(), Some((0., 0)));
    }
    #[test]
    fn marks_and_span_handle_degenerate_and_extreme_inputs() {
        assert!(marks([0., 0.]).is_empty());
        assert!(marks([5., 5.]).is_empty());
        assert!(marks([1., 0.]).is_empty());
        assert!(marks([f64::NAN, 1.]).is_empty());
        assert!(marks([0., f64::INFINITY]).is_empty());
        assert!(marks([1e20, 1e20 + 1.]).is_empty());
        let graph = Graph {
            axes: ["seconds", "m"],
            measured: vec![vec![[0., f64::NAN], [1., f64::INFINITY]]],
            ours: vec![[0., 1.75e308]],
        };
        let y = span(&graph, 1, [None; 2], 10.);
        assert!(y[0].is_finite() && y[1].is_finite() && y[1] > y[0], "{y:?}");
        let x = span(&graph, 0, [None; 2], 10.);
        assert!(x[1] >= 10., "{x:?}");
    }
    #[test]
    fn fixed_bounds_prevent_axis_rescaling() {
        let graph = Graph {
            axes: ["seconds", "m"],
            measured: vec![],
            ours: vec![[0., 0.005]],
        };
        let x = span(&graph, 0, [Some(0.), Some(16.)], 16.);
        let y = span(&graph, 1, [Some(-0.15), Some(0.75)], 16.);
        assert_eq!(x, [0., 16.]);
        assert_eq!(y, [-0.15, 0.75]);
    }
}
