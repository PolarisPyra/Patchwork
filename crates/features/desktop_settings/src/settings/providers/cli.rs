//! A CLI's Details: its version and path and its own read-only diagnostics above, then its flags
//! or settings, its models and the environment variables it starts with, one tab at a time. It
//! takes the pane while it is open.

// Rust guideline compliant 2026-11-29

use std::ops::Range;

use gpui::component::scroll::ScrollableElement as _;
use gpui::component::tooltip::Tooltip;
use gpui::component::tab::{self, TabBar};
use gpui::component::Disableable as _;
use gpui::component::Selectable as _;
use gpui::component::Sizable as _;
use gpui::component::table::{TableBody, TableCell, TableRow};
use patchwork_client::local::core::provider::{AgentKind, ProviderKind};
use patchwork_client::local::core::provider::cli_info::{
    CliPage, InfoCommand, CliFeature as Feature, CliRows as Rows, CliReading as Info,
};
use gpui::{
    prelude::*, px, AnyElement, FontWeight, Length, Role, SharedString, TestSupportExt as _,
    UniformListScrollHandle, Window, div, uniform_list,
};
use patchwork_design_icons::IconName;
use patchwork_design_theme::{Theme, font_mono, fs_sm, fs_xs, radius, radius_sm, theme};

use patchwork_design_icons::icon;

use crate::settings::SettingsDialog;
use patchwork_views_logos::{agent_label, agent_logo};
use patchwork_design_icons::Spinner;
use crate::settings::controls::{FieldKind, alert, detail_header, empty, tildify};

/// The field the rows are searched with.
const SEARCH_FIELD: &str = "cli-search";
/// The widest a row's detail is drawn.
const DETAIL: f32 = 260.;
/// The width of the column that says whether a row is on.
const STATE: f32 = 32.;
/// The height of a flag's or setting's row. Every row is one line, so the list draws only the
/// rows in view.
const ROW_H: f32 = 28.;
/// The tallest the list of flags or settings is drawn before it scrolls.
const LIST_MAX: f32 = 448.;

/// What `kind`'s Details page offers, when Patchwork can read its CLI.
fn cli(kind: AgentKind) -> Option<CliPage> {
    kind.provider().cli_page()
}

/// Whether Patchwork can read `kind`'s details, so its row offers them.
pub fn has_details(kind: AgentKind) -> bool {
    cli(kind).is_some()
}

/// Reads `kind`'s CLI.
fn read(kind: AgentKind) -> Result<Info, patchwork_client::local::core::Error> {
    kind.provider().read_cli()
}

/// Runs one of `kind`'s read-only diagnostics commands.
fn run_command(
    kind: AgentKind,
    command: InfoCommand,
) -> Result<String, patchwork_client::local::core::Error> {
    kind.provider().run_cli_command(command)
}

/// A part of the Details page, shown one at a time under its tabs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Section {
    /// The CLI's flags or settings.
    #[default]
    Rows,
    /// The models it offers.
    Models,
    /// The variables it starts with.
    Env,
}

/// The sections `spec` offers, with their tabs' labels. Models show once some were read.
fn sections(spec: &CliPage, models: bool) -> Vec<(Section, &'static str)> {
    let mut out = Vec::new();
    if let Some(rows) = spec.rows {
        let label = if rows == Rows::Flags {
            "Flags"
        } else {
            "Settings"
        };
        out.push((Section::Rows, label));
    }
    if models {
        out.push((Section::Models, "Models"));
    }
    if spec.env.is_some() {
        out.push((Section::Env, "Environment"));
    }
    out
}

