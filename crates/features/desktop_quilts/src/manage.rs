//! Keeping quilts: pinning one to the gallery's top, renaming it, deleting it, and the menu
//! that does each from a card.

// Rust guideline compliant 2026-10-09

use std::sync::Arc;

use gpui::{PromptLevel, WeakEntity, Window, div, prelude::*};

use super::catalog::QuiltsPage;
use gpui::component::ActiveTheme as _;
use gpui::component::menu::{PopupMenu, PopupMenuItem};
use patchwork_design_icons::IconName;
use patchwork_design_tasks::off_thread;
use gpui::component::input::{InputEvent, InputState};

impl QuiltsPage {
    /// The menu of the quilt `id`, `pinned` or not: pin or unpin, rename, and delete.
    pub(super) fn quilt_menu(
        this: &WeakEntity<Self>,
        id: &str,
        pinned: bool,
        menu: PopupMenu,
    ) -> PopupMenu {
        let item = |label: &str,
                    icon: IconName,
                    act: fn(&mut Self, &str, &mut Window, &mut Context<Self>)| {
            let (this, id) = (this.clone(), id.to_owned());
            PopupMenuItem::new(label.to_owned())
                .icon(icon)
                .on_click(move |_, window, cx| {
                    let _ = this.update(cx, |this, cx| act(this, &id, window, cx));
                })
        };
        let delete = {
            let (this, id) = (this.clone(), id.to_owned());
            PopupMenuItem::element(|_, cx| div().text_color(cx.theme().danger).child("Delete…"))
                .icon(IconName::Trash)
                .on_click(move |_, window, cx| {
                    let _ = this.update(cx, |this, cx| this.delete(id.clone(), window, cx));
                })
        };
        menu.item(if pinned {
            item("Unpin", IconName::PushPinSlash, |this, id, _, cx| {
                this.pin(id.to_owned(), false, cx);
            })
        } else {
            item("Pin", IconName::PushPin, |this, id, _, cx| {
                this.pin(id.to_owned(), true, cx);
            })
        })
        .item(item("Rename…", IconName::PencilSimple, Self::start_rename))
        .separator()
        .item(delete)
    }

    /// Pins the quilt `id` to the gallery's top, or unpins it.
    pub(super) fn pin(&mut self, id: String, pinned: bool, cx: &mut Context<Self>) {
        if pinned {
            self.play(super::patch::Act::Hop, cx);
        }
        let core = Arc::clone(&self.core);
        // The core tells the window, which reads them again.
        off_thread(cx, move || core.pin_quilt(&id, pinned), Self::failed);
    }

    /// Opens the quilt `id` with a field in place of its title, which Enter saves and Escape
    /// leaves.
    pub(super) fn start_rename(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected.as_deref() != Some(id) {
            self.select(id.to_owned(), cx);
        }
        let Some(title) = self
            .list
            .iter()
            .find(|a| a.id == id)
            .map(|a| a.title.clone())
        else {
            return;
        };
        let field = cx.new(|cx| {
            let mut field = InputState::new(window, cx).placeholder("Title");
            field.set_value(title, window, cx);
            field
        });
        self.rename_events = Some(cx.subscribe(&field, |this, _, e: &InputEvent, cx| {
            if matches!(e, InputEvent::PressEnter { .. }) {
                this.finish_rename(cx);
            }
        }));
        let focus = gpui::Focusable::focus_handle(field.read(cx), cx);
        window.focus(&focus, cx);
        self.renaming = Some(field);
        cx.notify();
    }

    /// Saves the title typed for the opened quilt.
    pub(super) fn finish_rename(&mut self, cx: &mut Context<Self>) {
        let (Some(field), Some(id)) = (self.renaming.take(), self.selected.clone()) else {
            return;
        };
        let title = field.read(cx).value().trim().to_owned();
        cx.notify();
        if title.is_empty() || self.current().is_some_and(|a| a.title == title) {
            return;
        }
        let core = Arc::clone(&self.core);
        off_thread(cx, move || core.rename_quilt(&id, &title), Self::failed);
    }

    /// Leaves the title as it was.
    pub(super) fn cancel_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.renaming = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Asks, then deletes the quilt `id` with every version, going back to the gallery when it
    /// was the one opened.
    pub(super) fn delete(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(quilt) = self.list.iter().find(|a| a.id == id) else {
            return;
        };
        let answer = window.prompt(
            PromptLevel::Warning,
            &format!("Delete \u{201c}{}\u{201d}?", quilt.title),
            Some("Every version of it is deleted too."),
            &["Delete", "Cancel"],
            cx,
        );
        let core = Arc::clone(&self.core);
        cx.spawn(async move |this, cx| {
            if answer.await != Ok(0) {
                return;
            }
            let _ = this.update(cx, |_, cx| {
                off_thread(
                    cx,
                    move || core.delete_quilt(&id).map(|()| id),
                    |this, deleted, cx| match deleted {
                        // The core tells the window, which reads them again.
                        Ok(id) if this.selected.as_ref() == Some(&id) => this.close(cx),
                        done => this.failed(done.map(drop), cx),
                    },
                );
            });
        })
        .detach();
    }

    /// Shows what went wrong, when something did.
    fn failed(&mut self, done: Result<(), patchwork_platform::Error>, cx: &mut Context<Self>) {
        if let Err(e) = done {
            log::warn!(error:% = e; "could not change a quilt: {{error}}");
            self.error = Some(e.to_string());
            cx.notify();
        }
    }
}
