//! The handoff box above the composer: the brief each `#chat` in the draft is sent as.
//!
//! Picking a chat starts its brief at once. The box shows it being written, then the brief itself,
//! which can be read in full and edited, or why it could not be written, with Retry. A send while a
//! brief is being written waits for it and goes out by itself when every brief is ready; editing
//! the draft, Escape or the send button gives the message back. A failed brief keeps the message.

// Rust guideline compliant 2026-10-09

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, App, AppContext as _, Entity, Focusable as _, Role, Task, Window, div, prelude::*,
    px,
};
use patchwork_client::AppState;
use patchwork_domain::handoff::Brief;
use patchwork_ui::editor::{TextArea, Textarea};
use patchwork_ui::icons::{IconName, icon};
use patchwork_ui::text::markdown::markdown;
use patchwork_ui::{Theme, fs_sm, fs_xs, line_height, radius, tabular_figures};
use quilt::{ShimmerText, Skeleton};

use super::Composer;
use crate::chat::host::ChatEvent;

/// How many lines of a brief show until it is expanded, here and in a sent message.
pub(crate) const COLLAPSED_LINES: f32 = 6.;

/// The sections a brief is written in, which the placeholder is shaped after.
const SECTIONS: usize = 4;

/// Where the cause of a failure names the setting that picks the writer.
const SETTING_PAGE: &str = "models";

/// One chat's brief.
pub(super) enum Handoff {
    /// A model is writing it.
    Writing { since: Instant },
    /// It is written. `editor` holds the text while it is being edited, and `edited` says the
    /// user changed it, which makes it theirs: it is sent as they left it, never checked again.
    Ready {
        brief: Brief,
        expanded: bool,
        editor: Option<Entity<TextArea>>,
        edited: bool,
    },
    /// It could not be written, for the reason given.
    Failed(String),
}

/// The briefs of the chats picked into the draft, and a send waiting on them.
#[derive(Default)]
pub(super) struct Handoffs {
    by_chat: HashMap<String, Handoff>,
    /// A send waiting for briefs, with whether it was the alternate send (Ctrl+Enter).
    held: Option<bool>,
    /// Redraws the elapsed seconds while a brief is being written.
    ticker: Option<Task<()>>,
    /// Chats whose brief is being checked for the held send, or written anew after a check
    /// found it no longer holds.
    checking: HashSet<String>,
    /// Chats whose brief was found to hold for the held send.
    checked: HashSet<String>,
}

impl Handoffs {
    /// Whether a send is waiting for briefs.
    pub(super) fn holding(&self) -> bool {
        self.held.is_some()
    }

    fn writing(&self) -> bool {
        self.by_chat
            .values()
            .any(|h| matches!(h, Handoff::Writing { .. }))
    }

    /// Forgets the checks made for a send, once it went out or was given back.
    fn forget_checks(&mut self) {
        self.checking.clear();
        self.checked.clear();
    }
}

impl Composer {
    /// The ids and names of the chats the draft brings in.
    fn handoff_chats(&self, cx: &App) -> Vec<(String, String)> {
        let text = &self.editor.read(cx).content;
        let ids = patchwork_ui::chat::sigils::referenced_chats(text, &self.sigil.picked_chats);
        ids.into_iter()
            .filter_map(|id| {
                let (name, _) = self.sigil.picked_chats.iter().find(|(_, i)| *i == id)?;
                Some((id, name.trim_start_matches('#').trim().to_string()))
            })
            .collect()
    }

    /// Whether a brief of a chat the draft brings in is still being written.
    pub(super) fn generating_handoff(&self, cx: &App) -> bool {
        self.handoff_chats(cx)
            .iter()
            .any(|(id, _)| matches!(self.handoffs.by_chat.get(id), Some(Handoff::Writing { .. })))
    }

