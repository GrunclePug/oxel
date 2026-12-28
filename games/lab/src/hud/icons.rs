//! Stroked instrument glyphs in a 24 point drawing square.
use egui::{Color32, Painter, Pos2, Shape, Stroke, Vec2, vec2};

#[derive(Clone, Copy)]
pub enum Icon {
    Ridge,
    Drive,
    Dig,
    Soil,
    Water,
    Blast,
    Grade,
    Play,
    Pause,
    Reset,
    Chart,
    Setup,
    Help,
    Down,
    Close,
    Camera,
    Back,
    /// A knob that somebody turned.
    Knob,
    Left,
    Right,
    Plus,
    Minus,
}

pub fn icon(p: &Painter, which: Icon, center: Pos2, size: f32, color: Color32) {
    let k = size / 24.;
    let at = |a: [f32; 2]| center + vec2(a[0] - 12., a[1] - 12.) * k;
    let stroke = Stroke::new((k * 1.8).max(1.25), color);
    let path = |points: &[[f32; 2]]| {
        p.add(Shape::line(
            points.iter().copied().map(at).collect(),
            stroke,
        ));
    };
    let ring = |x, y, r| {
        p.circle_stroke(at([x, y]), k * r, stroke);
    };
    let dot = |x, y, r| {
        p.circle_filled(at([x, y]), k * r, color);
    };
    let line = |a, b| {
        p.line_segment([at(a), at(b)], stroke);
    };
    match which {
        Icon::Ridge => {
            path(&[[1., 18.], [9., 5.], [15., 15.]]);
            path(&[
                [6., 19.],
                [11., 11.],
                [13., 14.],
                [17., 8.],
                [23., 19.],
                [6., 19.],
            ]);
            path(&[[7., 9.], [10., 9.], [11., 8.]]);
        }
        Icon::Drive => {
            ring(12., 12., 9.7);
            ring(12., 12., 2.3);
            path(&[
                [2.7, 10.3],
                [7., 10.3],
                [10., 11.],
                [10.6, 13.6],
                [12., 21.5],
                [13.4, 13.6],
                [14., 11.],
                [17., 10.3],
                [21.3, 10.3],
            ]);
        }
        Icon::Dig => {
            path(&[
                [2., 21.],
                [3., 14.],
                [7., 10.],
                [14., 17.],
                [10., 21.],
                [2., 21.],
            ]);
            line([9., 15.], [17.5, 6.5]);
            path(&[
                [16., 3.],
                [17., 6.],
                [21., 8.],
                [23., 5.],
                [19., 1.],
                [16., 3.],
            ]);
        }
        Icon::Soil => {
            path(&[
                [1.5, 19.],
                [5., 14.],
                [9., 12.],
                [13., 7.],
                [17., 10.],
                [19., 14.],
                [22.5, 19.],
                [1.5, 19.],
            ]);
            for [x, y] in [
                [14., 13.],
                [10., 15.],
                [16., 16.],
                [8., 6.],
                [12., 3.],
                [5., 9.],
            ] {
                dot(x, y, 1.);
            }
        }
        Icon::Water => {
            path(&[
                [12., 1.7],
                [9., 6.],
                [6., 10.],
                [4.8, 13.6],
                [5.2, 17.],
                [7., 19.8],
                [10., 21.5],
                [14., 21.5],
                [17., 19.8],
                [18.8, 17.],
                [19.2, 13.6],
                [18., 10.],
                [15., 6.],
                [12., 1.7],
            ]);
            path(&[[8., 14.], [8.4, 16.], [10., 17.5]]);
        }
        Icon::Blast => {
            path(&[
                [2., 20.],
                [8., 17.],
                [3., 9.],
                [10., 12.],
                [13., 2.],
                [15., 12.],
                [22., 8.],
                [17., 17.],
                [22., 20.],
                [2., 20.],
            ]);
            line([18., 5.], [20., 2.]);
            line([7., 6.], [5., 3.]);
        }
        Icon::Grade => {
            path(&[
                [2., 11.],
                [9., 7.],
                [15., 9.],
                [22., 5.],
                [22., 13.],
                [2., 13.],
                [2., 11.],
            ]);
            line([2., 18.], [22., 18.]);
            line([6., 21.], [18., 21.]);
        }
        Icon::Pause => {
            for x in [-3.5, 3.5] {
                p.rect_filled(
                    egui::Rect::from_center_size(center + Vec2::X * x * k, vec2(3.5, 15.) * k),
                    1,
                    color,
                );
            }
        }
        Icon::Play => {
            p.add(Shape::convex_polygon(
                [[6., 3.], [21., 12.], [6., 21.]].map(at).to_vec(),
                color,
                Stroke::NONE,
            ));
        }
        Icon::Reset => {
            let points = (0..=22)
                .map(|i| {
                    let a = -1.42 + (i as f32) * 0.222;
                    center + vec2(a.cos(), a.sin()) * 8.5 * k
                })
                .collect();
            p.add(Shape::line(points, stroke));
            path(&[[2.3, 3.], [3.6, 9.5], [10., 8.2]]);
        }
        Icon::Chart => {
            line([3., 3.], [3., 21.]);
            line([3., 21.], [22., 21.]);
            path(&[[6., 15.], [10., 10.], [14., 13.], [21., 5.]]);
            dot(21., 5., 1.6);
        }
        Icon::Setup => {
            for (y, x) in [(5., 8.), (12., 16.), (19., 10.)] {
                line([2., y], [x - 2.5, y]);
                ring(x, y, 2.5);
                line([x + 2.5, y], [22., y]);
            }
        }
        Icon::Help => {
            ring(12., 12., 9.5);
            path(&[
                [9., 9.],
                [10., 7.5],
                [12., 7.],
                [14., 7.5],
                [15., 9.],
                [14.6, 10.5],
                [12., 12.5],
                [12., 14.],
            ]);
            dot(12., 17., 1.15);
        }
        Icon::Knob => {
            ring(12., 13.5, 6.);
            line([12., 13.5], [15.4, 8.8]);
            for [x, y] in [
                [2.5, 19.],
                [1.8, 11.],
                [5.8, 4.3],
                [12., 1.8],
                [18.2, 4.3],
                [22.2, 11.],
                [21.5, 19.],
            ] {
                dot(x, y, 1.1);
            }
        }
        Icon::Left => path(&[[15., 5.], [8., 12.], [15., 19.]]),
        Icon::Right => path(&[[9., 5.], [16., 12.], [9., 19.]]),
        Icon::Plus => {
            line([12., 5.], [12., 19.]);
            line([5., 12.], [19., 12.]);
        }
        Icon::Minus => line([5., 12.], [19., 12.]),
        Icon::Down => path(&[[5., 9.], [12., 16.], [19., 9.]]),
        Icon::Close => {
            line([5., 5.], [19., 19.]);
            line([5., 19.], [19., 5.]);
        }
        Icon::Camera => {
            path(&[
                [2., 7.],
                [7., 7.],
                [9., 4.],
                [15., 4.],
                [17., 7.],
                [22., 7.],
                [22., 20.],
                [2., 20.],
                [2., 7.],
            ]);
            ring(12., 13., 4.);
        }
        Icon::Back => {
            line([3., 12.], [21., 12.]);
            path(&[[9., 6.], [3., 12.], [9., 18.]]);
        }
    }
}
