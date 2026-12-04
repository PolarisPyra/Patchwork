//! A message the person sent and the chips of what was
//! attached to it. A message whose turn can be undone offers Restore, and
//! a very long one, such as a pasted log, shows its first lines until expanded.

// Rust guideline compliant 2026-11-29

use crate::prelude::*;
use patchwork_client::AppState;
use patchwork_design_theme::chat::attachment_chip;
use patchwork_design_theme::logos::platform_logo;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use gpui::{
    AnyElement, App, Div, Hsla, ObjectFit, PromptLevel, SharedString, Window, div, img, prelude::*,
    px, relative,
};
use patchwork_client::local::core::chats::{Attachment, AttachmentKind, Message};

use patchwork_design_theme::text::display_title;
use patchwork_design_theme::text::markdown::{plain_with_chips, user_markdown};
use crate::composer::sigil_menu::chats::context_name;
use patchwork_design_theme::icons::IconName;
use patchwork_design_theme::{fs_md, fs_xs, radius, radius_sm, Theme};
use gpui::component::bubble::{Bubble, BubbleContent, BubbleVariant};
use gpui::component::message::MessageAlignment;
use gpui::component::Sizable as _;
use gpui::component::button::ButtonVariants as _;
use patchwork_design_theme::text::format_clock;
use patchwork_design_theme::icons::icon;
use patchwork_design_theme::chat::image_markdown::without_image_markdown;
use crate::window::{is_working};

/// User messages longer than this show their first lines until expanded: laying out all of one
/// is slow each time it is drawn.
const LONG_MESSAGE_CHARS: usize = 20_000;
const PREVIEW_LINES: usize = 40;

/// The box a sent image fits in. A smaller image shows at its own size, so it stays sharp.
const TILE_MAX_W: f32 = 260.;
const TILE_MAX_H: f32 = 180.;

/// The long messages expanded, the messages of the open chat whose turn can be undone, and the
/// sizes of its sent images.
#[derive(Default)]
pub struct UserState {
    pub(crate) expanded: HashSet<String>,
    /// The chat and whether it was working when its checkpoints were asked for.
    checked: Option<(String, bool)>,
    checkpoints: HashSet<String>,
    /// Each sent image's width and height by path, once read: `None` while it is read, or if it
    /// cannot be.
    image_sizes: HashMap<String, Option<(u32, u32)>>,
}

/// A sent image shown large, as a thumbnail; its chip if it cannot be read. With its `size` read,
/// it shrinks to fit the tile's box and is never enlarged; until then it is the box's height.
fn attachment_tile(id: String, a: &Attachment, size: Option<(u32, u32)>, t: &Theme) -> AnyElement {
    let chip = attachment_chip(id.clone(), a, t);
    let fallback = std::cell::RefCell::new(Some(chip));
    // Both sides are set: with only `max_h`, layout works the height out again from the clamped
    // width and draws a tall image past the space measured for it.
    let image = match size {
        Some((width, height)) if width > 0 && height > 0 => {
            let (width, height) = (width as f32, height as f32);
            let scale = (TILE_MAX_W / width).min(TILE_MAX_H / height).min(1.);
            img(PathBuf::from(&a.path))
                .w(px((width * scale).round()))
                .h(px((height * scale).round()))
        }
        _ => img(PathBuf::from(&a.path))
            .h(px(TILE_MAX_H))
            .max_w(px(TILE_MAX_W)),
    };
    div()
        .id(SharedString::from(id))
        .child(
            image
                .rounded(px(radius()))
                .border_1()
                .border_color(t.border)
                .object_fit(ObjectFit::Cover)
                .with_fallback(move || {
                    fallback
                        .borrow_mut()
                        .take()
                        .map_or_else(|| div().into_any_element(), IntoElement::into_any_element)
                }),
        )
        .into_any_element()
}

