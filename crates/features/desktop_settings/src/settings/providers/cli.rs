//! A CLI's Details: its version and path, its flags or settings, its
//! models, and its own read-only diagnostics. It takes the pane while it is open.

// Rust guideline compliant 2026-11-29

use gpui::component::scroll::ScrollableElement as _;
use gpui::component::Disableable as _;
use gpui::component::Selectable as _;
use gpui::component::Sizable as _;
use gpui::component::table::{Table, TableBody, TableCell, TableRow};
use patchwork_client::local::core::provider::{AgentKind, ProviderKind};
use patchwork_client::local::core::provider::cli_info::{
    CliPage, InfoCommand, CliFeature as Feature, CliRows as Rows, CliReading as Info,
};
use gpui::{
    prelude::*, px, AnyElement, FontWeight, Length, Role, SharedString, TestSupportExt as _,
    Window, div,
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
        });
        self.scroll.set_offset(gpui::point(px(0.), px(0.)));
        self.read_details(cx);
    }

    pub(in crate::settings) fn close_details(&mut self, cx: &mut Context<Self>) {
        self.providers.details = None;
        self.drop_fields(SEARCH_FIELD);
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
    let query = d
        .providers
        .details
        .as_ref()
        .map(|x| x.query.clone())
        .unwrap_or_default();
    let search = spec.rows.map(|rows| {
        let what = if rows == Rows::Flags {
            "flags"
        } else {
            "settings"
        };
        d.field(
            SEARCH_FIELD,
            format!("Search {what}"),
            &query,
            &format!("Search {what}"),
            FieldKind {
                live: true,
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
        .w(px(208.))
        .flex_none()
        .gap_1p5()
    });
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
        patchwork_design_theme::button(id)
            .small()
            .disabled(busy)
            .label("Read again")
            .when(!busy, |b| {
                b.on_click(cx.listener(|d, _, _, cx| d.read_details(cx)))
            })
    };

    let Some(info) = &details.info else {
        return div()
            .flex()
            .flex_col()
            .child(header)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_color(t.text_muted)
                    .when(details.error.is_none(), |r| {
                        r.child(Spinner::new().with_size(px(14.)).color(t.text_muted))
                    })
                    .child(details.error.clone().unwrap_or_else(|| "Reading…".into()))
                    .when(details.error.is_some(), |r| {
                        r.child(read_again("details-retry"))
                    }),
            )
            .into_any_element();
    };

    let q = details.query.trim().to_lowercase();
    let all = &info.features;
    let features: Vec<&Feature> = all
        .iter()
        .filter(|f| {
            (!details.filtered || f.kept)
                && (q.is_empty()
                    || format!("{} {}", f.name, f.detail)
                        .to_lowercase()
                        .contains(&q))
        })
        .collect();
    let enabled = all.iter().filter(|f| f.enabled == Some(true)).count();
    let filtered = details.filtered;

    let summary = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_1p5()
        .pb_3()
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .child(info.version.clone()),
        )
        .child(
            div()
                .text_size(px(fs_sm()))
                .text_color(t.text_subtle)
                .child(tildify(&info.path)),
        )
        .children(spec.rows.map(|rows| {
            div()
                .ml_auto()
                .text_size(px(fs_sm()))
                .text_color(t.text_muted)
                .child(match rows {
                    Rows::Flags => format!("{enabled} of {} flags on", all.len()),
                    Rows::Settings => format!("{} settings", all.len()),
                })
        }));

    let muted = t.text_muted;
    let commands: Vec<_> = spec
        .commands
        .iter()
        .map(|&(label, title, command)| {
            let title = format!("{} {title}", spec.name);
            patchwork_design_theme::button(SharedString::from(format!("cmd-{label}")))
                .small()
                .disabled(busy)
                .accessibility_label(label)
                .when(command == InfoCommand::Doctor, |b| {
                    b.child(icon(IconName::Stethoscope, 13.))
                })
                .child(label)
                .when(!busy, |b| {
                    b.on_click(cx.listener(move |d, _, _, cx| {
                        d.run_details_command(title.clone(), command, cx);
                    }))
                })
        })
        .collect();
    let tools = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_1p5()
        .pb_3()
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
                            .text_color(muted)
                    }
                })
                .child(div().text_size(px(fs_sm())).child(label))
                .on_click(cx.listener(|d, _, _, cx| {
                    if let Some(x) = &mut d.providers.details {
                        x.filtered = !x.filtered;
                    }
                    cx.notify();
                }))
        }))
        .children(search.map(|s| {
            div()
                .flex()
                .items_center()
                .relative()
                .child(s.pl(px(26.)))
                .child(
                    div()
                        .absolute()
                        .left(px(8.))
                        .text_color(muted)
                        .child(icon(IconName::MagnifyingGlass, 13.)),
                )
        }))
        .child(
            div()
                .ml_auto()
                .flex()
                .gap_1p5()
                .children(commands)
                .child(read_again("details-read")),
        );

    let output = details.output.clone().map(|(title, text)| {
        div()
            .mb_3()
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
                        patchwork_design_theme::button("output-close")
                            .small()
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
                    .text_size(px(patchwork_design_theme::fs_sm()))
                    .line_height(gpui::relative(1.5))
                    .child(text),
            )
    });

    let rows: Vec<_> = features
        .iter()
        .map(|f| feature_row(&f.name, &f.detail, f.enabled, &t))
        .collect();
    let table = spec.rows.map(|kind| {
        let what = if kind == Rows::Flags {
            "Flags"
        } else {
            "Settings"
        };
        // The kit's table does not scroll, so the box around it does.
        div()
            .id("cli-features")
            .max_h(px(300.))
            .overflow_y_scrollbar()
            .rounded(px(radius()))
            .border_1()
            .border_color(t.border)
            .text_size(px(fs_sm()))
            .map(|b| {
                if features.is_empty() {
                    b.child(empty(
                        if all.is_empty() {
                            // The providers' own notes end in a period; an empty state's title does not.
                            spec.empty.trim_end_matches('.')
                        } else {
                            "Nothing matches"
                        },
                        &t,
                    ))
                } else {
                    b.child(
                        Table::new()
                            .accessibility_label(what)
                            .small()
                            .child(TableBody::new().children(rows)),
                    )
                }
            })
    });

    let models = (!info.models.is_empty()).then(|| {
        div()
            .id("cli-models")
            .role(Role::List)
            .aria_label("Models")
            .mt_3()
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
    });

    div()
        .flex()
        .flex_col()
        .child(header)
        .child(summary)
        .child(tools)
        .children(output)
        .children(table)
        .children(models)
        .children(details.error.clone().map(|e| alert("details-error", e)))
        .into_any_element()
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
                .text_size(px(patchwork_design_theme::fs_sm()))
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
    use gpui::component::table::{Table, TableBody};
    use gpui::test::TestWindowExt as _;
    use gpui::{TestAppContext, TestSupportExt as _, Window, div, prelude::*, px};
    use patchwork_design_theme::Theme;

    use super::{DETAIL, STATE, feature_row};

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

    #[gpui::test]
    fn a_detail_keeps_to_its_column_before_the_state(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui::init(cx);
            cx.set_global(gpui::component::Theme::default());
        });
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
}
