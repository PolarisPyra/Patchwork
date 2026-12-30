//! The card a Patchwork agent tool leaves in a reply: a file, a picture, findings, a schedule.
//!
//! The tool's output is a [`ToolCard`] as JSON. The card shows its title, its text, its picture,
//! its rows and its buttons; a row or a button opens a file or a page, starts a chat, fills the
//! composer, or runs another tool for this chat. Output that is not a card reads as one line.

// Rust guideline compliant 2026-10-09

use std::path::{Path, PathBuf};
use std::sync::Arc;

use quilt::Sizable as _;
use gpui::{Div, FontWeight, ObjectFit, SharedString, Window, div, img, prelude::*, px};
use patchwork_client::AppState;
use patchwork_client::local::core::chats::{Message, StepStatus, ToolCall};
use patchwork_domain::chats::{CardAction, CardKind, CardRow, ToolCard};
use patchwork_ui::chat::turn_contents::{is_running, tool_label};
use patchwork_ui::icons::{IconName, Spinner, icon};
use patchwork_ui::{
    Theme, Toast, font_mono, fs_md, fs_sm, fs_xs, push_toast, radius, radius_lg, radius_sm,
};

use crate::window::Workspace;

/// Most rows a card lists before it counts the rest.
const ROWS_SHOWN: usize = 12;

/// The icon beside a card's title.
fn kind_icon(kind: CardKind) -> IconName {
    match kind {
        CardKind::File => IconName::File,
        CardKind::Message => IconName::ChatText,
        CardKind::Notification => IconName::Bell,
        CardKind::Artifact => IconName::FileText,
        CardKind::Image => IconName::Image,
        CardKind::Findings => IconName::ListChecks,
        CardKind::Preview => IconName::Globe,
        CardKind::Schedule => IconName::Clock,
        CardKind::Chapter | CardKind::Draft => IconName::NotePencil,
        CardKind::Task => IconName::ChatCircle,
        CardKind::Plugin => IconName::PlugsConnected,
        CardKind::Research => IconName::MagnifyingGlass,
        CardKind::Session => IconName::Sparkle,
        CardKind::Monitor => IconName::Terminal,
        CardKind::List => IconName::ListBullets,
    }
}

/// The card for call `i` of reply `m`, or a single line while it runs or when it has no card.
pub(super) fn tool_card(
    m: &Message,
    i: usize,
    tool: &ToolCall,
    t: &Theme,
    cx: &mut Context<Workspace>,
) -> Div {
    let output = tool.output.as_deref().unwrap_or_default();
    if m.is_streaming() && is_running(tool) {
        return status_line(
            Spinner::new()
                .with_size(px(12.))
                .color(t.text_muted)
                .into_any_element(),
            tool_label(tool),
            t.text_muted,
        );
    }
    if tool.status == StepStatus::Error {
        let reason = output.lines().next().unwrap_or("Failed");
        return status_line(
            icon(IconName::XCircle, 12.).into_any_element(),
            format!("{}: {reason}", tool_label(tool)),
            t.danger,
        );
    }
    let scheme = if t.is_dark() { "dark" } else { "light" };
    if (tool.name == "MCP" || tool.name.starts_with("mcp__"))
        && let Some(url) = patchwork_domain::chats::app_view(output)
            .and_then(|page| patchwork_client::local::core::mcp::app_view_url(page, scheme))
    {
        let key = format!("{}-card-{i}", m.id);
        let card = app_card(tool, output);
        let said = Some(card.body.clone()).filter(|s| !s.is_empty());
        return web_card(&key, &card, url, said, t, cx);
    }
    let Some(card) = ToolCard::parse(output) else {
        let first = output
            .lines()
            .find(|l| !l.trim().is_empty())
            .unwrap_or_default();
        let label = if first.is_empty() {
            tool_label(tool)
        } else {
            format!("{}: {first}", tool_label(tool))
        };
        return status_line(
            icon(IconName::CheckCircle, 12.).into_any_element(),
            label,
            t.text_muted,
        );
    };
    let key = format!("{}-card-{i}", m.id);
    if matches!(card.card, CardKind::Chapter) {
        return chapter(&card, t);
    }
    if let Some(url) = web_page(&card) {
        return web_card(&key, &card, url, None, t, cx);
    }
    div().pb_3().child(
        div()
            .id(SharedString::from(key.clone()))
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .rounded(px(radius_lg()))
            .bg(t.bg_panel)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .text_color(t.text_muted)
                    .child(icon(kind_icon(card.card), 14.))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(fs_sm()))
                            .font_weight(FontWeight::BOLD)
                            .text_color(t.text)
                            .child(card.title.clone()),
                    ),
            )
            .when(!card.body.is_empty(), |d| {
                // A terminal's output keeps its columns.
                let output =
                    matches!(card.card, CardKind::Monitor) && card.data.get("terminal").is_some();
                d.child(
                    div()
                        .text_size(px(fs_sm()))
                        .text_color(t.text_muted)
                        .when(output, |d| d.font_family(font_mono()))
                        .child(card.body.clone()),
                )
            })
            .when_some(card.image.clone(), |d, path| {
                d.child(picture(&key, path, t, cx))
            })
            .when(!card.rows.is_empty(), |d| {
                d.child(rows(&key, &card.rows, t, cx))
            })
            .when(!card.actions.is_empty(), |d| {
                d.child(actions(&key, &card.actions, t, cx))
            }),
    )
}