/// The window's user message methods, for any [`ChatWindow`].
pub trait UserMessageExt: ChatWindow {
    /// Reads the size of each image sent in the open chat off the main thread, from the file's
    /// header, once per path. A message whose image size arrives is measured again.
    fn load_image_sizes(&mut self, cx: &mut Context<Self>) {
        let ui: &mut crate::ChatUi = self;
        let Some(chat) = ui.chat.as_ref() else {
            return;
        };
        let mut paths = Vec::new();
        for m in &chat.messages {
            for a in &m.attachments {
                if a.kind == AttachmentKind::Image
                    && !ui.transcript.user.image_sizes.contains_key(&a.path)
                {
                    ui.transcript.user.image_sizes.insert(a.path.clone(), None);
                    paths.push(a.path.clone());
                }
            }
        }
        if paths.is_empty() {
            return;
        }
        patchwork_design_theme::tasks::off_thread(
            cx,
            move || {
                paths
                    .into_iter()
                    .map(|path| {
                        let size = image::image_dimensions(&path)
                            .inspect_err(|e| {
                                log::warn!(
                                    error:% = e;
                                    "could not read the size of a sent image: {{error}}"
                                );
                            })
                            .ok();
                        (path, size)
                    })
                    .collect::<Vec<_>>()
            },
            move |this, sizes, cx| {
                let Some(chat) = this.chat.as_ref() else {
                    return;
                };
                let changed: HashSet<&str> = chat
                    .messages
                    .iter()
                    .filter(|m| {
                        m.attachments
                            .iter()
                            .any(|a| sizes.iter().any(|(path, _)| *path == a.path))
                    })
                    .map(|m| m.id.as_str())
                    .collect();
                for (i, row) in this.transcript.rows.1.iter().enumerate() {
                    if changed.contains(row.id.as_str()) {
                        this.transcript.list.remeasure_items(i..i + 1);
                    }
                }
                this.transcript.user.image_sizes.extend(sizes);
                cx.notify();
            },
        );
    }

    /// Asks off the main thread which messages of the open chat can be restored, again each
    /// time a reply starts or ends.
    fn load_checkpoints(&mut self, cx: &mut Context<Self>) {
        let Some(chat) = self.chat.as_ref() else {
            return;
        };
        let key = (chat.id.clone(), is_working(chat));
        if self.transcript.user.checked.as_ref() == Some(&key) {
            return;
        }
        let has_project = chat.project_id.is_some();
        self.transcript.user.checked = Some(key.clone());
        self.transcript.user.checkpoints.clear();
        if !has_project {
            return;
        }
        let core = Arc::clone(&self.core);
        let id = key.0.clone();
        patchwork_design_theme::tasks::off_thread(
            cx,
            move || core.checkpoints(&id),
            move |this, ids, cx| {
                if this.transcript.user.checked.as_ref() == Some(&key) {
                    this.transcript.user.checkpoints = ids.into_iter().collect();
                    cx.notify();
                }
            },
        );
    }

    /// Restoring rewrites the project's files, so it asks first. The undone message goes back
    /// into an empty composer, to edit or send again.
    fn restore_checkpoint(
        &mut self,
        message_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((chat_id, text, attachments)) =
            self.chat.as_ref().filter(|t| !is_working(t)).and_then(|t| {
                let m = t.messages.iter().find(|m| m.id == message_id)?;
                Some((t.id.clone(), m.text.clone(), m.attachments.clone()))
            })
        else {
            return;
        };
        let answer = window.prompt(
            PromptLevel::Warning,
            "Restore checkpoint",
            Some(
                "Put the project's files back as they were before this message? Changes made \
                 since, by the agent or by you, are discarded, files created since are deleted, \
                 and this message and the ones after it are removed.",
            ),
            &["Restore", "Cancel"],
            cx,
        );
        let core = Arc::clone(&self.core);
        let message_id = message_id.to_string();
        cx.spawn_in(window, async move |this, cx| {
            if answer.await != Ok(0) {
                return;
            }
            let restored = cx
                .background_spawn(async move { core.restore_checkpoint(&chat_id, &message_id) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                AppState::set_error(cx, None);
                match restored {
                    Ok(_) => {
                        this.transcript.user.checked = None;
                        this.composer
                            .update(cx, |c, cx| c.fill(&text, attachments, window, cx));
                    }
                    Err(e) => AppState::set_error(cx, Some(e.to_string())),
                }
                this.reload(cx);
            });
        })
        .detach();
    }
}

