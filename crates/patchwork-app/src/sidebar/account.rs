//! The sidebar footer's account switcher: every provider's accounts in one menu, the account the
//! open chat or the next task runs as checked. Picking one switches to it, like the account
//! chip in the composer, or moves the chat to that provider's account.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{Anchor, AnyElement, Window, WeakEntity, div, prelude::*, px};
use quilt::button::ButtonVariants as _;
use patchwork_client::AppState;
use patchwork_client::local::core::accounts::{ACCOUNT_PROVIDERS, own_id};
use patchwork_ui::icons::{IconName, icon};
use patchwork_ui::logos::agent_label;
use patchwork_ui::{ICON_BUTTON_ICON, ICON_BUTTON_SIZE, chrome_button_look, radius};
use quilt::menu::{DropdownMenu as _, PopupMenuItem};

use crate::window::Workspace;

/// How long loaded account labels are reused while the app state keeps changing.
const IDENTITIES_FRESH: Duration = Duration::from_secs(10);

/// The sidebar footer's account switcher button.
pub struct AccountSwitcher {
    workspace: WeakEntity<Workspace>,
    /// Whether the menu is open, which lights the button.
    menu_open: bool,
    /// What each account is called in the menu: its provider-reported email where there is one,
    /// else a short status for a provider's own sign-in, else the account's name, by account id.
    /// Read as the open menu draws each row, so labels that arrive after it opened show.
    identities: Rc<RefCell<HashMap<String, String>>>,
    /// When the labels were last asked of the providers.
    identities_at: Option<Instant>,
}

impl AccountSwitcher {
    /// The closed switcher over `workspace`.
    pub(crate) fn new(workspace: WeakEntity<Workspace>, cx: &mut Context<Self>) -> Self {
        AppState::observe(cx, |this, cx| {
            this.refresh_identities(false, cx);
            cx.notify();
        })
        .detach();
        if let Some(workspace) = workspace.upgrade() {
            cx.observe(&workspace, |_, _, cx| cx.notify()).detach();
        }
        let mut switcher = Self {
            workspace,
            menu_open: false,
            identities: Rc::new(RefCell::new(HashMap::new())),
            identities_at: None,
        };
        switcher.refresh_identities(true, cx);
        switcher
    }

    /// Asks each provider who its accounts are signed in as, off the UI thread since a probe
    /// starts a CLI, so the menu shows an email rather than the provider's own `own sign-in`
    /// placeholder. Skipped while the last answer is fresh, unless `force`.
    fn refresh_identities(&mut self, force: bool, cx: &mut Context<Self>) {
        if !force
            && self
                .identities_at
                .is_some_and(|at| at.elapsed() < IDENTITIES_FRESH)
        {
            return;
        }
        self.identities_at = Some(Instant::now());
        let core = Arc::clone(AppState::get(cx).core());
        patchwork_ui::tasks::off_thread(
            cx,
            move || {
                let mut labels = HashMap::new();
                for provider in ACCOUNT_PROVIDERS {
                    for view in core.account_views(provider, None, false) {
                        let label = match view.account.identity {
                            Some(identity) => identity,
                            None if view.account.is_own() => {
                                if view.status.usable() {
                                    view.detail
                                } else {
                                    "Not signed in".to_string()
                                }
                            }
                            None => view.account.name.clone(),
                        };
                        labels.insert(view.account.id, label);
                    }
                }
                labels
            },
            |switcher, labels, cx| {
                *switcher.identities.borrow_mut() = labels;
                // The open menu's rows are views of these labels; redraw them in place.
                cx.refresh_windows();
                cx.notify();
            },
        );
    }
}

impl Render for AccountSwitcher {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(workspace) = self.workspace.upgrade() else {
            return div().into_any_element();
        };
        let groups = {
            let w = workspace.read(cx);
            w.composer
                .read(cx)
                .switch_groups(w.chat.as_ref(), w.project(cx), cx)
        };
        if groups.is_empty() {
            return div().into_any_element();
        }
        let open = self.menu_open;
        let glyph: AnyElement = icon(IconName::CircleUser, ICON_BUTTON_ICON).into_any_element();
        let weak = self.workspace.clone();
        let this = cx.entity().downgrade();
        let labels = Rc::clone(&self.identities);
        patchwork_ui::button("account-switcher")
            .custom(chrome_button_look(open, cx))
            .w(px(ICON_BUTTON_SIZE))
            .h(px(ICON_BUTTON_SIZE))
            .p_0()
            .rounded(px(radius()))
            .accessibility_label("Accounts")
            .aria_expanded(open)
            .child(glyph)
            .dropdown_menu_with_anchor(Anchor::BottomLeft, move |mut menu, _, _| {
                let mut first = true;
                for group in &groups {
                    if !first {
                        menu = menu.separator();
                    }
                    first = false;
                    menu = menu.item(PopupMenuItem::label(agent_label(group.agent)));
                    for choice in &group.choices {
                        let weak = weak.clone();
                        let agent = group.agent;
                        let account = choice.account.clone();
                        // The signed-in email when the provider reports one, so the menu says
                        // which account each row is; until it arrives, the account's name. The
                        // row reads the label as it draws, so an already-open menu updates.
                        let key = account.clone().unwrap_or_else(|| own_id(agent));
                        let identities = Rc::clone(&labels);
                        let fallback = choice.name.clone();
                        menu = menu.item(
                            PopupMenuItem::element(move |_, _| {
                                let label = identities
                                    .borrow()
                                    .get(&key)
                                    .cloned()
                                    .unwrap_or_else(|| fallback.clone());
                                div()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .child(label)
                            })
                            .icon(IconName::CircleUser)
                            .checked(choice.active)
                            .on_click(move |_, window, cx| {
                                if let Some(workspace) = weak.upgrade() {
                                    let composer = workspace.read(cx).composer.clone();
                                    composer.update(cx, |c, cx| {
                                        c.choose_account_for(agent, account.as_deref(), window, cx);
                                    });
                                }
                            }),
                        );
                    }
                }
                let weak = weak.clone();
                menu.min_w(px(230.))
                    .max_h(px(420.))
                    .scrollable(true)
                    .separator()
                    .item(
                        PopupMenuItem::new("Manage accounts…")
                            .icon(IconName::GearSix)
                            .on_click(move |_, window, cx| {
                                if let Some(workspace) = weak.upgrade() {
                                    workspace.update(cx, |w, cx| {
                                        w.open_settings(Some("accounts"), window, cx);
                                    });
                                }
                            }),
                    )
            })
            .on_open_change(move |open, _, cx| {
                let open = *open;
                let _ = this.update(cx, |switcher, cx| {
                    switcher.menu_open = open;
                    if open {
                        switcher.refresh_identities(true, cx);
                    }
                    cx.notify();
                });
            })
            .into_any_element()
    }
}