/// The card for an MCP tool's app view: the tool's name, and the start of what it returned.
fn app_card(tool: &ToolCall, output: &str) -> ToolCard {
    let name = tool
        .name
        .rsplit("__")
        .next()
        .filter(|_| tool.name.starts_with("mcp__"))
        .or_else(|| {
            tool.summary
                .rsplit('.')
                .next()
                .filter(|_| tool.name == "MCP")
        })
        .unwrap_or(&tool.name);
    let said = output
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with(patchwork_domain::chats::APP_VIEW))
        .unwrap_or_default();
    ToolCard::new(CardKind::Preview, name.replace('_', " ")).body(said)
}

/// Whether `url` is a safe HTTP(S) page for the embedded browser canvas.
fn is_http_url(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    lower.starts_with("https://") || lower.starts_with("http://")
}

/// The page a card shows, for a card the canvas's browser can open: a page the agent visited,
/// a screenshot of one, or a preview server.
fn web_page(card: &ToolCard) -> Option<String> {
    card.actions.iter().find_map(|action| match action {
        CardAction::OpenBrowser { url, .. } if is_http_url(url) => Some(url.clone()),
        _ => None,
    })
}

/// A page as one compact row: its picture when there is one, its title and address (or `said`,
/// what an app view says it shows, as its saved page means nothing to the person), opening in
/// the canvas's Browser tab on click, and the card's other buttons after.
fn web_card(
    key: &str,
    card: &ToolCard,
    url: String,
    said: Option<String>,
    t: &Theme,
    cx: &mut Context<Workspace>,
) -> Div {
    let open = url.clone();
    // The picture's own button and the canvas button say what the row already does.
    let rest: Vec<CardAction> = card
        .actions
        .iter()
        .filter(|action| {
            !matches!(action, CardAction::OpenBrowser { .. })
                && !matches!(action, CardAction::OpenPath { path, .. } if card.image.as_ref() == Some(path))
        })
        .cloned()
        .collect();
    let shown_url = said.unwrap_or(url);
    let thumb = div()
        .relative()
        .flex_none()
        .w_20()
        .h_12()
        .rounded(px(radius_sm()))
        .overflow_hidden()
        .bg(t.bg_hover)
        .text_color(t.text_muted)
        .map(|d| match card.image.clone() {
            Some(path) => d.child(
                // The box is `w_20` by `h_12`.
                img(patchwork_ui::thumbnails::thumbnail(
                    path,
                    patchwork_ui::thumbnails::Fit::Box {
                        width: 80.,
                        height: 48.,
                    },
                ))
                .absolute()
                .inset_0()
                .size_full()
                .object_fit(ObjectFit::Cover),
            ),
            None => d
                .flex()
                .items_center()
                .justify_center()
                .child(icon(kind_icon(card.card), 16.)),
        });
    div().pb_3().child(
        div()
            .flex()
            // Narrow chats move the buttons below the page instead of squeezing its name away.
            .flex_wrap()
            .items_center()
            .gap_2()
            .p_2()
            .rounded(px(radius_lg()))
            .bg(t.bg_panel)
            .child(
                div()
                    .id(SharedString::from(key.to_string()))
                    .flex()
                    .items_center()
                    .gap_3()
                    .flex_1()
                    .min_w_40()
                    .p_1()
                    .rounded(px(radius_sm()))
                    .cursor_pointer()
                    .hover(|s| s.bg(t.bg_hover))
                    .child(thumb)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .min_w_0()
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(fs_sm()))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(t.text)
                                    .child(card.title.clone()),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(fs_xs()))
                                    .text_color(t.text_muted)
                                    .child(shown_url),
                            ),
                    )
                    .on_click(cx.listener(move |w, _, window, cx| {
                        w.open_browser(Some(open.clone()), window, cx);
                    })),
            )
            .when(!rest.is_empty(), |d| {
                d.child(div().flex_none().child(actions(key, &rest, t, cx)))
            }),
    )
}

