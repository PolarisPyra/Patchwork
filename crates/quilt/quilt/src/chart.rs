//! Area series share one canvas and a row of hover targets.
use gpui::{
    Div, Hsla, PathBuilder, SharedString, div, linear_color_stop, linear_gradient, point,
    prelude::*, px, relative,
};
use quilt_swatch::{Theme, fs_xs};

#[derive(Debug)]
pub struct Series {
    pub color: Hsla,
    pub values: Vec<f64>,
}

#[derive(Debug)]
pub struct Period {
    pub label: SharedString,
    pub tooltip: String,
}

/// Draw series in order, with values in the range from zero to the top of the scale.
#[must_use]
pub fn area_chart(
    series: Vec<Series>,
    periods: Vec<Period>,
    top: f64,
    labels: [String; 3],
    t: &Theme,
) -> Div {
    let count = periods.len();
    if count < 2 || top <= 0. {
        return div();
    }
    let line = t.border;
    let graph = gpui::canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let width = bounds.size.width;
            let height = bounds.size.height;
            let start = bounds.origin;
            let step = width / (count - 1) as f32;
            for fraction in [0., 0.5, 1.] {
                let mut x = px(0.);
                while x < width {
                    window.paint_quad(gpui::fill(
                        gpui::Bounds::new(
                            start + point(x, height * fraction),
                            gpui::size(px(3.).min(width - x), px(1.)),
                        ),
                        line,
                    ));
                    x += px(6.);
                }
            }
            for Series { color, values } in series {
                if values.len() != count {
                    continue;
                }
                let at = |i: usize| {
                    start
                        + point(
                            step * i as f32,
                            height * (1. - (values[i] / top).clamp(0., 1.) as f32),
                        )
                };
                let mut fill = PathBuilder::fill();
                let mut stroke = PathBuilder::stroke(px(1.5));
                for path in [&mut fill, &mut stroke] {
                    path.move_to(at(0));
                    for i in 1..count {
                        let a = at(i - 1);
                        let b = at(i);
                        let mid = a.x + step / 2.;
                        path.cubic_bezier_to(b, point(mid, a.y), point(mid, b.y));
                    }
                }
                fill.line_to(start + point(width, height));
                fill.line_to(start + point(px(0.), height));
                fill.close();
                if let Ok(path) = fill.build() {
                    window.paint_path(
                        path,
                        linear_gradient(
                            180.,
                            linear_color_stop(color.opacity(0.28), 0.),
                            linear_color_stop(color.opacity(0.), 1.),
                        ),
                    );
                }
                if let Ok(path) = stroke.build() {
                    window.paint_path(path, color);
                }
            }
        },
    )
    .size_full();
    let axis = div()
        .flex_none()
        .w(px(44.))
        .pr_1()
        .flex()
        .flex_col()
        .justify_between()
        .items_end()
        .children(labels);
    let step = 1. / (count - 1) as f32;
    let targets = periods.into_iter().enumerate().map(|(i, period)| {
        let first = i == 0;
        let last = i == count - 1;
        let center = i as f32 * step;
        let label = first
            || last
            || (1..count.min(6) - 1).any(|k| k * (count - 1) / (count.min(6) - 1) == i);
        div()
            .id(("period", i))
            .absolute()
            .h_full()
            .top_0()
            .left(relative((center - step / 2.).max(0.)))
            .w(relative(if first || last { step / 2. } else { step }))
            .tooltip(crate::overlay::text_tooltip(period.tooltip))
            .when(label, |target| {
                target.child(
                    div()
                        .absolute()
                        .top_full()
                        .mt_1()
                        .map(|d| {
                            if first {
                                d.left_0()
                            } else if last {
                                d.right_0()
                            } else {
                                d.left(relative(0.5)).ml(px(-36.)).w(px(72.)).text_center()
                            }
                        })
                        .whitespace_nowrap()
                        .child(period.label),
                )
            })
    });
    div()
        .size_full()
        .flex()
        .pb(px(22.))
        .text_size(px(fs_xs()))
        .text_color(t.text_subtle)
        .child(axis)
        .child(
            div()
                .relative()
                .flex_1()
                .min_w_0()
                .h_full()
                .child(graph)
                .children(targets),
        )
}
