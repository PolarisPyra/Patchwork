use gpui::component::input::{Input, InputEvent, InputState, MoveDown, MoveUp};
use gpui::{
    Entity, EventEmitter, FocusHandle, Focusable, FontWeight, SharedString, Subscription, Window,
    div, prelude::*, px,
};
use patchwork_client::local::core::source_control::{GitBranch, git_branches};
use patchwork_ui::icons::{IconName, icon};
use patchwork_ui::{font_mono, fs_md, fs_sm, fs_xs, radius, radius_sm, roomy, theme};

pub(crate) const WIDTH: f32 = 560.;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Scope {
    Local,
    Remote,
    All,
}

impl Scope {
    const ALL: [Self; 3] = [Self::Local, Self::Remote, Self::All];

    fn label(self) -> &'static str {
        match self {
            Self::Local => "Local",
            Self::Remote => "Remote",
            Self::All => "All",
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) enum BranchEvent {
    Checkout(String),
    Close,
}

pub(crate) struct BranchSwitcherDialog {
    project_name: String,
    branches: Vec<GitBranch>,
    loading: bool,
    error: Option<String>,
    scope: Scope,
    selected: usize,
    search: Entity<InputState>,
    _search_sub: Subscription,
    focus: FocusHandle,
}

impl EventEmitter<BranchEvent> for BranchSwitcherDialog {}

impl Focusable for BranchSwitcherDialog {
    fn focus_handle(&self, cx: &gpui::App) -> FocusHandle {
        self.search.focus_handle(cx)
    }
}

impl BranchSwitcherDialog {
    pub(crate) fn new(
        project_name: String,
        root: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search branches…"));
        let search_sub =
            cx.subscribe_in(
                &search,
                window,
                |this, _, event: &InputEvent, _, cx| match event {
                    InputEvent::Change => {
                        this.selected = 0;
                        cx.notify();
                    }
                    InputEvent::PressEnter { .. } => {
                        this.confirm(cx);
                    }
                    _ => {}
                },
            );

        let task =
            cx.background_spawn(async move { git_branches(&root).map_err(|e| e.to_string()) });
        cx.spawn(async move |this, cx| {
            let loaded = task.await;
            let _ = this.update(cx, |this, cx| {
                this.loading = false;
                match loaded {
                    Ok(mut list) => {
                        list.retain(|b| b.kind == "local" || b.kind == "remote");
                        list.sort_by(|a, b| {
                            b.current
                                .cmp(&a.current)
                                .then_with(|| a.kind.cmp(&b.kind))
                                .then_with(|| a.name.cmp(&b.name))
                        });
                        this.branches = list;
                        this.error = None;
                    }
                    Err(err) => {
                        this.error = Some(err);
                    }
                }
                cx.notify();
            });
        })
        .detach();

        Self {
            project_name,
            branches: Vec::new(),
            loading: true,
            error: None,
            scope: Scope::Local,
            selected: 0,
            search,
            _search_sub: search_sub,
            focus: cx.focus_handle(),
        }
    }

    pub(crate) fn focus_search(&self, window: &mut Window, cx: &mut Context<Self>) {
        let handle = self.search.focus_handle(cx);
        window.focus(&handle, cx);
    }

    fn matches_scope(&self, branch: &GitBranch) -> bool {
        match self.scope {
            Scope::Local => branch.kind == "local",
            Scope::Remote => branch.kind == "remote",
            Scope::All => true,
        }
    }

    fn count_for(&self, scope: Scope) -> usize {
        self.branches
            .iter()
            .filter(|b| match scope {
                Scope::Local => b.kind == "local",
                Scope::Remote => b.kind == "remote",
                Scope::All => true,
            })
            .count()
    }

    fn visible_indices(&self, cx: &gpui::App) -> Vec<usize> {
        let query = self.search.read(cx).value().trim().to_lowercase();
        self.branches
            .iter()
            .enumerate()
            .filter(|(_, branch)| {
                if !self.matches_scope(branch) {
                    return false;
                }
                if query.is_empty() {
                    return true;
                }
                branch.name.to_lowercase().contains(&query)
                    || branch.subject.to_lowercase().contains(&query)
                    || branch
                        .upstream
                        .as_deref()
                        .is_some_and(|u| u.to_lowercase().contains(&query))
            })
            .map(|(ix, _)| ix)
            .collect()
    }

    fn step(&mut self, delta: isize, cx: &mut Context<Self>) {
        let len = self.visible_indices(cx).len();
        if len == 0 {
            self.selected = 0;
            return;
        }
        self.selected = if delta < 0 {
            self.selected.checked_sub(1).unwrap_or(len - 1)
        } else {
            (self.selected + 1) % len
        };
        cx.notify();
    }

    fn confirm(&mut self, cx: &mut Context<Self>) {
        let visible = self.visible_indices(cx);
        let Some(&ix) = visible.get(self.selected).or_else(|| visible.first()) else {
            return;
        };
        let Some(branch) = self.branches.get(ix) else {
            return;
        };
        if branch.current {
            cx.emit(BranchEvent::Close);
        } else {
            cx.emit(BranchEvent::Checkout(branch.name.clone()));
        }
    }
}

impl Render for BranchSwitcherDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let visible = self.visible_indices(cx);
        let selected = if visible.is_empty() {
            0
        } else {
            self.selected.min(visible.len() - 1)
        };