/// The section shown: `wanted` when it is offered, or else the first one offered.
fn shown(offered: &[(Section, &'static str)], wanted: Section) -> Option<Section> {
    offered
        .iter()
        .find(|(s, _)| *s == wanted)
        .or_else(|| offered.first())
        .map(|(s, _)| *s)
}

/// The indexes of the `features` the search `query` and the filter leave, in order.
fn kept_rows(features: &[Feature], query: &str, only_kept: bool) -> Vec<usize> {
    let q = query.trim().to_lowercase();
    features
        .iter()
        .enumerate()
        .filter(|(_, f)| {
            (!only_kept || f.kept)
                && (q.is_empty()
                    || f.name.to_lowercase().contains(&q)
                    || f.detail.to_lowercase().contains(&q))
        })
        .map(|(i, _)| i)
        .collect()
}

/// The open Details page.
pub struct Details {
    kind: AgentKind,
    info: Option<Info>,
    error: Option<String>,
    query: String,
    filtered: bool,
    /// The last command's title and output.
    output: Option<(String, String)>,
    busy: bool,
    /// The section whose tab is open.
    section: Section,
    /// Where the list of flags or settings is scrolled.
    rows_scroll: UniformListScrollHandle,
    /// What Restart CLI or Check last said.
    pub(super) env_note: Option<super::env::Note>,
    /// The variables Check found a process has other values for.
    pub(super) env_differing: Vec<String>,
}

impl SettingsDialog {
    /// The CLI whose details are open, if any.
    pub(in crate::settings) fn details_kind(&self) -> Option<AgentKind> {
        self.providers.details.as_ref().map(|d| d.kind)
    }

    pub(in crate::settings) fn open_details(&mut self, kind: AgentKind, cx: &mut Context<Self>) {
        self.providers.details = Some(Details {
            kind,
            info: None,
            error: None,
            query: String::new(),
            filtered: false,
            output: None,
            busy: false,
            section: Section::default(),
            rows_scroll: UniformListScrollHandle::new(),
            env_note: None,
            env_differing: Vec::new(),
        });
        self.scroll.set_offset(gpui::point(px(0.), px(0.)));
        self.read_details(cx);
    }

    pub(in crate::settings) fn close_details(&mut self, cx: &mut Context<Self>) {
        self.providers.details = None;
        self.drop_fields(SEARCH_FIELD);
        self.drop_fields(super::env::FIELDS);
        cx.notify();
    }

    fn read_details(&mut self, cx: &mut Context<Self>) {
        let Some(details) = &mut self.providers.details else {
            return;
        };
        details.busy = true;
        details.error = None;
        let kind = details.kind;
        self.run(
            move || read(kind),
            move |d, info, _| {
                if let Some(details) = d.providers.details.as_mut().filter(|x| x.kind == kind) {
                    details.busy = false;
                    match info {
                        Ok(info) => details.info = Some(info),
                        Err(e) => details.error = Some(e.to_string()),
                    }
                }
            },
            cx,
        );
        cx.notify();
    }

    fn run_details_command(&mut self, title: String, command: InfoCommand, cx: &mut Context<Self>) {
        let Some(details) = &mut self.providers.details else {
            return;
        };
        details.busy = true;
        details.error = None;
        details.output = None;
        let kind = details.kind;
        self.run(
            move || run_command(kind, command),
            move |d, out, _| {
                if let Some(details) = d.providers.details.as_mut().filter(|x| x.kind == kind) {
                    details.busy = false;
                    match out {
                        Ok(text) if text.trim().is_empty() => {
                            details.output = Some((title, "Nothing to report.".into()));
                        }
                        Ok(text) => details.output = Some((title, text)),
                        Err(e) => details.error = Some(e.to_string()),
                    }
                }
            },
            cx,
        );
        cx.notify();
    }

    /// Opens the tab of `section`.
    fn open_details_tab(&mut self, section: Section, cx: &mut Context<Self>) {
        if let Some(x) = &mut self.providers.details {
            x.section = section;
        }
        cx.notify();
    }
}

pub fn render(
    d: &mut SettingsDialog,
    window: &mut Window,
    cx: &mut Context<SettingsDialog>,
) -> AnyElement {
    let t = *theme(cx);
    let Some(kind) = d.providers.details.as_ref().map(|x| x.kind) else {
        return div().into_any_element();
    };
    let Some(spec) = cli(kind) else {
        return div().into_any_element();
    };
    let Some(details) = &d.providers.details else {
        return div().into_any_element();
    };
    let models = details.info.as_ref().is_some_and(|i| !i.models.is_empty());
    let offered = sections(&spec, models);
    let section = shown(&offered, details.section);

    // Only the open section is drawn.
    let content = match section {
        Some(Section::Rows) => rows_section(d, &spec, window, cx),
        Some(Section::Models) => models_section(d, &t),
        Some(Section::Env) => spec
            .env
            .map(|vars| super::env::section(d, kind, vars, window, cx)),
        None => None,
    };
    let Some(details) = &d.providers.details else {
        return div().into_any_element();
    };
    let busy = details.busy;
    let back = |d: &mut SettingsDialog, cx: &mut Context<SettingsDialog>| d.close_details(cx);
    let logo = agent_logo(kind, None, 24.);
    let header = detail_header("details", logo, agent_label(kind), back, cx)
        .pt_3()
        .pb_4();
    let read_again = |id: &'static str| {
        patchwork_design_theme::action_button(id)
            .disabled(busy)
            .label("Read again")
            .when(!busy, |b| {
                b.on_click(cx.listener(|d, _, _, cx| d.read_details(cx)))
            })
    };

    // The version and path once read; until then, that it is reading or why it could not.
    let summary = if let Some(info) = &details.info {
        let all = &info.features;
        let enabled = all.iter().filter(|f| f.enabled == Some(true)).count();
        let path = tildify(&info.path);
        div()
            .flex()
            .flex_col()
            .min_w_0()
            .gap_0p5()
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap_2()
                    .child(
                        div()
                            .flex_none()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(format!("Version {}", info.version)),
                    )
                    .children(spec.rows.map(|rows| {
                        div()
                            .flex_none()
                            .text_size(px(fs_sm()))
                            .text_color(t.text_muted)
                            .child(match rows {
                                Rows::Flags => format!("{enabled} of {} flags on", all.len()),
                                Rows::Settings => format!("{} settings", all.len()),
                            })
                    })),
            )
            .child(
                div()
                    .id("details-path")
                    .min_w_0()
                    .truncate()
                    .font_family(font_mono())
                    .text_size(px(fs_sm()))
                    .text_color(t.text_subtle)
                    .tooltip({
                        let path = path.clone();
                        move |window, cx| Tooltip::new(path.clone()).build(window, cx)
                    })
                    .child(path),
            )
    } else {
        div()
            .flex()
            .min_w_0()
            .items_center()
            .gap_2()
            .text_color(t.text_muted)
            .when(details.error.is_none(), |r| {
                r.child(Spinner::new().with_size(px(14.)).color(t.text_muted))
            })
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .child(details.error.clone().unwrap_or_else(|| "Reading…".into())),
            )
    };

    let commands: Vec<_> = spec
        .commands
        .iter()
        .map(|&(label, title, command)| {
            let title = format!("{} {title}", spec.name);
            patchwork_design_theme::action_button(SharedString::from(format!("cmd-{label}")))
                .disabled(busy)
                .accessibility_label(label)
                .when(command == InfoCommand::Doctor, |b| {
                    b.child(icon(IconName::Stethoscope, 16.))
                })
                .child(label)
                .when(!busy, |b| {
                    b.on_click(cx.listener(move |d, _, _, cx| {
                        d.run_details_command(title.clone(), command, cx);
                    }))
                })
        })
        .collect();
    // What the CLI is on its own lines, then a toolbar of what can be asked of it.
    let top = div().flex().flex_col().gap_3().pb_4().child(summary).child(
        div()
            .flex()
            .flex_wrap()
            .gap_1p5()
            .children(commands)
            .child(read_again("details-read")),
    );

    let output = details.output.clone().map(|(title, text)| {
        div()
            .mb_4()
            .overflow_hidden()
            .rounded(px(radius()))
            .border_1()
            .border_color(t.border)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .border_b_1()
                    .border_color(t.border)
                    .py_1()
                    .pr_1()
                    .pl_3()
                    .text_size(px(fs_xs()))
                    .text_color(t.text_subtle)
                    .child(title)
                    .child(
                        patchwork_design_theme::action_button("output-close")
                            .label("Close")
                            .on_click(cx.listener(|d, _, _, cx| {
                                if let Some(x) = &mut d.providers.details {
                                    x.output = None;
                                }
                                cx.notify();
                            })),
                    ),
            )
            .child(
                div()
                    .id("command-output")
                    .max_h(px(220.))
                    .overflow_y_scrollbar()
                    .px_3()
                    .py_2()
                    .font_family(font_mono())
                    .text_size(px(fs_sm()))
                    .line_height(gpui::relative(1.5))
                    .child(text),
            )
    });
    // A failed command says so here; a failed reading says so in the summary.
    let error = details
        .info
        .as_ref()
        .and(details.error.clone())
        .map(|e| alert("details-error", e).mb_4());

    let selected = section
        .and_then(|s| offered.iter().position(|(o, _)| *o == s))
        .unwrap_or(0);
    let picks: Vec<Section> = offered.iter().map(|(s, _)| *s).collect();
    let tabs = (offered.len() > 1).then(|| {
        TabBar::new("cli-tabs")
            .segmented()
            .with_size(gpui::component::Size::Medium)
            .mb_3()
            .selected_index(selected)
            .children(
                offered
                    .iter()
                    .map(|(_, label)| tab::Tab::new().label(*label).cursor_pointer()),
            )
            .on_click(cx.listener(move |d, ix: &usize, _, cx| {
                if let Some(&section) = picks.get(*ix) {
                    d.open_details_tab(section, cx);
                }
            }))
    });

    div()
        .flex()
        .flex_col()
        .child(header)
        .child(top)
        .children(output)
        .children(error)
        .children(tabs)
        .children(content)
        .into_any_element()
}

