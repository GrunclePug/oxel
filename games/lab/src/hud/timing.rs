//! The picture clock and the simulation clock, on the same scale.
use super::*;
use crate::stats::{BUDGETS, HISTORY, Timings};

const PITCH: u16 = 21;
const TEXT: u16 = 12;
const SMALL: u16 = 11;
pub(super) const HEIGHT: u16 = 15 * PITCH;

pub(super) fn draw(ui: &Ui, view: Rect, timing: &Timings) {
    let p = ui.painter();
    let info = timing.stats();
    let width = view.width();
    let left = view.left();
    let right = view.right();
    let small = f32::from(SMALL);
    let normal = f32::from(TEXT);
    let y = |line: u16| view.top() + f32::from(PITCH * line + PITCH / 2);
    let pair = |line, name, value| {
        text(p, pos2(left, y(line)), A::LEFT_CENTER, name, normal, DIM);
        bold(
            p,
            pos2(right, y(line)),
            A::RIGHT_CENTER,
            value,
            normal,
            PAPER,
        );
    };
    let frames = info.frame_ms.samples;
    let fps = if info.elapsed_s > 0. {
        frames as f64 / info.elapsed_s
    } else {
        0.
    };
    bold(
        p,
        pos2(left, y(0)),
        A::LEFT_CENTER,
        format!("{fps:.1} fps"),
        normal,
        PAPER,
    );
    bold(
        p,
        pos2(view.center().x, y(0)),
        A::CENTER_CENTER,
        format!("1% low   {:.1} fps", info.low_1_fps),
        normal,
        AMBER,
    );
    text(
        p,
        pos2(right, y(0)),
        A::RIGHT_CENTER,
        format!("{frames} frame{}", if frames == 1 { "" } else { "s" }),
        normal,
        DIM,
    );

    // One bar per presentation. A mark on it shows how much simulated
    // time actually passed, including zero while paused.
    let graph = Rect::from_min_max(pos2(left, y(1)), pos2(right, y(4)));
    let col = graph.width() / HISTORY as f32;
    let ceiling = BUDGETS[2] as f32 / 1000.;
    let height = |ms: f64| graph.height() * (ms as f32 / ceiling).min(1.);
    p.rect_filled(graph, 2, Color::from_black_alpha(80));
    let start = HISTORY.saturating_sub(frames as usize);
    for (i, sample) in timing.recent().enumerate() {
        let x = left + (i + start) as f32 * col;
        let bar = height(sample.real_ms);
        let colour = if sample.real_ms * 1000. > f64::from(BUDGETS[1]) {
            RED
        } else if sample.real_ms * 1000. > f64::from(BUDGETS[0]) {
            AMBER
        } else {
            DIM
        };
        p.rect_filled(bounds(x, graph.bottom() - bar, col - 1., bar), 0, colour);
        let at = graph.bottom() - height(sample.simulated_ms);
        p.line_segment([pos2(x, at), pos2(x + col, at)], Stroke::new(2., MINT));
    }
    for us in &BUDGETS[..2] {
        let level = graph.bottom() - height(f64::from(*us) / 1000.);
        p.line_segment(
            [pos2(left, level), pos2(right, level)],
            Stroke::new(1., Color::from_white_alpha(55)),
        );
    }
    text(
        p,
        pos2(left, y(1)),
        A::LEFT_BOTTOM,
        "Frame · 0–50 ms",
        small,
        DIM,
    );
    text(
        p,
        pos2(right, y(1)),
        A::RIGHT_BOTTOM,
        "Simulated",
        small,
        MINT,
    );

    let columns = ["Mean", "Median", "p95", "p99", "Worst"];
    let cell = (width - f32::from(6 * TEXT)) / columns.len() as f32;
    let column = |i: usize| right - (columns.len() - i - 1) as f32 * cell;
    bold(p, pos2(left, y(5)), A::LEFT_CENTER, "ms", small, DIM);
    for (i, label) in columns.iter().enumerate() {
        bold(p, pos2(column(i), y(5)), A::RIGHT_CENTER, label, small, DIM);
    }
    for (line, label, data) in [
        (6, "Frame", info.frame_ms),
        (7, "Step CPU", info.step_cpu_ms),
        (8, "Draw CPU", info.draw_cpu_ms),
        (9, "GPU", info.gpu_ms),
    ] {
        text(p, pos2(left, y(line)), A::LEFT_CENTER, label, normal, PAPER);
        for (i, ms) in [data.mean, data.median, data.p95, data.p99, data.worst]
            .into_iter()
            .enumerate()
        {
            let value = if data.samples == 0 {
                "–".to_owned()
            } else if ms >= 1000. {
                format!("{:.1}s", ms / 1000.)
            } else {
                format!("{ms:.2}")
            };
            bold(
                p,
                pos2(column(i), y(line)),
                A::RIGHT_CENTER,
                value,
                normal,
                PAPER,
            );
        }
    }
    let [fast, slow, lost] = info.over_ms;
    for (x, align, title, count) in [
        (left, A::LEFT_CENTER, ">16.7 ms", fast),
        (view.center().x, A::CENTER_CENTER, ">33 ms", slow),
        (right, A::RIGHT_CENTER, ">50 ms", lost),
    ] {
        bold(
            p,
            pos2(x, y(10)),
            align,
            format!("{title}   {count}"),
            normal,
            if count == 0 { DIM } else { AMBER },
        );
    }
    let long = |sample: Option<crate::stats::Long>| {
        sample.map_or_else(
            || "–".to_owned(),
            |l| {
                let mut caption = format!("{:.1} ms at {:.2} s", l.ms, l.at_s);
                if !l.pass.is_empty() {
                    use std::fmt::Write;
                    let _ = write!(caption, "    {}  {:.1} ms", l.pass, l.pass_ms);
                }
                caption
            },
        )
    };
    pair(11, "Last long", long(info.last_long));
    pair(12, "Last long GPU", long(info.last_gpu_long));
    let motion = info.motion;
    pair(
        13,
        "Last frame",
        format!(
            "{} step{}     {:.1} ms sim / {:.1} ms real",
            motion.steps,
            if motion.steps == 1 { "" } else { "s" },
            motion.simulated_ms,
            motion.real_ms
        ),
    );
    pair(
        14,
        "Since reset",
        format!(
            "{:.2} steps/frame     {:.1} s sim / {:.1} s real",
            info.steps_per_frame, info.simulated_s, info.elapsed_s
        ),
    );
}

/// Independent of the scroll position, next to Close.
pub(super) fn reset(ui: &Ui, close: Rect, timing: &mut Timings) {
    let gap = f32::from(SMALL);
    let right = close.left() - gap;
    let width = f32::from(7 * TEXT);
    let button_rect = bounds(
        right - width,
        close.top() + 2.,
        width,
        close.height() - 2. * 2.,
    );
    let press = button(ui, button_rect, "reset times", "", false);
    let inset = vec2(gap, 0.);
    bold(
        ui.painter(),
        button_rect.left_center() + inset,
        A::LEFT_CENTER,
        "Reset",
        f32::from(TEXT),
        PAPER,
    );
    text(
        ui.painter(),
        button_rect.right_center() - inset,
        A::RIGHT_CENTER,
        "F3",
        f32::from(SMALL),
        AMBER,
    );
    if press.clicked() {
        timing.reset();
    }
}
