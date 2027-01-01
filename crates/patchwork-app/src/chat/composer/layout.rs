//! The composer drawn, as the web redesign's frame: an outer surface holding the workspace row,
//! and inside it a lighter card holding the attachments, the draft and the footer.

use std::rc::Rc;
use std::time::{Duration, Instant};

use patchwork_client::AppState;
use quilt::Sizable as _;
use gpui::{
    Animation, AnimationExt as _, ExternalPaths, Focusable, KeyDownEvent, MouseButton, Role,
    SharedString, Window, canvas, div, ease_out_quint, prelude::*, px,
};
use quilt::button::ButtonVariants as _;
use quilt::menu::{ContextMenuExt as _, PopupMenuItem};
use patchwork_ui::editor::{Paste, PastePlain, TextArea};
use quilt::ScrollableElement as _;
use patchwork_ui::{fs_lg, fs_sm, fs_xs, line_height, radius, radius_xl, theme};
use patchwork_ui::text::format_tokens;

use super::draft::{Composer, ComposerWidth, PLACEHOLDER};
use super::background::Tasks;
use super::plan::TurnPlan;
use super::queued::Queued;
use super::footer::FooterState;
use super::access_picker::access_of;
use super::menus::{Menu, compact_label};
use super::model_picker::effort_name;
use super::send::queue_by_default;
use super::workspace_row::WorkspaceState;
use patchwork_ui::chat::attachment_chip;
use crate::chat::host::ChatEvent;

/// The widest the composer grows, as the web's `max-w-[760px]`.
pub(crate) const MAX_W: f32 = 760.;
const MAX_W_WIDE: f32 = 1040.;
const CHIP_ENTER: Duration = Duration::from_millis(180);
/// How long after a first Escape a second one stops the running reply.
const STOP_AGAIN: Duration = Duration::from_secs(2);
const CHIP_RISE: f32 = 6.;

/// The id of the hint a first Escape shows, so the second takes it down.
#[derive(Debug)]
struct StopHint;

impl Render for Composer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.render_composer(window, cx)
    }
}