/// The flags or settings: the filter and search, then the rows that are left. The list draws
/// only the rows in view, so a CLI with hundreds of flags scrolls as lightly as one with a few.
fn rows_section(
    d: &mut SettingsDialog,
    spec: &CliPage,
    window: &mut Window,
    cx: &mut Context<SettingsDialog>,
) -> Option<AnyElement> {
    let t = *theme(cx);
    let rows = spec.rows?;
    let what = if rows == Rows::Flags {
        "flags"
    } else {
        "settings"
    };
    let query = d.providers.details.as_ref()?.query.clone();
    let search = d
        .field(
            SEARCH_FIELD,
            format!("Search {what}"),
            &query,
            &format!("Search {what}"),
            FieldKind {
                live: true,
                search: true,
                ..Default::default()
            },
            |d, text, cx| {
                if let Some(x) = &mut d.providers.details {
                    x.query = text;
                }
                cx.notify();
            },
            window,
            cx,
        )
        .w(px(240.))
        .flex_none()
        .gap_1p5();
    let details = d.providers.details.as_ref()?;
    let filtered = details.filtered;
    let tools = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_1p5()
        .pb_3()
        .child(search)
        .children(spec.filter.map(|label| {
            patchwork_design_theme::button("details-filter")
                .accessibility_label(label)
                .toggled(filtered)
                .selected(filtered)
                .h_7()
                .px_2p5()
                .rounded(px(radius_sm()))
                .map(|b| {
                    if filtered {
                        b.border_color(t.accent)
                            .bg(t.bg_accent_soft)
                            .text_color(t.accent_text)
                    } else {
                        b.border_color(t.border_strong)
                            .bg(gpui::transparent_black())
                            .text_color(t.text_muted)
                    }
                })
                .child(div().text_size(px(fs_sm())).child(label))
                .on_click(cx.listener(|d, _, _, cx| {
                    if let Some(x) = &mut d.providers.details {
                        x.filtered = !x.filtered;
                    }
                    cx.notify();
                }))
        }));

    // Until the CLI is read, the summary above says how that is going.
    let info = details.info.as_ref()?;
    let all = &info.features;
    let kept = kept_rows(all, &query, filtered);
    let box_ = div()
        .rounded(px(radius()))
        .border_1()
        .border_color(t.border)
        .overflow_hidden()
        .text_size(px(fs_sm()));
    if kept.is_empty() {
        let title = if all.is_empty() {
            // The providers' own notes end in a period; an empty state's title does not.
            spec.empty.trim_end_matches('.')
        } else {
            "Nothing matches"
        };
        return Some(
            div()
                .flex()
                .flex_col()
                .child(tools)
                .child(box_.child(empty(title, &t)))
                .into_any_element(),
        );
    }
    let count = kept.len();
    let scroll = details.rows_scroll.clone();
    // Its height set by the rows, up to the most it shows before it scrolls.
    let height = (count as f32 * ROW_H).min(LIST_MAX);
    let list = uniform_list(
        "cli-features-list",
        count,
        cx.processor(move |d: &mut SettingsDialog, range: Range<usize>, _, cx| {
            let t = *theme(cx);
            let Some(features) = d
                .providers
                .details
                .as_ref()
                .and_then(|x| x.info.as_ref())
                .map(|i| &i.features)
            else {
                return Vec::new();
            };
            range
                .filter_map(|i| {
                    let f = features.get(*kept.get(i)?)?;
                    let row = feature_row(&f.name, &f.detail, f.enabled, &t)
                        .h(px(ROW_H))
                        .when(i > 0, gpui::Styled::border_t_1);
                    Some(TableBody::new().small().child(row))
                })
                .collect()
        }),
    )
    .track_scroll(&scroll)
    .size_full();
    Some(
        div()
            .flex()
            .flex_col()
            .child(tools)
            .child(
                box_.id("cli-features")
                    .role(Role::Table)
                    .aria_label(if rows == Rows::Flags {
                        "Flags"
                    } else {
                        "Settings"
                    })
                    .relative()
                    .h(px(height))
                    .child(list)
                    .vertical_scrollbar(&scroll),
            )
            .into_any_element(),
    )
}

