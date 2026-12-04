//! The tools in the dock's tab bar for the view that shows, and the terminals' tabs.

// Rust guideline compliant 2026-11-28

use std::collections::HashMap;

use gpui::component::ActiveTheme as _;
use gpui::component::Disableable as _;
use gpui::component::Sizable as _;
use gpui::component::button::ButtonVariants as _;
use gpui::component::menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenuItem};
use gpui::component::tab::{Tab, TabBar};
use gpui::{AnyElement, MouseButton, WeakEntity, div, prelude::*, px};
use patchwork_design_theme::icons::{IconName, icon};
use patchwork_design_theme::{fs_md, radius_sm, theme};

use super::menus::fill;
use super::open_tabs::{Dock, DockTab};

/// The size of the header's icon buttons, as the web panel's `icon-xs`.
pub(crate) const TOOL: f32 = 24.;

/// The views the dock offers, in the order their tabs are drawn. The Screen tab is there only
/// while an agent uses the computer.
pub(crate) fn view_tabs(computer_use: bool) -> &'static [(DockTab, &'static str)] {
    static ALL: [(DockTab, &str); 3] = [
        (DockTab::Terminal, "Terminal"),
        (DockTab::Output, "Output"),
        (DockTab::Screen, "Screen"),
    ];
    if computer_use { &ALL } else { &ALL[..2] }
}