impl<W: ChatWindow> UserMessageExt for W {}

/// The text a user message shows, as it was typed: all of it, or the first lines of a long one
/// not expanded, with its chips and the chats it names as links to them. Find in chat searches
/// the same text.
pub(crate) fn shown_text(m: &Message, expanded: bool, cx: &App) -> String {
    plain_with_chips(&cut_text(m, expanded), &named_chats(m, cx))
}

/// The chats a user message brought in, each as its `# Title` and its id while it is kept.
fn named_chats(m: &Message, cx: &App) -> Vec<(String, Option<String>)> {
    let attached: Vec<&str> = m
        .attachments
        .iter()
        .map(|a| a.name.as_str())
        .filter(|name| name.ends_with(" chat.md"))
        .collect();
    if attached.is_empty() {
        return Vec::new();
    }
    let chats = &AppState::get(cx).chats;
    attached
        .into_iter()
        .map(
            |name| match chats.iter().find(|c| context_name(c) == name) {
                Some(chat) => (
                    format!("# {}", display_title(chat.title.trim())),
                    Some(chat.id.clone()),
                ),
                None => (format!("# {}", name.trim_end_matches(" chat.md")), None),
            },
        )
        .collect()
}

fn cut_text(m: &Message, expanded: bool) -> String {
    let full = without_image_markdown(&m.text);
    if full.len() <= LONG_MESSAGE_CHARS || expanded {
        return full;
    }
    let lines: Vec<&str> = full.split('\n').collect();
    if lines.len() > PREVIEW_LINES {
        lines[..PREVIEW_LINES].join("\n")
    } else {
        let mut end = LONG_MESSAGE_CHARS;
        while !full.is_char_boundary(end) {
            end -= 1;
        }
        full[..end].to_string()
    }
}

/// The bubble around a message's `text`, at the right of the message's column.
///
/// A row lays the bubble out, so its width is the text's width on one line, capped by the
/// column, and the text wraps at the width it is drawn at. In the column itself the bubble would
/// shrink to its wrapped lines, which leaves it a fraction narrower than its widest line: that
/// line then wraps once more, below the bubble's bottom, and is cut off.
fn bubble((bg, fg): (Hsla, Hsla), text: impl IntoElement) -> Div {
    div().w_full().flex().child(
        Bubble::new()
            .alignment(MessageAlignment::End)
            .with_variant(BubbleVariant::Muted)
            // At most the column's width, so a wide code block or table in the message scrolls
            // inside the bubble instead of pushing it past the transcript's left edge. The kit
            // stops at 80% of the row, but the column is already the message's width.
            .max_w_full()
            .content(
                BubbleContent::new()
                    .rounded(px(16.))
                    .border_0()
                    .bg(bg)
                    .text_color(fg)
                    .px_4()
                    .py_2p5()
                    .text_size(px(fs_md()))
                    .line_height(relative(1.55)),
            )
            .child(text),
    )
}

/// The key of a user message's text, under which find in chat searches and marks it.
pub(crate) fn user_text_key(id: &str) -> SharedString {
    SharedString::from(format!("u-{id}"))
}

