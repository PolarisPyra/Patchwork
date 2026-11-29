//! The commit box with its button and menu, and the pull request bar under it.

// Rust guideline compliant 2026-10-09

use gpui::component::Sizable as _;
use gpui::component::Disableable as _;
use gpui::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui::component::input::Textarea;
use gpui::component::spinner::Spinner;
use gpui::{ClickEvent, Div, Role, SharedString, Stateful, WeakEntity, div, prelude::*, px};
use patchwork_client::local::core::source_control::{CommitOptions, PullRequest, RepoAction};

use gpui::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use patchwork_design_icons::IconName;
use patchwork_design_theme::{fs_md, fs_sm, radius_sm, Theme};

use patchwork_design_icons::icon;
use super::file_groups::group_button;
use super::git_status::{ChangesView, GitAction, git_actions, operation_title};
use patchwork_client::local::core::source_control::Operation;

impl ChangesView {
    /// The commit message box and the Commit button with its menu (`CommitBox`).
    pub(super) fn commit_box(&self, has_changes: bool, t: &Theme, cx: &mut Context<Self>) -> Div {
        let ((primary, primary_label), menu) = git_actions(self.sync.as_ref(), has_changes);
        let busy = self.busy.is_some();
        let lead_icon = if primary_label == "Publish branch" {
            IconName::CloudArrowUp
        } else {
            match primary {
                Some(GitAction::Push) => IconName::ArrowUp,
                Some(GitAction::Pull) => IconName::ArrowDown,
                Some(GitAction::OpenPr | GitAction::ViewPr) => IconName::GitPullRequest,
                Some(GitAction::Sync) => IconName::ArrowsClockwise,
                _ => IconName::Check,
            }
        };
        let open_link = ButtonCustomVariant::new(cx).foreground(t.accent_text);
        let primary_enabled = primary.is_some() && !busy;
        let menu_enabled = self.sync.is_some() && !busy;
        let operation = self.sync.as_ref().and_then(|s| s.operation);
        let pr_number = self
            .sync
            .as_ref()
            .and_then(|s| s.pull_request.as_ref())
            .map(|p| p.number);
        let write_enabled = has_changes && !busy;
        let entity = cx.entity().downgrade();
        div()
            .flex()
            .flex_col()
            .gap_2()
            .px_2()
            .pt_1()
            .pb_2()
            .when_some(operation, |d, operation| {
                d.child(
                    div()
                        .id("operation")
                        .role(Role::Status)
                        .px_0p5()
                        .text_size(px(fs_sm()))
                        .text_color(t.warning)
                        .child(format!("{} in progress", operation_title(operation))),
                )
            })
            .children(self.ask_field(t, cx))
            .child(
                // The kit's textarea draws its own border, fill and focus ring; the right
                // padding keeps the text clear of the button over its corner.
                div()
                    .relative()
                    .child(
                        Textarea::new(&self.message)
                            .aria_label("Commit message")
                            .w_full()
                            .pr_7()
                            .text_size(px(fs_md())),
                    )
                    // The hint, wrapped, over the empty box: inside the kit's 1px border and
                    // medium input padding, and clear of the button.
                    .when(self.message_text(cx).is_empty(), |d| {
                        d.child(
                            div()
                                .absolute()
                                .top(px(9.))
                                .left(px(11.))
                                .right_7()
                                .text_size(px(fs_md()))
                                .line_height(gpui::rems(1.25))
                                .text_color(t.text_subtle)
                                .child(self.message_hint.clone()),
                        )
                    })
                    .child(
                        Button::new("write-message")
                            .ghost()
                            .xsmall()
                            .icon(IconName::Sparkle)
                            .accessibility_label("Write commit message")
                            .tooltip("Write commit message")
                            .disabled(!write_enabled)
                            .absolute()
                            .top_0p5()
                            .right_0p5()
                            .on_click(cx.listener(|this, _, _, cx| this.write_message(cx))),
                    ),
            )
            .child(
                div()
                    .h_7()
                    .flex()
                    .child(
                        Button::new("commit")
                            .primary()
                            .accessibility_label(
                                self.busy.clone().unwrap_or_else(|| primary_label.clone()),
                            )
                            .disabled(!primary_enabled)
                            .when(!primary_enabled, |b| b.opacity(0.5))
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .rounded(px(0.))
                            .rounded_l(px(radius_sm()))
                            .bg(t.accent)
                            .px_2()
                            .text_color(t.text_on_accent)
                            .child(
                                div()
                                    .min_w_0()
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .text_size(px(fs_md()))
                                    .child(if busy {
                                        Spinner::new()
                                            .icon(gpui::component::IconName::LoaderCircle)
                                            .with_size(gpui::px(12.))
                                            .color(t.text_on_accent)
                                            .into_any_element()
                                    } else {
                                        icon(lead_icon, 14.).into_any_element()
                                    })
                                    .child(
                                        div()
                                            .truncate()
                                            .child(self.busy.clone().unwrap_or(primary_label)),
                                    ),
                            )
                            .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                                if let Some(action) = primary.filter(|_| primary_enabled) {
                                    this.start(action, e.position(), window, cx);
                                }
                            })),
                    )
                    .child(
                        Button::new("commit-actions")
                            .primary()
                            .accessibility_label("More actions")
                            .tooltip("More actions")
                            .disabled(!menu_enabled)
                            .when(!menu_enabled, |b| b.opacity(0.5))
                            .h_7()
                            .w_6()
                            .p_0()
                            .rounded(px(0.))
                            .rounded_r(px(radius_sm()))
                            .border_l_1()
                            .border_color(gpui::black().opacity(0.2))
                            .bg(t.accent)
                            .text_color(t.text_on_accent)
                            .child(icon(IconName::CaretDown, 12.))
                            .dropdown_menu_with_anchor(gpui::Anchor::TopRight, move |m, _, _| {
                                commit_action_items(&entity, &menu, pr_number, operation)
                                    .into_iter()
                                    .fold(m.min_w(px(180.)), PopupMenu::item)
                            }),
                    ),
            )
            .when_some(self.result.clone(), move |d, (text, pr)| {
                d.child(
                    div()
                        .id("commit-result")
                        .role(Role::Status)
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .px_0p5()
                        .text_size(px(fs_sm()))
                        .text_color(t.text_muted)
                        .child(div().min_w_0().truncate().child(text))
                        .when_some(pr, |d, pr| {
                            d.child(
                                Button::new("open-pr")
                                    .custom(open_link)
                                    .accessibility_label("Open")
                                    .h_auto()
                                    .p_0()
                                    .group("open-pr")
                                    .child(
                                        div()
                                            .text_size(px(fs_sm()))
                                            .group_hover("open-pr", gpui::Styled::underline)
                                            .child("Open"),
                                    )
                                    .on_click(move |_, _, cx| cx.open_url(&pr.url)),
                            )
                        }),
                )
            })
            .when_some(self.error.clone(), |d, e| d.child(alert(e, fs_sm(), t)))
    }

    /// The branch's open pull request: its checks, its comments, and sending them to the agent.
    pub(super) fn pull_request_bar(
        &self,
        pr: &PullRequest,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let checks = if pr.failed > 0 {
            Some(format!("{} failed", pr.failed))
        } else if pr.pending > 0 {
            Some(format!("{} running", pr.pending))
        } else if pr.passed > 0 {
            Some("Checks passed".to_string())
        } else {
            None
        };
        let comments = (pr.comments > 0).then(|| {
            format!(
                "{} {}",
                pr.comments,
                if pr.comments == 1 {
                    "comment"
                } else {
                    "comments"
                }
            )
        });
        let url = pr.url.clone();
        let number = pr.number;
        let failed = pr.failed > 0;
        div()
            .flex()
            .flex_col()
            .gap_1()
            .px_2()
            .pb_2()
            .child(
                div()
                    .h_6()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .text_size(px(fs_sm()))
                    .text_color(t.text_muted)
                    .child(
                        Button::new("pr-link")
                            .custom(ButtonCustomVariant::new(cx).foreground(t.text))
                            .small()
                            .accessibility_label(format!("Pull request #{number}"))
                            .h_auto()
                            .p_0()
                            .group("pr-link")
                            .child(icon(IconName::GitPullRequest, 14.))
                            .child(
                                div()
                                    .text_size(px(fs_sm()))
                                    .group_hover("pr-link", gpui::Styled::underline)
                                    .child(format!("#{number}")),
                            )
                            .on_click(move |_, _, cx| cx.open_url(&url)),
                    )
                    .child(
                        div()
                            .id("pr-status")
                            .role(Role::Status)
                            .flex()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .when_some(checks.clone(), |d, c| {
                                d.child(div().when(failed, |d| d.text_color(t.danger)).child(c))
                            })
                            .when(checks.is_some() && comments.is_some(), |d| {
                                d.child("\u{a0}·\u{a0}")
                            })
                            .children(comments),
                    )
                    .when(pr.failed > 0 || pr.comments > 0, |d| {
                        let busy = self.pr_busy;
                        d.child(
                            group_button(
                                "send-feedback",
                                "Send to agent",
                                if busy {
                                    Spinner::new()
                                        .icon(gpui::component::IconName::LoaderCircle)
                                        .with_size(gpui::px(12.))
                                        .color(t.text_subtle)
                                        .into_any_element()
                                } else {
                                    icon(IconName::PaperPlaneRight, 14.).into_any_element()
                                },
                                t,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    if !this.pr_busy {
                                        this.send_feedback(number, cx);
                                    }
                                },
                            )),
                        )
                    }),
            )
            .when_some(self.pr_error.clone(), |d, e| d.child(alert(e, fs_sm(), t)))
    }
}

