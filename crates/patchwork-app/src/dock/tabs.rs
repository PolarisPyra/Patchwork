//! The tools in the dock's tab bar for the view that shows, and the terminals' tabs.

use std::collections::HashMap;

use gpui::{AnyElement, App, MouseButton, WeakEntity, div, prelude::*, px};
use patchwork_ui::icons::{IconName, icon};
use patchwork_ui::{fs_md, radius, theme};
use quilt::Disableable as _;
use quilt::Sizable as _;
use quilt::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use quilt::menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenuItem};
use quilt::tab::{Tab, TabBar};

use super::menus::fill;
use super::open_tabs::{Dock, DockTab};

/// The side of a square icon button in the dock header, in pixels.
pub(crate) const TOOL: f32 = 26.;
/// The side of a dock header button's Phosphor icon, in pixels, leaving the same 5px room around
/// the glyph as the title bar's action buttons.
pub(crate) const TOOL_ICON: f32 = 16.;

/// The title bar's hover/active look for dock header controls: muted at rest, brightening on the
/// full hover surface under the pointer.
pub(crate) fn dock_button_look(cx: &App) -> ButtonCustomVariant {
    let t = *theme(cx);
    ButtonCustomVariant::new(cx)
        .foreground(t.text_muted)
        .hover(t.bg_hover)
        .hover_foreground(t.text)
        .active(t.bg_hover)
}

/// A square Phosphor icon button in the dock header, matching the title bar's action buttons.
pub(crate) fn dock_icon_button(
    id: &'static str,
    label: &'static str,
    name: IconName,
    cx: &App,
) -> Button {
    icon_button_with_look(id, label, name, dock_button_look(cx))
}

fn icon_button_with_look(
    id: &'static str,
    label: &'static str,
    name: IconName,
    look: ButtonCustomVariant,
) -> Button {
    patchwork_ui::button(id)
        .custom(look)
        .w(px(TOOL))
        .h(px(TOOL))
        .p_0()
        .rounded(px(radius()))
        .accessibility_label(label)
        .child(icon(name, TOOL_ICON))
}

/// The views the dock offers, in the order their tabs are drawn.
pub(crate) const VIEW_TABS: [(DockTab, &str); 2] =
    [(DockTab::Terminal, "Terminal"), (DockTab::Output, "Output")];

