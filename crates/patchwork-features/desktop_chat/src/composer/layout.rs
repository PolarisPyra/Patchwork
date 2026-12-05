//! The composer drawn, as the web redesign's frame: an outer surface holding the workspace row,
//! and inside it a lighter card holding the attachments, the draft and the footer.

// Rust guideline compliant 2026-11-28

use std::rc::Rc;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use patchwork_client::AppState;
use gpui::{
    Animation, AnimationExt as _, Bounds, ExternalPaths, Focusable, KeyDownEvent, LineCap,
    LineJoin, MouseButton, PathBuilder, PathStyle, Pixels, Point, Role, SharedString,
    StrokeOptions, Window, canvas, div, ease_out_quint, hsla, point, prelude::*, px,
};
use gpui::component::menu::ContextMenuExt as _;
use patchwork_design_theme::editor::{Paste, TextArea};
use gpui::component::scroll::ScrollableElement as _;
use patchwork_design_theme::{fs_lg, fs_xs, theme};
use patchwork_design_theme::text::format_tokens;

use super::draft::{Composer, PLACEHOLDER};
use super::background::Tasks;
use super::plan::TurnPlan;
use super::queued::Queued;
use super::footer::FooterState;
use super::access_picker::access_of;
use super::menus::{Menu, compact_label};
use super::model_picker::effort_name;
use super::send::queue_by_default;
use super::workspace_row::WorkspaceState;
use patchwork_design_theme::chat::attachment_chip;
use crate::host::ChatEvent;

/// The height of a line of the draft: the web's 15px at `leading-[1.45]`.
const LINE: f32 = 22.;
/// The widest the composer grows, as the web's `max-w-[760px]`.
pub(crate) const MAX_W: f32 = 760.;
const CHIP_ENTER: Duration = Duration::from_millis(180);
const CHIP_RISE: f32 = 6.;
const COMPOSER_RADIUS: f32 = 16.;
const GOAL_RADIUS: f32 = COMPOSER_RADIUS - 1.;
const GOAL_SEGMENTS: usize = 96;
const GOAL_CURVE_STEPS: usize = 8;
const GOAL_LAP: f32 = 8.;
const GOAL_STROKE: f32 = 2.;
const GOAL_SATURATION: f32 = 0.78;
const GOAL_LIGHTNESS: f32 = 0.72;

fn goal_edge(bounds: Bounds<Pixels>, distance: f32) -> Point<Pixels> {
    let x = f32::from(bounds.origin.x) + 1.;
    let y = f32::from(bounds.origin.y) + 1.;
    let width = (f32::from(bounds.size.width) - 2.).max(0.);
    let height = (f32::from(bounds.size.height) - 2.).max(0.);
    let radius = GOAL_RADIUS.min(width / 2.).min(height / 2.);
    let horizontal = width - 2. * radius;
    let vertical = height - 2. * radius;
    let arc = std::f32::consts::FRAC_PI_2 * radius;
    let perimeter = 2. * (horizontal + vertical) + 4. * arc;
    let mut along = distance.rem_euclid(1.) * perimeter;
    let corner = |cx: f32, cy: f32, angle: f32| {
        point(px(cx + radius * angle.cos()), px(cy + radius * angle.sin()))
    };
    if along < horizontal {
        return point(px(x + radius + along), px(y));
    }
    along -= horizontal;
    if along < arc && radius > 0. {
        return corner(
            x + width - radius,
            y + radius,
            -std::f32::consts::FRAC_PI_2 + along / radius,
        );
    }
    along -= arc;
    if along < vertical {
        return point(px(x + width), px(y + radius + along));
    }
    along -= vertical;
    if along < arc && radius > 0. {
        return corner(x + width - radius, y + height - radius, along / radius);
    }
    along -= arc;
    if along < horizontal {
        return point(px(x + width - radius - along), px(y + height));
    }
    along -= horizontal;
    if along < arc && radius > 0. {
        return corner(
            x + radius,
            y + height - radius,
            std::f32::consts::FRAC_PI_2 + along / radius,
        );
    }
    along -= arc;
    if along < vertical {
        return point(px(x), px(y + height - radius - along));
    }
    along -= vertical;
    if radius > 0. {
        return corner(
            x + radius,
            y + radius,
            std::f32::consts::PI + along / radius,
        );
    }
    point(px(x), px(y))
}

