//! A chat carried on in its agent's own CLI.
//!
//! "Continue in terminal" resumes its session in a terminal tab, and while it is there a strip
//! above the composer offers to bring it back, which reads the turns taken in the CLI into the
//! chat.
//!
//! Sending a message brings it back as well.

use crate::window::Workspace;
use patchwork_client::AppState;
use std::sync::Arc;

use gpui::{Div, div, prelude::*, px};
use patchwork_ui::icons::IconName;
use patchwork_ui::{Theme, fs_xs};

use super::goal_bar::strip_action;
use super::notice_strip;

impl Workspace {
    pub(crate) fn bring_back_from_cli(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.chat.as_ref().map(|c| c.id.clone()) else {
            return;
        };
        let core = Arc::clone(&self.core);
        let chat = id.clone();
        patchwork_ui::tasks::off_thread(
            cx,
            move || core.bring_back_from_cli(&chat),
            move |this, back, cx| {
                match back {
                    Ok(_) => {
                        this.in_cli.remove(&id);
                    }
                    Err(e) => AppState::set_error(cx, Some(e.to_string())),
                }
                this.reload(cx);
            },
        );
    }
}

/// The strip above the composer while the open chat is carried on in a terminal.
pub fn in_terminal(w: &Workspace, t: &Theme, cx: &mut Context<Workspace>) -> Option<Div> {
    let chat = w.chat.as_ref().filter(|c| w.in_cli.contains(&c.id))?;
    let cli = if chat.agent == patchwork_client::local::core::provider::AgentKind::Codex {
        "Codex"
    } else {
        "Claude Code"
    };
    Some(notice_strip(
        "in-terminal",
        IconName::Terminal,
        format!("Continued in {cli}"),
        div()
            .flex_1()
            .min_w_0()
            .truncate()
            .text_size(px(fs_xs()))
            .text_color(t.text_subtle)
            .child("Exit it in the terminal, then bring the chat back here"),
        strip_action("bring-back-from-cli", "Bring back", t)
            .on_click(cx.listener(|w, _, _, cx| w.bring_back_from_cli(cx))),
        t,
    ))
}
