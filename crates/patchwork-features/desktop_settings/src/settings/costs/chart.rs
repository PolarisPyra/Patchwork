//! The bar chart: cost or tokens for each day of the range, or each month of all time, stacked by
//! provider over a scale. A bar picked by the pointer or the arrow keys shows its figures in a
//! card beside it.
//!
//! The kit's `BarChart` draws one value a bar, so the stacks are drawn with the kit's plot
//! parts: its band and linear scales, grid, axis labels and bars. The bars' hover, names and
//! keys are elements laid over the plot, one a bar.

// Rust guideline compliant 2026-11-29

use patchwork_design_theme::logos::agent_label;
use gpui::component::Sizable as _;
use gpui::component::ThemeStyled as _;
use gpui::component::description_list::DescriptionList;
use gpui::component::plot::scale::{Scale as _, ScaleBand, ScaleLinear};
use gpui::component::plot::shape::Bar;
use gpui::component::plot::{AxisLabelSide, AxisText, Grid, IntoPlot, Plot, PlotAxis};
use gpui::component::separator::Separator;
use gpui::{
    AnyElement, App, Bounds, Corners, Div, ElementId, FontWeight, Hsla, KeyDownEvent, Pixels, Role,
    SharedString, Stateful, TextAlign, Window, div, point, prelude::*, px, relative, size,
};
use patchwork_client::local::core::costs::{Bucket, CostReport};

use super::rows::{amount, series, value};
use crate::settings::SettingsDialog;
use patchwork_design_theme::{Theme, fs_sm, fs_xs};

/// The plot's height, without its labels.
const PLOT: f32 = 132.;
/// The width of the scale's labels at the left.
const AXIS: f32 = 44.;
/// The height of the period labels under the plot, with the gap above them.
const PERIODS: f32 = 22.;
/// How much of the scale a period without replies fills, so the axis reads as periods.
const SLIVER: f64 = 0.015;
/// How much of their color the bars beside a picked one keep.
const DIM: f32 = 0.4;

/// A bar's period: `Nov 19`, or `Nov 2026` for a month.
pub(super) fn period(report: &CostReport, b: &Bucket) -> String {
    if report.monthly {
        b.start.format("%b %Y").to_string()
    } else {
        b.start.format("%b %-d").to_string()
    }
}

/// The top of the scale: `top` rounded up to 1, 2, 2.5 or 5 times a power of ten, so its half
/// is a round figure too.
pub(super) fn scale_top(top: f64) -> f64 {
    if top <= 0. {
        return 1.;
    }
    let power = 10f64.powf(top.log10().floor());
    let step = [1., 2., 2.5, 5., 10.]
        .into_iter()
        .find(|s| s * power >= top)
        .unwrap_or(10.);
    step * power
}

/// A dot of `color` before `name`, as the legends and the card show a provider.
pub(super) fn swatch(name: impl Into<SharedString>, color: Hsla) -> Div {
    div()
        .flex()
        .items_center()
        .gap_1p5()
        .min_w_0()
        .child(div().flex_none().size_2().rounded_full().bg(color))
        .child(div().min_w_0().truncate().child(name.into()))
}

/// Each provider in its colour, when there is more than one.
pub(super) fn legend(id: &'static str, report: &CostReport, t: &Theme) -> Option<AnyElement> {
    (report.providers.len() > 1).then(|| {
        div()
            .id(id)
            .role(Role::List)
            .aria_label("Providers")
            .flex()
            .flex_wrap()
            .gap_x_3()
            .gap_y_1()
            .text_size(px(fs_xs()))
            .text_color(t.text_muted)
            .children(report.providers.iter().enumerate().map(|(ix, p)| {
                div()
                    .id(ElementId::Integer(ix as u64))
                    .role(Role::ListItem)
                    .aria_label(agent_label(p.agent))
                    .child(swatch(agent_label(p.agent), series(p.agent, t)))
            }))
            .into_any_element()
    })
}

