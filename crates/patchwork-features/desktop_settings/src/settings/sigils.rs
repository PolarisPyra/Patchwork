//! Settings → Shortcuts → Sigils: the character that opens each of
//! the composer's menus. Clicking one takes the next symbol typed as its new one.

// Rust guideline compliant 2026-11-28

use gpui::{AnyElement, KeyDownEvent, SharedString, div, prelude::*, px};

use crate::settings::SettingsDialog;
use patchwork_design_theme::chat::{
    sigils::SIGIL_KINDS, sigils::STATE_KEY, sigils::Sigils, sigils::default_sigil, sigils::to_saved,
};
use patchwork_design_theme::icons::IconName;
use patchwork_design_theme::{fs_sm, radius_sm, Theme};
use gpui::component::Selectable as _;
use gpui::component::button::{ButtonCustomVariant, ButtonVariants as _};
use patchwork_design_theme::icons::icon;

pub const SIGILS_PAGE: &str = "Sigils";

impl SettingsDialog {
    #[must_use]
    pub fn sigils(&self, cx: &Context<Self>) -> Sigils {
        cx.try_global::<Sigils>().cloned().unwrap_or_default()
    }

    pub fn save_sigils(&mut self, sigils: Sigils, cx: &mut Context<Self>) {
        // The page's alert says when the save failed, as it does for the other settings; the
        // menus still take the new sigil for this run.
        self.error = sigil_save_error(self.core.set_state(STATE_KEY, &to_saved(&sigils)));
        cx.set_global(sigils);
        cx.notify();
    }

    /// Takes the symbol typed while a sigil is being recorded. True when one is.
    pub fn record_sigil(&mut self, e: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let Some(kind) = self.shortcuts.recording_sigil else {
            return false;
        };
        if e.keystroke.key == "escape" {
            self.shortcuts.recording_sigil = None;
            cx.notify();
            return true;
        }
        let typed = e.keystroke.key_char.as_deref().unwrap_or(&e.keystroke.key);
        let mut chars = typed.chars();
        let (Some(c), None) = (chars.next(), chars.next()) else {
            return true;
        };
        let sigils = self.sigils(cx);
        if let Some(problem) = sigils.problem(kind, c) {
            self.shortcuts.refused = Some(problem);
        } else {
            self.shortcuts.recording_sigil = None;
            self.save_sigils(sigils.with(kind, c), cx);
        }
        cx.notify();
        true
    }
}

/// The sigil rows to show: all of them on their page, or the ones a search matches.
pub fn rows(
    d: &SettingsDialog,
    page: &str,
    query: &str,
    t: &Theme,
    cx: &mut Context<SettingsDialog>,
) -> Vec<AnyElement> {
    let sigils = d.sigils(cx);
    let (hover, muted, fg) = (t.bg_hover, t.text_muted, t.text);
    SIGIL_KINDS
        .iter()
        .filter(|&&(kind, _, title)| {
            if query.is_empty() {
                page == SIGILS_PAGE
            } else {
                title.to_lowercase().contains(query)
                    || SIGILS_PAGE.to_lowercase().contains(query)
                    || sigils.of(kind).to_string() == query
            }
        })
        .map(|&(kind, key, title)| {
            let recording = d.shortcuts.recording_sigil == Some(kind);
            let changed = sigils.of(kind) != default_sigil(kind);
            div()
                .border_b_1()
                .border_color(t.border)
                .py_1p5()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(div().min_w_0().flex_1().text_color(fg).child(title))
                        .when(changed && !recording, |r| {
                            r.child(
                                patchwork_design_theme::button(SharedString::from(format!(
                                    "reset-sigil-{key}"
                                )))
                                .ghost()
                                .accessibility_label(format!("Reset sigil for {title}"))
                                .size_6()
                                .p_0()
                                .rounded(px(radius_sm()))
                                .text_color(muted)
                                .child(icon(IconName::ArrowCounterClockwise, 12.))
                                .on_click(cx.listener(
                                    move |d, _, _, cx| {
                                        let next = d.sigils(cx).reset(kind);
                                        d.save_sigils(next, cx);
                                    },
                                )),
                            )
                        })
                        .child(
                            patchwork_design_theme::button(SharedString::from(format!(
                                "change-sigil-{key}"
                            )))
                            .custom(
                                ButtonCustomVariant::new(cx)
                                    .foreground(fg)
                                    .hover(hover)
                                    .active(hover),
                            )
                            .accessibility_label(format!("Change sigil for {title}"))
                            .selected(recording)
                            .h_auto()
                            .rounded(px(radius_sm()))
                            .border_1()
                            .px_2()
                            .py_1()
                            .map(|b| {
                                if recording {
                                    b.border_color(t.accent).bg(t.bg_accent_soft)
                                } else {
                                    b.border_color(gpui::transparent_black())
                                }
                            })
                            .map(|b| {
                                if recording {
                                    b.child(
                                        div()
                                            .text_size(px(fs_sm()))
                                            .text_color(t.accent_text)
                                            .child("Type a symbol…"),
                                    )
                                } else {
                                    b.child(super::shortcuts::kbd(&[sigils.of(kind).to_string()]))
                                }
                            })
                            .on_click(cx.listener(
                                move |d, _, window, cx| {
                                    d.shortcuts.refused = None;
                                    d.shortcuts.recording = None;
                                    d.shortcuts.recording_sigil =
                                        if d.shortcuts.recording_sigil == Some(kind) {
                                            None
                                        } else {
                                            Some(kind)
                                        };
                                    window.focus(&d.focus, cx);
                                    cx.notify();
                                },
                            )),
                        ),
                )
                .when(recording, |r| {
                    r.children(d.shortcuts.refused.clone().map(|e| {
                        div()
                            .id("sigil-refused")
                            .role(gpui::Role::Alert)
                            .mt_0p5()
                            .text_right()
                            .text_size(px(fs_sm()))
                            .text_color(t.danger)
                            .child(e)
                    }))
                })
                .into_any_element()
        })
        .collect()
}

/// The page alert's text for a sigil save, or `None` when it saved.
fn sigil_save_error<E: std::fmt::Display>(saved: Result<(), E>) -> Option<String> {
    saved.err().map(|e| {
        log::warn!(error:% = e; "could not save the sigils: {{error}}");
        format!("Couldn't save the sigils. They apply until Patchwork restarts. {e}")
    })
}

#[cfg(test)]
mod tests {
    use super::sigil_save_error;

    #[test]
    fn a_failed_sigil_save_reads_as_an_error() {
        let shown = sigil_save_error(Err("disk full")).unwrap();
        assert!(shown.starts_with("Couldn't save the sigils."));
        assert!(shown.ends_with("disk full"));
    }

    #[test]
    fn a_saved_sigil_clears_the_error() {
        assert_eq!(sigil_save_error::<&str>(Ok(())), None);
    }
}
