//! Settings → General, its chat sections: the agent a new chat starts with, how a chat is answered and steered, how many steps and tokens a turn of
//! Patchwork's own agent may take, what a launch does with replies the last session cut off, and
//! whether a task opens in the open tab or a new one.

use gpui::{AnyElement, Window, prelude::*};
use patchwork_client::local::core::settings::{ResumeAtLaunch, Settings};

use crate::settings::SettingsDialog;
use crate::settings::controls::{Section, segmented, switch_row, token_row};
use patchwork_ui::theme;
use patchwork_ui::icons::IconName;
use quilt::{Disableable as _, Sizable as _, button::ButtonVariants as _};

const RESUMES: [(ResumeAtLaunch, &str); 3] = [
    (ResumeAtLaunch::Always, "Always"),
    (ResumeAtLaunch::Ask, "Ask"),
    (ResumeAtLaunch::Never, "Never"),
];

/// Where an opened task shows: in the open task's tab, or in a tab of its own.
const TAB_CHOICES: [(bool, &str); 2] = [(false, "Current tab"), (true, "New tab")];
const COMPOSER_WIDTH_CHOICES: [(bool, &str); 2] = [(false, "Standard"), (true, "Wide")];
const COMPOSER_DENSITY_CHOICES: [(bool, &str); 2] = [(false, "Comfortable"), (true, "Compact")];

/// The tool step limits a turn of Patchwork's own agent can have, with 0 for unlimited.
const STEP_LIMITS: [(u32, &str); 5] = [
    (32, "32"),
    (64, "64"),
    (128, "128"),
    (256, "256"),
    (0, "Unlimited"),
];

/// The token limits a turn of Patchwork's own agent can have, with 0 for none.
const TOKEN_LIMITS: [(u64, &str); 5] = [
    (0, "Off"),
    (1_000_000, "1M"),
    (5_000_000, "5M"),
    (20_000_000, "20M"),
    (50_000_000, "50M"),
];

/// The switches of the pane: their id, their title, whether each is on, and how to set it.
type Flag = (
    &'static str,
    &'static str,
    fn(&Settings) -> bool,
    fn(&mut Settings, bool),
);
const FLAGS: [Flag; 10] = [
    (
        "allow-concurrent-agents",
        "Allow concurrent agents in the same folder",
        |s| s.allow_concurrent_agents,
        |s, on| s.allow_concurrent_agents = on,
    ),
    (
        "show-thoughts",
        "Show thoughts",
        |s| s.show_thoughts,
        |s, on| s.show_thoughts = on,
    ),
    (
        "compact-tools",
        "Compact tool activity",
        |s| s.compact_tools,
        |s, on| s.compact_tools = on,
    ),
    (
        "copy-as-plain-text",
        "Copy as plain text",
        |s| s.copy_as_plain_text,
        |s, on| s.copy_as_plain_text = on,
    ),
    (
        "keep-finished-tasks",
        "Keep task list open when done",
        |s| s.keep_finished_tasks,
        |s, on| s.keep_finished_tasks = on,
    ),
    (
        "confirm-answers",
        "Click answers twice to send",
        |s| s.confirm_answers,
        |s, on| s.confirm_answers = on,
    ),
    (
        "steer-while-working",
        "Enter steers a running reply",
        |s| s.steer_while_working,
        |s, on| s.steer_while_working = on,
    ),
    (
        "granular-chats",
        "Orchestration",
        |s| s.granular_chats,
        |s, on| s.granular_chats = on,
    ),
    (
        "chat-tools",
        "Agents can start and message chats",
        |s| !s.chat_tools_off,
        |s, on| s.chat_tools_off = !on,
    ),
    (
        "show-usage",
        "Show token usage bar",
        |s| s.tokens.show_usage,
        |s, on| s.tokens.show_usage = on,
    ),
];

/// The ids of the switches the Transcript section holds; the rest are about the agent.
const TRANSCRIPT: [&str; 7] = [
    "show-thoughts",
    "compact-tools",
    "copy-as-plain-text",
    "confirm-answers",
    "steer-while-working",
    "granular-chats",
    "show-usage",
];

