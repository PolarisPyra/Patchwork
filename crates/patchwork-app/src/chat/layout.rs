//! The chat drawn: its transcript or its empty state, and what sits around the composer.

use crate::window::Workspace;
use gpui::component::Disableable as _;
use gpui::component::button::{Button, ButtonCustomVariant};
use gpui::component::button::ButtonVariants as _;
use gpui::component::Sizable as _;
use patchwork_client::GitModel;
use patchwork_client::AppState;
use patchwork_ui::logos::agent_logo;
use gpui::{
    AnyElement, App, Div, FontWeight, Role, SharedString, Window, div, prelude::*, px, relative,
    Entity, FocusHandle, Subscription, WeakEntity,
};
use patchwork_ui::icons::IconName;
use patchwork_ui::{InScheme, Theme, fs_md, fs_sm, fs_xl, radius_lg, radius_sm, theme};
use patchwork_ui::text::display_title;

use crate::chat::panes::PaneId;
use super::transcript::message_list::{sync_transcript, transcript};
use super::{backdrop, tabs};
use super::top_right::buttons::header;
use super::above_composer::{missing_folder, in_terminal, agent_questions};
use patchwork_ui::in_scheme;
use crate::chat::top_right::find_bar::FindState;

/// How long a chat just chosen waits for the files under its last replies before it shows anyway.
pub const OPEN_HOLD: std::time::Duration = std::time::Duration::from_millis(250);

/// The last messages whose files a chat just chosen waits for: about a screenful.
pub(super) const HELD_MESSAGES: usize = 10;

/// What covers the chat while files are held over it, naming where they go.
fn drop_overlay(t: &Theme) -> impl IntoElement {
    div()
        .id("drop-overlay")
        .absolute()
        .inset_0()
        .invisible()
        .flex()
        .items_center()
        .justify_center()
        .bg(t.bg_app.opacity(0.8))
        .drag_over::<gpui::ExternalPaths>(|style, _, _, _| style.visible())
        .child(
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap_3()
                .max_w(px(360.))
                .px_8()
                .py_6()
                .rounded(px(radius_lg()))
                .bg(t.accent)
                .text_color(t.text_on_accent)
                .child(patchwork_ui::icons::icon(IconName::Paperclip, 28.))
                .child(
                    div()
                        .text_size(px(fs_xl()))
                        .font_weight(FontWeight::BOLD)
                        .text_center()
                        .child("Attach to conversation"),
                ),
        )
}

