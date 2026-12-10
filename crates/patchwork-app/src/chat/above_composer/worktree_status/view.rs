use crate::window::Workspace;
use patchwork_ui::text_tooltip;
use gpui::component::button::ButtonCustomVariant;
use gpui::component::button::ButtonVariants as _;
use gpui::component::Sizable as _;
use gpui::component::group_box::{GroupBox, GroupBoxVariants as _};
use gpui::component::tag::Tag;
use gpui::component::toolbar::Toolbar;

use gpui::{
    Anchor, ClipboardItem, FontWeight, Role, SharedString, Stateful, StyleRefinement, div,
    prelude::*, px,
};
use patchwork_services::platform::ssh::is_remote;
use patchwork_client::local::core::merge_queue::MergeStage;

use crate::chat::above_composer::goal_bar::strip_action;
use patchwork_ui::{Choice, fill_menu};
use gpui::component::menu::DropdownMenu as _;
use gpui::component::scroll::ScrollableElement as _;
use patchwork_ui::icons::IconName;
use patchwork_ui::{Theme, fs_sm, fs_xs, radius_sm};
use patchwork_ui::icons::icon;
use crate::chat::window::{is_working};

use super::labels::{no_worktree, queue_label, status_tag, summary};
use super::{FILES_MAX_HEIGHT, Step};