/// The models the CLI offers, each with its context window, efforts and tag.
fn models_section(d: &SettingsDialog, t: &Theme) -> Option<AnyElement> {
    let info = d.providers.details.as_ref()?.info.as_ref()?;
    Some(
        div()
            .id("cli-models")
            .role(Role::List)
            .aria_label("Models")
            .overflow_hidden()
            .rounded(px(radius()))
            .border_1()
            .border_color(t.border)
            .children(info.models.iter().enumerate().map(|(i, m)| {
                div()
                    .id(SharedString::from(format!("cli-model-{}", m.id)))
                    .role(Role::ListItem)
                    .flex()
                    .min_w_0()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .py_1p5()
                    .when(i > 0, |r| r.border_t_1().border_color(t.border))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(m.name.clone()),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(fs_xs()))
                            .text_color(t.text_subtle)
                            .child(
                                m.context_window
                                    .map(|w| format!("{}k", (w as f64 / 1000.).round()))
                                    .unwrap_or_default(),
                            ),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(fs_xs()))
                            .text_color(t.text_muted)
                            .child(m.efforts.join(" · ")),
                    )
                    .children(m.tag.clone().map(|tag| {
                        div()
                            .flex_none()
                            .rounded(px(radius_sm()))
                            .bg(t.bg_selected_muted)
                            .px_1p5()
                            .text_size(px(fs_xs()))
                            .text_color(t.text_muted)
                            .child(tag)
                    }))
            }))
            .into_any_element(),
    )
}