pub fn user_message<W: ChatWindow>(w: &W, m: &Message, t: &Theme, cx: &mut Context<W>) -> Div {
    let mut header = match m.via {
        Some(platform) => format!(
            "You on {} · {}",
            platform.label(),
            format_clock(m.created_at)
        ),
        None => format!("You · {}", format_clock(m.created_at)),
    };
    // The words already say where it came from, so the logo is left out of the accessibility tree.
    let via = m.via.map(|platform| platform_logo(platform, 12.));
    if m.steer {
        header.push_str(" · Steer");
    }
    let full_len = without_image_markdown(&m.text).len();
    let long = full_len > LONG_MESSAGE_CHARS;
    let expanded = w.transcript.user.expanded.contains(&m.id);
    let text = shown_text(m, expanded, cx);
    let working = w.chat.as_ref().is_some_and(is_working);
    let action = |id: String, label: SharedString, glyph: Option<IconName>| {
        patchwork_design_theme::button(SharedString::from(id))
            .ghost()
            .small()
            .accessibility_label(label.clone())
            .h_6()
            .px_1p5()
            .rounded(px(radius_sm()))
            .text_color(t.text_muted)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .text_size(px(fs_xs()))
                    .children(glyph.map(|g| icon(g, 13.)))
                    .child(label),
            )
    };
    let group = SharedString::from(format!("user-{}", m.id));
    let restore = (!working && w.transcript.user.checkpoints.contains(&m.id)).then(|| {
        let message_id = m.id.clone();
        action(
            format!("restore-{}", m.id),
            "Restore".into(),
            Some(IconName::ArrowUUpLeft),
        )
        .opacity(0.6)
        .group_hover(group.clone(), |s| s.opacity(1.))
        .focus(|s| s.opacity(1.))
        .on_click(
            cx.listener(move |w, _, window, cx| w.restore_checkpoint(&message_id, window, cx)),
        )
    });
    let attachments = (!m.attachments.is_empty()).then(|| {
        div().flex().flex_wrap().justify_end().gap_1p5().children(
            m.attachments.iter().enumerate().map(|(i, a)| {
                let id = format!("attachment-{}-{i}", m.id);
                if a.kind == AttachmentKind::Image {
                    let size = w
                        .transcript
                        .user
                        .image_sizes
                        .get(&a.path)
                        .copied()
                        .flatten();
                    attachment_tile(id, a, size, t)
                } else {
                    attachment_chip(id, a, t).into_any_element()
                }
            }),
        )
    });
    let toggle = long.then(|| {
        let id = m.id.clone();
        let label = if expanded {
            "Show less".to_string()
        } else {
            format!(
                "Show full message ({}k characters)",
                (full_len as f32 / 1000.).round()
            )
        };
        action(format!("expand-{}", m.id), label.into(), None)
            .aria_expanded(expanded)
            .on_click(cx.listener(move |w, _, _, cx| {
                if !w.transcript.user.expanded.remove(&id) {
                    w.transcript.user.expanded.insert(id.clone());
                }
                cx.notify();
            }))
    });
    div().flex().flex_col().items_end().child(
        div()
            .group(group)
            // A set width, not a cap: the bubble's row needs it to wrap the text at the width
            // the text is then drawn at. What the column holds sits at its right.
            .w(relative(0.75))
            .min_w_0()
            .flex()
            .flex_col()
            .items_end()
            .gap_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .px_2()
                    // As tall as Restore, so the message keeps its height when it comes or goes.
                    .min_h_6()
                    .text_size(px(fs_xs()))
                    .text_color(t.text_subtle)
                    .children(restore)
                    .children(via)
                    .child(header),
            )
            .children(attachments)
            .when(full_len > 0, |d| {
                d.child(bubble(
                    (t.bubble, t.text),
                    user_markdown(text, user_text_key(&m.id)),
                ))
            })
            .children(toggle),
    )
}

