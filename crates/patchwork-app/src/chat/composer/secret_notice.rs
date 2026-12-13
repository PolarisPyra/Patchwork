use gpui::{Div, Role, Stateful, div, prelude::*, px};
use patchwork_domain::secrets::{detect_secrets, redact_secrets};
use patchwork_ui::icons::{IconName, icon};
use patchwork_ui::{Theme, fs_sm, radius};

use super::Composer;

impl Composer {
    pub(super) fn secret_notice(&self, t: &Theme, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let draft = self.editor.read(cx).content.clone();
        if self.dismissed_secret_text.as_deref() == Some(draft.as_str()) {
            return None;
        }
        let matches = detect_secrets(&draft);
        if matches.is_empty() {
            return None;
        }
        let summary = if matches.len() == 1 {
            format!("Possible credential in draft ({})", matches[0].label)
        } else {
            format!("Possible credentials in draft ({} detected)", matches.len())
        };
        let dismiss_text = draft;
        Some(
            div()
                .id("composer-secret-notice")
                .role(Role::Status)
                .mb_1p5()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .px_3()
                .py_1p5()
                .rounded(px(radius()))
                .bg(t.bg_panel)
                .text_size(px(fs_sm()))
                .child(
                    icon(IconName::Warning, 14.)
                        .flex_none()
                        .text_color(t.warning),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .whitespace_normal()
                        .text_color(t.text)
                        .child(summary),
                )
                .child(
                    patchwork_ui::action_button("redact-draft-secrets")
                        .label("Redact")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.redact_draft_secrets(cx);
                        })),
                )
                .child(
                    patchwork_ui::action_button("dismiss-secret-notice")
                        .label("Dismiss")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.dismissed_secret_text = Some(dismiss_text.clone());
                            cx.notify();
                        })),
                ),
        )
    }

    fn redact_draft_secrets(&mut self, cx: &mut Context<Self>) {
        let current = self.editor.read(cx).content.clone();
        let redacted = redact_secrets(&current);
        if redacted != current {
            self.editor.update(cx, |ed, cx| ed.set_text(&redacted, cx));
        }
        self.dismissed_secret_text = None;
        cx.notify();
    }
}