/// One provider's part of a bar, or the sliver of a period without replies.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Segment {
    /// The bar the part is in, counted from the left.
    bar: usize,
    /// Where the part starts on the scale.
    from: f64,
    /// Where the part ends on the scale.
    to: f64,
    color: Hsla,
    /// Whether the part is the top of its bar, which is rounded.
    tip: bool,
}

/// The bar at `bar` as its parts, the first of `parts` at the bottom.
///
/// A part without a value is left out. A bar without any part is a sliver of `idle`, `SLIVER`
/// of `top` high.
fn stack(
    bar: usize,
    parts: impl IntoIterator<Item = (f64, Hsla)>,
    top: f64,
    idle: Hsla,
) -> Vec<Segment> {
    let mut at = 0.;
    let mut out: Vec<Segment> = parts
        .into_iter()
        .filter(|(v, _)| *v > 0.)
        .map(|(v, color)| {
            let from = at;
            at += v;
            Segment {
                bar,
                from,
                to: at,
                color,
                tip: false,
            }
        })
        .collect();
    match out.last_mut() {
        Some(last) => last.tip = true,
        None => out.push(Segment {
            bar,
            from: 0.,
            to: top * SLIVER,
            color: idle,
            tip: true,
        }),
    }
    out
}

/// The bars that have their period under the plot, of `n`: the first, the middle and the last.
fn marked(n: usize) -> Vec<usize> {
    match n {
        0 => vec![],
        1 => vec![0],
        2 => vec![0, 1],
        _ => vec![0, n / 2, n - 1],
    }
}

/// The gap between two of `n` bars.
fn gap(n: usize) -> f32 {
    if n > 45 { 1. } else { 3. }
}

/// The stacked bars over their scale, with the scale's figures at the left and the periods
/// under it, all drawn with the kit's plot parts.
#[derive(IntoPlot)]
struct Bars {
    segments: Vec<Segment>,
    /// How many bars there are.
    count: usize,
    /// The top of the scale.
    top: f64,
    /// The figures at the top, the half and the foot of the scale.
    scale: [SharedString; 3],
    /// The bars that have their period under them, with the period.
    periods: Vec<(usize, SharedString)>,
    /// The bar whose neighbors are dimmed.
    picked: Option<usize>,
    line: Hsla,
    label: Hsla,
}