#[cfg(test)]
mod tests {
    use super::bubble;
    use gpui::base::text::{TextView, TextViewState};
    use gpui::base::test_support::texts;
    use gpui::test::{TestSupportExt as _, TestWindowExt as _};
    use gpui::{
        AppContext as _, Bounds, Entity, ListAlignment, ListState, Pixels, Point, TestAppContext,
        Window, WindowBounds, WindowOptions, div, hsla, list, prelude::*, px, relative, size,
    };

    /// A pasted log: long paths that break inside words, inline code and soft line breaks.
    const LOG: &str = "thread 'main' (1865378) panicked at /home/me/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/gpui-pre-0.3.14/src/elements/div.rs:867:9:\nhover style already set\nnote: run with `RUST_BACKTRACE=1` environment variable to display a backtrace\n~/Projects/PatchworkADE main <1 !15 > cargo run   7s 10:23:40 AM\n    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.21s\n     Running `target/debug/patchwork`\n\nthread 'main' (1867152) panicked at /home/me/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/gpui-pre-0.3.14/src/elements/div.rs:867:9:\nhover style already set\nnote: run with `RUST_BACKTRACE=1` environment variable to display a backtrace\n\nnow its crashing whenever i open a changed file in the git view";

    /// A transcript row as the chat draws one: a list item holding the message's column, three
    /// quarters of the row wide, with the bubble at its right and nothing below it.
    struct Row {
        text: Entity<TextViewState>,
        list: ListState,
    }

    impl Render for Row {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let text = self.text.clone();
            div().size_full().flex().flex_col().child(
                list(self.list.clone(), move |_, _, _| {
                    div()
                        .px_6()
                        .child(
                            div().flex().flex_col().items_end().child(
                                div()
                                    .id("column")
                                    .test_support()
                                    .w(relative(0.75))
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .items_end()
                                    .child(bubble(
                                        (hsla(0., 0., 0.5, 1.), hsla(0., 0., 0., 1.)),
                                        TextView::new(&text),
                                    )),
                            ),
                        )
                        .into_any_element()
                })
                .flex_1(),
            )
        }
    }

    /// The message's column and the box around all the text drawn in it, with `source` in a
    /// window `width` wide.
    fn drawn(
        cx: &mut TestAppContext,
        source: &str,
        width: f32,
    ) -> (Bounds<Pixels>, Bounds<Pixels>) {
        let source = source.to_owned();
        let window = cx.update(|cx| {
            gpui::init(cx);
            let bounds = Bounds {
                origin: Point::default(),
                size: size(px(width), px(1200.)),
            };
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..WindowOptions::default()
            };
            gpui::open_window(options, cx, move |_, cx| {
                cx.new(|cx| Row {
                    text: cx.new(|cx| TextViewState::markdown(&source, cx)),
                    list: ListState::new(1, ListAlignment::Top, px(800.)),
                })
            })
            .expect("a test window")
            .0
        });
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let text = texts(window)
                .iter()
                .map(gpui::base::test_support::TextSnapshot::bounds)
                .reduce(|a, b| a.union(&b))
                .expect("the message's text is drawn");
            (window.find("column").bounds(), text)
        })
        .expect("the window draws")
    }

    #[gpui::test]
    fn a_wrapped_message_draws_every_line_inside_its_bubble(cx: &mut TestAppContext) {
        // Widths at which the bubble, sized to its wrapped lines, cut off its last line.
        for width in [449., 552., 565., 604., 617., 760., 900., 1072.] {
            let (column, text) = drawn(cx, LOG, width);
            assert!(
                text.bottom() <= column.bottom(),
                "at {width}px the text ends at {:?}, below the bubble's {:?}",
                text.bottom(),
                column.bottom()
            );
        }
    }

    #[gpui::test]
    fn a_short_message_hugs_the_right_edge(cx: &mut TestAppContext) {
        let (column, text) = drawn(cx, "hello there", 760.);
        assert!(text.bottom() <= column.bottom());
        assert!(
            text.left() > column.center().x,
            "the bubble spans the column: text from {:?} in {column:?}",
            text.left()
        );
    }
}
