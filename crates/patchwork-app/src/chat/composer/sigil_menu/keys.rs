//! The menu's keys, and what picking a row does.

use patchwork_client::AppState;
use super::commands::{Runs, runs_of};
use super::rows;
use std::ops::Range;
use std::sync::Arc;
use quilt::menu::{Confirm, SelectDown, SelectUp};
use gpui::{Focusable as _, PromptLevel, Window, prelude::*};
use crate::chat::composer::Composer;
use crate::chat::composer::menus::Menu;
use crate::chat::host::ChatEvent;
use patchwork_ui::chat::{sigils::SigilKind, sigils::Sigils};

impl Composer {
    /// Up or Down while the menu has the keys.
    pub(in crate::chat::composer) fn sigil_arrow(
        &mut self,
        step: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.mention_key(if step < 0 { "up" } else { "down" }, window, cx) {
            return;
        }
        let count = self.sigil.open.as_ref().map_or(0, |(_, items)| items.len());
        if count > 0 {
            let next = (self.sigil.highlight as isize + step).rem_euclid(count as isize) as usize;
            self.sigil.highlight = next;
            if let Some(list) = &self.sigil.list {
                rows::highlight(&list.state, next, window, cx);
            }
            cx.notify();
        }
    }

    /// Tab: a folder opens, listing what is in it; anything else is picked.
    pub(in crate::chat::composer) fn sigil_tab(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.mention_key("tab", window, cx) {
            return;
        }
        let Some((tk, items)) = &self.sigil.open else {
            return;
        };
        let Some(item) = items.get(self.sigil.highlight) else {
            return;
        };
        if tk.kind == SigilKind::Files && item.name.ends_with('/') {
            let sigils = cx.try_global::<Sigils>().cloned().unwrap_or_default();
            let text = format!("{}{}", sigils.of(SigilKind::Files), item.name);
            let range = tk.range.clone();
            self.editor
                .update(cx, |e, cx| e.replace(range, &text, window, cx));
            return;
        }
        let name = item.name.clone();
        self.complete(&name, window, cx);
    }

    /// Enter picks the highlighted entry, unless nothing is listed or the command is typed in
    /// full, which sends it. True when it picked.
    pub(in crate::chat::composer) fn sigil_enter(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.sigil.mentions.is_some() {
            return self.mention_key("enter", window, cx);
        }
        let Some((tk, items)) = &self.sigil.open else {
            return false;
        };
        let Some(item) = items.get(self.sigil.highlight) else {
            return false;
        };
        if tk.kind != SigilKind::Files && tk.text.eq_ignore_ascii_case(&item.name) {
            return false;
        }
        let name = item.name.clone();
        // Later in a draft, a command that runs on pick runs, as a click does, and keeps the rest.
        if tk.kind == SigilKind::Commands && !tk.whole && runs_of(&name) == Some(Runs::Pick) {
            let token = tk.range.clone();
            self.run_local(&name, Some(token), window, cx);
            return true;
        }
        self.complete(&name, window, cx);
        true
    }

    /// Escape hides the open menu until the draft changes. True when one was open.
    pub(in crate::chat::composer) fn sigil_escape(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.mention_key("escape", window, cx) {
            return true;
        }
        if self.sigil.open.is_none() {
            return false;
        }
        self.sigil.closed = true;
        cx.notify();
        true
    }

    /// A row was clicked: a command that runs on pick runs at once, and anything else goes in.
    pub(super) fn sigil_select(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some((tk, items)) = &self.sigil.open else {
            return;
        };
        let Some(item) = items.get(i) else {
            return;
        };
        let name = item.name.clone();
        if tk.kind == SigilKind::Commands && runs_of(&name) == Some(Runs::Pick) {
            // Only the word typed goes; whatever else is written stays.
            let token = (!tk.whole).then(|| tk.range.clone());
            self.run_local(&name, token, window, cx);
            return;
        }
        self.complete(&name, window, cx);
    }