impl Dock {
    /// The tools at the header's right for the view that shows.
    pub(crate) fn header_tools(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let t = *theme(cx);
        let this = cx.entity().downgrade();
        let tool = |id: &'static str, label: &'static str, name: IconName| {
            patchwork_design_theme::button(id)
                .ghost()
                .small()
                .icon(name)
                .tooltip(label)
                .accessibility_label(label)
                .size(px(TOOL))
        };
        match self.tab {
            DockTab::Terminal => {
                let mut tools: Vec<AnyElement> = self.find_bar(cx).into_iter().collect();
                let current = self.active_shell().map(|s| (s.id, s.name.clone()));
                let name = match &current {
                    Some((_, name)) => name.clone(),
                    None if self.starting || self.pending_start.is_some() => "Starting…".into(),
                    None => "Terminal".into(),
                };
                // The terminal chooser: which terminals there are, and which is in view.
                tools.push(
                    patchwork_design_theme::button("terminal-chooser")
                        .ghost()
                        .accessibility_label("Open terminals")
                        .h(px(TOOL))
                        .px_1p5()
                        .rounded(px(radius_sm()))
                        .text_color(t.text_muted)
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .text_size(px(fs_md()))
                                .child(icon(IconName::TerminalWindow, 14.))
                                // Wide enough for "Starting…" and "Terminal" alike, so the swap holds still.
                                .child(div().min_w_16().max_w(px(140.)).truncate().child(name))
                                .child(icon(IconName::CaretDown, 11.)),
                        )
                        .dropdown_menu_with_anchor(
                            gpui::Anchor::TopRight,
                            fill(this.clone(), Dock::terminal_items),
                        )
                        .into_any_element(),
                );
                // New terminal, with its shell beside it, as VS Code's `+ ⌄` is.
                let mut new = div().flex().items_center().child(
                    patchwork_design_theme::button("terminal-new")
                        .ghost()
                        .small()
                        .icon(IconName::Plus)
                        .accessibility_label("New terminal")
                        .tooltip("New terminal")
                        .size(px(TOOL))
                        .on_click(cx.listener(|this, _, _, cx| this.start(true, None, cx))),
                );
                // An SSH host starts the user's login shell there; the shells listed are this
                // computer's.
                if self.host.is_none() && self.shell_choices.len() > 1 {
                    let find = this.clone();
                    new = new.child(
                        patchwork_design_theme::button("terminal-shells")
                            .ghost()
                            .accessibility_label("Choose a shell")
                            .h(px(TOOL))
                            .w_4()
                            .p_0()
                            .rounded(px(radius_sm()))
                            .text_color(t.text_muted)
                            .child(icon(IconName::CaretDown, 11.))
                            .dropdown_menu_with_anchor(
                                gpui::Anchor::TopRight,
                                fill(this.clone(), Dock::shell_items),
                            )
                            // The shells installed are looked for again each time the menu opens.
                            .on_open_change(move |open, _, cx| {
                                if *open {
                                    let _ = find.update(cx, Dock::find_shells);
                                }
                            }),
                    );
                }
                tools.push(new.into_any_element());
                let active = current.map(|(id, _)| id);
                tools.push(
                    tool("terminal-kill", "Kill the terminal", IconName::Trash)
                        .disabled(active.is_none())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(id) = active {
                                this.kill(id, cx);
                            }
                        }))
                        .into_any_element(),
                );
                tools.push(
                    tool(
                        "terminal-more",
                        "More terminal actions",
                        IconName::DotsThree,
                    )
                    .dropdown_menu_with_anchor(gpui::Anchor::TopRight, fill(this, Dock::more_items))
                    .into_any_element(),
                );
                tools
            }
            DockTab::Output => {
                let channel = self.output.channel().cloned();
                let name = channel.as_ref().map(|c| c.name.clone());
                let mut tools = vec![
                    patchwork_design_theme::button("output-log")
                        .ghost()
                        .small()
                        .accessibility_label(format!("Log: {}", name.as_deref().unwrap_or("none")))
                        .label(name.unwrap_or_else(|| "No logs yet".into()))
                        .dropdown_caret(true)
                        .dropdown_menu_with_anchor(
                            gpui::Anchor::TopRight,
                            fill(this.clone(), Dock::log_items),
                        )
                        .into_any_element(),
                ];
                if let Some(channel) = channel {
                    let level = *(channel.setting)(&mut self.logging.clone());
                    let current = patchwork_model::logging::LOG_LEVELS
                        .iter()
                        .find(|(l, _)| *l == level)
                        .map_or("", |(_, label)| label);
                    tools.push(
                        patchwork_design_theme::button("output-level")
                            .ghost()
                            .small()
                            .accessibility_label(format!("{} log level: {current}", channel.name))
                            .label(current)
                            .dropdown_caret(true)
                            .dropdown_menu_with_anchor(
                                gpui::Anchor::TopRight,
                                fill(this, Dock::level_items),
                            )
                            .into_any_element(),
                    );
                }
                tools.push(
                    tool("output-folder", "Open logs folder", IconName::FolderOpen)
                        .on_click(|_, _, cx| {
                            match patchwork_client::local::core::logging::logs_folder() {
                                Ok(logs) => cx.open_with_system(&logs),
                                Err(e) => {
                                    log::warn!(error:% = e; "could not open the logs folder: {{error}}");
                                    patchwork_client::AppState::set_error(
                                        cx,
                                        Some(format!("Couldn't open the logs folder. {e}")),
                                    );
                                }
                            }
                        })
                        .into_any_element(),
                );
                tools
            }
            DockTab::Screen => Vec::new(),
        }
    }

    /// The terminals' tabs, gpui-kit's tab bar over the active one once there is more than one.
    pub(crate) fn shell_tabs(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let t = *theme(cx);
        let active = self.active_shell().map(|s| s.id);
        let selected = self.shown().position(|s| active == Some(s.id));
        let mut seen: HashMap<String, usize> = HashMap::new();
        let tabs: Vec<Tab> = self
            .shown()
            .map(|shell| {
                let id = shell.id;
                let on = active == Some(id);
                let label = numbered(&mut seen, &shell.name);
                let exited = shell.exit_code.is_some();
                let close = patchwork_design_theme::button(("shell-kill", id as usize))
                    .ghost()
                    .xsmall()
                    .icon(IconName::X)
                    .accessibility_label(format!("Close {label}"))
                    .tooltip(format!("Close {label}"))
                    .mr_0p5()
                    .when(!on, |b| {
                        b.opacity(0.)
                            .group_hover("shell-tab", |s| s.opacity(1.))
                            .focus(|s| s.opacity(1.))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.kill(id, cx);
                    }));
                let weak = cx.entity().downgrade();
                Tab::new()
                    .cursor_pointer()
                    .aria_label(label.clone())
                    .group("shell-tab")
                    // Right-click on the name opens the terminal's menu.
                    .child(
                        div()
                            .id(("shell-tab-label", id as usize))
                            .min_w_0()
                            .truncate()
                            .when(exited, |d| d.line_through().opacity(0.6))
                            .child(label)
                            .context_menu(move |menu, _, _| {
                                let weak = weak.clone();
                                menu.item(
                                    PopupMenuItem::element(|_, cx| {
                                        div().text_color(cx.theme().danger).child("Kill terminal")
                                    })
                                    .icon(IconName::Trash)
                                    .on_click(
                                        move |_, _, cx| {
                                            let _ = weak.update(cx, |p, cx| p.kill(id, cx));
                                        },
                                    ),
                                )
                            }),
                    )
                    .suffix(close)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.active = Some(id);
                        window.focus(&this.term_focus, cx);
                        cx.notify();
                    }))
                    // Middle-click kills the terminal.
                    .on_mouse_down(
                        MouseButton::Middle,
                        cx.listener(move |this, _, _, cx| this.kill(id, cx)),
                    )
            })
            .collect();
        TabBar::new("shell-tabs")
            .small()
            .max_width(px(200.))
            .flex_none()
            .bg(t.bg_panel)
            .when_some(selected, TabBar::selected_index)
            .children(tabs)
    }

    /// The terminal chooser's items: the terminals, numbered, with the one in view checked, then
    /// find and kill.
    pub(crate) fn terminal_items(&self, this: &WeakEntity<Self>) -> Vec<PopupMenuItem> {
        let active = self.active_shell().map(|s| s.id);
        let mut items: Vec<PopupMenuItem> = self
            .shown()
            .enumerate()
            .map(|(i, shell)| {
                let (id, this) = (shell.id, this.clone());
                let label = if shell.exit_code.is_some() {
                    format!("{}: {} (exited)", i + 1, shell.name)
                } else {
                    format!("{}: {}", i + 1, shell.name)
                };
                PopupMenuItem::new(label)
                    .on_click(move |_, window, cx| {
                        let _ = this.update(cx, |p, cx| {
                            p.active = Some(id);
                            window.focus(&p.term_focus, cx);
                            cx.notify();
                        });
                    })
                    .checked(active == Some(id))
            })
            .collect();
        let (find, kill) = (this.clone(), this.clone());
        items.push(PopupMenuItem::separator());
        items.push(
            PopupMenuItem::new("Find…")
                .on_click(move |_, window, cx| {
                    let _ = find.update(cx, |p, cx| p.open_find(window, cx));
                })
                .icon(IconName::MagnifyingGlass),
        );
        items.push(
            PopupMenuItem::new("Kill the terminal")
                .disabled(active.is_none())
                .on_click(move |_, _, cx| {
                    let _ = kill.update(cx, |p, cx| {
                        if let Some(id) = active {
                            p.kill(id, cx);
                        }
                    });
                })
                .icon(IconName::Trash),
        );
        items
    }

    /// The terminal's other actions: find and clearing the screen. The dock's own menu zooms it.
    pub(crate) fn more_items(&self, this: &WeakEntity<Self>) -> Vec<PopupMenuItem> {
        let (find, clear) = (this.clone(), this.clone());
        vec![
            PopupMenuItem::new("Find…")
                .on_click(move |_, window, cx| {
                    let _ = find.update(cx, |p, cx| p.open_find(window, cx));
                })
                .icon(IconName::MagnifyingGlass),
            PopupMenuItem::new("Clear the screen").on_click(move |_, _, cx| {
                let _ = clear.update(cx, Dock::clear_screen);
            }),
        ]
    }
}

