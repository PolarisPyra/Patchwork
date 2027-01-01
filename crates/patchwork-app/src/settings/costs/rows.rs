//! The Costs pane's tiles, and the rows of its breakdowns.

use patchwork_ui::logos::{agent_label, agent_logo};
use quilt::Sizable as _;
use quilt::Progress;
use gpui::{AnyElement, Div, ElementId, FontWeight, Hsla, Role, SharedString, div, prelude::*, px};
use patchwork_domain::provider::AgentKind;
use patchwork_client::local::core::costs::{ChatCost, CostFilter, ProviderCost, Tally};

use crate::settings::SettingsDialog;
use crate::settings::controls::list_box;
use crate::settings::dialog::SettingsEvent;
use patchwork_ui::{Theme, fs_lg, fs_sm, fs_xs, radius, radius_lg};
use quilt::button::{Button, ButtonVariants as _};
use patchwork_ui::text::format_tokens;

/// `$12.34`, `$1,234`, or `<$0.01` for a cost too small to show.
pub(super) fn dollars(cost: f64) -> String {
    if cost <= 0. {
        "$0.00".into()
    } else if cost < 0.01 {
        "<$0.01".into()
    } else if cost < 1000. {
        format!("${cost:.2}")
    } else {
        format!("${}", grouped(cost.round() as u64))
    }
}

/// `33,271,711,671`.
pub(super) fn grouped(n: u64) -> String {
    let whole = n.to_string();
    let mut out = String::new();
    for (i, c) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// What a tally measures on the charts: its cost, or its tokens.
pub(super) fn value(tally: &Tally, by_cost: bool) -> f64 {
    if by_cost {
        tally.cost()
    } else {
        tally.tokens() as f64
    }
}

/// A charted value written out: `$12.34`, or `45.2k` tokens.
pub(super) fn amount(value: f64, by_cost: bool) -> String {
    if by_cost {
        dollars(value)
    } else {
        format_tokens(value as u64)
    }
}

pub(super) fn measured(tally: &Tally, by_cost: bool) -> String {
    if !by_cost {
        return format_tokens(tally.tokens());
    }
    if tally.unpriced == 0 {
        dollars(tally.cost())
    } else if tally.unpriced == tally.tokens() {
        "No price".to_owned()
    } else {
        format!("{}+", dollars(tally.cost()))
    }
}

/// One cell of a strip: a name, a figure, and a smaller second figure.
pub(super) struct Cell {
    pub(super) label: &'static str,
    pub(super) value: String,
    pub(super) detail: String,
}

/// A row of figures in one box, side by side.
pub(super) fn strip(
    id: &'static str,
    label: &'static str,
    cells: Vec<Cell>,
    t: &Theme,
) -> AnyElement {
    let border = t.border;
    let cell_bg = t.bg_elevated;
    div()
        .id(id)
        .role(Role::Group)
        .aria_label(label)
        .flex()
        .flex_wrap()
        .gap(px(1.))
        .bg(border)
        .overflow_hidden()
        .rounded(px(radius()))
        .border_1()
        .border_color(border)
        .children(cells.into_iter().enumerate().map(|(i, c)| {
            div()
                .id(ElementId::Integer(i as u64))
                .role(Role::Group)
                .aria_label(SharedString::from(format!(
                    "{}: {}, {}",
                    c.label, c.value, c.detail
                )))
                .flex()
                .flex_col()
                .flex_1()
                .items_center()
                .gap_0p5()
                .min_w(px(108.))
                .bg(cell_bg)
                .px_2()
                .py_3()
                .child(
                    div()
                        .max_w_full()
                        .truncate()
                        .text_size(px(fs_lg()))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(c.value),
                )
                .child(
                    div()
                        .text_size(px(fs_sm()))
                        .text_color(t.text_muted)
                        .child(c.label),
                )
                .child(
                    div()
                        .max_w_full()
                        .text_size(px(fs_xs()))
                        .text_color(t.text_subtle)
                        .truncate()
                        .child(c.detail),
                )
        }))
        .into_any_element()
}

/// A thin bar filled to `share` (0–1) of its width.
fn share_bar(id: impl Into<ElementId>, share: f64, color: Hsla) -> Progress {
    Progress::new(id)
        .xsmall()
        .color(color)
        .value((share.clamp(0., 1.) * 100.) as f32)
}

/// `tally`'s share of `whole`: of the cost, or of the tokens when nothing has a cost.
fn share(tally: &Tally, whole: &Tally) -> f64 {
    if whole.cost() > 0. {
        tally.cost() / whole.cost()
    } else if whole.tokens() > 0 {
        tally.tokens() as f64 / whole.tokens() as f64
    } else {
        0.
    }
}

/// A name, its tokens, and its cost or "No price" when none of it has one.
fn line(name: String, tally: &Tally, t: &Theme) -> Div {
    let cost = measured(tally, true);
    div()
        .flex()
        .items_center()
        .gap_3()
        .child(div().flex_1().min_w_0().truncate().child(name))
        .child(
            div()
                .flex_none()
                .text_size(px(fs_sm()))
                .text_color(t.text_muted)
                .child(format!("{} tokens", format_tokens(tally.tokens()))),
        )
        .child(
            div()
                .flex_none()
                .min_w_20()
                .text_right()
                .font_weight(FontWeight::MEDIUM)
                .when(tally.unpriced >= tally.tokens(), |d| {
                    d.text_color(t.text_subtle)
                })
                .child(cost),
        )
}

/// What a screen reader reads for a row.
fn spoken(name: &str, tally: &Tally) -> SharedString {
    let cost = measured(tally, true);
    format!(
        "{name}: {cost}, {} tokens, {} replies",
        format_tokens(tally.tokens()),
        tally.replies
    )
    .into()
}

/// One row of a breakdown: a name, its tokens and cost, and a bar for its share of `whole`.
pub(super) fn row(id: usize, name: String, tally: &Tally, whole: &Tally, t: &Theme) -> AnyElement {
    div()
        .id(ElementId::Integer(id as u64))
        .role(Role::ListItem)
        .aria_label(spoken(&name, tally))
        .flex()
        .flex_col()
        .gap_1p5()
        .px_3()
        .py_2()
        .child(line(name, tally, t))
        .child(share_bar(("cost-share", id), share(tally, whole), t.accent))
        .into_any_element()
}

/// A provider's colour in the charts, their legends and its row: Claude orange, Codex the text
/// colour (white on a dark theme), the API providers blue.
#[expect(
    clippy::match_wildcard_for_single_variants,
    reason = "an agent added later takes Auggie's colour until it has its own"
)]
pub(super) fn series(agent: AgentKind, t: &Theme) -> Hsla {
    match agent {
        AgentKind::Claude => t.hues[0],
        AgentKind::Codex => t.text,
        AgentKind::Api => t.accent,
        AgentKind::Antigravity => t.hues[1],
        AgentKind::OpenCode => t.hues[2],
        AgentKind::Qwen => t.hues[5],
        AgentKind::Kimi => t.hues[4],
        AgentKind::Grok => t.hues[6],
        _ => t.hues[3],
    }
}

