//! The menu drawn over the chat box while a `/` command, `$` skill, `@` file or `&` agent is
//! typed, as the web composer's slash and mention menus.

use super::commands::scored;
use super::commands::Item;
use super::commands::commands;
use super::commands::file_items;
use super::commands::FILE_LIMIT;
use super::commands::token;
use super::commands::{Runs, Token, runs_of};
use super::open_menu::Mentions;
use super::chats::chat_items;
use super::rows;
use patchwork_client::AppState;
use std::rc::Rc;
use gpui::{AnyElement, WeakEntity, Window, deferred, div, prelude::*, px, relative};
use patchwork_domain::provider::AgentKind;
use crate::chat::composer::Composer;
use crate::chat::composer::menus::Roles;
use crate::chat::host::Mention;
use patchwork_ui::chat::{sigils::SigilKind, sigils::Sigils};
use patchwork_ui::Theme;
use patchwork_ui::{Choice, fill_menu};
use quilt::menu::PopupMenu;
use gpui::Focusable as _;

impl Composer {
    /// Works out the menu for the word before the caret, reading its list when it opens, and
    /// draws it when it shows.
    pub(in crate::chat::composer) fn sigil_menu(
        &mut self,
        agent: AgentKind,
        t: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let sigils = cx.try_global::<Sigils>().cloned().unwrap_or_default();
        let editor = self.editor.read(cx);
        let token = editor
            .caret()
            .and_then(|caret| token(&editor.content, caret, &sigils));
        let kind = token.as_ref().map(|tk| tk.kind);
        let project = self.host.project(cx).map(|p| p.id.clone());
        // The host may list its own places for `@`, as the orchestrator page lists projects and
        // chats.
        let mentions = self
            .host
            .mentions(cx)
            .filter(|_| kind == Some(SigilKind::Files));
        let typed = kind.map(|kind| (kind, project));
        if typed != self.sigil.kind {
            self.sigil.kind = typed;
            match kind {
                Some(SigilKind::Files) if mentions.is_none() => self.load_files(cx),
                Some(SigilKind::Skills) => self.load_skills(cx),
                Some(SigilKind::Agents) => self.load_roles(cx),
                _ => {}
            }
        }
        if let Some(mentions) = mentions {
            let token = token.filter(|_| !self.sigil.closed);
            return self.mention_menu(&mentions, token, window, cx);
        }
        self.sigil.mentions = None;
        let open = token.filter(|_| !self.sigil.closed).and_then(|tk| {
            let query = tk.query();
            let items = match tk.kind {
                SigilKind::Files => return Some((file_items(&self.sigil.files, &query), tk)),
                // `/new` and `/clear` only run as the whole message, so later in a draft they
                // are not offered: picking one would have to replace what is written. Any other
                // command typed later moves to the front when the message is sent.
                // Read only while "/" is typed, not copied for every frame.
                SigilKind::Commands => commands(
                    agent,
                    self.host
                        .chat(cx)
                        .map_or(&[][..], |chat| chat.slash_commands.as_slice()),
                )
                .into_iter()
                .filter(|item| {
                    tk.whole || runs_of(&item.name) != Some(Runs::Send) || item.name == "/compact"
                })
                .collect(),
                SigilKind::Skills => self
                    .sigil
                    .skills
                    .iter()
                    .map(|(name, description)| Item {
                        name: format!("${name}"),
                        description: description.clone().unwrap_or_else(|| "Skill".into()),
                    })
                    .collect(),
                SigilKind::Agents => match &self.roles {
                    Roles::Loaded(agents) => agents
                        .iter()
                        .map(|a| Item {
                            name: format!("&{}", a.name),
                            description: a.description.clone().unwrap_or_else(|| "Agent".into()),
                        })
                        .collect(),
                    Roles::Loading => Vec::new(),
                },
                SigilKind::Chats => {
                    let state = AppState::get(cx);
                    let open = self.host.chat(cx).map(|c| c.id.as_str());
                    let (items, ids) = chat_items(&state.chats, open, &state.settings.projects);
                    self.sigil.chat_ids = ids;
                    let items = scored(items, &query);
                    return (!items.is_empty()).then_some((items, tk));
                }
            };
            let items = scored(items, &query);
            // Later in a draft, a "/" that matches nothing is a path, so no menu shows for it.
            (tk.whole || !items.is_empty()).then_some((items, tk))
        });
        let has_items = open.as_ref().is_some_and(|(items, _)| !items.is_empty());
        self.editor.update(cx, |e, _| e.menu_keys = has_items);
        let Some((items, tk)) = open else {
            self.sigil.open = None;
            return None;
        };
        self.sigil.highlight = self.sigil.highlight.min(items.len().saturating_sub(1));
        let items: Rc<[Item]> = items.into();
        // Quilt's list draws the rows; the keys stay in the draft, which moves its highlight.
        let list = self.sigil_list(window, cx);
        let (kind, sigil) = (tk.kind, sigils.of(tk.kind));
        let highlight = self.sigil.highlight;
        rows::show(&list, kind, sigil, Rc::clone(&items), highlight, window, cx);
        self.sigil.open = Some((tk, items));
        Some(
            div()
                .absolute()
                .left_0()
                .right_0()
                .bottom(relative(1.))
                .pb_1p5()
                .child(deferred(rows::card(&list, t, cx)).with_priority(1))
                .into_any_element(),
        )
    }
}