/// One flag or setting as a row of the kit's table: its name, its detail and whether it is on.
///
/// The kit's cells split a row evenly and pad themselves; these keep the name wide, the detail
/// to its text and the state narrow, so the row sets the padding.
fn feature_row(name: &str, detail: &str, enabled: Option<bool>, t: &Theme) -> TableRow {
    TableRow::new()
        .id(SharedString::from(format!("feature-{name}")))
        .items_center()
        .gap_2()
        .px_2()
        .py_1()
        .child(
            TableCell::new()
                .flex_1()
                .min_w_0()
                .p_0()
                .font_family(font_mono())
                .text_size(px(fs_sm()))
                .child(div().flex_1().min_w_0().truncate().child(name.to_string())),
        )
        .child(
            TableCell::new()
                .flex_none()
                .flex_basis(Length::Auto)
                .min_w_0()
                .max_w(px(DETAIL))
                .p_0()
                .font_family(font_mono())
                .text_size(px(fs_xs()))
                .text_color(t.text_muted)
                .child(
                    div()
                        .id(SharedString::from(format!("feature-detail-{name}")))
                        .test_support()
                        .min_w_0()
                        .truncate()
                        .child(detail.to_string()),
                ),
        )
        .child(
            TableCell::new()
                .text_right()
                .flex_none()
                .w(px(STATE))
                .min_w_0()
                .p_0()
                .text_size(px(fs_sm()))
                .map(|c| match enabled {
                    Some(true) => c.text_color(t.accent_text).child("on"),
                    Some(false) => c.text_color(t.text_subtle).child("off"),
                    None => c,
                }),
        )
}

#[cfg(test)]
mod tests {
    use std::ops::Range;

    use gpui::component::Sizable as _;
    use gpui::component::table::{Table, TableBody};
    use gpui::test::TestWindowExt as _;
    use gpui::{TestAppContext, TestSupportExt as _, Window, div, prelude::*, px, uniform_list};
    use patchwork_client::local::core::provider::cli_info::{
        CliFeature as Feature, CliPage, CliRows as Rows,
    };
    use patchwork_design_theme::Theme;

    use super::{DETAIL, LIST_MAX, ROW_H, STATE, Section, feature_row, kept_rows, sections, shown};

    fn feature(name: &str, detail: &str, kept: bool) -> Feature {
        Feature {
            name: name.into(),
            detail: detail.into(),
            enabled: None,
            kept,
            source: None,
        }
    }

    fn page(rows: Option<Rows>, env: bool) -> CliPage {
        CliPage {
            name: "cli",
            commands: &[],
            rows,
            filter: None,
            empty: "Nothing.",
            env: env.then_some(&[]),
        }
    }

