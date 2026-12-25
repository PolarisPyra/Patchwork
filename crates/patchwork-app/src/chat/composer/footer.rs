//! The row under the draft, as the web composer's footer: the "+" menu, the model and the agent
//! role at the left; the context ring, access, Stop and the round send button at the right.

use std::time::Duration;

use patchwork_client::AppState;
use patchwork_ui::logos::agent_logo;
use patchwork_ui::chat::sigils::{Sigils, SigilKind};
use quilt::overlay::Popup;
use gpui::{
    Animation, AnimationExt as _, AnyElement, Div, Role, Stateful, Window, div, ease_out_quint,
    prelude::*, px,
};
use patchwork_ui::icons::IconName;
use patchwork_ui::{Theme, fs_md, fs_sm, fs_xs, tabular_figures};
use quilt::Disableable as _;
use quilt::button::{ButtonCustomVariant, ButtonVariants as _};
use patchwork_ui::icons::icon;

use super::account_picker::account_label;
use super::chips::{chip, fill_ring, trigger};
use super::draft::{Composer, ComposerWidth, Picks};
use super::menus::Menu;

/// The send and stop discs, as the web's `size-7`.
const DISC: f32 = 28.;
const CONTROL_ENTER: Duration = Duration::from_millis(160);

/// What the footer shows, read from the window before any of its buttons is built.
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is a separate fact about the turn that the buttons read"
)]
pub(super) struct FooterState {
    pub picks: Picks,
    pub model_label: String,
    /// The effort's name beside the model, when the model takes one.
    pub effort: Option<String>,
    /// How full the context is, the tokens in it and the label saying so, when its limit is
    /// known.
    pub context: Option<(f32, u64, String)>,
    pub compact: String,
    pub access: (&'static str, IconName),
    pub working: bool,
    pub compacting: bool,
    pub answering: bool,
    pub busy: bool,
    pub goal_open: bool,
    pub empty: bool,
    pub folder_missing: bool,
    pub queue_next: bool,
    pub can_compact: bool,
    pub compact_layout: bool,
    pub width: ComposerWidth,
    pub draft_words: usize,
}

impl Composer {
    /// The footer row inside the card, with `tasks`, the background tasks chip, at the right.
    pub(super) fn footer(
        &mut self,
        s: &FooterState,
        tasks: Option<AnyElement>,
        t: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let picks = &s.picks;
        let dense = s.width.is_dense();
        let wrap = s.width.wraps();
        let tight = s.width.is_tight();
        let ultra_tight = s.width.is_ultra_tight();
        let has_tasks = tasks.is_some();
        let account_name = account_label(&AppState::get(cx).settings, picks);
        let attach = {
            let (hover, fg) = (t.bg_hover, t.text);
            let sigils = cx.try_global::<Sigils>().cloned().unwrap_or_default();
            let mention = sigils.of(SigilKind::Files);
            let command = sigils.of(SigilKind::Commands);
            let plus = patchwork_ui::button("attach")
                .custom(
                    ButtonCustomVariant::new(cx)
                        .foreground(fg)
                        .hover(hover)
                        .active(hover),
                )
                .accessibility_label("Add context")
                .tooltip(format!(
                    "Add context ({mention} for mentions, {command} for actions)"
                ))
                .size_6()
                .px_0()
                .flex_none()
                .rounded_full()
                .text_color(t.text_muted)
                .child(icon(IconName::Plus, 16.));
            self.chip_with_menu(Menu::Attach, plus, picks, s.can_compact, t, window, cx)
                .flex_none()
        };
        let show_effort = !(ultra_tight || tight && account_name.is_some());
        let model = {
            let button = model_trigger_sized(
                picks.agent,
                picks.model.as_deref(),
                &s.model_label,
                s.effort.as_deref(),
                dense,
                show_effort,
                t,
                cx,
            );
            self.chip_with_menu(Menu::Model, button, picks, s.can_compact, t, window, cx)
        };
        // The agent role the chat runs as: Rust's own, kept beside the model.
        let role = picks.role.clone();
        let default_role = role.is_none();
        let icon_only_role = default_role && (ultra_tight || (tight && account_name.is_some()));
        let role_aria = match &role {
            Some(role) => format!("Agent: {role}"),
            None => "Agent: none".into(),
        };
        let role_button = if icon_only_role {
            trigger(
                "agent-role",
                role_aria.clone(),
                div().child(icon(IconName::Robot, 14.).flex_none()).child(
                    icon(IconName::CaretDown, 12.)
                        .flex_none()
                        .text_color(t.text_muted),
                ),
                dense,
                t,
                cx,
            )
            .tooltip(role_aria)
        } else {
            chip(
                "agent-role",
                role_aria,
                icon(IconName::Robot, 14.).into_any_element(),
                role.unwrap_or_else(|| "Agent".into()),
                dense,
                t,
                cx,
            )
            .flex_shrink(1.)
        };
        let agent_role = self
            .chip_with_menu(
                Menu::Agent,
                role_button,
                picks,
                s.can_compact,
                t,
                window,
                cx,
            )
            .when(!wrap && default_role, gpui::Styled::flex_none);
        // The Claude account the chat runs on, once there is more than one to pick from.
        let account = account_name.map(|name| {
            let button = chip(
                "account",
                format!("Account: {name}"),
                icon(IconName::Key, 14.).into_any_element(),
                name,
                dense,
                t,
                cx,
            )
            .flex_shrink(1.);
            self.chip_with_menu(Menu::Account, button, picks, s.can_compact, t, window, cx)
        });
        let context = self.context_trigger(s, t, window, cx);
        let (access, access_icon) = s.access;
        let icon_only_access = ultra_tight || (tight && (s.busy || has_tasks));
        let access_aria = format!("Access: {access}");
        let access_button = if icon_only_access {
            trigger(
                "access",
                access_aria.clone(),
                div().child(icon(access_icon, 14.).flex_none()).child(
                    icon(IconName::CaretDown, 12.)
                        .flex_none()
                        .text_color(t.text_muted),
                ),
                dense,
                t,
                cx,
            )
            .tooltip(access_aria)
        } else {
            trigger(
                "access",
                access_aria,
                div()
                    .child(icon(access_icon, 14.).flex_none())
                    .child(div().min_w_0().max_w_32().truncate().child(access))
                    .child(
                        icon(IconName::CaretDown, if dense { 12. } else { 14. })
                            .flex_none()
                            .text_color(t.text_muted),
                    ),
                dense,
                t,
                cx,
            )
            .flex_shrink(1.)
        };
        let access = self.chip_with_menu(
            Menu::Access,
            access_button,
            picks,
            s.can_compact,
            t,
            window,
            cx,
        );
        let stoppable = s.busy || s.goal_open;
        if stoppable && !self.motion.was_busy {
            self.motion.stop_seq = self.motion.stop_seq.wrapping_add(1);
        }
        self.motion.was_busy = stoppable;
        let stop = stoppable.then(|| {
            let compacting = s.compacting;
            let (bg, hover) = (
                t.bg_selected_muted,
                if compacting {
                    t.bg_selected_muted
                } else {
                    t.bg_hover
                },
            );
            let label = if compacting {
                "Compacting context. Wait for it to finish"
            } else if s.working {
                "Stop the reply"
            } else if s.goal_open {
                "Stop the goal"
            } else {
                "Stop background commands"
            };
            let fg = if compacting { t.text_subtle } else { t.text };
            let look = ButtonCustomVariant::new(cx)
                .foreground(fg)
                .hover(hover)
                .active(hover);
            div()
                .relative()
                .flex_none()
                .child(
                    patchwork_ui::button("stop")
                        .custom(look)
                        .disabled(compacting)
                        .accessibility_label(label)
                        .size(px(DISC))
                        .tooltip(label)
                        .p_0()
                        .rounded_full()
                        .bg(bg)
                        .text_color(fg)
                        .child(icon(IconName::Stop, 16.))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            if !compacting {
                                cx.emit(crate::chat::host::ChatEvent::Stop);
                            }
                        })),
                )
                .with_animation(
                    ("composer-stop-in", self.motion.stop_seq),
                    Animation::new(CONTROL_ENTER).with_easing(ease_out_quint()),
                    |el, d| el.opacity(d).top(px(4. * (1. - d))),
                )
        });
        let send = self.send_controls(s, t, window, cx);
        let draft_count = (!dense && !s.working && !has_tasks && s.draft_words > 0).then(|| {
            let word_label = if s.draft_words == 1 { "word" } else { "words" };
            div()
                .flex_none()
                .px_1p5()
                .text_size(px(fs_xs()))
                .text_color(t.text_muted)
                .font_features(tabular_figures())
                .child(format!("{} {word_label}", s.draft_words))
        });
        let compact_vertical = s.compact_layout || tight;
        div()
            .id("composer-controls")
            .role(Role::Toolbar)
            .aria_label("Composer controls")
            .w_full()
            .min_w_0()
            .flex()
            .when(wrap, gpui::Styled::flex_wrap)
            .items_center()
            .justify_between()
            .gap_x_1()
            .when(dense, |d| d.gap_y_0p5().px_1p5())
            .when(!dense, |d| d.gap_y_1().px_2())
            .when(compact_vertical, |d| d.pt_0p5().pb_1())
            .when(!compact_vertical, |d| d.pt_1().pb_2())
            .child(
                div()
                    .when(!wrap, gpui::Styled::flex_1)
                    .min_w_0()
                    .when(wrap, gpui::Styled::max_w_full)
                    .flex()
                    .items_center()
                    .when(dense, gpui::Styled::gap_x_0p5)
                    .child(attach)
                    .child(model)
                    .child(agent_role)
                    .children(account),
            )
            .child(
                div()
                    .when(!wrap, gpui::Styled::flex_none)
                    .when(wrap, |d| {
                        d.ml_auto().min_w_0().max_w_full().flex_wrap().justify_end()
                    })
                    .flex()
                    .items_center()
                    .gap_0p5()
                    .children(draft_count)
                    .children(tasks)
                    .child(context)
                    .child(access)
                    .children(stop)
                    .children(send),
            )
    }

    /// How full the context is, as the web's ring and count, opening the Compact menu.
    fn context_trigger(
        &mut self,
        s: &FooterState,
        t: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Popup {
        let compact = &s.compact;
        let dense = s.width.is_dense();
        let button = match &s.context {
            Some((used, tokens, detail)) => trigger(
                "compact",
                format!("{detail}. Compact at: {compact}"),
                div()
                    .child(fill_ring(*used, t))
                    .child(patchwork_ui::text::format_tokens(*tokens)),
                dense,
                t,
                cx,
            )
            .tooltip(detail.clone())
            .h(px(DISC))
            .when(dense, gpui::Styled::px_1p5)
            .when(!dense, gpui::Styled::px_2)
            .text_color(t.text_muted),
            None => chip(
                "compact",
                format!("Context usage unavailable. Compact at {compact}"),
                icon(IconName::ArrowsInSimple, 14.).into_any_element(),
                compact.clone(),
                dense,
                t,
                cx,
            )
            .tooltip(format!("Context usage unavailable. Compact at {compact}")),
        };
        self.chip_with_menu(
            Menu::Compact,
            button,
            &s.picks,
            s.can_compact,
            t,
            window,
            cx,
        )
    }

    /// The round send button, and while a turn runs the caret choosing whether it queues or
    /// steers, which the web's lacks. None when a turn runs and there is nothing to send.
    fn send_controls(
        &mut self,
        s: &FooterState,
        t: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        #[cfg(feature = "voice")]
        if self
            .voice
            .as_ref()
            .is_some_and(|v| !v.installing() || self.editor.read(cx).content.is_empty())
            || self.voice_offer.is_some()
            || (AppState::get(cx).settings.voice.enabled
                && s.empty
                && self.editor.read(cx).content.is_empty()
                && !s.answering
                && !s.busy
                && !s.goal_open
                && !s.folder_missing
                && self.host.picks_project(cx)
                && !self.host.has_queued(cx))
        {
            return Some(self.voice_button(t, cx));
        }
        if self.handoffs.holding() {
            return Some(self.waiting_button(t, cx));
        }
        let shown = s.answering || !(s.working && s.empty);
        if shown && !self.motion.was_send_shown {
            self.motion.send_show_seq = self.motion.send_show_seq.wrapping_add(1);
        }
        self.motion.was_send_shown = shown;
        if !shown {
            self.motion.was_split_mode = false;
            return None;
        }
        let label = if s.answering {
            "Send answer"
        } else if !s.working {
            "Send message"
        } else if s.queue_next {
            "Queue message"
        } else {
            "Steer message"
        };
        let blocked = s.folder_missing || s.empty || self.generating_handoff(cx);
        let split = s.working && !s.answering;
        let show_mode = split && !s.empty;
        if show_mode && !self.motion.was_split_mode {
            self.motion.send_mode_seq = self.motion.send_mode_seq.wrapping_add(1);
        }
        self.motion.was_split_mode = show_mode;
        let (fill, glyph) = (t.text, t.bg_editor);
        // The text's colour with the editor's on it, a shade lighter on hover; faint while there
        // is nothing to send.
        let look = ButtonCustomVariant::new(cx)
            .foreground(glyph)
            .hover(fill.opacity(0.9))
            .active(fill.opacity(0.9));
        let glyph_el = div()
            .relative()
            .flex()
            .items_center()
            .justify_center()
            .child(icon(IconName::ArrowUp, 16.));
        let glyph_el = div()
            .relative()
            .flex()
            .items_center()
            .justify_center()
            .child(glyph_el)
            .with_animation(
                "composer-send-glyph-send",
                Animation::new(CONTROL_ENTER).with_easing(ease_out_quint()),
                |el, d| el.opacity(d).top(px(3. * (1. - d))),
            );
        let disc = patchwork_ui::button("send")
            .custom(look)
            .accessibility_label(label)
            .disabled(blocked)
            .tooltip(if split && self.host.has_queued(cx) {
                "Ctrl+Enter steers with the first queued message"
            } else if split && s.queue_next {
                "Enter queues this message. Ctrl+Enter steers now"
            } else if split {
                "Enter steers now. Ctrl+Enter queues this message"
            } else {
                label
            })
            .h(px(DISC))
            .rounded(px(0.))
            .map(|b| {
                if split && s.width.is_dense() {
                    b.pl_1p5().pr_1().rounded_l_full()
                } else if split {
                    b.pl_2().pr_1().rounded_l_full()
                } else {
                    b.w(px(DISC)).px_0().rounded_full()
                }
            })
            .map(|b| {
                if blocked {
                    b.bg(t.bg_selected_muted).text_color(t.text_subtle)
                } else {
                    b.bg(fill).text_color(glyph)
                }
            })
            .on_click(cx.listener(|this, _, window, cx| this.send(false, window, cx)))
            .map(|button| {
                if split {
                    button.label(if s.queue_next { "Queue" } else { "Steer" })
                } else {
                    button.child(glyph_el)
                }
            });
        let mode = show_mode.then(|| {
            let hover = fill.opacity(0.9);
            let look = ButtonCustomVariant::new(cx)
                .foreground(glyph)
                .hover(hover)
                .active(hover);
            let caret = patchwork_ui::button("send-mode")
                .custom(look)
                .accessibility_label("Choose queue or steer")
                .tooltip("Choose queue or steer")
                .h(px(DISC))
                .w(px(22.))
                .px_0()
                .flex_none()
                .rounded(px(0.))
                .rounded_r_full()
                .bg(fill)
                .text_color(glyph)
                .child(icon(IconName::CaretDown, 12.));
            let popup =
                self.chip_with_menu(Menu::Send, caret, &s.picks, s.can_compact, t, window, cx);
            div()
                .flex_none()
                .overflow_hidden()
                .child(popup)
                .with_animation(
                    ("composer-send-mode-in", self.motion.send_mode_seq),
                    Animation::new(CONTROL_ENTER).with_easing(ease_out_quint()),
                    |el, d| el.w(px(22. * d)).opacity(d),
                )
        });
        let group = div()
            .relative()
            .ml_1()
            .flex()
            .flex_none()
            .items_center()
            .text_size(px(if s.width.is_dense() { fs_sm() } else { fs_md() }))
            .child(disc)
            .children(mode);
        if self.motion.send_show_seq > 1 {
            Some(
                group
                    .with_animation(
                        ("composer-send-in", self.motion.send_show_seq),
                        Animation::new(CONTROL_ENTER).with_easing(ease_out_quint()),
                        |el, d| el.opacity(d).top(px(4. * (1. - d))),
                    )
                    .into_any_element(),
            )
        } else {
            Some(group.into_any_element())
        }
    }
}