    /// Hands `key` to the menu of the host's mentions, when it is open. True when it took it;
    /// Escape it leaves to hide the menu as any other.
    fn mention_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(mentions) = &self.sigil.mentions else {
            return false;
        };
        let action: Box<dyn gpui::Action> = match key {
            "up" => Box::new(SelectUp),
            "down" => Box::new(SelectDown),
            "enter" | "tab" => Box::new(Confirm),
            _ => return false,
        };
        // The keys stay in the draft, so the menu is handed them where it was drawn.
        let focus = mentions.menu.focus_handle(cx);
        focus.dispatch_action(action.as_ref(), window, cx);
        cx.notify();
        true
    }

    /// Picks the host's mention `id`: its `@` word leaves the draft and the host is told.
    pub(super) fn pick_mention(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((tk, _)) = &self.sigil.open {
            let range = tk.range.clone();
            self.editor
                .update(cx, |e, cx| e.replace(range, "", window, cx));
        }
        self.sigil.mentions = None;
        self.host.mention(id, cx);
        self.focus(window, cx);
        cx.notify();
    }

    /// Puts the pick in the draft. Later in the draft it replaces just the word typed; a pick
    /// for a draft that is only that word replaces the draft.
    fn complete(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some((tk, _)) = &self.sigil.open else {
            return;
        };
        let range = if tk.kind == SigilKind::Files || !tk.whole {
            tk.range.clone()
        } else {
            0..self.editor.read(cx).content.len()
        };
        let mut name = name.to_string();
        if tk.kind == SigilKind::Chats {
            let id = self
                .sigil
                .chat_ids
                .iter()
                .find(|(n, _)| *n == name)
                .map(|(_, id)| id.clone());
            name = format!("# {}", name.get(1..).unwrap_or_default());
            if let Some(id) = id {
                self.sigil.picked_chats.retain(|(n, _)| *n != name);
                self.sigil.picked_chats.push((name.clone(), id.clone()));
                self.start_handoff(id, window, cx);
            }
            self.sync_mentions(cx);
        } else if tk.kind == SigilKind::Files {
            // Kept as `@path`, which the editor draws as the file's or folder's icon and name.
            name = format!("@{name}");
            if !self.sigil.picked_files.contains(&name) {
                self.sigil.picked_files.push(name.clone());
            }
            self.sync_mentions(cx);
        }
        let text = format!("{name} ");
        self.editor
            .update(cx, |e, cx| e.replace(range, &text, window, cx));
        self.focus(window, cx);
    }

    /// Runs a command Patchwork handles itself (`runLocalCommand`). With `token`, the command was
    /// picked later in a draft and only that word is taken out; without, the draft is cleared.
    pub(in crate::chat::composer) fn run_local(
        &mut self,
        name: &str,
        token: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if name == "/clear" {
            return self.clear_chat(window, cx);
        }
        match token {
            Some(token) => {
                // The word goes with one space beside it, so no double space is left.
                let content = &self.editor.read(cx).content;
                let token = if content[token.end..].starts_with(' ') {
                    token.start..token.end + 1
                } else if content[..token.start].ends_with(' ') {
                    token.start - 1..token.end
                } else {
                    token
                };
                self.editor
                    .update(cx, |e, cx| e.replace(token, "", window, cx));
            }
            None => self.editor.update(cx, |e, cx| e.clear(window, cx)),
        }
        match name {
            "/compact" => cx.emit(ChatEvent::Command("/compact")),
            "/model" => self.open_menu(Menu::Model, window, cx),
            "/access" => self.open_menu(Menu::Access, window, cx),
            "/role" => self.open_menu(Menu::Agent, window, cx),
            // /new starts a fresh chat; the current one is kept in the sidebar.
            "/new" => cx.emit(ChatEvent::NewChat),
            _ => {}
        }
        cx.notify();
    }

    /// /clear asks first: the messages are deleted and cannot be recovered.
    fn clear_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chat = self.host.chat(cx).map(|chat| {
            let detail = format!(
                "Clear {}? Its messages are deleted and the agent forgets this conversation.",
                patchwork_ui::text::display_title(&chat.title)
            );
            (chat.id.clone(), detail)
        });
        let Some((id, detail)) = chat else {
            self.editor.update(cx, |e, cx| e.clear(window, cx));
            return;
        };
        let answer = window.prompt(
            PromptLevel::Warning,
            "Clear chat",
            Some(&detail),
            &["Clear", "Cancel"],
            cx,
        );
        let core = Arc::clone(AppState::get(cx).core());
        cx.spawn_in(window, async move |this, cx| {
            if answer.await != Ok(0) {
                return;
            }
            let cleared = cx
                .background_spawn(async move { core.clear_chat(&id) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.editor.update(cx, |e, cx| e.clear(window, cx));
                this.attachments.clear();
                if let Err(e) = cleared {
                    AppState::set_error(cx, Some(e.to_string()));
                }
                cx.emit(ChatEvent::Reload);
            });
        })
        .detach();
    }
}