    /// Starts the brief of each chat the draft brings in that has none yet, such as the chats
    /// of a draft saved before the app last closed.
    pub(super) fn start_missing_handoffs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.sigil.picked_chats.is_empty() {
            return;
        }
        let missing: Vec<String> = self
            .handoff_chats(cx)
            .into_iter()
            .map(|(id, _)| id)
            .filter(|id| !self.handoffs.by_chat.contains_key(id))
            .collect();
        for id in missing {
            self.start_handoff(id, window, cx);
        }
    }

    /// Starts writing chat `id`'s brief, unless it is written or being written.
    pub(super) fn start_handoff(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(
            self.handoffs.by_chat.get(&id),
            Some(Handoff::Writing { .. } | Handoff::Ready { .. })
        ) {
            return;
        }
        self.handoffs.by_chat.insert(
            id.clone(),
            Handoff::Writing {
                since: Instant::now(),
            },
        );
        self.tick(cx);
        let core = Arc::clone(AppState::get(cx).core());
        cx.spawn_in(window, async move |this, cx| {
            let chat = id.clone();
            let written = cx
                .background_spawn(async move { core.handoff_brief(&chat) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                // A brief written because a check found the last one no longer held is as new
                // as the send waiting on it.
                let checked = this.handoffs.checking.remove(&id) && written.is_ok();
                let state = match written {
                    Ok(brief) => Handoff::Ready {
                        brief,
                        expanded: false,
                        editor: None,
                        edited: false,
                    },
                    Err(e) => Handoff::Failed(e.to_string()),
                };
                // A mention taken out while its brief was written leaves nothing to fill.
                if this.handoffs.by_chat.contains_key(&id) {
                    if checked {
                        this.handoffs.checked.insert(id.clone());
                    }
                    this.handoffs.by_chat.insert(id, state);
                }
                this.resume_held(window, cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Redraws once a second while a brief is being written, for its elapsed seconds.
    fn tick(&mut self, cx: &mut Context<Self>) {
        if self.handoffs.ticker.is_some() {
            return;
        }
        self.handoffs.ticker = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let more = this
                    .update(cx, |this, cx| {
                        cx.notify();
                        let more = this.handoffs.writing();
                        if !more {
                            this.handoffs.ticker = None;
                        }
                        more
                    })
                    .unwrap_or(false);
                if !more {
                    break;
                }
            }
        }));
    }

    /// Whether the send must wait for briefs. It starts any brief the draft names that is not
    /// being written, and holds the send while one is; a failed brief keeps the message back.
    pub(super) fn hold_for_handoffs(
        &mut self,
        alternate: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let chats = self.handoff_chats(cx);
        // A send the user starts checks its briefs afresh; one going out after waiting keeps the
        // checks made while it waited.
        if self.handoffs.held.is_none() {
            self.handoffs.forget_checks();
        }
        for (id, _) in &chats {
            if !self.handoffs.by_chat.contains_key(id) {
                self.start_handoff(id.clone(), window, cx);
            }
        }
        let mut waiting = false;
        let mut check = Vec::new();
        for (id, _) in &chats {
            match self.handoffs.by_chat.get(id) {
                Some(Handoff::Failed(_)) => {
                    self.handoffs.held = None;
                    self.handoffs.forget_checks();
                    cx.notify();
                    return true;
                }
                Some(Handoff::Writing { .. }) => waiting = true,
                // A brief written a while ago may no longer hold, so it is checked before it
                // goes; one the user edited or is editing is theirs and goes as it is.
                Some(Handoff::Ready { editor, edited, .. })
                    if !edited && editor.is_none() && !self.handoffs.checked.contains(id) =>
                {
                    if !self.handoffs.checking.contains(id) {
                        check.push(id.clone());
                    }
                    waiting = true;
                }
                None | Some(Handoff::Ready { .. }) => {}
            }
        }
        for id in check {
            self.check_handoff(id, window, cx);
        }
        self.handoffs.held = waiting.then_some(alternate);
        cx.notify();
        waiting
    }

    /// Checks, for the held send, that chat `id`'s written brief still holds: the chat has not
    /// moved on and the settings choose the same writer. When it does not, a new one is
    /// written, and the box shows it being written.
    fn check_handoff(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.handoffs.checking.insert(id.clone());
        let core = Arc::clone(AppState::get(cx).core());
        cx.spawn_in(window, async move |this, cx| {
            let chat = id.clone();
            let kept = cx
                .background_spawn(async move { core.kept_handoff(&chat) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                let handoffs = &mut this.handoffs;
                // A send given back, or a chat taken out or edited meanwhile, wants no check.
                let wanted = handoffs.checking.contains(&id);
                let Some(Handoff::Ready {
                    brief,
                    edited,
                    editor,
                    ..
                }) = handoffs.by_chat.get_mut(&id)
                else {
                    handoffs.checking.remove(&id);
                    return;
                };
                if !wanted || *edited || editor.is_some() {
                    handoffs.checking.remove(&id);
                    if wanted {
                        handoffs.checked.insert(id);
                    }
                    this.resume_held(window, cx);
                    return;
                }
                match kept {
                    Ok(Some(kept)) => {
                        *brief = kept;
                        handoffs.checking.remove(&id);
                        handoffs.checked.insert(id);
                    }
                    // The check stays open, so the brief written now counts as checked.
                    Ok(None) => {
                        handoffs.by_chat.remove(&id);
                        this.start_handoff(id, window, cx);
                    }
                    Err(e) => {
                        handoffs.checking.remove(&id);
                        handoffs.by_chat.insert(id, Handoff::Failed(e.to_string()));
                    }
                }
                this.resume_held(window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Sends the held message once no brief it needs is being written.
    fn resume_held(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(alternate) = self.handoffs.held else {
            return;
        };
        let chats = self.handoff_chats(cx);
        let pending = chats.iter().any(|(id, _)| {
            self.handoffs.checking.contains(id)
                || matches!(
                    self.handoffs.by_chat.get(id),
                    Some(Handoff::Writing { .. }) | None
                )
        });
        if pending {
            return;
        }
        // Still held, so the send keeps the checks made while it waited.
        self.send(alternate, window, cx);
    }

    /// Gives a held message back to edit. False when none was held.
    pub(super) fn release_held(&mut self, cx: &mut Context<Self>) -> bool {
        let held = self.handoffs.held.take().is_some();
        self.handoffs.forget_checks();
        if held {
            cx.notify();
        }
        held
    }

    /// The text of chat `id`'s brief as it will be sent: as edited, when it was.
    pub(super) fn handoff_text(&self, id: &str, cx: &App) -> Option<String> {
        match self.handoffs.by_chat.get(id)? {
            Handoff::Ready {
                brief,
                editor: Some(editor),
                ..
            } => Some(patchwork_domain::handoff::join(
                &brief.header,
                editor.read(cx).value(),
            )),
            Handoff::Ready { brief, .. } => Some(brief.text()),
            Handoff::Writing { .. } | Handoff::Failed(_) => None,
        }
    }

    /// Forgets the briefs once the message carrying them is sent.
    pub(super) fn clear_handoffs(&mut self) {
        self.handoffs.by_chat.clear();
        self.handoffs.held = None;
        self.handoffs.forget_checks();
    }

    /// Takes chat `id` out of the draft, its `#name` and its brief.
    fn drop_handoff(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let names: Vec<String> = self
            .sigil
            .picked_chats
            .iter()
            .filter(|(_, i)| i == id)
            .map(|(n, _)| n.clone())
            .collect();
        self.sigil.picked_chats.retain(|(_, i)| i != id);
        self.handoffs.by_chat.remove(id);
        self.handoffs.checking.remove(id);
        self.handoffs.checked.remove(id);
        let mut text = self.editor.read(cx).content.clone();
        for name in &names {
            text = text
                .replace(&format!("{name} "), "")
                .replace(name.as_str(), "");
        }
        self.editor.update(cx, |e, cx| {
            let len = e.content.len();
            e.replace(0..len, &text, window, cx);
        });
        self.sync_mentions(cx);
        self.resume_held(window, cx);
        cx.notify();
    }

    /// Writes chat `id`'s brief again, after it failed.
    fn retry_handoff(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.handoffs.by_chat.remove(id);
        self.start_handoff(id.to_string(), window, cx);
    }

    /// Opens chat `id`'s brief to edit, or closes the editor and keeps what it holds.
    fn toggle_edit(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Handoff::Ready {
            brief,
            editor,
            edited,
            ..
        }) = self.handoffs.by_chat.get_mut(id)
        else {
            return;
        };
        if let Some(open) = editor.take() {
            let body = open.read(cx).value().trim().to_string();
            if body != brief.body.trim() {
                brief.body = body;
                *edited = true;
            }
        } else {
            let text = brief.body.clone();
            let area = cx.new(|cx| {
                let mut area = TextArea::multi_line(cx).auto_grow(6, 16);
                area.set_value(&text, window, cx);
                area
            });
            window.focus(&area.focus_handle(cx), cx);
            *editor = Some(area);
        }
        cx.notify();
    }

    fn toggle_expanded(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(Handoff::Ready { expanded, .. }) = self.handoffs.by_chat.get_mut(id) {
            *expanded = !*expanded;
            cx.notify();
        }
    }

    /// The box: one section per chat the draft brings in, or nothing when it brings in none.
    pub(super) fn handoff_box(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let chats = self.handoff_chats(cx);
        let sections: Vec<AnyElement> = chats
            .iter()
            .filter_map(|(id, title)| {
                let state = self.handoffs.by_chat.get(id)?;
                Some(self.handoff_section(id, title, state, t, cx))
            })
            .collect();
        if sections.is_empty() {
            return None;
        }
        Some(
            div()
                .id("composer-handoffs")
                .role(Role::Group)
                .aria_label("Chats brought in")
                .mb_1p5()
                .flex()
                .flex_col()
                .gap_3()
                .px_3()
                .py_2()
                .rounded(px(radius()))
                .bg(t.bg_panel)
                .text_size(px(fs_sm()))
                .children(sections)
                .into_any_element(),
        )
    }

    fn handoff_section(
        &self,
        id: &str,
        title: &str,
        state: &Handoff,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key = |what: &str| gpui::SharedString::from(format!("handoff-{what}-{id}"));
        let remove = {
            let id = id.to_string();
            patchwork_ui::button(key("remove"))
                .accessibility_label("Take this chat out")
                .tooltip("Take this chat out")
                .child(icon(IconName::X, 12.))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.drop_handoff(&id, window, cx);
                }))
        };
        let head = div().flex().items_center().gap_1p5().min_w_0().child(
            icon(IconName::ChatCircle, 14.)
                .flex_none()
                .text_color(t.text_muted),
        );
        match state {
            Handoff::Writing { since } => {
                let label = format!("Generating handoff from {title}");
                let shimmer = ShimmerText::new(label)
                    .id(key("shimmer"))
                    .duration(Duration::from_millis(2500))
                    .highlight_color(t.text)
                    .spread(px(60.))
                    .text_color(t.text_muted)
                    .min_w_0()
                    .truncate();
                let seconds = div()
                    .flex_none()
                    .text_color(t.text_subtle)
                    .font_features(tabular_figures())
                    .child(format!("{}s", since.elapsed().as_secs()));
                let skeleton = (0..SECTIONS).map(|i| {
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(Skeleton::new().h_2().w(px(72. + 16. * (i % 2) as f32)))
                        .child(Skeleton::new().secondary().h_2())
                });
                div()
                    .id(key("section"))
                    .role(Role::Status)
                    .aria_label(format!("Generating handoff from {title}"))
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        head.child(div().flex_1().min_w_0().child(shimmer))
                            .child(seconds)
                            .child(remove),
                    )
                    .child(div().flex().flex_col().gap_2().children(skeleton))
                    .into_any_element()
            }
            Handoff::Failed(cause) => {
                let retry = {
                    let id = id.to_string();
                    patchwork_ui::action_button(key("retry"))
                        .label("Retry")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.retry_handoff(&id, window, cx);
                        }))
                };
                let setting = cause.contains("Settings → Models").then(|| {
                    patchwork_ui::action_button(key("setting"))
                        .label("Open settings")
                        .on_click(cx.listener(|_, _, _, cx| {
                            cx.emit(ChatEvent::OpenSettings(SETTING_PAGE));
                        }))
                });
                div()
                    .id(key("section"))
                    .role(Role::Alert)
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        head.child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_color(t.text)
                                .child(format!("No handoff from {title}")),
                        )
                        .child(remove),
                    )
                    .child(
                        div()
                            .flex()
                            .items_start()
                            .gap_1p5()
                            .child(
                                icon(IconName::Warning, 14.)
                                    .flex_none()
                                    .text_color(t.danger),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .whitespace_normal()
                                    .text_color(t.text_muted)
                                    .child(cause.clone()),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap_2()
                            .children(setting)
                            .child(retry),
                    )
                    .into_any_element()
            }
            Handoff::Ready {
                brief,
                expanded,
                editor,
                ..
            } => {
                let tokens = brief.text().len().div_ceil(4);
                let edit = {
                    let id = id.to_string();
                    let label = if editor.is_some() { "Done" } else { "Edit" };
                    patchwork_ui::button(key("edit"))
                        .label(label)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.toggle_edit(&id, window, cx);
                        }))
                };
                let body = if let Some(editor) = editor {
                    div()
                        .child(Textarea::new(editor).aria_label("Handoff brief"))
                        .into_any_element()
                } else {
                    let lines = px(line_height(fs_sm()) * COLLAPSED_LINES);
                    let fold = {
                        let id = id.to_string();
                        patchwork_ui::button(key("fold"))
                            .label(if *expanded { "Show less" } else { "Show all" })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.toggle_expanded(&id, cx);
                            }))
                    };
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .id(key("body"))
                                .when(!*expanded, |d| d.max_h(lines).overflow_hidden())
                                .text_color(t.text)
                                .child(markdown(brief.body.clone(), key("markdown"))),
                        )
                        .child(div().flex().child(fold))
                        .into_any_element()
                };
                div()
                    .id(key("section"))
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        head.child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_color(t.text)
                                .child(format!("Handoff from {title}")),
                        )
                        .child(
                            div()
                                .flex_none()
                                .text_size(px(fs_xs()))
                                .text_color(t.text_muted)
                                .font_features(tabular_figures())
                                .child(format!("{} · ~{tokens} tokens", brief.writer)),
                        )
                        .child(edit)
                        .child(remove),
                    )
                    .child(body)
                    .into_any_element()
            }
        }
    }
}
