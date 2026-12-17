//! The dialogs and menus drawn over the window: what is open, and drawing them.

pub(crate) mod activity_replay;
pub(crate) mod add_project;
pub(crate) mod attention_inbox;
pub(crate) mod branch_switcher;
pub(crate) mod chat_outline;
pub(crate) mod credential;
pub(crate) mod granular;
pub(crate) mod handoff;
pub(crate) mod interrupted;
pub(crate) mod model_switcher;
pub(crate) mod prompt_history;
pub(crate) mod prompt_studio;
pub(crate) mod workflows;

use std::sync::Arc;

use gpui::{App, Entity, StyleRefinement, Window, deferred, div, prelude::*};
use crate::dialogs::add_project::AddProject;
use crate::dialogs::attention_inbox::AttentionInboxDialog;
use crate::dialogs::branch_switcher::BranchSwitcherDialog;
use crate::dialogs::chat_outline::ChatOutlineDialog;
use crate::background::BackgroundDialog;
use crate::dialogs::credential::CredentialDialog;
use crate::dialogs::granular::GranularDialog;
use crate::dialogs::model_switcher::ModelSwitcherDialog;
use crate::search::Palette;
use crate::settings::SettingsDialog;

use crate::screens::background::Owner;

/// The dialogs and menus over the window, each while it is open.
///
/// The workspace opens and closes them, since what each does when it closes reaches into the
/// rest of the window; this view keeps them and draws them over everything.
pub(crate) struct Dialogs {
    pub(crate) preview: Option<patchwork_ui::chat::ImagePreview>,
    /// Search, while its dialog is open. The kit's dialog layer draws it.
    pub(crate) palette: Option<Entity<Palette>>,
    pub(crate) attention_inbox: Option<Entity<AttentionInboxDialog>>,
    pub(crate) branch_switcher: Option<Entity<BranchSwitcherDialog>>,
    pub(crate) chat_outline: Option<Entity<ChatOutlineDialog>>,
    pub(crate) model_switcher: Option<Entity<ModelSwitcherDialog>>,
    pub(crate) settings: Option<Entity<SettingsDialog>>,
    pub(crate) add_project: Option<Entity<AddProject>>,
    /// A chat's background picker, with whose background it picks.
    pub(crate) background: Option<(Owner, Entity<BackgroundDialog>)>,
    pub(crate) granular: Option<Entity<GranularDialog>>,
    /// Git's sign-in questions, shown while a command waits on one.
    pub(crate) credentials: Entity<CredentialDialog>,
    /// Whether the notice asking to resume the replies the last session cut off shows.
    pub(crate) interrupted: bool,
    /// Whether the toolbar's machine menu is open.
    pub(crate) machine_menu_open: bool,
}

impl Dialogs {
    /// None open, with the dialogs that live as long as the window.
    pub(crate) fn new(credentials: Entity<CredentialDialog>) -> Self {
        Self {
            preview: None,
            palette: None,
            attention_inbox: None,
            branch_switcher: None,
            chat_outline: None,
            model_switcher: None,
            settings: None,
            add_project: None,
            background: None,
            granular: None,
            credentials,
            interrupted: false,
            machine_menu_open: false,
        }
    }

    /// Whether a dialog or a menu is over the window. It keeps the keys to itself.
    pub(crate) fn covered(&self, cx: &App) -> bool {
        self.preview.is_some()
            || self.palette.is_some()
            || self.attention_inbox.is_some()
            || self.branch_switcher.is_some()
            || self.chat_outline.is_some()
            || self.model_switcher.is_some()
            || self.settings.is_some()
            || self.background.is_some()
            || self.granular.is_some()
            || self.credentials.read(cx).is_open()
            || self.add_project.is_some()
            || self.machine_menu_open
    }
}

impl Render for Dialogs {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Laid over the whole window, as its own children were, and drawn after the rest of it.
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .children(
                self.preview
                    .as_ref()
                    .map(|preview| deferred(preview.layer(window, cx)).with_priority(2)),
            )
            // Cached, so a moving chat backdrop under them does not draw them again each frame.
            .children(
                self.settings
                    .clone()
                    .map(|d| deferred(d.cached(overlay())).with_priority(2)),
            )
            .children(
                self.background
                    .as_ref()
                    .map(|(_, d)| deferred(d.clone()).with_priority(2)),
            )
    }
}

/// The window-filling place of a dialog drawn over everything.
fn overlay() -> StyleRefinement {
    StyleRefinement::default()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
}

impl crate::window::Workspace {
    /// Asks, in a notice in the window's corner, whether to resume the `waiting` replies the last
    /// session cut off.
    pub(crate) fn ask_to_resume(
        &mut self,
        waiting: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let resuming = cx.entity().downgrade();
        let closed = resuming.clone();
        let notice = interrupted::notice(
            waiting,
            move |_, cx| {
                let _ = resuming.update(cx, |this, cx| {
                    let core = Arc::clone(&this.core);
                    let task = cx.background_spawn(async move { core.resume_interrupted() });
                    cx.spawn(async move |this, cx| {
                        task.await;
                        this.update(cx, Self::reload)
                    })
                    .detach();
                });
            },
            move |_, cx| {
                let _ = closed.update(cx, |this, cx| {
                    this.dialogs_mut(cx, |d| d.interrupted = false);
                });
            },
        );
        self.dialogs_mut(cx, |d| d.interrupted = true);
        patchwork_ui::push_toast(notice, window, cx);
    }

    /// Takes down the notice asking to resume interrupted replies. Returns whether it showed.
    pub(crate) fn dismiss_resume(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.dialogs.read(cx).interrupted {
            return false;
        }
        patchwork_ui::remove_toast::<interrupted::InterruptedNotice>(window, cx);
        true
    }

    /// Settings, while open.
    pub(crate) fn settings_dialog(&self, cx: &App) -> Option<Entity<SettingsDialog>> {
        self.dialogs.read(cx).settings.clone()
    }

    /// Changes what is open over the window, and draws it again.
    pub(crate) fn dialogs_mut<R>(&self, cx: &mut App, change: impl FnOnce(&mut Dialogs) -> R) -> R {
        self.dialogs.update(cx, |d, cx| {
            let changed = change(d);
            cx.notify();
            changed
        })
    }
}