impl Composer {
    /// Quilt’s menu over the chat box, listing the host's places for the `@` word `token`:
    /// each with its own places in a menu beside it, or, once a name is typed, every place with
    /// it in its name or where it is.
    fn mention_menu(
        &mut self,
        mentions: &[Mention],
        token: Option<Token>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let listed = token.map(|tk| {
            let query = tk.query();
            let items = mention_items(mentions, &query, &cx.weak_entity());
            (tk, query, items)
        });
        let Some((tk, query, (ids, items))) = listed.filter(|(_, _, (ids, _))| !ids.is_empty())
        else {
            self.sigil.open = None;
            self.sigil.mentions = None;
            self.editor.update(cx, |e, _| e.menu_keys = false);
            return None;
        };
        self.editor.update(cx, |e, _| e.menu_keys = true);
        self.sigil.open = Some((tk, Rc::from([])));
        let made_for = (query, ids);
        if self.sigil.mentions.as_ref().map(|m| &m.made_for) != Some(&made_for) {
            // The keys stay in the draft, and go back there when the menu closes.
            let draft = self.editor.focus_handle(cx);
            let menu = PopupMenu::build(window, cx, move |m, window, cx| {
                let m = m
                    .min_w(px(220.))
                    .max_h(px(420.))
                    .scrollable(true)
                    .action_context(draft)
                    .label("Projects and chats");
                fill_menu(m, &items, window, cx)
            });
            self.sigil.mentions = Some(Mentions::new(made_for, menu, cx));
        }
        let menu = self.sigil.mentions.as_ref()?.menu.clone();
        Some(
            div()
                .absolute()
                .left_0()
                .bottom(relative(1.))
                .pb_1p5()
                .child(deferred(menu).with_priority(quilt::overlay::POPUP_PRIORITY))
                .into_any_element(),
        )
    }
}

/// The rows for the host's `mentions`, and the ids of the places they pick: each place with its
/// own in a menu beside it, or, for a typed `query`, every place whose name or whereabouts hold
/// it, with where it is after its name.
fn mention_items(
    mentions: &[Mention],
    query: &str,
    composer: &WeakEntity<Composer>,
) -> (Vec<String>, Vec<Choice>) {
    let mut ids = Vec::new();
    let mut pick = |m: &Mention| {
        ids.push(m.id.clone());
        let (id, composer) = (m.id.clone(), composer.clone());
        Choice::new(m.label.clone(), move |window, cx| {
            let (id, composer) = (id.clone(), composer.clone());
            // The menu runs its row inside the composer's own key handling, so the pick waits
            // until that is done.
            window.defer(cx, move |window, cx| {
                let _ = composer.update(cx, |this, cx| this.pick_mention(&id, window, cx));
            });
        })
        .icon(m.icon)
    };
    let items = if query.is_empty() {
        fn tree(m: &Mention, pick: &mut dyn FnMut(&Mention) -> Choice) -> Choice {
            let item = if m.children.is_empty() {
                pick(m)
            } else {
                let rows = m.children.iter().map(|c| tree(c, pick)).collect();
                Choice::submenu(m.label.clone(), rows).icon(m.icon)
            };
            if m.separated { item.separated() } else { item }
        }
        mentions.iter().map(|m| tree(m, &mut pick)).collect()
    } else {
        mentions
            .iter()
            .flat_map(|m| {
                if m.children.is_empty() {
                    std::slice::from_ref(m)
                } else {
                    m.children.as_slice()
                }
            })
            .filter(|m| {
                m.label.to_lowercase().contains(query) || m.detail.to_lowercase().contains(query)
            })
            .take(FILE_LIMIT)
            .map(|m| pick(m).detail(m.detail.clone()))
            .collect()
    };
    (ids, items)
}