/// `name` as a terminal's tab shows it: a name shared by several terminals is numbered from the
/// second on, zsh then zsh 2. `seen` counts the names met so far.
fn numbered(seen: &mut HashMap<String, usize>, name: &str) -> String {
    let n = seen.entry(name.to_owned()).or_default();
    *n += 1;
    if *n == 1 {
        name.to_owned()
    } else {
        format!("{name} {n}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screen_tab_shows_only_while_the_computer_is_used() {
        let tabs = |on| view_tabs(on).iter().map(|(t, _)| *t).collect::<Vec<_>>();
        assert_eq!(tabs(false), [DockTab::Terminal, DockTab::Output]);
        assert_eq!(
            tabs(true),
            [DockTab::Terminal, DockTab::Output, DockTab::Screen]
        );
    }

    #[test]
    fn tab_index_maps_back_to_its_view() {
        for on in [false, true] {
            let views = view_tabs(on);
            for (ix, (tab, _)) in views.iter().enumerate() {
                assert_eq!(views.iter().position(|(t, _)| t == tab), Some(ix));
            }
        }
        assert!(view_tabs(false).get(2).is_none());
    }

    #[test]
    fn shared_names_are_numbered_from_the_second() {
        let mut seen = HashMap::new();
        let labels: Vec<String> = ["zsh", "bash", "zsh", "zsh"]
            .iter()
            .map(|n| numbered(&mut seen, n))
            .collect();
        assert_eq!(labels, ["zsh", "bash", "zsh 2", "zsh 3"]);
    }
}