/// The chat sections of the General page: what a new chat starts with, what the transcript
/// shows, and how far an agent may go on its own.
pub fn sections(
    d: &mut SettingsDialog,
    window: &mut Window,
    cx: &mut Context<SettingsDialog>,
) -> Vec<AnyElement> {
    let t = *theme(cx);
    let default = (!d.settings.agents.is_empty())
        .then(|| token_row("Default agent", &t).child(d.default_picker(window, cx)));
    let s = &d.settings;
    let (mut transcript, mut agent) = (Vec::new(), Vec::new());
    for &(id, title, get, set) in &FLAGS {
        let row = switch_row(
            id,
            title,
            get(s),
            move |d, on, cx| d.update(|s| set(s, on), cx),
            cx,
        );
        if TRANSCRIPT.contains(&id) {
            transcript.push(row);
        } else {
            agent.push(row);
        }
    }
    let window_section = Section::new("Window").child(switch_row(
        "close-to-tray",
        "Close to systray",
        s.close_to_tray,
        |d, on, cx| {
            d.update(|s| s.close_to_tray = on, cx);
            crate::sync_close_to_tray(on, cx);
        },
        cx,
    ));
    let new_chats =
        Section::new("New chats")
            .children(default)
            .child(token_row("Open tasks in", &t).child(segmented(
                "tasks-in-new-tab",
                "Open tasks in",
                s.tasks_in_new_tab,
                &TAB_CHOICES,
                &t,
                |d, new_tab, cx| d.update(|s| s.tasks_in_new_tab = new_tab, cx),
                cx,
            )));
    let minutes = s.reply_idle_minutes;
    let adjust = |id, label, icon, value: Option<u32>| {
        patchwork_ui::button(id)
            .ghost()
            .xsmall()
            .icon(icon)
            .accessibility_label(label)
            .disabled(value.is_none())
            .when_some(value, |button, value| {
                button.on_click(cx.listener(move |d, _, _, cx| {
                    d.update(|s| s.reply_idle_minutes = value, cx);
                }))
            })
    };
    let timeout = token_row("Reply idle timeout", &t).child(
        gpui::div()
            .flex()
            .items_center()
            .gap_2()
            .child(adjust(
                "idle-minus",
                "Decrease idle timeout",
                IconName::Minus,
                minutes.checked_sub(1),
            ))
            .child(if minutes == 0 {
                "Off".to_owned()
            } else {
                format!("{minutes} min")
            })
            .child(adjust(
                "idle-plus",
                "Increase idle timeout",
                IconName::Plus,
                minutes.checked_add(1),
            ))
            .child(
                patchwork_ui::button("idle-none")
                    .ghost()
                    .small()
                    .label("None")
                    .disabled(minutes == 0)
                    .on_click(
                        cx.listener(|d, _, _, cx| d.update(|s| s.reply_idle_minutes = 0, cx)),
                    ),
            ),
    );
    let agent = Section::new("Agents")
        .child(timeout)
        .children(agent)
        .child(token_row("Tool step limit", &t).child(segmented(
            "step-limit",
            "Tool step limit",
            s.turn_step_limit,
            &STEP_LIMITS,
            &t,
            |d, limit, cx| d.update(|s| s.turn_step_limit = limit, cx),
            cx,
        )))
        .child(token_row("Token limit per turn", &t).child(segmented(
            "token-limit",
            "Token limit per turn",
            s.turn_token_limit,
            &TOKEN_LIMITS,
            &t,
            |d, limit, cx| d.update(|s| s.turn_token_limit = limit, cx),
            cx,
        )))
        .child(
            token_row("Resume interrupted replies at launch", &t).child(segmented(
                "resume-at-launch",
                "Resume interrupted replies at launch",
                s.resume_at_launch,
                &RESUMES,
                &t,
                |d, resume, cx| d.update(|s| s.resume_at_launch = resume, cx),
                cx,
            )),
        );
    let composer = Section::new("Composer")
        .child(token_row("Composer width", &t).child(segmented(
            "composer-width",
            "Composer width",
            s.composer_wide,
            &COMPOSER_WIDTH_CHOICES,
            &t,
            |d, wide, cx| d.update(|s| s.composer_wide = wide, cx),
            cx,
        )))
        .child(token_row("Composer density", &t).child(segmented(
            "composer-density",
            "Composer density",
            s.composer_compact,
            &COMPOSER_DENSITY_CHOICES,
            &t,
            |d, compact, cx| d.update(|s| s.composer_compact = compact, cx),
            cx,
        )));
    vec![
        window_section.into_any_element(),
        new_chats.into_any_element(),
        composer.into_any_element(),
        Section::new("Transcript")
            .children(transcript)
            .into_any_element(),
        agent.into_any_element(),
    ]
}