/// One muted line with `mark` before it: a call still running, a failure, or plain output.
fn status_line(mark: gpui::AnyElement, label: String, color: gpui::Hsla) -> Div {
    div().pb_2().child(
        div()
            .flex()
            .items_center()
            .gap_1p5()
            .min_w_0()
            .text_size(px(fs_xs()))
            .text_color(color)
            .child(mark)
            .child(div().min_w_0().truncate().child(label)),
    )
}

/// A chapter mark: a heading that starts a new part of the conversation.
fn chapter(card: &ToolCard, t: &Theme) -> Div {
    div()
        .pt_2()
        .pb_3()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .text_size(px(fs_md()))
                .font_weight(FontWeight::BOLD)
                .text_color(t.text)
                .child(card.title.clone()),
        )
        .when(!card.body.is_empty(), |d| {
            d.child(
                div()
                    .text_size(px(fs_sm()))
                    .text_color(t.text_muted)
                    .child(card.body.clone()),
            )
        })
}

/// The card's picture: GIFs animate inline without controls or a lightbox; static images open in
/// the canvas on click.
fn picture(key: &str, path: String, t: &Theme, cx: &mut Context<Workspace>) -> gpui::Stateful<Div> {
    let is_gif = patchwork_ui::media::is_gif(&path);
    let open = path.clone();
    let source = if is_gif {
        patchwork_ui::media::gif::animated_gif(&path, 720., 256.)
    } else {
        patchwork_ui::thumbnails::thumbnail(
            path,
            patchwork_ui::thumbnails::Fit::Box {
                width: 720.,
                height: 256.,
            },
        )
    };
    let box_div = div()
        .id(SharedString::from(format!("{key}-image")))
        // A fixed box with the image pinned to all four edges: with only one
        // side set, layout works the other out from the image's own shape and
        // paints it past the space measured for it.
        .relative()
        .flex_none()
        .w_full()
        .h_64()
        .rounded(px(radius_sm()))
        .bg(t.bg_hover)
        .child(
            // `h_64` tall and as wide as the transcript, which seldom passes 720px.
            img(source)
                .id(SharedString::from(format!("{key}-image-media")))
                .absolute()
                .inset_0()
                .size_full()
                .rounded(px(radius_sm()))
                .object_fit(ObjectFit::Contain),
        );
    if is_gif {
        box_div
    } else {
        box_div
            .cursor_pointer()
            .on_click(cx.listener(move |w, _, window, cx| w.open_linked_file(&open, window, cx)))
    }
}