/// `$0.12/reply · 45.2k tokens/reply`.
fn per_reply(tally: &Tally) -> String {
    let n = tally.replies.max(1);
    if tally.unpriced > 0 {
        return format!(
            "{} unpriced tokens · {} tokens/reply",
            grouped(tally.unpriced),
            format_tokens(tally.tokens() / n)
        );
    }
    format!(
        "{}/reply · {} tokens/reply",
        dollars(tally.cost() / n as f64),
        format_tokens(tally.tokens() / n)
    )
}

/// `In:out 42:1 · 87% cached`: the prompt tokens to each output token, and the share of the
/// prompt read from the cache.
fn mix(tally: &Tally) -> String {
    let prompt = tally.input + tally.cache_read + tally.cache_write;
    let ratio = if tally.output == 0 {
        "In:out n/a".to_string()
    } else {
        let r = prompt as f64 / tally.output as f64;
        if r >= 10. {
            format!("In:out {r:.0}:1")
        } else {
            format!("In:out {r:.1}:1")
        }
    };
    format!("{ratio} · {:.0}% cached", tally.cache_share() * 100.)
}

/// A row's small second line.
fn detail(text: String, t: &Theme) -> Div {
    div()
        .text_size(px(fs_sm()))
        .text_color(t.text_subtle)
        .truncate()
        .child(text)
}