/// The focused pane `pane`: the open chat whole, with its tabs over it.
pub fn focused_chat(
    w: &mut Workspace,
    v: &mut ChatView,
    pane: PaneId,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    w.load_reply_files(cx);
    w.sync_secret_fields(window, cx);
    w.load_checkpoints(cx);
    w.load_image_sizes(cx);
    w.sync_chat_draft(cx);
    // Over a background drawn for a scheme, the chat is drawn as the Orchestrator page is.
    let scheme = backdrop::chat_scheme(w, cx);
    let _scope = scheme.map(InScheme::enter);
    let t = *theme(cx);
    // A reply seen streaming keeps its steps open once it settles.
    let ui: &mut crate::chat::ChatUi = w;
    if let Some(chat) = &ui.chat {
        for m in &chat.messages {
            if m.is_streaming() {
                ui.transcript.streamed.insert(m.id.clone());
            }
        }
    }
    // The files under a reply load after it first draws and add rows beneath it, so a chat just
    // chosen waits for its last replies' files rather than jumping up as they arrive.
    let held = w.opened_at.elapsed() < OPEN_HOLD
        && w.chat.as_ref().is_some_and(|chat| {
            w.transcript.rows.0.as_deref() != Some(chat.id.as_str())
                && (w.outputs_loading.as_deref() == Some(chat.id.as_str())
                    || chat.messages.iter().rev().take(HELD_MESSAGES).any(|m| {
                        GitModel::read(cx)
                            .reply_files
                            .get(&m.id)
                            .is_some_and(|f| f.loading)
                    }))
        });
    if !held {
        sync_transcript(w, cx);
    }
    let notes = w.shows_notes(cx);
    v.mark_find(w.chat.as_ref(), notes, &w.transcript.user.expanded, cx);
    let body = match &w.chat {
        Some(chat) if held && !chat.messages.is_empty() => div().flex_1().into_any_element(),
        Some(chat) if !chat.messages.is_empty() => {
            transcript(w, None, chat, &t, window, cx).into_any_element()
        }
        _ => empty_chat(w, &t, cx).into_any_element(),
    };
    let is_new = w.chat.as_ref().is_none_or(|t| t.messages.is_empty());
    let banner = w.approval_banner(cx);
    w.shown_choice = None;
    let prompt = agent_questions::panel(w, &t, window, cx);
    // What sits over the composer is as wide as it and centred with it.
    let centred = || {
        div()
            .w_full()
            .max_w(px(crate::chat::composer::layout::MAX_W))
            .mx_auto()
    };
    // The composer shows the worktree's status on the line above it.
    w.load_worktree(cx);
    w.load_worktree_told(cx);
    let missing = missing_folder::missing_folder(w, &t, cx);
    let away = in_terminal::in_terminal(w, &t, cx);
    let parent = subagent_footer(w, &t, cx);
    let header = (!is_new).then(|| header(w, v, &t, window, cx));
    w.reveal_find(v, window, cx);
    let composer = w.composer.clone();
    #[cfg(not(feature = "voice"))]
    let (live_voice, live_overlay): (bool, Option<AnyElement>) = (false, None);
    #[cfg(feature = "voice")]
    let (live_voice, live_overlay) = {
        let live_voice = w.composer.read(cx).is_live_voice();
        let live_title = w
            .chat
            .as_ref()
            .map_or_else(|| "New chat".to_owned(), |c| display_title(&c.title));
        let live_subtitle = w.chat.as_ref().and_then(|c| c.model.clone());
        let live_overlay = live_voice
            .then(|| {
                crate::chat::composer::voice::orb::live_overlay(
                    &w.composer,
                    live_title,
                    live_subtitle,
                    &t,
                    cx,
                )
            })
            .flatten();
        (live_voice, live_overlay)
    };
    let content = div()
        .relative()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .min_h_0()
        .when(is_new, gpui::Styled::justify_center)
        .when(live_voice, |d| d.opacity(0.26))
        .child(body)
        .children(header)
        .when_some(parent, gpui::ParentElement::child)
        .when(w.composer_shown(), |c| {
            c.on_drop(move |files: &gpui::ExternalPaths, window, cx| {
                composer.update(cx, |c, cx| c.drop_paths(files.paths(), window, cx));
            })
            .child(
                div().w_full().flex_none().px_6().pb_4().child(
                    centred()
                        .children(banner)
                        .children(missing)
                        .children(away)
                        .children(prompt)
                        .child(w.composer.clone()),
                ),
            )
            .child(drop_overlay(&t))
        });
    let chat = div()
        .id("chat")
        .role(Role::Main)
        .aria_label("Chat")
        // Timers, counts and diff columns throughout the chat change in place; equal-width
        // digits keep them from jittering. Letters are unaffected.
        .font_features(patchwork_ui::tabular_figures())
        .relative()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .min_h_0()
        .text_color(t.text)
        .child(content)
        .children(live_overlay);
    let chat = match tabs::tab_strip(w, pane, &t, cx) {
        Some(strip) => div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(strip)
            .child(chat)
            .into_any_element(),
        None => chat.into_any_element(),
    };
    match scheme {
        Some(scheme) => in_scheme(scheme, chat).into_any_element(),
        None => chat.into_any_element(),
    }
}

/// A subagent's chat is its transcript; it takes no messages. Nor does a chat looked in on from
/// the orchestrator page, which takes its replies through the pill there.
pub(super) fn subagent_footer(
    w: &Workspace,
    t: &Theme,
    cx: &mut Context<Workspace>,
) -> Option<Div> {
    let chat = w.chat.as_ref()?;
    if w.peeking && chat.parent.is_none() {
        let back = patchwork_ui::button("peek-back")
            .ghost()
            .small()
            .icon(IconName::ArrowLeft)
            .accessibility_label("Back to the orchestrator")
            .flex_none()
            .on_click(cx.listener(|w, _, _, cx| w.back_to_orchestrator(cx)));
        let link = bar_link("peek-orchestrator", "Board".into(), true, t, cx)
            .on_click(cx.listener(|w, _, _, cx| w.back_to_orchestrator(cx)));
        return Some(read_only_bar(t, Some(back), "Opened from", link));
    }
    let parent = chat.parent.as_ref()?;
    let found = AppState::get(cx)
        .chats
        .iter()
        .find(|p| p.id == parent.chat_id);
    let title = found.map_or_else(|| "a deleted chat".to_string(), |p| display_title(&p.title));
    let found_id = found.map(|p| p.id.clone());
    let link = bar_link("subagent-parent", title.into(), found_id.is_some(), t, cx)
        .flex_shrink(1.)
        .min_w_0();
    let link = match found_id {
        Some(id) => link.on_click(cx.listener(move |w, _, _, cx| w.open_chat(&id, cx))),
        None => link,
    };
    // Back to the chat shown before, or to the parent when the subagent was opened first.
    let parent_id = found.map(|p| p.id.clone());
    let back = (w.can_go_back() || parent_id.is_some()).then(|| {
        patchwork_ui::button("subagent-back")
            .ghost()
            .small()
            .icon(IconName::ArrowLeft)
            .accessibility_label("Go back")
            .flex_none()
            .on_click(cx.listener(move |w, _, _, cx| {
                if w.can_go_back() {
                    w.go_back(cx);
                } else if let Some(id) = &parent_id {
                    w.open_chat(id, cx);
                }
            }))
    });
    Some(read_only_bar(t, back, "Subagent of", link))
}