/// The card's rows; one with a file or an address opens it on click.
fn rows(key: &str, rows: &[CardRow], t: &Theme, cx: &mut Context<Workspace>) -> Div {
    let more = rows.len().saturating_sub(ROWS_SHOWN);
    div()
        .flex()
        .flex_col()
        .children(rows.iter().take(ROWS_SHOWN).enumerate().map(|(n, row)| {
            let target = row
                .path
                .clone()
                .map(|path| CardAction::OpenPath {
                    label: String::new(),
                    path,
                    line: row.line,
                })
                .or_else(|| {
                    row.url.clone().map(|url| CardAction::OpenUrl {
                        label: String::new(),
                        url,
                    })
                });
            let level = match row.level.as_str() {
                "critical" | "high" => Some(("High", t.danger)),
                "medium" => Some(("Medium", t.warning)),
                "low" => Some(("Low", t.text_muted)),
                _ => None,
            };
            let place = row
                .path
                .as_deref()
                .map(|path| {
                    let name = Path::new(path)
                        .file_name()
                        .map_or_else(|| path.to_string(), |n| n.to_string_lossy().into_owned());
                    row.line
                        .map_or(name.clone(), |line| format!("{name}:{line}"))
                })
                // A row named after its file already says where it points.
                .filter(|place| *place != row.label);
            div()
                .id(SharedString::from(format!("{key}-row-{n}")))
                .flex()
                .items_baseline()
                .gap_2()
                .px_2()
                .py_1()
                .rounded(px(radius_sm()))
                .text_size(px(fs_sm()))
                .when_some(level, |d, (label, color)| {
                    d.child(
                        div()
                            .flex_none()
                            .text_size(px(fs_xs()))
                            .text_color(color)
                            .child(label),
                    )
                })
                .child(
                    div()
                        .flex_none()
                        .max_w_1_2()
                        .truncate()
                        .text_color(t.text)
                        .child(row.label.clone()),
                )
                .when(!row.detail.is_empty(), |d| {
                    d.child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .truncate()
                            .text_color(t.text_muted)
                            .child(row.detail.clone()),
                    )
                })
                .when_some(place, |d, place| {
                    d.child(
                        div()
                            .flex_none()
                            .ml_auto()
                            .text_size(px(fs_xs()))
                            .text_color(t.text_subtle)
                            .child(place),
                    )
                })
                .when_some(target, |d, action| {
                    d.cursor_pointer()
                        .hover(|s| s.bg(t.bg_hover))
                        .on_click(cx.listener(move |w, _, window, cx| {
                            run_action(w, &action, window, cx);
                        }))
                })
        }))
        .when(more > 0, |d| {
            d.child(
                div()
                    .px_2()
                    .pt_1()
                    .text_size(px(fs_xs()))
                    .text_color(t.text_muted)
                    .child(format!("{more} more")),
            )
        })
}

/// The card's buttons.
fn actions(key: &str, actions: &[CardAction], t: &Theme, cx: &mut Context<Workspace>) -> Div {
    div()
        .flex()
        .flex_wrap()
        .gap_1p5()
        .children(actions.iter().enumerate().map(|(n, action)| {
            let action = action.clone();
            // Hover changes the text, never the surface.
            let hover = t.text;
            div()
                .id(SharedString::from(format!("{key}-action-{n}")))
                .cursor_pointer()
                .px_2()
                .py_1()
                .rounded(px(radius()))
                .text_size(px(fs_sm()))
                .text_color(t.text_muted)
                .hover(move |s| s.text_color(hover))
                .child(action.label().to_string())
                .on_click(cx.listener(move |w, _, window, cx| {
                    run_action(w, &action, window, cx);
                }))
        }))
}

/// A title for a chat started from a card: the prompt's first line, cut short.
fn title_of(prompt: &str) -> String {
    let line = prompt.lines().next().unwrap_or("New chat").trim();
    let mut title: String = line.chars().take(48).collect();
    if line.chars().count() > 48 {
        title.push('…');
    }
    title
}

