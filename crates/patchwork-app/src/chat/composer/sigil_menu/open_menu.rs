//! The open menu, and reading the files and skills it lists.

use patchwork_client::AppState;
use super::commands::Item;
use super::commands::Token;
use super::rows::SigilRows;
use std::rc::Rc;
use std::sync::Arc;
use super::rows::Picked;
use quilt::menu::PopupMenu;
use gpui::{App, DismissEvent, Entity, Subscription, Window, prelude::*};
use crate::chat::composer::Composer;
use patchwork_ui::chat::sigils::SigilKind;

/// The host's places, in Quilt’s menu: what it was made for, and the menu.
pub(super) struct Mentions {
    /// The word typed after `@` and the ids listed, which make a new menu when they change.
    pub(super) made_for: (String, Vec<String>),
    pub(super) menu: Entity<PopupMenu>,
    _dismissed: Subscription,
}

impl Mentions {
    pub(super) fn new(
        made_for: (String, Vec<String>),
        menu: Entity<PopupMenu>,
        cx: &mut Context<Composer>,
    ) -> Self {
        // A press outside hides it, as Escape does, until the draft changes; a pick changes the
        // draft, which shows it again for the word then typed.
        let dismissed = cx.subscribe(&menu, |this, _, _: &DismissEvent, cx| {
            this.sigil.closed = true;
            cx.notify();
        });
        Self {
            made_for,
            menu,
            _dismissed: dismissed,
        }
    }
}

#[derive(Default)]
pub struct SigilMenu {
    /// Escape hid the menu; it shows again once the draft changes.
    pub(super) closed: bool,
    pub(super) highlight: usize,
    /// The kind of word last under the caret, and the project it was typed in: its list is read
    /// again each time a menu opens, and when the project changes under it.
    pub(super) kind: Option<(SigilKind, Option<String>)>,
    pub(super) files: Vec<super::commands::Candidate>,
    /// The menu `@` opens when the host lists its own places in place of files.
    pub(super) mentions: Option<Mentions>,
    /// The enabled skills' names and descriptions.
    pub(super) skills: Vec<(String, Option<String>)>,
    /// The word and entries of the open menu, as last drawn.
    pub(super) open: Option<(Token, Rc<[Item]>)>,
    /// The list of the entries, made the first time a menu shows.
    pub(super) list: Option<Rows>,
    pub(super) chat_ids: Vec<(String, String)>,
    pub(in crate::chat::composer) picked_chats: Vec<(String, String)>,
    /// The files and folders picked from the `@` menu, as written: `@path`, a folder ending in `/`.
    pub(super) picked_files: Vec<String>,
    /// The draft as last seen, so each change can tell what it put in.
    pub(super) seen: String,
}

/// The list of the open menu's entries, and the composer hearing a click on one.
pub(super) struct Rows {
    pub(super) state: Entity<SigilRows>,
    _picked: Subscription,
}

impl Composer {
    /// The list the menu's entries are drawn in.
    pub(super) fn sigil_list(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<SigilRows> {
        if let Some(rows) = &self.sigil.list {
            return rows.state.clone();
        }
        let state = cx.new(|_| SigilRows::new());
        // The list reports a click on a row as a pick; the keys never reach it.
        let picked = cx.subscribe_in(&state, window, |this, _, event: &Picked, window, cx| {
            this.sigil_select(event.0, window, cx);
        });
        self.sigil.list = Some(Rows {
            state: state.clone(),
            _picked: picked,
        });
        state
    }

    /// The draft changed: the menu shows again, from the top, for the word now typed.
    pub(in crate::chat::composer) fn draft_changed(&mut self) {
        self.sigil.closed = false;
        self.sigil.highlight = 0;
    }

    /// Another draft came in whole, such as another chat's: it is what later edits are told
    /// apart from, and no menu opens for its last word until the person types.
    pub(in crate::chat::composer) fn draft_swapped(&mut self, cx: &App) {
        self.sigil.seen = self.editor.read(cx).content.clone();
        self.sigil.closed = true;
        self.sigil.highlight = 0;
    }

    pub(super) fn load_files(&mut self, cx: &mut Context<Self>) {
        let Some(project) = self.host.project(cx).map(|p| p.id.clone()) else {
            self.sigil.files.clear();
            return;
        };
        let core = Arc::clone(AppState::get(cx).core());
        self.sigil.files.clear();
        let listed = project.clone();
        patchwork_ui::tasks::off_thread(
            cx,
            move || core.list_files(&project).map(super::commands::index_files),
            move |this, files, cx| {
                // A listing that arrives after the project changed is another project's files.
                let current = this
                    .sigil
                    .kind
                    .as_ref()
                    .and_then(|(_, project)| project.as_ref());
                if current != Some(&listed) {
                    return;
                }
                match files {
                    Ok(files) => this.sigil.files = files,
                    Err(e) => {
                        log::warn!(error:% = e; "could not list the project's files: {{error}}");
                    }
                }
                cx.notify();
            },
        );
    }

    pub(super) fn load_skills(&mut self, cx: &mut Context<Self>) {
        let settings = AppState::get(cx).settings.shared();
        let project = self.host.project(cx);
        let listed = project.map(|p| p.id.clone());
        let root = project.map(|p| std::path::PathBuf::from(&p.path));
        let task = cx.background_spawn(async move {
            patchwork_client::local::core::extensions::skills::all_in_project(
                &settings,
                root.as_deref(),
            )
        });
        cx.spawn(async move |this, cx| {
            let skills = task.await;
            this.update(cx, |this, cx| {
                let current = this
                    .sigil
                    .kind
                    .as_ref()
                    .and_then(|(_, project)| project.as_ref());
                if current != listed.as_ref() {
                    return;
                }
                this.sigil.skills = skills
                    .into_iter()
                    .filter(|s| s.enabled)
                    .map(|s| (s.name, s.description))
                    .collect();
                cx.notify();
            })
        })
        .detach();
    }
}