impl Composer {
    fn render_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        self.start_missing_handoffs(window, cx);
        let t = *theme(cx);
        let host = std::rc::Rc::clone(&self.host);
        let (agent, model, working, vision_set) = {
            let picks = self.picks(cx);
            let working = host
                .chat(cx)
                .is_some_and(patchwork_client::local::core::chats::Chat::is_replying);
            (
                picks.agent,
                picks.model,
                working,
                AppState::get(cx).settings.vision.is_some(),
            )
        };
        self.ensure_models(agent, cx);
        // A reply ending may have changed what the model's server serves.
        if working != self.was_working {
            self.recheck_model();
        }
        self.check_model(agent, model.as_deref(), working, cx);
        let notice = self.model_notice(agent, model.as_deref(), vision_set, &t, cx);
        let worktree_parts = host.worktree(&t, cx);
        let (worktree, worktree_files) = (worktree_parts.strip, worktree_parts.files);
        let (worktree_pick, worktree_told) = (worktree_parts.pick, worktree_parts.told);
        let usage = host
            .chat(cx)
            .filter(|t| AppState::get(cx).settings.tokens.show_usage && !t.messages.is_empty())
            .map(|chat| {
                patchwork_ui::chat::usage::usage_line(
                    chat,
                    AppState::get(cx).settings.tokens.warn_above,
                    &t,
                )
            });
        let picks = self.picks(cx);
        let footer_access = picks.access;
        let folder_missing = host.folder_missing(cx);
        let chat = host.chat(cx);
        let has_messages = chat.is_some_and(|chat| !chat.messages.is_empty());
        let goal_pending = chat
            .and_then(|chat| chat.goal.as_ref())
            .is_some_and(|goal| {
                goal.status == patchwork_client::local::core::chats::GoalStatus::Active
            });
        let agent = picks.agent;
        let (model_label, effort) =
            self.model_caption(agent, picks.model.as_deref(), picks.effort.as_deref());
        let effective = picks.compact.unwrap_or(picks.fallback_window);
        let full = self
            .models_of(agent)
            .and_then(|list| list.iter().find(|m| m.id == picks.model))
            .and_then(|m| m.context_window)
            .or_else(|| chat.and_then(patchwork_client::local::core::chats::Chat::context_window));
        let limit = if effective > 0 { Some(effective) } else { full };
        // How full the context is against where it compacts, as the footer's ring.
        let context = limit.filter(|&n| n > 0).and_then(|limit| {
            let tokens = chat?.current_context()?;
            let used = tokens as f32 / limit as f32;
            let detail = format!(
                "{} of {} tokens used ({:.0}%). {} remaining before compaction",
                format_tokens(tokens),
                format_tokens(limit),
                used * 100.,
                format_tokens(limit.saturating_sub(tokens)),
            );
            Some((used.clamp(0., 1.), tokens, detail))
        });
        let busy = chat.is_some_and(patchwork_client::local::core::chats::Chat::is_busy);
        if working != self.was_working {
            self.was_working = working;
            self.queue_next = None;
            if self.menu == Some(Menu::Send) {
                self.menu = None;
            }
        }
        let queue_next = self
            .queue_next
            .unwrap_or_else(|| queue_by_default(host.as_ref(), cx));
        // The send menu checks what the button does.
        self.queues = queue_next;
        let can_compact = chat.is_some_and(|t| !t.messages.is_empty()) && !working;
        let goal = chat.and_then(|chat| chat.goal.as_ref()).filter(|goal| {
            goal.status != patchwork_client::local::core::chats::GoalStatus::Complete
        });
        let goal_active = goal.is_some_and(|goal| {
            goal.status == patchwork_client::local::core::chats::GoalStatus::Active
        });
        let goal_seconds =
            goal.map(|goal| goal.seconds_used(patchwork_services::platform::now_ms()));
        let queued: Vec<Queued> = chat
            .map(|chat| {
                chat.messages
                    .iter()
                    .filter(|m| m.queued)
                    .map(|m| Queued {
                        id: m.id.clone(),
                        text: m.text.clone(),
                        files: m.attachments.len(),
                    })
                    .collect()
            })
            .unwrap_or_default();
        let compacting =
            chat.is_some_and(|c| c.is_compacting() || AppState::get(cx).core().compacting(&c.id));
        let turn_plan = chat.and_then(TurnPlan::of);
        let project = host.project(cx).map(|p| p.name.clone());
        let (task_button, checklist) = self.plan_parts(turn_plan, &t, cx);
        let inner = quilt::window::window_inner_size(window);
        let (inner_w, inner_h) = (f32::from(inner.width), f32::from(inner.height));
        let measured_w = self.motion.card_width.get();
        let width = if measured_w > 0.5 {
            ComposerWidth::of(measured_w)
        } else {
            ComposerWidth::from_window(inner_w)
        };
        let (composer_wide, composer_compact, granular_on) = {
            let settings = &AppState::get(cx).settings;
            (
                settings.composer_wide,
                settings.composer_compact,
                settings.granular_chats,
            )
        };
        let granular = granular_on
            .then(|| {
                let state = AppState::get(cx);
                let core = state.core();
                let chat_id = host.chat(cx).map(|c| c.id.as_str());
                let project_id = host.project(cx).map(|p| p.id.as_str());
                let project_default = project_id.and_then(|id| core.project_granular(id));
                let active = chat_id
                    .and_then(|id| core.chat_granular(id).ok())
                    .or_else(|| project_default.clone());
                if chat_id.is_none() && project_id.is_none() {
                    return None;
                }
                let exec = active.as_ref().and_then(|g| g.reserves.executor.as_ref());
                let label = match exec {
                    Some(pick) => format!("Exec: {}", patchwork_ui::logos::agent_label(pick.agent)),
                    None => "Orchestration".to_string(),
                };
                let tip = match (exec, project_default.is_some()) {
                    (Some(pick), true) => format!(
                        "Orchestration (project default, executor: {})",
                        patchwork_ui::logos::agent_label(pick.agent)
                    ),
                    (Some(pick), false) => format!(
                        "Orchestration (executor: {})",
                        patchwork_ui::logos::agent_label(pick.agent)
                    ),
                    (None, true) => "Orchestration (using project default)".to_string(),
                    (None, false) => "Orchestration".to_string(),
                };
                Some((label, tip))
            })
            .flatten();
        let row = WorkspaceState {
            project,
            worktree_pick,
            worktree,
            goal_seconds,
            plan: task_button,
            granular,
            tight: width.is_tight(),
            compact_layout: composer_compact,
        };
        let queued = self.queued_list(&queued, working, compacting, &t, cx);
        let editor = self.editor.read(cx);
        let empty = editor.content.trim().is_empty() && self.attachments.is_empty();
        let draft_words = editor.content.split_whitespace().count();
        let editor_focus = editor.focus_handle(cx);
        let editor_scroll = editor.scroll.clone();
        let answering = host.answering(cx);
        let placeholder = if answering {
            "Type your answer…"
        } else {
            match (working, queue_next) {
                (false, _) if !self.attachments.is_empty() => "What should I do with these files?",
                (false, _) if has_messages => "What should we change next?",
                (false, _) => PLACEHOLDER,
                (true, false) => "Steer the reply…",
                (true, true) => "Queue the next message…",
            }
        };
        if editor.placeholder.as_ref() != placeholder {
            self.editor.update(cx, |e, cx| {
                e.placeholder = SharedString::new_static(placeholder);
                cx.notify();
            });
        }
        let focused = editor_focus.is_focused(window);
        self.motion.sync_attachment_ids(&self.attachments);
        // Files written in the text show there, not here.
        let attachments: Vec<_> = self
            .attachments
            .iter()
            .filter(|a| !self.inline.contains(&a.path))
            .map(|a| {
                let key = self.motion.attachment_id(&a.path);
                let path = a.path.clone();
                let chip = attachment_chip(format!("attachment-{key}"), a, &t).child(
                    // A bare icon, which brightens on hover and never fills with a color.
                    patchwork_ui::button(("remove-attachment", key))
                        .text()
                        .xsmall()
                        .text_color(t.text_muted)
                        .icon(patchwork_ui::icons::IconName::X)
                        .accessibility_label("Remove attachment")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.attachments.retain(|item| item.path != path);
                            window.focus(&this.editor.focus_handle(cx), cx);
                            cx.notify();
                        })),
                );
                div().relative().child(chip).with_animation(
                    ("composer-chip-in", key),
                    Animation::new(CHIP_ENTER).with_easing(ease_out_quint()),
                    |el, d| el.opacity(d).top(px(CHIP_RISE * (1. - d))),
                )
            })
            .collect();
        let access = access_of(footer_access);
        let footer = FooterState {
            picks,
            model_label,
            effort,
            context,
            compact: compact_label(effective),
            access,
            working,
            compacting,
            answering,
            busy,
            goal_open: goal_pending,
            empty,
            folder_missing,
            queue_next,
            can_compact,
            compact_layout: composer_compact,
            width,
            draft_words,
        };
        let tasks = host
            .chat(cx)
            .map(|chat| Tasks::of(chat, &host.tasks_listed_elsewhere(cx)))
            .unwrap_or_default();
        let tasks = self.tasks_chip(&tasks, width, &t, window, cx);
        if goal_active {
            self.tick_each_second(cx);
        }
        let row = self.workspace_row(row, &footer.picks, &t, window, cx);
        let footer = self.footer(&footer, tasks, &t, window, cx);
        let sigil_menu = self.sigil_menu(agent, &t, window, cx);
        let now = Instant::now();
        if attachments.is_empty() {
            let mut eased = self.motion.attachments_grow.get();
            if eased.to > 0.5 {
                eased.ease_to(0., now);
                self.motion.attachments_grow.set(eased);
            }
        }
        let att_state = self.motion.attachments_grow.get();
        let (att_height, att_easing) = att_state.at(now);
        if att_easing {
            window.request_animation_frame();
        }
        let attached = if !attachments.is_empty() {
            let grow = Rc::clone(&self.motion.attachments_grow);
            let measure = canvas(
                move |bounds, window, _| {
                    let natural = f32::from(bounds.size.height);
                    let mut eased = grow.get();
                    if (natural - eased.to).abs() > 0.5 {
                        eased.ease_to(natural, Instant::now());
                        grow.set(eased);
                        window.refresh();
                    }
                },
                |_, (), _, _| {},
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full();
            let list = div()
                .id("composer-attachments")
                .role(Role::List)
                .aria_label("Attachments")
                .w_full()
                .flex()
                .flex_wrap()
                .gap_1p5()
                .px_2()
                .pt_2()
                .children(attachments);
            let inner = div()
                .w_full()
                .absolute()
                .left_0()
                .right_0()
                .bottom_0()
                .child(measure)
                .child(list);
            Some(
                div()
                    .w_full()
                    .relative()
                    .overflow_hidden()
                    .h(px(att_height.max(0.)))
                    .opacity(att_state.open_alpha(att_height))
                    .child(inner),
            )
        } else if att_height > 0.5 || att_easing {
            Some(div().w_full().overflow_hidden().h(px(att_height.max(0.))))
        } else {
            None
        };
        #[cfg(feature = "voice")]
        let voice = if let Some(session) = self.voice.as_ref().filter(|v| v.is_live() && empty) {
            let agent = self
                .host
                .chat(cx)
                .map_or("Agent", |chat| chat.agent.identity().name);
            let size = fs_lg();
            Some(session.live_line(agent, composer_compact, size, line_height(size), &t))
        } else {
            match self.voice.as_ref().filter(|_| empty) {
                Some(v) => Some(v.bubble(&t, cx)),
                None => self
                    .voice_offer
                    .as_ref()
                    .filter(|_| empty)
                    .map(|_| self.offer_bubble(&t, cx)),
            }
        };
        #[cfg(not(feature = "voice"))]
        let voice: Option<gpui::AnyElement> = None;
        let card_radius = radius_xl();
        let draft_size = fs_lg();
        let line = line_height(draft_size);
        let short_window = inner_h < 500.;
        let compact_editor = composer_compact || width.is_tight() || short_window;
        let height_share = if short_window { 0.35 } else { 0.45 };
        let available = (inner_h * height_share).max(line * 2.);
        let height = if self.expanded {
            available
        } else {
            (line * 13.).min(available)
        };
        let card_width = Rc::clone(&self.motion.card_width);
        let width_probe = canvas(
            move |bounds, window, _| {
                let next = f32::from(bounds.size.width);
                let prev = card_width.get();
                if (next - prev).abs() > 0.5 {
                    let changed = prev <= 0.5 || ComposerWidth::of(next) != ComposerWidth::of(prev);
                    card_width.set(next);
                    if changed {
                        window.refresh();
                    }
                }
            },
            |_, (), _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        let account_confirm = self.account_switch.as_ref().map(|pending| {
            let reason = pending.reason.clone();
            div()
                .id("composer-account-confirm")
                .mx_3()
                .my_2()
                .px_3()
                .py_2()
                .flex()
                .items_center()
                .gap_2()
                .rounded(px(radius()))
                .bg(t.bg_hover)
                .text_size(px(fs_sm()))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_color(t.text_muted)
                        .child(reason),
                )
                .child(
                    patchwork_ui::action_button("account-switch-confirm")
                        .label("Switch account")
                        .primary()
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.confirm_account_switch(window, cx);
                        })),
                )
                .child(
                    patchwork_ui::action_button("account-switch-cancel")
                        .label("Cancel")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.account_switch = None;
                            cx.notify();
                        })),
                )
        });
        let card = div()
            .relative()
            .min_w_0()
            .flex()
            .flex_col()
            .cursor_text()
            .rounded(px(card_radius))
            .border_1()
            .border_color(if focused {
                t.border_strong
            } else {
                t.border_tint()
            })
            .bg(t.bg_tint())
            .child(width_probe)
            .children(sigil_menu)
            .children(attached)
            .child(
                div()
                    .relative()
                    .w_full()
                    .min_w_0()
                    .child(
                        div()
                            .id("composer-editor")
                            .when(voice.is_some(), |editor| editor.opacity(0.))
                            .w_full()
                            .min_w_0()
                            .min_h(px(if self.expanded {
                                height
                            } else if compact_editor {
                                line * 1.5
                            } else {
                                line * 2.
                            }))
                            .max_h(px(height))
                            .overflow_y_scroll()
                            .track_scroll(&editor_scroll)
                            .when(compact_editor, |editor| editor.px_2p5().pt_1p5().pb_0p5())
                            .when(!compact_editor, |editor| editor.px_3().pt_2p5().pb_0p5())
                            .text_size(px(draft_size))
                            .line_height(px(line))
                            // The field is only as tall as its text; a right-click on the box around it
                            // opens the field's Edit menu too.
                            .on_mouse_down(MouseButton::Right, {
                                let editor = self.editor.clone();
                                move |e, window, cx| {
                                    editor.update(cx, |ed, cx| ed.place_for_menu(e, window, cx));
                                }
                            })
                            .context_menu({
                                let editor = self.editor.clone();
                                move |menu, _, cx| {
                                    let paste_editor = editor.clone();
                                    TextArea::edit_menu(&editor, menu, cx).item(
                                        PopupMenuItem::new("Paste as code block").on_click(
                                            move |_, window, cx| {
                                                paste_editor.update(cx, |ed, cx| {
                                                    ed.paste_as_code_block(window, cx);
                                                });
                                            },
                                        ),
                                    )
                                }
                            })
                            .child(self.editor.clone()),
                    )
                    .vertical_scrollbar(&editor_scroll)
                    .children(voice),
            )
            .children(account_confirm)
            .child(footer);
        let frame = div()
            .id("composer-frame")
            .relative()
            .min_w_0()
            .flex()
            .flex_col()
            .rounded(px(card_radius + 4.))
            .border_1()
            .border_color(t.border_tint())
            .bg(t.bg_editor.opacity(0.82))
            .px_1()
            .pb_1()
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| {
                let keys = &e.keystroke;
                let m = &keys.modifiers;
                if keys.key == "enter"
                    && m.control
                    && m.shift
                    && !m.alt
                    && !m.platform
                    && this.editor.focus_handle(cx).is_focused(window)
                {
                    this.expanded = !this.expanded;
                    cx.notify();
                    return cx.stop_propagation();
                }
                if keys.key == "escape" {
                    #[cfg(feature = "voice")]
                    if this.end_voice(cx) {
                        return cx.stop_propagation();
                    }
                    if this.sigil_escape(window, cx) {
                        return cx.stop_propagation();
                    }
                    // A message waiting for its handoffs goes back to edit.
                    if this.release_held(cx) {
                        return cx.stop_propagation();
                    }
                    if this.expanded && this.editor.focus_handle(cx).is_focused(window) {
                        this.expanded = false;
                        cx.notify();
                        return cx.stop_propagation();
                    }
                    // Escape twice in the draft stops a running reply (unless it is compacting);
                    // the first press only says so, since Escape also dismisses so much else.
                    let running = this.host.chat(cx).is_some_and(|chat| {
                        chat.is_replying()
                            && !chat.is_compacting()
                            && !AppState::get(cx).core().compacting(&chat.id)
                    });
                    if running && this.editor.focus_handle(cx).is_focused(window) {
                        let armed = this
                            .stop_armed
                            .take()
                            .is_some_and(|at| at.elapsed() < STOP_AGAIN);
                        if armed {
                            log::info!("composer: Escape pressed twice, stopping the reply");
                            patchwork_ui::remove_toast::<StopHint>(window, cx);
                            cx.emit(ChatEvent::Stop);
                        } else {
                            this.stop_armed = Some(Instant::now());
                            patchwork_ui::push_toast(
                                patchwork_ui::Toast::new("Press Esc again to stop the reply")
                                    .id::<StopHint>(),
                                window,
                                cx,
                            );
                        }
                        cx.stop_propagation();
                    }
                    return;
                }
                if keys.key == "up"
                    && m.alt
                    && !m.control
                    && !m.shift
                    && !m.platform
                    && this.edit_latest_queued(window, cx)
                {
                    return cx.stop_propagation();
                }
                // The web's formatting keys, which the "+" menu lists beside Bold and Italic.
                let plain = (m.control || m.platform) && !m.alt && !m.shift;
                if plain && this.editor.focus_handle(cx).is_focused(window) {
                    let marks = match keys.key.as_str() {
                        "b" => "**",
                        "i" => "*",
                        _ => return,
                    };
                    this.format(marks, marks, window, cx);
                    cx.stop_propagation();
                }
            }))
            // A picture or a file on the clipboard is attached; text goes in the editor. Ctrl+Shift+V
            // pastes the same way, as the editor only takes text.
            .capture_action(cx.listener(|this, _: &Paste, window, cx| {
                if this.editor.focus_handle(cx).is_focused(window) {
                    this.paste(window, cx);
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &PastePlain, window, cx| {
                if this.editor.focus_handle(cx).is_focused(window) {
                    this.paste(window, cx);
                    cx.stop_propagation();
                }
            }))
            // Files, folders or pictures dropped on the chat box are attached to the message,
            // files and folders written into the text where they were dropped.
            .on_drop(cx.listener(|this, files: &ExternalPaths, window, cx| {
                this.drop_paths(files.paths(), Some(window.mouse_position()), window, cx);
                cx.stop_propagation();
            }))
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                // A control, or the editor itself, has already answered the press.
                if window.default_prevented() {
                    return;
                }
                if !editor_focus.is_focused(window) {
                    window.focus(&editor_focus, cx);
                }
                // Without this the workspace, which is focusable too, takes the focus back.
                window.prevent_default();
            })
            // The checklist floats above the row, over the chat, rather than pushing the row up.
            .child(row.relative().children(checklist))
            .children(queued)
            .child(card);
        // The token use, on the line just above the frame.
        let usage = usage.map(|usage| {
            div()
                .mb_1()
                .when(width.is_tight(), gpui::Styled::px_1p5)
                .when(width.is_dense() && !width.is_tight(), gpui::Styled::px_2)
                .when(!width.is_dense(), gpui::Styled::px_4)
                .flex()
                .min_w_0()
                .text_size(px(fs_xs()))
                .line_height(px(line_height(fs_xs())))
                .child(usage)
        });
        let max_width = if composer_wide { MAX_W_WIDE } else { MAX_W };
        let secret_notice = self.secret_notice(&t, cx);
        let handoffs = self.handoff_box(&t, cx);
        div()
            .id("composer")
            .role(Role::Group)
            .aria_label("Composer")
            .w_full()
            .min_w_0()
            .max_w(px(max_width))
            .mx_auto()
            .flex()
            .flex_col()
            .children(notice)
            .children(handoffs)
            .children(secret_notice)
            .children(worktree_told)
            .children(worktree_files)
            .children(usage)
            .child(frame)
            .into_any_element()
    }
}

impl Composer {
    pub(super) fn model_caption(
        &self,
        agent: patchwork_domain::provider::AgentKind,
        model: Option<&str>,
        effort: Option<&str>,
    ) -> (String, Option<String>) {
        let runs_on = self.runs_on(agent, model);
        let model_label = self
            .models_of(agent)
            .and_then(|list| list.iter().find(|m| m.id.as_deref() == runs_on))
            .map(|m| m.label.clone())
            .or_else(|| model.map(str::to_owned))
            .unwrap_or_else(|| "Default".into());
        let levels = agent.model_efforts(model, self.models_of(agent));
        let effort = (!levels.is_empty())
            .then(|| effort_name(effort.filter(|e| levels.iter().any(|l| l == e))));

        (model_label, effort)
    }
}