impl Composer {
    /// The send button while a message waits for its handoffs: a spinner, which gives the
    /// message back when pressed.
    fn waiting_button(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let label = "Waiting for handoff. Press to keep editing";
        let look = ButtonCustomVariant::new(cx)
            .foreground(t.text)
            .hover(t.bg_hover)
            .active(t.bg_hover);
        div()
            .relative()
            .ml_1()
            .flex_none()
            .child(
                patchwork_ui::button("send-waiting")
                    .custom(look)
                    .accessibility_label("Waiting for handoff")
                    .tooltip(label)
                    .size(px(DISC))
                    .p_0()
                    .rounded_full()
                    .bg(t.bg_selected_muted)
                    .text_color(t.text)
                    .child(quilt::Spinner::new().color(t.text_muted))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.release_held(cx);
                    })),
            )
            .into_any_element()
    }
}

pub(super) fn model_trigger(
    agent: patchwork_domain::provider::AgentKind,
    model: Option<&str>,
    label: &str,
    effort: Option<&str>,
    t: &Theme,
    cx: &gpui::App,
) -> quilt::button::Button {
    model_trigger_sized(agent, model, label, effort, false, true, t, cx)
}

#[expect(
    clippy::too_many_arguments,
    reason = "each argument is a separate piece of the model chip and its narrow-pane density"
)]
fn model_trigger_sized(
    agent: patchwork_domain::provider::AgentKind,
    model: Option<&str>,
    label: &str,
    effort: Option<&str>,
    dense: bool,
    show_effort: bool,
    t: &Theme,
    cx: &gpui::App,
) -> quilt::button::Button {
    let mut aria = format!("Choose model: {label}");
    if let Some(effort) = effort {
        aria = format!("{aria}, effort {effort}");
    }
    let row = div()
        .child(div().flex_none().child(agent_logo(agent, model, 14.)))
        .child(
            div()
                .min_w_0()
                .max_w(px(180.))
                .truncate()
                .child(label.to_owned()),
        )
        .children(
            show_effort
                .then_some(effort)
                .flatten()
                .map(str::to_owned)
                .map(|effort| div().flex_none().text_color(t.text_muted).child(effort)),
        )
        .child(
            icon(IconName::CaretDown, 12.)
                .flex_none()
                .text_color(t.text_muted),
        );
    let button = trigger("model", aria, row, dense, t, cx).flex_shrink(1.);
    if !show_effort || dense || label.len() > 16 {
        let tip = match effort {
            Some(effort) => format!("{label} ({effort})"),
            None => label.to_owned(),
        };
        button.tooltip(tip)
    } else {
        button
    }
}