impl Plot for Bars {
    fn paint(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        let axis = px(AXIS).min(bounds.size.width);
        let plot = Bounds::new(
            bounds.origin + point(axis, px(0.)),
            size(bounds.size.width - axis, px(PLOT)),
        );
        let width = f32::from(plot.size.width);
        let n = self.count;
        // The bars fill the width with `gap` between them, as the elements over them do.
        let inner = if n > 1 && width > 0. {
            gap(n) * (n - 1) as f32 / width
        } else {
            0.
        };
        let x = ScaleBand::new(0..n, [0., width]).padding_inner(inner);
        let y = ScaleLinear::new([0., self.top], [PLOT, 0.]);
        let band = x.band_width();
        let font = px(fs_xs());

        Grid::new()
            .y([0., PLOT / 2., PLOT].map(px))
            .stroke(self.line)
            .paint(&plot, window);

        let figures = self
            .scale
            .iter()
            .zip([0., PLOT / 2., PLOT])
            .map(|(figure, at)| {
                AxisText::new(figure.clone(), px(at), self.label)
                    .font_size(font)
                    .align(TextAlign::Right)
            });
        let last = self.periods.len().saturating_sub(1);
        let periods = self.periods.iter().enumerate().map(|(i, (bar, name))| {
            let left = x.tick(bar).unwrap_or(0.);
            // The first and the last stay inside the plot; one between is under its bar.
            let (at, align) = match i {
                0 => (left, TextAlign::Left),
                i if i == last => (left + band, TextAlign::Right),
                _ => (left + band / 2., TextAlign::Center),
            };
            AxisText::new(name.clone(), px(at), self.label)
                .font_size(font)
                .align(align)
        });
        PlotAxis::new()
            .x(px(PLOT))
            .x_axis(false)
            .x_label(periods)
            // The figures end a little before the plot.
            .y(px(-6.))
            .y_axis(false)
            .y_label(figures)
            .y_label_side(AxisLabelSide::Start)
            .paint(&plot, window, cx);

        let picked = self.picked;
        let placed = |tip: bool| {
            self.segments
                .iter()
                .filter(|s| s.tip == tip)
                .filter_map(|s| {
                    let dim = picked.is_some_and(|p| p != s.bar);
                    let color = if dim { s.color.opacity(DIM) } else { s.color };
                    Some((x.tick(&s.bar)?, y.tick(&s.from)?, y.tick(&s.to)?, color))
                })
                .collect::<Vec<_>>()
        };
        for (tip, radii) in [
            (false, Corners::all(px(0.))),
            (
                true,
                Corners {
                    top_left: px(2.),
                    top_right: px(2.),
                    ..Corners::all(px(0.))
                },
            ),
        ] {
            Bar::new()
                .data(placed(tip))
                .cross(|&(left, ..)| Some(left))
                .band_width(band)
                .base(|&(_, from, ..)| from)
                .value(|&(_, _, to, _)| Some(to))
                .fill(|&(.., color), _, _| color)
                .corner_radii(radii)
                .paint(&plot, window, cx);
        }
    }
}
/// What a bar holds, as a screen reader reads it.
fn spoken(report: &CostReport, b: &Bucket, by_cost: bool) -> String {
    let mut out = format!(
        "{}: {}, {} replies",
        period(report, b),
        amount(value(&b.tally, by_cost), by_cost),
        b.tally.replies
    );
    if b.by_agent.len() > 1 {
        let parts: Vec<String> = b
            .by_agent
            .iter()
            .map(|(agent, tally)| {
                format!(
                    "{} {}",
                    agent_label(*agent),
                    amount(value(tally, by_cost), by_cost)
                )
            })
            .collect();
        out.push_str(". ");
        out.push_str(&parts.join(", "));
    }
    out
}

/// The picked bar's card: its period, each provider's part, and the total.
fn card(
    report: &CostReport,
    ix: usize,
    b: &Bucket,
    by_cost: bool,
    t: &Theme,
    cx: &App,
) -> Stateful<Div> {
    let n = report.buckets.len().max(1);
    // The card sits right of a bar in the left half, and left of one in the right half.
    let at = (ix as f32 + 0.5) / n as f32;
    let line = |name: Div, figure: String| {
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .child(name)
            .child(div().flex_none().text_color(t.text).child(figure))
    };
    div()
        .id("costs-picked")
        .role(Role::Status)
        .aria_label(SharedString::from(spoken(report, b, by_cost)))
        .absolute()
        .top(px(4.))
        .map(|d| {
            if at < 0.5 {
                d.left(relative(at)).ml_2p5()
            } else {
                d.right(relative(1. - at)).mr_2p5()
            }
        })
        .w(px(170.))
        .flex()
        .flex_col()
        .gap_1()
        .p_2p5()
        // Drawn as the app's other floating cards are.
        .popover_style(cx)
        .text_size(px(fs_xs()))
        .text_color(t.text_muted)
        .child(
            div()
                .text_color(t.text)
                .font_weight(FontWeight::MEDIUM)
                .child(period(report, b)),
        )
        .children(b.by_agent.iter().map(|(agent, tally)| {
            line(
                swatch(agent_label(*agent), series(*agent, t)),
                amount(value(tally, by_cost), by_cost),
            )
        }))
        .child(Separator::horizontal())
        .child(
            line(
                div().child("Total"),
                amount(value(&b.tally, by_cost), by_cost),
            )
            .font_weight(FontWeight::MEDIUM),
        )
        .child(div().child(format!("{} replies", b.tally.replies)))
}