/// Rounds the outer corners of a list's first and last row button to the list's box, which
/// clips to a rectangle, so the fill a picked or hovered row paints keeps the box's corners.
/// `(ix, rows)` is the row's place in a list of `rows` rows.
fn round_ends(row: Button, (ix, rows): (usize, usize)) -> Button {
    row.when(ix == 0, |b| b.rounded_t(px(radius_lg())))
        .when(ix + 1 == rows, |b| b.rounded_b(px(radius_lg())))
}

/// A breakdown row that narrows the page to `filter`, or back to every reply while it is the
/// filter set. `(ix, rows)` is its place in a list of `rows` rows.
fn filter_row(
    (ix, rows): (usize, usize),
    label: String,
    filter: CostFilter,
    on: Option<&CostFilter>,
    content: Vec<AnyElement>,
    t: &Theme,
    cx: &mut Context<SettingsDialog>,
) -> Button {
    let on = on == Some(&filter);
    patchwork_ui::button(ElementId::Integer(ix as u64))
        .ghost()
        .accessibility_label(label)
        .toggled(on)
        .h_auto()
        .px_3()
        .py_2()
        .rounded_none()
        .map(|b| round_ends(b, (ix, rows)))
        .when(on, |d| d.bg(t.bg_selected))
        .child(
            div()
                .w_full()
                .min_w_0()
                .flex()
                .flex_col()
                .items_stretch()
                .gap_1p5()
                .text_base()
                .children(content),
        )
        .on_click(cx.listener(move |d, _, _, cx| {
            d.toggle_cost_filter(Some(filter.clone()), cx);
        }))
}

/// A model's or project's row, which narrows the page to it. A model's shows what a reply costs
/// and how its tokens split. `pick` is the filter the row sets, then the one set now.
/// `(ix, rows)` is its place in a list of `rows` rows.
pub(super) fn pick_row(
    (ix, rows): (usize, usize),
    name: String,
    tally: &Tally,
    whole: &Tally,
    (filter, on): (CostFilter, Option<&CostFilter>),
    t: &Theme,
    cx: &mut Context<SettingsDialog>,
) -> AnyElement {
    let more = matches!(filter, CostFilter::Model(..))
        .then(|| format!("{} · {}", per_reply(tally), mix(tally)));
    let label = match &more {
        Some(more) => format!("{}. {more}", spoken(&name, tally)),
        None => spoken(&name, tally).to_string(),
    };
    let content = [
        line(name, tally, t).into_any_element(),
        share_bar(("cost-pick-share", ix), share(tally, whole), t.accent).into_any_element(),
    ]
    .into_iter()
    .chain(more.map(|m| detail(m, t).into_any_element()))
    .collect();
    filter_row((ix, rows), label, filter, on, content, t, cx).into_any_element()
}

/// A provider's row: its share of the range in its chart colour, what a reply costs, then its
/// today, this month and all time. It narrows the page to the provider. `(ix, rows)` is its
/// place in a list of `rows` rows.
pub(super) fn provider_row(
    (ix, rows): (usize, usize),
    p: &ProviderCost,
    whole: &Tally,
    on: Option<&CostFilter>,
    t: &Theme,
    cx: &mut Context<SettingsDialog>,
) -> AnyElement {
    let name = agent_label(p.agent).to_string();
    let periods = format!(
        "Today {} · This month {} · All time {}",
        measured(&p.today, true),
        measured(&p.month, true),
        measured(&p.all, true)
    );
    let each = per_reply(&p.in_range);
    let label = format!("{}. {each}. {periods}", spoken(&name, &p.in_range));
    let content = vec![
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(agent_logo(p.agent, None, 16.))
            .child(line(name, &p.in_range, t).flex_1().min_w_0())
            .into_any_element(),
        share_bar(
            ("cost-provider-share", ix),
            share(&p.in_range, whole),
            series(p.agent, t),
        )
        .into_any_element(),
        detail(each, t).into_any_element(),
        detail(periods, t).into_any_element(),
    ];
    filter_row(
        (ix, rows),
        label,
        CostFilter::Provider(p.agent),
        on,
        content,
        t,
        cx,
    )
    .into_any_element()
}