/// Does what a card's button or row says, for the open chat.
fn run_action(
    w: &mut Workspace,
    action: &CardAction,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    match action {
        CardAction::OpenPath { path, .. } => w.open_linked_file(path, window, cx),
        CardAction::Reveal { path, .. } => patchwork_ui::reveal_path(Path::new(path), cx),
        CardAction::OpenUrl { url, .. } => {
            if patchwork_ui::text::links::is_web(url) {
                patchwork_ui::open_url(url, cx);
            }
        }
        CardAction::OpenBrowser { url, .. } => {
            if is_http_url(url) || url.eq_ignore_ascii_case("about:blank") {
                w.open_browser(Some(url.clone()), window, cx);
            }
        }
        CardAction::OpenChat { chat_id, .. } => w.open_chat(chat_id, cx),
        CardAction::UseDraft { text, .. } => {
            w.composer
                .update(cx, |c, cx| c.set_draft(text, Vec::new(), cx));
        }
        CardAction::Copy { text, .. } => {
            patchwork_clipboard::write_text(text.clone(), cx);
            push_toast(Toast::new("Copied"), window, cx);
        }
        CardAction::StartChat { prompt, .. } => {
            let project = w.chat.as_ref().and_then(|c| c.project_id.clone());
            let new = w
                .composer
                .read(cx)
                .new_chat(project, &AppState::get(cx).settings);
            w.start_chat(new, &title_of(prompt), prompt.clone(), cx);
        }
        CardAction::SaveAs { path, .. } => save_as(path, window, cx),
        CardAction::RunTool { tool, args, .. } => run_tool(w, tool, args, window, cx),
    }
}

/// Asks where to save a copy of `path`, then copies it there.
fn save_as(path: &str, window: &mut Window, cx: &mut Context<Workspace>) {
    let from = PathBuf::from(path);
    let name = from
        .file_name()
        .map_or_else(|| "file".to_string(), |n| n.to_string_lossy().into_owned());
    let dir = dirs_downloads().unwrap_or_else(|| {
        from.parent()
            .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
    });
    let picked = cx.prompt_for_new_path(&dir, Some(&name));
    cx.spawn_in(window, async move |this, cx| {
        let saved = match picked.await {
            Ok(Ok(Some(to))) => cx
                .background_spawn(async move { std::fs::copy(&from, to).map(|_| ()) })
                .await
                .map_err(|e| e.to_string()),
            Ok(Ok(None)) | Err(_) => return,
            Ok(Err(e)) => Err(e.to_string()),
        };
        let _ = this.update_in(cx, |_, window, cx| match saved {
            Ok(()) => push_toast(Toast::new(format!("Saved {name}")), window, cx),
            Err(e) => push_toast(
                Toast::error(format!("Couldn't save {name}. {e}")),
                window,
                cx,
            ),
        });
    })
    .detach();
}

/// The person's Downloads folder wherever the system keeps it, also when moved to another drive
/// or a cloud folder, or the home folder when there is none.
fn dirs_downloads() -> Option<PathBuf> {
    dirs::download_dir()
        .filter(|dir| dir.is_dir())
        .or_else(patchwork_services::platform::files::paths::home_dir)
}

/// Runs agent tool `tool` for the open chat, off the UI thread, and toasts what it did.
fn run_tool(
    w: &mut Workspace,
    tool: &str,
    args: &str,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    let Some(chat_id) = w.chat.as_ref().map(|c| c.id.clone()) else {
        return;
    };
    let args: serde_json::Value = serde_json::from_str(args).unwrap_or(serde_json::Value::Null);
    let core = Arc::clone(&w.core);
    let tool = tool.to_string();
    let task = cx.background_spawn(async move { core.run_card_tool(&chat_id, &tool, &args) });
    cx.spawn_in(window, async move |this, cx| {
        let ran = task.await;
        let _ = this.update_in(cx, |this, window, cx| {
            match ran {
                Ok(out) => {
                    let said = ToolCard::parse(&out).map_or_else(
                        || out.lines().next().unwrap_or("Done").to_string(),
                        |card| card.title,
                    );
                    push_toast(Toast::new(said), window, cx);
                }
                Err(e) => push_toast(Toast::error(e.to_string()), window, cx),
            }
            this.reload(cx);
        });
    })
    .detach();
}