    #[test]
    fn the_tabs_are_the_sections_the_cli_offers() {
        let labels = |p: &CliPage, models| -> Vec<&str> {
            sections(p, models).into_iter().map(|(_, l)| l).collect()
        };
        assert_eq!(
            labels(&page(Some(Rows::Flags), true), true),
            ["Flags", "Models", "Environment"]
        );
        assert_eq!(
            labels(&page(Some(Rows::Settings), true), false),
            ["Settings", "Environment"],
            "models show once some were read"
        );
        assert_eq!(labels(&page(None, false), false), Vec::<&str>::new());
    }

    #[test]
    fn a_tab_no_longer_offered_falls_back_to_the_first() {
        let offered = sections(&page(Some(Rows::Flags), true), false);
        assert_eq!(shown(&offered, Section::Env), Some(Section::Env));
        assert_eq!(shown(&offered, Section::Models), Some(Section::Rows));
        assert_eq!(shown(&[], Section::Rows), None);
    }

    #[test]
    fn the_search_matches_a_name_or_detail_and_the_filter_keeps_its_rows() {
        let all = [
            feature("tengu_alpha", "true", true),
            feature("beta", "\"ALL_SHELL\"", false),
            feature("gamma", "false", true),
        ];
        assert_eq!(kept_rows(&all, "", false), [0, 1, 2]);
        assert_eq!(kept_rows(&all, " Tengu ", false), [0]);
        assert_eq!(kept_rows(&all, "all_shell", false), [1]);
        assert_eq!(kept_rows(&all, "", true), [0, 2]);
        assert!(kept_rows(&all, "beta", true).is_empty());
    }

    /// Two flags in the kit's table, one with a detail longer than its column.
    struct Flags;

    impl Render for Flags {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let t = Theme::dark();
            let long = "a detail far too long for its column ".repeat(8);
            div()
                .id("flags")
                .test_support()
                .w(px(480.))
                .child(Table::new().child(TableBody::new().children([
                    feature_row("short", "stable", Some(true), &t),
                    feature_row("long", &long, None, &t),
                ])))
        }
    }

    fn init(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui::init(cx);
            cx.set_global(gpui::component::Theme::default());
        });
    }

    #[gpui::test]
    fn a_detail_keeps_to_its_column_before_the_state(cx: &mut TestAppContext) {
        init(cx);
        let (_, cx) = cx.add_window_view(|_, _| Flags);
        cx.update(|window, cx| {
            window.render_frame(cx);
            let table = window.find("flags").bounds();
            let short = window.find("feature-detail-short").bounds();
            let long = window.find("feature-detail-long").bounds();
            assert!(
                short.size.width < px(DETAIL),
                "a short detail is as wide as its text"
            );
            assert_eq!(
                long.size.width,
                px(DETAIL),
                "a long detail is cut at the column"
            );
            // Both end where the state's column starts: the row's padding and gap are 8px each.
            let state = table.right() - px(8. + STATE + 8.);
            assert_eq!(short.right(), state);
            assert_eq!(long.right(), state);
            assert!(long.top() > short.top(), "the rows are one under the other");
        });
    }

    /// Many flags in a list as tall as the page draws it, each row as the page draws it.
    struct ManyFlags;

    impl Render for ManyFlags {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let list = uniform_list(
                "many",
                500,
                cx.processor(|_, range: Range<usize>, _, _| {
                    let t = Theme::dark();
                    range
                        .map(|i| {
                            let row = feature_row(&format!("flag{i}"), "true", Some(true), &t)
                                .h(px(ROW_H))
                                .when(i > 0, gpui::Styled::border_t_1);
                            TableBody::new().small().child(row)
                        })
                        .collect()
                }),
            )
            .size_full();
            div().w(px(480.)).h(px(LIST_MAX)).child(list)
        }
    }

    #[gpui::test]
    fn the_list_draws_only_the_rows_in_view_at_their_set_height(cx: &mut TestAppContext) {
        init(cx);
        let (_, cx) = cx.add_window_view(|_, _| ManyFlags);
        cx.update(|window, cx| {
            window.render_frame(cx);
            // Rows after the first carry a border, which moves their text by half a pixel.
            let first = window.find("feature-detail-flag1").bounds();
            let second = window.find("feature-detail-flag2").bounds();
            assert_eq!(
                second.top() - first.top(),
                px(ROW_H),
                "each row is as tall as the list takes it to be"
            );
            assert!(window.try_find("feature-detail-flag10").is_some());
            assert!(
                window.try_find("feature-detail-flag400").is_none(),
                "a row out of view is not drawn"
            );
        });
    }
}