pub(super) fn chart(
    report: &CostReport,
    picked: Option<usize>,
    by_cost: bool,
    t: &Theme,
    cx: &mut Context<SettingsDialog>,
) -> AnyElement {
    let n = report.buckets.len();
    let top = scale_top(
        report
            .buckets
            .iter()
            .map(|b| value(&b.tally, by_cost))
            .fold(0., f64::max),
    );
    let picked = picked.filter(|&ix| ix < n);
    let segments = report
        .buckets
        .iter()
        .enumerate()
        .flat_map(|(ix, b)| {
            let parts = b
                .by_agent
                .iter()
                .map(|(agent, tally)| (value(tally, by_cost), series(*agent, t)));
            stack(ix, parts, top, t.bg_hover)
        })
        .collect();
    let bars = Bars {
        segments,
        count: n,
        top,
        scale: [top, top / 2., 0.].map(|v| amount(v, by_cost).into()),
        periods: marked(n)
            .into_iter()
            .filter_map(|ix| Some((ix, period(report, report.buckets.get(ix)?).into())))
            .collect(),
        picked,
        line: t.border,
        label: t.text_subtle,
    };
    // One element over each bar takes the pointer and names the bar; the kit's plot draws it.
    let over = report.buckets.iter().enumerate().map(|(ix, b)| {
        div()
            .id(ElementId::Integer(ix as u64))
            .role(Role::ListItem)
            .aria_label(SharedString::from(spoken(report, b, by_cost)))
            .aria_selected(picked == Some(ix))
            .flex_1()
            .h_full()
            .on_hover(cx.listener(move |d, over: &bool, _, cx| {
                if *over {
                    d.costs.bar = Some(ix);
                } else if d.costs.bar == Some(ix) {
                    d.costs.bar = None;
                }
                cx.notify();
            }))
    });
    let what = if by_cost { "cost" } else { "tokens" };
    let per = if report.monthly { "Monthly" } else { "Daily" };
    let title = format!("{per} {what}");
    let shown = picked
        .and_then(|ix| report.buckets.get(ix).map(|b| (ix, b)))
        .map(|(ix, b)| card(report, ix, b, by_cost, t, cx));
    let plot = div()
        .id("costs-bars")
        .role(Role::List)
        .aria_label(SharedString::from(title.clone()))
        .tab_index(0)
        .absolute()
        .top_0()
        .left(px(AXIS))
        .right_0()
        .h(px(PLOT))
        .child(
            div()
                .absolute()
                .inset_0()
                .flex()
                .gap(px(gap(n)))
                .children(over),
        )
        .children(shown)
        .on_key_down(cx.listener(move |d, e: &KeyDownEvent, _, cx| {
            if n == 0 {
                return;
            }
            let at = d.costs.bar.filter(|&ix| ix < n);
            let next = match e.keystroke.key.as_str() {
                "left" => at.map_or(n - 1, |ix| ix.saturating_sub(1)),
                "right" => at.map_or(n - 1, |ix| (ix + 1).min(n - 1)),
                "home" => 0,
                "end" => n - 1,
                "escape" if at.is_some() => {
                    d.costs.bar = None;
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                _ => return,
            };
            d.costs.bar = Some(next);
            cx.stop_propagation();
            cx.notify();
        }));
    let unit = if report.monthly { "month" } else { "day" };
    let peak = report.peak(by_cost).map_or_else(
        || "—".into(),
        |b| {
            format!(
                "{} · {}",
                period(report, b),
                amount(value(&b.tally, by_cost), by_cost)
            )
        },
    );
    let average = if by_cost {
        amount(report.daily_cost, true)
    } else {
        amount(report.daily_tokens as f64, false)
    };
    // The figures under the chart, each name over its value, in three columns.
    let facts = DescriptionList::vertical()
        .bordered(false)
        .columns(3)
        .small()
        .item(format!("Peak {unit}"), peak, 1)
        .item("Daily average", average, 1)
        .item(
            format!("Active {unit}s"),
            format!("{} of {n}", report.active_periods()),
            1,
        );
    div()
        .flex()
        .flex_col()
        .gap_2()
        .flex_1()
        .min_w_0()
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .text_size(px(fs_sm()))
                        .font_weight(FontWeight::MEDIUM)
                        .child(title),
                )
                .children(legend("costs-legend", report, t)),
        )
        .child(
            div()
                .relative()
                .w_full()
                .h(px(PLOT + PERIODS))
                .child(bars)
                .child(plot),
        )
        .child(facts)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use gpui::test::{TestSupportExt as _, TestWindowExt as _};
    use gpui::{Hsla, TestAppContext, Window, div, hsla, prelude::*, px};

    use super::{Bars, PLOT, Segment, marked, scale_top, stack};

    const A: Hsla = Hsla {
        h: 0.,
        s: 1.,
        l: 0.5,
        a: 1.,
    };
    const B: Hsla = Hsla {
        h: 0.5,
        s: 1.,
        l: 0.5,
        a: 1.,
    };

    #[test]
    fn the_parts_of_a_bar_stack_from_zero_with_the_last_on_top() {
        let parts = stack(3, [(2., A), (0., B), (1.5, B)], 5., A);
        let part = |from, to, color, tip| Segment {
            bar: 3,
            from,
            to,
            color,
            tip,
        };
        assert_eq!(parts, [part(0., 2., A, false), part(2., 3.5, B, true)]);
    }

    #[test]
    fn a_period_without_replies_keeps_a_sliver() {
        let parts = stack(0, [(0., A)], 200., B);
        assert_eq!(parts.len(), 1);
        assert_eq!((parts[0].from, parts[0].to), (0., 3.));
        assert_eq!(parts[0].color, B);
        assert!(parts[0].tip);
    }

    #[test]
    fn the_first_middle_and_last_periods_are_labeled() {
        assert_eq!(marked(0), [0usize; 0]);
        assert_eq!(marked(1), [0]);
        assert_eq!(marked(2), [0, 1]);
        assert_eq!(marked(30), [0, 15, 29]);
    }

    #[test]
    fn the_scale_ends_on_a_round_figure_at_or_over_the_peak() {
        assert_eq!(scale_top(0.), 1.);
        assert_eq!(scale_top(1.), 1.);
        assert_eq!(scale_top(18.), 20.);
        assert_eq!(scale_top(21.), 25.);
        assert_eq!(scale_top(260.), 500.);
        assert_eq!(scale_top(600.), 1000.);
    }

    /// The plot alone, with `count` bars of two parts each.
    struct Drawn {
        count: usize,
    }

    impl Render for Drawn {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let segments = (0..self.count)
                .flat_map(|bar| stack(bar, [(1., A), (bar as f64, B)], 10., A))
                .collect();
            let drawn = div().id("drawn").test_support().w(px(400.));
            drawn.h(px(PLOT + 22.)).child(Bars {
                segments,
                count: self.count,
                top: 10.,
                scale: ["10".into(), "5".into(), "0".into()],
                periods: marked(self.count)
                    .into_iter()
                    .map(|bar| (bar, format!("Day {bar}").into()))
                    .collect(),
                picked: Some(0),
                line: hsla(0., 0., 0.5, 1.),
                label: hsla(0., 0., 0.5, 1.),
            })
        }
    }

    #[gpui::test]
    fn the_kit_plot_draws_any_count_of_bars(cx: &mut TestAppContext) {
        cx.update(gpui::init);
        for count in [0, 1, 2, 60] {
            let (_, cx) = cx.add_window_view(|_, _| Drawn { count });
            cx.update(|window, cx| {
                window.render_frame(cx);
                assert_eq!(window.find("drawn").bounds().size.width, px(400.));
            });
        }
    }
}