/// An error under what failed.
fn alert(text: String, size: f32, t: &Theme) -> Stateful<Div> {
    div()
        .id(SharedString::from(format!("alert:{text}")))
        .role(Role::Alert)
        .px_0p5()
        .text_size(px(size))
        .text_color(t.danger)
        .child(text)
}

/// The Commit button menu's rows: the actions `menu` offers, then the commit variants and undo.
fn commit_action_items(
    entity: &WeakEntity<ChangesView>,
    menu: &[GitAction],
    pr_number: Option<u32>,
    operation: Option<Operation>,
) -> Vec<PopupMenuItem> {
    let mut items: Vec<PopupMenuItem> = menu
        .iter()
        .map(|&action| {
            let label = action_label(action, pr_number, operation);
            let entity = entity.clone();
            PopupMenuItem::new(label).on_click(move |_, window, cx| {
                // A menu the action opens in turn opens where this one was picked.
                let at = window.mouse_position();
                let _ = entity.update(cx, |this, cx| this.start(action, at, window, cx));
            })
        })
        .collect();
    let with = |label: &str, options: CommitOptions| {
        let entity = entity.clone();
        PopupMenuItem::new(label.to_string()).on_click(move |_, _, cx| {
            let _ = entity.update(cx, |this, cx| {
                this.run(GitAction::Commit, None, options, cx);
            });
        })
    };
    let none = CommitOptions::default();
    if !items.is_empty() {
        items.push(PopupMenuItem::separator());
    }
    items.extend([
        with("Commit all", CommitOptions { all: true, ..none }),
        with(
            "Amend last commit",
            CommitOptions {
                amend: true,
                ..none
            },
        ),
        with(
            "Commit, signed off",
            CommitOptions {
                signoff: true,
                ..none
            },
        ),
        with(
            "Commit without hooks",
            CommitOptions {
                no_verify: true,
                ..none
            },
        ),
        with(
            "Commit empty",
            CommitOptions {
                allow_empty: true,
                ..none
            },
        ),
    ]);
    let entity = entity.clone();
    items.push(PopupMenuItem::separator());
    items.push(
        PopupMenuItem::new("Undo last commit")
            .on_click(move |_, _, cx| {
                let _ = entity.update(cx, |this, cx| {
                    this.act("Undoing…", RepoAction::UndoCommit, cx);
                });
            })
            .icon(IconName::ArrowCounterClockwise),
    );
    items
}

/// An action's row in the Commit button's menu, naming the pull request or stopped operation.
fn action_label(action: GitAction, pr_number: Option<u32>, operation: Option<Operation>) -> String {
    match (action, pr_number, operation) {
        (GitAction::ViewPr, Some(n), _) => format!("{} #{n}", action.label()),
        (GitAction::Abort, _, Some(operation)) => format!("Abort {}", operation_title(operation)),
        _ => action.label().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn view_pull_request_names_its_number() {
        assert_eq!(
            action_label(GitAction::ViewPr, Some(42), None),
            "View pull request #42"
        );
    }

    #[test]
    fn abort_names_the_stopped_operation() {
        assert_eq!(
            action_label(GitAction::Abort, None, Some(Operation::Rebase)),
            "Abort Rebase"
        );
    }

    #[test]
    fn other_actions_keep_their_label() {
        assert_eq!(action_label(GitAction::Push, Some(42), None), "Push");
    }
}