/// The bar in place of the composer: a back button, where the chat was opened from, and that it
/// takes no messages here.
fn read_only_bar(
    t: &Theme,
    back: Option<impl IntoElement>,
    from: &'static str,
    link: impl IntoElement,
) -> Div {
    div()
        .flex()
        .w_full()
        .flex_none()
        .items_center()
        .gap_2()
        .border_t_1()
        .border_color(t.border)
        .px_6()
        .py_2p5()
        .text_size(px(fs_sm()))
        .text_color(t.text_muted)
        .children(back)
        .child(div().flex_none().child(from))
        .child(link)
        .child(
            div()
                .ml_auto()
                .flex_none()
                .text_color(t.text_subtle)
                .child("Read-only"),
        )
}

/// The link in the read-only bar to where the chat was opened from: text on the hover fill, and
/// inert while there is nowhere to go.
fn bar_link(id: &'static str, label: SharedString, enabled: bool, t: &Theme, cx: &App) -> Button {
    let look = ButtonCustomVariant::new(cx)
        .foreground(t.text)
        .hover(t.bg_hover)
        .active(t.bg_hover);
    patchwork_ui::button(id)
        .custom(look)
        .accessibility_label(label.clone())
        .disabled(!enabled)
        .h_auto()
        .px_1()
        .rounded(px(radius_sm()))
        .line_height(relative(1.5))
        .text_color(t.text)
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_size(px(fs_sm()))
                .child(label),
        )
}

/// What a chat shows before its first message.
pub(super) fn empty_chat(w: &Workspace, t: &Theme, cx: &gpui::App) -> Div {
    let agent = w
        .chat
        .as_ref()
        .map_or_else(|| AppState::get(cx).settings.default_agent(), |t| t.agent);
    let project = w.project(cx);
    let suggestions: &[&str] = if project.is_some() {
        &[
            "Explain this codebase",
            "Find and fix a bug",
            "Write tests for…",
        ]
    } else {
        &["Explain a concept", "Draft a script", "Review a snippet"]
    };
    // Pills on the panel's fill with the strong border, the hover fill on hover.
    let look = ButtonCustomVariant::new(cx)
        .color(t.border_strong)
        .foreground(t.text)
        .hover(t.bg_hover)
        .active(t.bg_hover);
    div()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_4()
        .p_6()
        .child(agent_logo(
            agent,
            w.chat.as_ref().and_then(|t| t.model.as_deref()),
            40.,
        ))
        .child(
            div()
                .text_size(px(fs_xl()))
                .font_weight(FontWeight::SEMIBOLD)
                .child(match project {
                    Some(p) => format!("What should we build in {}?", p.name),
                    None => "What's on your mind?".into(),
                }),
        )
        .when(project.is_none(), |c| {
            c.child(
                div().mt(px(-6.)).text_color(t.text_muted).child(
                    "This chat has no project; the agent works in a private scratch folder.",
                ),
            )
        })
        .child(
            div()
                .flex()
                .flex_wrap()
                .justify_center()
                .max_w(px(560.))
                .gap_2()
                .children(suggestions.iter().map(|s| {
                    let composer = w.composer.clone();
                    // Written into the composer to finish or send, with what is attached kept.
                    let text = s.trim_end_matches('…');
                    patchwork_ui::button(SharedString::from(*s))
                        .custom(look)
                        .accessibility_label(*s)
                        .on_click(move |_, window, cx| {
                            composer.update(cx, |c, cx| {
                                let attached = c.draft(cx).1;
                                c.set_draft(text, attached, cx);
                                c.focus(window, cx);
                            });
                        })
                        .h_7()
                        .rounded(px(14.))
                        .border_1()
                        .border_color(t.border_strong)
                        .bg(t.bg_panel)
                        .text_color(t.text)
                        .px_3()
                        .child(div().text_size(px(fs_md())).child(*s))
                })),
        )
}

/// One chat on screen and the state of its view.
pub struct ChatView {
    pub workspace: WeakEntity<Workspace>,
    /// Where the keys go back to when nothing in the chat had them.
    pub home_focus: FocusHandle,
    pub find: FindState,
    _changes: Subscription,
}

impl ChatView {
    /// A view drawing from `workspace`, redrawn whenever it changes.
    pub fn new(
        workspace: &Entity<Workspace>,
        home_focus: FocusHandle,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            workspace: workspace.downgrade(),
            home_focus,
            find: FindState::default(),
            _changes: cx.observe(workspace, |_, _, cx| cx.notify()),
        }
    }
}

impl Render for ChatView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let workspace = self.workspace.clone();
        let body = workspace
            .update(cx, |w, cx| crate::chat::panes::panes(w, self, window, cx))
            .ok();
        div().size_full().flex().children(body)
    }
}
