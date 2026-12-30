//! What pulls on the tree at the end of the cable, and what gives way.
use super::*;
use oxel_plants::woods::Line;

impl Hud {
    pub(super) fn cable(ui: &Ui, line: &Line, right: f32, bottom: f32) {
        let r = bounds(right - 290., bottom - 112., 290., 112.);
        panel(ui, r, "cable");
        let p = ui.painter();
        let left = r.left() + 14.;
        let force = |n: f64| {
            if n < 9950. {
                format!("{:.1}", n / 1000.)
            } else {
                format!("{:.0}", n / 1000.)
            }
        };
        let number = p.text(
            pos2(left, r.top() + 24.),
            A::LEFT_CENTER,
            force(line.pull),
            FontId::new(30., FontFamily::Name("bold".into())),
            PAPER,
        );
        text(
            p,
            pos2(number.right() + 6., r.top() + 30.),
            A::LEFT_CENTER,
            "kN in the cable",
            11.,
            DIM,
        );
        bold(
            p,
            pos2(r.right() - 14., r.top() + 19.),
            A::RIGHT_CENTER,
            format!("{} kN", force(line.most)),
            13.,
            AMBER,
        );
        text(
            p,
            pos2(r.right() - 14., r.top() + 34.),
            A::RIGHT_CENTER,
            "most",
            10.,
            DIM,
        );
        let rows = [
            (line.tree.clone(), DIM),
            (
                format!("On {}, tied {:.1} m up", line.soil, line.height),
                DIM,
            ),
            (line.state.clone(), PAPER),
        ];
        for (i, (row, colour)) in rows.into_iter().enumerate() {
            text(
                p,
                pos2(left, r.top() + 55. + 19. * i as f32),
                A::LEFT_CENTER,
                row,
                12.,
                colour,
            );
        }
    }
}