        let tabs = div()
            .flex()
            .items_center()
            .gap_1()
            .children(Scope::ALL.into_iter().map(|scope| {
                let active = self.scope == scope;
                let count = self.count_for(scope);
                let label = if self.loading {
                    scope.label().to_string()
                } else {
                    format!("{} {count}", scope.label())
                };
                div()
                    .id(SharedString::from(format!(
                        "branch-scope-{}",
                        scope.label()
                    )))
                    .px_2p5()
                    .py_1()
                    .rounded(px(radius_sm()))
                    .cursor_pointer()
                    .text_size(px(fs_xs()))
                    .font_weight(if active {
                        FontWeight::BOLD
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(if active { t.text } else { t.text_muted })
                    .when(active, |d| d.bg(t.bg_hover))
                    .hover(|s| s.bg(t.bg_hover).text_color(t.text))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.scope = scope;
                        this.selected = 0;
                        cx.notify();
                    }))
                    .child(label)
            }));

        let body = if self.loading {
            div()
                .px_4()
                .py_8()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(fs_sm()))
                .text_color(t.text_muted)
                .child("Loading branches…")
                .into_any_element()
        } else if let Some(err) = &self.error {
            div()
                .px_4()
                .py_6()
                .text_size(px(fs_sm()))
                .text_color(t.danger)
                .child(err.clone())
                .into_any_element()
        } else if visible.is_empty() {
            div()
                .px_4()
                .py_8()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(fs_sm()))
                .text_color(t.text_muted)
                .child("No matching branches")
                .into_any_element()
        } else {
            div()
                .id("branch-switcher-list")
                .flex_1()
                .min_h_0()
                .max_h(px(360.))
                .overflow_y_scroll()
                .px_2()
                .pb_2()
                .flex()
                .flex_col()
                .gap_0p5()
                .children(visible.iter().enumerate().map(|(pos, &ix)| {
                    let branch = &self.branches[ix];
                    let name = branch.name.clone();
                    let current = branch.current;
                    let is_selected = pos == selected;
                    let mut meta_parts = Vec::new();
                    if current {
                        meta_parts.push("Current".to_string());
                    }
                    if let Some(upstream) = &branch.upstream {
                        meta_parts.push(format!("tracks {upstream}"));
                    }
                    if !branch.subject.trim().is_empty() {
                        meta_parts.push(branch.subject.trim().to_string());
                    }
                    let meta = meta_parts.join(" · ");

                    div()
                        .id(SharedString::from(format!("branch-row-{ix}")))
                        .px_3()
                        .py_2()
                        .rounded(px(radius_sm()))
                        .cursor_pointer()
                        .flex()
                        .items_start()
                        .gap_2p5()
                        .when(is_selected, |d| d.bg(t.bg_hover))
                        .hover(|s| s.bg(t.bg_hover))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            if current {
                                cx.emit(BranchEvent::Close);
                            } else {
                                cx.emit(BranchEvent::Checkout(name.clone()));
                            }
                        }))
                        .child(
                            div()
                                .pt(px(2.))
                                .text_color(if current { t.text } else { t.text_muted })
                                .child(icon(
                                    if current {
                                        IconName::Check
                                    } else {
                                        IconName::GitBranch
                                    },
                                    14.,
                                )),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap_0p5()
                                .child(
                                    div()
                                        .font_family(font_mono())
                                        .text_size(px(fs_sm()))
                                        .text_color(t.text)
                                        .font_weight(if current {
                                            FontWeight::BOLD
                                        } else {
                                            FontWeight::NORMAL
                                        })
                                        .truncate()
                                        .child(branch.name.clone()),
                                )
                                .when(!meta.is_empty(), |col| {
                                    col.child(
                                        div()
                                            .text_size(px(fs_xs()))
                                            .text_color(t.text_muted)
                                            .truncate()
                                            .child(meta),
                                    )
                                }),
                        )
                }))
                .into_any_element()
        };

        div()
            .track_focus(&self.focus)
            .w(px(WIDTH))
            .bg(t.bg_elevated)
            .rounded(px(radius()))
            .overflow_hidden()
            .flex()
            .flex_col()
            .capture_action(cx.listener(|this, _: &MoveUp, _, cx| {
                this.step(-1, cx);
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|this, _: &MoveDown, _, cx| {
                this.step(1, cx);
                cx.stop_propagation();
            }))
            .on_key_down(cx.listener(|_, e: &gpui::KeyDownEvent, _, cx| {
                if e.keystroke.key == "escape" {
                    cx.emit(BranchEvent::Close);
                    cx.stop_propagation();
                }
            }))
            .child(
                div()
                    .px(px(roomy(16.)))
                    .pt(px(roomy(14.)))
                    .pb_2()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .text_size(px(fs_md()))
                            .font_weight(FontWeight::BOLD)
                            .text_color(t.text)
                            .truncate()
                            .child(format!("Switch branch: {}", self.project_name)),
                    ),
            )
            .child(
                div().px(px(roomy(16.))).pb_2().child(
                    Input::new(&self.search)
                        .prefix(
                            div()
                                .text_color(t.text_subtle)
                                .child(icon(IconName::MagnifyingGlass, 14.)),
                        )
                        .aria_label("Search Git branches"),
                ),
            )
            .child(div().px(px(roomy(16.))).pb_2().child(tabs))
            .child(body)
    }
}