/// The range's cost split between the agents' own replies and their subagents and background
/// tasks.
pub(super) fn sources(all: &Tally, t: &Theme) -> AnyElement {
    let part = |tokens: u64, cost: f64, unpriced: u64| Tally {
        unpriced,
        input: tokens,
        input_cost: cost,
        replies: all.replies,
        ..Tally::default()
    };
    let main = part(
        all.tokens().saturating_sub(all.subagent_tokens),
        (all.cost() - all.subagent_cost).max(0.),
        all.unpriced.saturating_sub(all.unpriced_subagent),
    );
    let sub = part(
        all.subagent_tokens,
        all.subagent_cost,
        all.unpriced_subagent,
    );
    list_box(
        vec![
            row(0, "Main agents".into(), &main, all, t),
            row(1, "Subagents and background tasks".into(), &sub, all, t),
        ],
        t,
    )
    .id("costs-sources")
    .role(Role::List)
    .aria_label("Cost by source")
    .into_any_element()
}

/// The four kinds of token, each with its count and cost.
pub(super) fn kinds(all: &Tally, t: &Theme) -> AnyElement {
    let kind = |ix: usize, name: &str, tokens: u64, cost: f64, unpriced: u64| {
        let tally = Tally {
            unpriced,
            input: tokens,
            input_cost: cost,
            replies: all.replies,
            ..Tally::default()
        };
        row(ix, name.to_string(), &tally, all, t)
    };
    list_box(
        vec![
            kind(0, "Input", all.input, all.input_cost, all.unpriced_input),
            kind(
                1,
                "Cache reads",
                all.cache_read,
                all.cache_read_cost,
                all.unpriced_read,
            ),
            kind(
                2,
                "Cache writes",
                all.cache_write,
                all.cache_write_cost,
                all.unpriced_write,
            ),
            kind(
                3,
                "Output",
                all.output,
                all.output_cost,
                all.unpriced_output,
            ),
        ],
        t,
    )
    .id("costs-kinds")
    .role(Role::List)
    .aria_label("Tokens by kind")
    .into_any_element()
}

/// A chat's row, which opens the chat while it is still there. `(ix, rows)` is its place in
/// a list of `rows` rows.
pub(super) fn chat_row(
    (ix, rows): (usize, usize),
    chat: &ChatCost,
    whole: &Tally,
    t: &Theme,
    cx: &mut Context<SettingsDialog>,
) -> AnyElement {
    let name = match &chat.project {
        Some(project) => format!("{} · {project}", chat.title),
        None => chat.title.clone(),
    };
    let name = if chat.open {
        name
    } else {
        format!("{name} (deleted)")
    };
    let subagents = (chat.tally.subagent_tokens > 0).then(|| {
        format!(
            "Subagents {} · {} tokens",
            measured(
                &Tally {
                    input: chat.tally.subagent_tokens,
                    input_cost: chat.tally.subagent_cost,
                    unpriced: chat.tally.unpriced_subagent,
                    ..Tally::default()
                },
                true
            ),
            format_tokens(chat.tally.subagent_tokens)
        )
    });
    let spoken_as = |name: &str| match &subagents {
        Some(s) => SharedString::from(format!("{}. {s}", spoken(name, &chat.tally))),
        None => spoken(name, &chat.tally),
    };
    let body = || {
        div()
            .flex()
            .flex_col()
            .gap_1p5()
            .child(line(name.clone(), &chat.tally, t))
            .child(share_bar(
                SharedString::from(format!("cost-chat-share-{name}")),
                share(&chat.tally, whole),
                t.accent,
            ))
            .children(subagents.clone().map(|s| detail(s, t)))
    };
    if !chat.open {
        return body()
            .id(ElementId::Integer(ix as u64))
            .role(Role::ListItem)
            .aria_label(spoken_as(&name))
            .px_3()
            .py_2()
            .into_any_element();
    }
    let id = chat.chat_id.clone();
    patchwork_ui::button(ElementId::Integer(ix as u64))
        .ghost()
        .accessibility_label(spoken_as(&format!("Open {name}")))
        .h_auto()
        .px_3()
        .py_2()
        .rounded_none()
        .map(|b| round_ends(b, (ix, rows)))
        .child(body().w_full().min_w_0().items_stretch().text_base())
        .on_click(cx.listener(move |_, _, _, cx| cx.emit(SettingsEvent::OpenChat(id.clone()))))
        .into_any_element()
}