impl Dock {
    /// The tools at the header's right for the view that shows.
    pub(crate) fn header_tools(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let this = cx.entity().downgrade();
        let look = dock_button_look(cx);
        let tool = |id: &'static str, label: &'static str, name: IconName| {
            icon_button_with_look(id, label, name, look)
        };
        match self.tab {
            DockTab::Terminal => {
                let mut tools: Vec<AnyElement> = self.find_bar(cx).into_iter().collect();
                if self.can_reply
                    && self
                        .active_shell()
                        .and_then(|shell| shell.selection)
                        .is_some_and(|(a, b)| a != b)
                {
                    tools.push(
                        tool("terminal-reply", "Add selection to reply", IconName::Quotes)
                            .on_click(
                                cx.listener(|_, _, _, cx| cx.emit(super::DockEvent::AddSelection)),
                            )
                            .into_any_element(),
                    );
                }
                let current = self.active_shell().map(|s| (s.id, s.name.clone()));
                let name = match &current {
                    Some((_, name)) => name.clone(),
                    None if self.starting || self.pending_start.is_some() => "Starting…".into(),
                    None => "Terminal".into(),
                };
                // The terminal chooser: which terminals there are, and which is in view.
                tools.push(
                    patchwork_ui::button("terminal-chooser")
                        .custom(look)
                        .accessibility_label("Open terminals")
                        .min_w_0()
                        .flex_shrink(1.)
                        .h(px(TOOL))
                        .px_2()
                        .rounded(px(radius()))
                        .child(
                            div()
                                .flex()
                                .min_w_0()
                                .items_center()
                                .gap_1p5()
                                .text_size(px(fs_md()))
                                .child(icon(IconName::TerminalWindow, 15.).flex_none())
                                .child(div().min_w_0().max_w(px(140.)).truncate().child(name))
                                .child(icon(IconName::CaretDown, 12.).flex_none()),
                        )
                        .dropdown_menu_with_anchor(
                            gpui::Anchor::TopRight,
                            fill(this.clone(), Dock::terminal_items),
                        )
                        .into_any_element(),
                );
                // New terminal, with its shell beside it, as VS Code's `+ ⌄` is.
                let mut new = div().flex().items_center().gap_0p5().child(
                    tool("terminal-new", "New terminal", IconName::Plus)
                        .on_click(cx.listener(|this, _, _, cx| this.start(true, None, cx))),
                );
                // An SSH host starts the user's login shell there; the shells listed are this
                // computer's.
                if self.host.is_none() && self.shell_choices.len() > 1 {
                    let find = this.clone();
                    new = new.child(
                        patchwork_ui::button("terminal-shells")
                            .custom(look)
                            .accessibility_label("Choose a shell")
                            .h(px(TOOL))
                            .w_5()
                            .p_0()
                            .rounded(px(radius()))
                            .child(icon(IconName::CaretDown, 12.))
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
                let log_label = name.clone().unwrap_or_else(|| "No logs yet".into());
                let mut tools = vec![
                    patchwork_ui::button("output-log")
                        .custom(look)
                        .min_w_0()
                        .flex_shrink(1.)
                        .h(px(TOOL))
                        .px_2()
                        .rounded(px(radius()))
                        .accessibility_label(format!("Log: {}", name.as_deref().unwrap_or("none")))
                        .child(
                            div()
                                .flex()
                                .min_w_0()
                                .items_center()
                                .gap_1p5()
                                .text_size(px(fs_md()))
                                .child(div().min_w_0().truncate().child(log_label))
                                .child(icon(IconName::CaretDown, 12.).flex_none()),
                        )
                        .dropdown_menu_with_anchor(
                            gpui::Anchor::TopRight,
                            fill(this.clone(), Dock::log_items),
                        )
                        .into_any_element(),
                ];
                if let Some(channel) = channel {
                    let level = *(channel.setting)(&mut self.logging.clone());
                    let current = patchwork_domain::logging::LOG_LEVELS
                        .iter()
                        .find(|(l, _)| *l == level)
                        .map_or("", |(_, label)| label);
                    tools.push(
                        patchwork_ui::button("output-level")
                            .custom(look)
                            .min_w_0()
                            .flex_shrink(1.)
                            .h(px(TOOL))
                            .px_2()
                            .rounded(px(radius()))
                            .accessibility_label(format!("{} log level: {current}", channel.name))
                            .child(
                                div()
                                    .flex()
                                    .min_w_0()
                                    .items_center()
                                    .gap_1p5()
                                    .text_size(px(fs_md()))
                                    .child(div().min_w_0().truncate().child(current))
                                    .child(icon(IconName::CaretDown, 12.).flex_none()),
                            )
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
                                Ok(logs) => patchwork_ui::open_with_system(&logs, cx),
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
        }
    }

    /// The terminals' tabs, Quilt's tab bar over the active one once there is more than one.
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
                let close = patchwork_ui::button(("shell-kill", id as usize))
                    .ghost()
                    .xsmall()
                    .icon(IconName::X)
                    .accessibility_label(format!("Close {label}"))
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
                quilt::tab::tab(("shell", id as usize))
                    .cursor_pointer()
                    .aria_label(label.clone())
                    .group("shell-tab")
                    // Right-click on the name opens the terminal's menu.
                    .child(
                        div()
                            .id(("shell-tab-label", id as usize))
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .when(exited, |d| d.line_through().opacity(0.6))
                            .child(label)
                            .context_menu(move |menu, _, _| {
                                let weak = weak.clone();
                                menu.item(rename_item(weak.clone(), id)).item(
                                    PopupMenuItem::element(|_, cx| {
                                        div()
                                            .text_color(patchwork_ui::theme(cx).danger)
                                            .child("Kill terminal")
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
                    .child(close)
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
            .min_w_0()
            .overflow_hidden()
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
        if let Some(id) = active {
            items.push(rename_item(this.clone(), id));
        }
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

fn rename_item(dock: WeakEntity<Dock>, id: u32) -> PopupMenuItem {
    use patchwork_ui::editor::{Input, TextArea};
    use quilt::overlay::{DialogButtonProps, DialogExt as _};
    PopupMenuItem::new("Rename terminal…").on_click(move |_, window, cx| {
        let Some(target) = dock.upgrade() else {
            return;
        };
        let Some(shell) = target.read(cx).shells.iter().find(|s| s.id == id) else {
            return;
        };
        let name = shell.default_name.clone();
        let value = shell.name.clone();
        let field = cx.new(|cx| TextArea::input(cx).placeholder(name).default_value(value));
        let input = field.clone();
        let dock = dock.clone();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let dock = dock.clone();
            let input = input.clone();
            dialog
                .title("Rename terminal")
                .child(
                    Input::new(&input)
                        .cleanable(true)
                        .aria_label("Terminal name"),
                )
                .button_props(
                    DialogButtonProps::default()
                        .ok_text("Rename")
                        .show_cancel(true),
                )
                .on_ok(move |_, _, cx| {
                    let value = input.read(cx).value().trim().to_owned();
                    let _ = dock.update(cx, |dock, cx| {
                        if let Some(shell) = dock.shells.iter_mut().find(|s| s.id == id) {
                            shell.name = if value.is_empty() {
                                shell.default_name.clone()
                            } else {
                                value
                            };
                            cx.notify();
                        }
                    });
                    true
                })
        });
        field.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_everything(window, cx);
        });
    })
}