fn goal_border() -> impl IntoElement {
    static START: OnceLock<Instant> = OnceLock::new();
    let start = *START.get_or_init(Instant::now);
    canvas(
        |_, _, _| {},
        move |bounds, (), window, cx| {
            let phase = if cx.reduce_motion() {
                0.
            } else {
                window.request_animation_frame();
                (start.elapsed().as_secs_f32() / GOAL_LAP).fract()
            };
            let stroke = |width| {
                PathBuilder::stroke(px(width)).with_style(PathStyle::Stroke(StrokeOptions {
                    line_width: width,
                    line_cap: LineCap::Round,
                    line_join: LineJoin::Round,
                    ..Default::default()
                }))
            };
            let mut glow = stroke(GOAL_STROKE + 4.);
            glow.move_to(goal_edge(bounds, 0.));
            for index in 1..GOAL_SEGMENTS * GOAL_CURVE_STEPS {
                glow.line_to(goal_edge(
                    bounds,
                    index as f32 / (GOAL_SEGMENTS * GOAL_CURVE_STEPS) as f32,
                ));
            }
            glow.close();
            if let Ok(path) = glow.build() {
                window.paint_path(
                    path,
                    hsla(
                        (-phase).rem_euclid(1.),
                        GOAL_SATURATION,
                        GOAL_LIGHTNESS,
                        0.16,
                    ),
                );
            }
            let mut base = stroke(GOAL_STROKE);
            base.move_to(goal_edge(bounds, 0.));
            for index in 1..GOAL_SEGMENTS * GOAL_CURVE_STEPS {
                base.line_to(goal_edge(
                    bounds,
                    index as f32 / (GOAL_SEGMENTS * GOAL_CURVE_STEPS) as f32,
                ));
            }
            base.close();
            if let Ok(path) = base.build() {
                window.paint_path(
                    path,
                    hsla((-phase).rem_euclid(1.), GOAL_SATURATION, GOAL_LIGHTNESS, 1.),
                );
            }
            for index in 0..GOAL_SEGMENTS {
                let from = index as f32 / GOAL_SEGMENTS as f32;
                let to = (index + 1) as f32 / GOAL_SEGMENTS as f32;
                let mut path = stroke(GOAL_STROKE);
                path.move_to(goal_edge(bounds, from));
                for step in 1..=GOAL_CURVE_STEPS {
                    let position = from + (to - from) * step as f32 / GOAL_CURVE_STEPS as f32;
                    path.line_to(goal_edge(bounds, position));
                }
                if let Ok(path) = path.build() {
                    window.paint_path(
                        path,
                        hsla(
                            (from - phase).rem_euclid(1.),
                            GOAL_SATURATION,
                            (GOAL_LIGHTNESS
                                + 0.08 * (std::f32::consts::TAU * (from - phase)).cos())
                            .min(1.),
                            1.,
                        ),
                    );
                }
            }
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

impl Render for Composer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.render_composer(window, cx)
    }
}

impl Composer {
    fn render_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) -> gpui::AnyElement {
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
                patchwork_design_theme::chat::usage::usage_line(
                    chat,
                    AppState::get(cx).settings.tokens.warn_above,
                    &t,
                )
            });
        let picks = self.picks(cx);
        let footer_access = picks.access;
        let folder_missing = host.folder_missing(cx);
        let provider_commands = host
            .chat(cx)
            .map(|t| t.slash_commands.clone())
            .unwrap_or_default();
        let chat = host.chat(cx);
        let goal_pending = chat
            .and_then(|chat| chat.goal.as_ref())
            .is_some_and(|goal| goal_runs(goal.status));
        let agent = picks.agent;
        let model_label = self
            .models_of(agent)
            .and_then(|list| list.iter().find(|m| m.id == picks.model))
            .map(|m| m.label.clone())
            .or_else(|| picks.model.clone())
            .unwrap_or_else(|| "Default".into());
        let levels = agent.model_efforts(picks.model.as_deref(), self.models_of(agent));
        // A model that takes no level has none to show beside its name.
        let effort = (!levels.is_empty()).then(|| {
            effort_name(
                picks
                    .effort
                    .as_deref()
                    .filter(|e| levels.iter().any(|l| l == e)),
            )
        });
        let effective = picks.compact.unwrap_or(picks.fallback_window);
        let full = self
            .models_of(agent)
            .and_then(|list| list.iter().find(|m| m.id == picks.model))
            .and_then(|m| m.context_window)
            .or_else(|| chat.and_then(patchwork_client::local::core::chats::Chat::context_window));
        let limit = if effective > 0 { Some(effective) } else { full };
        // How full the context is against where it compacts, as the footer's ring.
        let context = limit.map(|limit| {
            let tokens = chat
                .and_then(patchwork_client::local::core::chats::Chat::current_context)
                .unwrap_or(0);
            let detail = format!(
                "Context: {} of {} tokens before it compacts",
                format_tokens(tokens),
                format_tokens(limit),
            );
            (tokens as f32 / limit as f32, tokens, detail)
        });
        let busy = chat.is_some_and(patchwork_client::local::core::chats::Chat::is_busy);
        if working != self.was_working {
            self.was_working = working;
            self.queue_next = None;
            if self.menu == Some(Menu::Send) {
                self.menu = None;
            }
        }
        let editing = host.editing_queued(cx);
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
                    })
                    .collect()
            })
            .unwrap_or_default();
        let turn_plan = chat.and_then(TurnPlan::of);
        let project = host.project(cx).map(|p| (p.name.clone(), p.path.clone()));
        let row = WorkspaceState {
            project,
            worktree_pick,
            worktree,
            goal_seconds,
            plan: self.plan_chip(turn_plan, &t, cx),
            queued: self.queued_chip(&queued, working, editing, &t, cx),
        };
        let editor = self.editor.read(cx);
        let empty = editor.content.trim().is_empty() && self.attachments.is_empty();
        let editor_focus = editor.focus_handle(cx);
        let editor_scroll = editor.scroll.clone();
        // While a turn runs, what is written steers it or waits for it, as the send button says.
        let placeholder = match (working, queue_next) {
            (false, _) => PLACEHOLDER,
            (true, false) => "Steer the reply…",
            (true, true) => "Queue the next message…",
        };
        if editor.placeholder.as_ref() != placeholder {
            self.editor.update(cx, |e, cx| {
                e.placeholder = SharedString::new_static(placeholder);
                cx.notify();
            });
        }
        let focused = editor_focus.is_focused(window);
        self.motion.sync_attachment_ids(&self.attachments);
        let attachments: Vec<_> = self
            .attachments
            .iter()
            .map(|a| {
                let key = self.motion.attachment_id(&a.path);
                let path = a.path.clone();
                let chip = attachment_chip(format!("attachment-{key}"), a, &t).on_remove(
                    cx.listener(move |this, _, window, cx| {
                        this.attachments.retain(|item| item.path != path);
                        window.focus(&this.editor.focus_handle(cx), cx);
                        cx.notify();
                    }),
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
            busy,
            goal_open: goal_pending,
            editing,
            empty,
            folder_missing,
            queue_next,
            can_compact,
        };
        let tasks = host
            .chat(cx)
            .map(|chat| Tasks::of(chat, &host.tasks_listed_elsewhere(cx)))
            .unwrap_or_default();
        let tasks = self.tasks_chip(&tasks, &t, cx);
        if goal_active {
            self.tick_each_second(cx);
        }
        let row = self.workspace_row(row, &footer.picks, &t, window, cx);
        let footer = self.footer(&footer, tasks, &t, window, cx);
        let sigil_menu = self.sigil_menu(agent, &provider_commands, &t, window, cx);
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
        let card = div()
            .relative()
            .flex()
            .flex_col()
            .cursor_text()
            .rounded(px(COMPOSER_RADIUS))
            .border_1()
            .border_color(if focused {
                t.border_strong
            } else {
                t.border_tint()
            })
            .bg(t.bg_tint())
            .children(goal_pending.then(goal_border))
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
                            .w_full()
                            .min_w_0()
                            .min_h_11()
                            .max_h(px(280.))
                            .overflow_y_scroll()
                            .track_scroll(&editor_scroll)
                            .px_3()
                            .pt_2p5()
                            .pb_0p5()
                            .text_size(px(fs_lg()))
                            .line_height(px(LINE))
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
                                move |menu, _, cx| TextArea::edit_menu(&editor, menu, cx)
                            })
                            .child(self.editor.clone()),
                    )
                    .vertical_scrollbar(&editor_scroll),
            )
            .child(footer);
        let frame = div()
            .id("composer-frame")
            .relative()
            .flex()
            .flex_col()
            .rounded(px(20.))
            .border_1()
            .border_color(t.text.opacity(0.055))
            .bg(t.bg_editor.opacity(0.82))
            .px(px(3.))
            .pb(px(3.))
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| {
                let keys = &e.keystroke;
                let m = &keys.modifiers;
                if keys.key == "escape" {
                    if this.sigil_escape(window, cx) {
                        return cx.stop_propagation();
                    }
                    // As the web's: Escape in the draft stops a running reply.
                    let running = this
                        .host
                        .chat(cx)
                        .is_some_and(patchwork_client::local::core::chats::Chat::is_replying);
                    if running && this.editor.focus_handle(cx).is_focused(window) {
                        cx.emit(ChatEvent::Stop);
                        cx.stop_propagation();
                    }
                    return;
                }
                if keys.key == "up" && m.alt && !m.control && !m.shift && !m.platform {
                    // Handled once this update is over: it reads this composer, which cannot be
                    // read from in here.
                    cx.emit(ChatEvent::EditLatestQueued);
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
            // A picture or a file on the clipboard is attached; text is the editor's to paste.
            .capture_action(cx.listener(|this, _: &Paste, _, cx| {
                if this.paste_attachments(cx) {
                    cx.stop_propagation();
                }
            }))
            // Files, folders or pictures dropped on the chat box are attached to the message.
            .on_drop(cx.listener(|this, files: &ExternalPaths, window, cx| {
                this.drop_paths(files.paths(), window, cx);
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
            .child(row)
            .child(card);
        // The token use, on the line just above the frame.
        let usage = usage.map(|usage| {
            div()
                .mb_1p5()
                .px_4()
                .flex()
                .min_w_0()
                .text_size(px(fs_xs()))
                .line_height(px(16.))
                .child(usage)
        });
        div()
            .id("composer")
            .role(Role::Group)
            .aria_label("Composer")
            .w_full()
            .max_w(px(MAX_W))
            .mx_auto()
            .flex()
            .flex_col()
            .children(notice)
            .children(worktree_told)
            .children(worktree_files)
            .children(usage)
            .child(frame)
            .into_any_element()
    }
}

/// Whether a goal is running, which the moving border and the Stop button show. A paused,
/// stalled or blocked goal keeps only its frozen timer.
fn goal_runs(status: patchwork_client::local::core::chats::GoalStatus) -> bool {
    status == patchwork_client::local::core::chats::GoalStatus::Active
}

#[cfg(test)]
mod tests {
    use gpui::{Bounds, point, px, size};
    use patchwork_client::local::core::chats::GoalStatus;

    use super::{GOAL_RADIUS, goal_edge, goal_runs};

    #[test]
    fn only_an_active_goal_runs() {
        assert!(goal_runs(GoalStatus::Active));
        for status in [
            GoalStatus::Paused,
            GoalStatus::Stalled,
            GoalStatus::Blocked,
            GoalStatus::Complete,
        ] {
            assert!(!goal_runs(status));
        }
    }

    #[test]
    fn goal_border_follows_inner_composer_corner() {
        let bounds = Bounds::new(point(px(0.), px(0.)), size(px(300.), px(100.)));
        let width = 298.;
        let height = 98.;
        let arc = std::f32::consts::FRAC_PI_2 * GOAL_RADIUS;
        let perimeter = 2. * (width + height - 4. * GOAL_RADIUS) + 4. * arc;
        let middle_of_corner = (width - 2. * GOAL_RADIUS + arc / 2.) / perimeter;
        let actual = goal_edge(bounds, middle_of_corner);
        let expected_x = 1. + width - GOAL_RADIUS + GOAL_RADIUS / 2_f32.sqrt();
        let expected_y = 1. + GOAL_RADIUS - GOAL_RADIUS / 2_f32.sqrt();
        assert!((f32::from(actual.x) - expected_x).abs() < 0.01);
        assert!((f32::from(actual.y) - expected_y).abs() < 0.01);
    }

    #[test]
    fn goal_border_closes_and_stays_inside_composer() {
        for (width, height) in [(300., 100.), (24., 12.), (2., 2.)] {
            let bounds = Bounds::new(point(px(0.), px(0.)), size(px(width), px(height)));
            let first = goal_edge(bounds, 0.);
            let last = goal_edge(bounds, 1.);
            assert_eq!(first, last);
            for index in 0..1024 {
                let point = goal_edge(bounds, index as f32 / 1024.);
                assert!((1. - 0.001..=width - 1. + 0.001).contains(&f32::from(point.x)));
                assert!((1. - 0.001..=height - 1. + 0.001).contains(&f32::from(point.y)));
            }
        }
    }
}