/// The open task's worktree, when it works in one and there is something to say about it.
///
/// That is its status for the composer's controls, before Format, and its changed files when
/// that status is opened, which go above the composer.
pub fn worktree_strip(
    w: &Workspace,
    t: &Theme,
    cx: &mut Context<Workspace>,
) -> (Option<Stateful<gpui::Div>>, Option<Stateful<gpui::Div>>) {
    let working = w.chat.as_ref().is_some_and(is_working);
    let Some(strip) = w.worktree.as_ref() else {
        return (None, None);
    };
    if strip.state.is_none()
        && let Some(failed) = &strip.failed
    {
        return (None, Some(no_worktree(failed, t)));
    }
    let Some(state) = strip.state.clone() else {
        return (None, None);
    };
    let pending = !state.changes.is_empty() || state.commits > 0;
    let off_branch = state.off_branch.clone();
    let landed_on = state.landed_on.clone();
    let queued = strip.queued;
    let idle = strip.busy.is_none() && !working && queued.is_none();
    let can_queue = strip.busy.is_none() && queued.is_none();
    let (open, conflicted, retry) = (strip.open, strip.conflicted, strip.retry.is_some());
    let message = off_branch
        .clone()
        .filter(|_| idle)
        .map(|on| {
            let branch = &state.worktree.branch;
            (format!("On {on} instead of {branch}"), true)
        })
        .or_else(|| strip.note.clone().map(|n| (n, false)))
        .or_else(|| {
            landed_on
                .clone()
                .filter(|_| idle)
                .map(|on| (format!("{on} already has these changes"), false))
        });
    let retry = idle && retry && strip.error.is_some();
    // Nothing to merge or bring in, nothing running and nothing to report: the line stays blank.
    if !pending
        && state.behind == 0
        && strip.busy.is_none()
        && queued.is_none()
        && message.is_none()
        && strip.error.is_none()
        && !conflicted
    {
        return (None, None);
    }
    let (muted, fg) = (t.text_muted, t.text);
    // Opening it shows the changed files and the Discard and Merge buttons.
    let can_open = pending;
    let branch: SharedString = state.worktree.branch.clone().into();
    // While only a note or an error shows, it still says the task works in its own worktree.
    let label: SharedString = strip
        .busy
        .map(str::to_owned)
        .or_else(|| queued.map(queue_label))
        .or_else(|| (pending || state.behind > 0).then(|| summary(&state)))
        .unwrap_or_else(|| "Worktree".to_owned())
        .into();
    let toggle = patchwork_ui::button("worktree-toggle")
        .custom(ButtonCustomVariant::new(cx).foreground(fg))
        .accessibility_label(label.clone())
        .when(can_open, |b| b.aria_expanded(open))
        .flex_none()
        .h_auto()
        .px_0()
        .line_height(px(16.))
        .text_color(muted)
        .child(
            div()
                .flex()
                .items_center()
                .gap_1p5()
                .text_size(px(fs_xs()))
                .child(
                    icon(IconName::Folders, 13.)
                        .flex_none()
                        .text_color(t.accent_text),
                )
                .child(
                    div()
                        .id("worktree-state")
                        .role(Role::Status)
                        .aria_label(label.clone())
                        .flex_none()
                        .whitespace_nowrap()
                        .font_weight(FontWeight::BOLD)
                        .text_color(t.text)
                        .child(label),
                )
                .child(
                    Tag::secondary()
                        .outline()
                        .min_w_0()
                        .child(div().min_w_0().truncate().child(branch)),
                )
                .when(can_open, |b| {
                    b.child(
                        icon(
                            if open {
                                IconName::CaretDown
                            } else {
                                IconName::CaretRight
                            },
                            12.,
                        )
                        .flex_none(),
                    )
                }),
        )
        .on_click(cx.listener(|w, _, _, cx| {
            if let Some(strip) = w.worktree.as_mut() {
                strip.open = !strip.open;
            }
            cx.notify();
        }));
    let items = worktree_menu(&state.worktree.root, cx);
    let more = patchwork_ui::button("worktree-menu")
        .ghost()
        .small()
        .icon(IconName::DotsThree)
        .accessibility_label("Worktree actions")
        .tooltip("Worktree actions")
        .flex_none()
        .dropdown_menu_with_anchor(Anchor::TopLeft, move |m, window, cx| {
            fill_menu(m.min_w(px(200.)), &items, window, cx)
        });
    let message = message.map(|(text, failed)| {
        let shown: SharedString = text.into();
        div()
            .id("worktree-message")
            .role(if failed { Role::Alert } else { Role::Status })
            .aria_label(shown.clone())
            .flex()
            .min_w_0()
            .tooltip(text_tooltip(shown.clone()))
            .child(status_tag(shown, failed))
            .into_any_element()
    });
    let controls = Toolbar::new("worktree-controls")
        // One line of the composer's controls, so the bar takes no room of its own and gives
        // way to them: a long message is cut short instead of pushing them out.
        .min_h_0()
        .p_0()
        .gap_2()
        .min_w_0()
        .flex_shrink(1.)
        // Its buttons keep their own look and height, which hosting them as sized controls
        // would replace with the bar's.
        .content(toggle)
        .content(more)
        .when(can_queue && off_branch.is_none() && idle, |d| {
            d.content(
                strip_action("worktree-bar-merge", "Merge", t)
                    .on_click(cx.listener(|w, _, _, cx| w.worktree_step(Step::Merge, cx))),
            )
        })
        .when(can_queue && off_branch.is_none(), |d| {
            d.content(
                strip_action("worktree-bar-queue", "Queue merge", t)
                    .tooltip("Merges it in its turn, once the project's checks pass on it")
                    .on_click(cx.listener(|w, _, _, cx| w.queue_worktree(true, cx))),
            )
        })
        .when(queued.is_some_and(|q| q != MergeStage::Merging), |d| {
            d.content(
                strip_action("worktree-leave-queue", "Leave queue", t)
                    .on_click(cx.listener(|w, _, _, cx| w.queue_worktree(false, cx))),
            )
        })
        .when(idle && conflicted, |d| {
            d.content(
                strip_action("worktree-resolve", "Ask to resolve", t)
                    .on_click(cx.listener(|w, _, _, cx| w.resolve_worktree(cx))),
            )
        })
        .when(idle && off_branch.is_some(), |d| {
            d.content(
                strip_action("worktree-switch-back", "Switch back", t)
                    .on_click(cx.listener(|w, _, _, cx| w.worktree_step(Step::SwitchBack, cx))),
            )
        })
        .when(idle && landed_on.is_some(), |d| {
            d.content(
                strip_action("worktree-clean-up", "Clean up", t)
                    .on_click(cx.listener(|w, _, _, cx| w.worktree_step(Step::CleanUp, cx))),
            )
        })
        .when(idle && state.behind > 0 && off_branch.is_none(), |d| {
            d.content(
                strip_action("worktree-update", "Update", t)
                    .on_click(cx.listener(|w, _, _, cx| w.worktree_step(Step::Update, cx))),
            )
        })
        .contents(message)
        .when(retry, |d| {
            d.content(
                strip_action("worktree-retry", "Retry", t)
                    .on_click(cx.listener(|w, _, window, cx| w.retry_worktree(window, cx))),
            )
        });
    let status = div()
        .id("worktree")
        .role(Role::Region)
        .aria_label("Worktree")
        .flex()
        .min_w_0()
        .items_center()
        .child(controls);
    let root = state.worktree.root.clone();
    let hover = t.bg_hover;
    let file_look = ButtonCustomVariant::new(cx)
        .foreground(t.text)
        .hover(hover)
        .active(hover);
    let list = (!state.changes.is_empty()).then(|| {
        div()
            .id("worktree-files")
            .role(Role::List)
            .aria_label("Changed files")
            .max_h(px(FILES_MAX_HEIGHT))
            .overflow_y_scrollbar()
            .py_1()
            .children(state.changes.iter().map(|change| {
                let path = change.path.clone();
                let root = root.clone();
                let counts = format!("+{} −{}", change.additions, change.deletions);
                let name: SharedString = change.path.clone().into();
                patchwork_ui::button(SharedString::from(format!("worktree-file-{}", change.path)))
                    .custom(file_look)
                    .accessibility_label(format!("{} {counts}", change.path))
                    .role(Role::ListItem)
                    .w_full()
                    .h_auto()
                    .px_2p5()
                    .py_1()
                    .rounded(px(0.))
                    .child(
                        div()
                            .size_full()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_size(px(fs_sm()))
                            .child(
                                icon(IconName::GitDiff, 12.)
                                    .flex_none()
                                    .text_color(t.text_subtle),
                            )
                            .child(div().min_w_0().flex_1().truncate().child(name))
                            .child(
                                div()
                                    .flex_none()
                                    .text_size(px(fs_xs()))
                                    .text_color(t.text_subtle)
                                    .child(counts),
                            ),
                    )
                    .on_click(cx.listener(move |w, _, window, cx| {
                        w.open_file_at(&path, root.clone(), None, true, window, cx);
                    }))
            }))
    });
    let actions = (can_queue && off_branch.is_none()).then(|| {
        div()
            .flex()
            .justify_end()
            .gap_2()
            .px_2p5()
            .py_1p5()
            .when(list.is_some(), |d| d.border_t_1().border_color(t.border))
            .when(idle, |d| {
                d.child(
                    strip_action("worktree-discard", "Discard…", t)
                        .text_color(t.danger)
                        .on_click(cx.listener(|w, _, window, cx| w.discard_worktree(window, cx))),
                )
            })
            .child(
                strip_action("worktree-queue", "Queue merge", t)
                    .tooltip("Merges it in its turn, once the project's checks pass on it")
                    .on_click(cx.listener(|w, _, _, cx| w.queue_worktree(true, cx))),
            )
            .when(idle, |d| {
                d.child(
                    strip_action("worktree-merge", "Merge", t)
                        .on_click(cx.listener(|w, _, _, cx| w.worktree_step(Step::Merge, cx))),
                )
            })
    });
    let panel = (open && can_open && (list.is_some() || actions.is_some())).then(|| {
        div()
            .id("worktree-panel")
            .role(Role::Region)
            .aria_label("Worktree changes")
            .mb_1p5()
            .text_size(px(fs_sm()))
            .child(
                GroupBox::new()
                    .id("worktree-changes")
                    .outline()
                    // The files run edge to edge and sit on the row above the actions, so the
                    // box drops its own padding and the gap between its children.
                    .content_style(
                        StyleRefinement::default()
                            .p_0()
                            .gap_0()
                            .rounded(px(radius_sm()))
                            .border_color(t.border)
                            .bg(t.bg_panel),
                    )
                    .children(list)
                    .children(actions),
            )
    });
    let panel = match strip.error.clone() {
        Some(error) => Some(
            div()
                .id("worktree-notice")
                .min_w_0()
                .mb_1p5()
                .child(crate::source_control::git_warning(
                    "worktree-error",
                    error,
                    t,
                ))
                .children(panel),
        ),
        None => panel,
    };
    (Some(status), panel)
}

/// The worktree's menu: copy its path, and on this machine open a terminal or the file manager
/// there.
fn worktree_menu(root: &str, cx: &Context<Workspace>) -> Vec<Choice> {
    let mut items = vec![{
        let root = root.to_owned();
        Choice::new("Copy path", move |_, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(root.clone()));
        })
        .icon(IconName::Copy)
    }];
    if !is_remote(root) {
        let this = cx.entity().downgrade();
        let (terminal, folder) = (root.to_owned(), root.to_owned());
        items.push(
            Choice::new("Open terminal here", move |window, cx| {
                let _ = this.update(cx, |w, cx| w.new_terminal_in(terminal.clone(), window, cx));
            })
            .icon(IconName::Terminal),
        );
        items.push(
            Choice::new("Open in file manager", move |_, cx| {
                cx.open_with_system(std::path::Path::new(&folder));
            })
            .icon(IconName::FolderOpen),
        );
    }
    items
}
