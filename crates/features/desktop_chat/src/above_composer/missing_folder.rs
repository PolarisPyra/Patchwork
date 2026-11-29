//! The project's folder going missing: once it has been moved or deleted, a strip above the composer
//! says so and offers to point the project elsewhere, and nothing is sent until it is.

// Rust guideline compliant 2026-11-29

use crate::prelude::*;
use patchwork_client::AppState;
use std::sync::Arc;

use gpui::{Div, FontWeight, div, prelude::*, px};

use super::goal_bar::strip_action;
use patchwork_design_icons::IconName;
use patchwork_design_theme::{fs_sm, fs_xs, radius_sm, Theme};
use patchwork_design_icons::icon;

/// How often a missing folder is looked for again.
const RECHECK: std::time::Duration = std::time::Duration::from_secs(3);

/// The window's missing folder methods, for any [`ChatWindow`].
pub trait MissingFolderExt: ChatWindow {
    /// Whether the open project's folder was looked for and not found.
    fn folder_missing(&self, cx: &gpui::App) -> bool {
        let path = self.project(cx).map(|p| p.path.as_str());
        matches!(&self.folder_check, Some((checked, Some(false))) if Some(checked.as_str()) == path)
    }

    /// Looks for the open project's folder off the main thread, once per path, and keeps looking
    /// for one that is missing: a drive mounted later brings it back.
    fn check_folder(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.project(cx).map(|p| p.path.clone()) else {
            return;
        };
        if self
            .folder_check
            .as_ref()
            .is_some_and(|(checked, _)| *checked == path)
        {
            return;
        }
        self.folder_check = Some((path.clone(), None));
        let task = cx.background_spawn({
            let path = path.clone();
            async move { patchwork_client::local::core::projects::folder_found(&path) }
        });
        cx.spawn(async move |this, cx| {
            let mut found = task.await;
            loop {
                let watched = this.update(cx, |this, cx| {
                    let check = this.folder_check.as_mut().filter(|(p, _)| *p == path);
                    let Some((_, seen)) = check else {
                        return false;
                    };
                    if *seen != found {
                        *seen = found;
                        cx.notify();
                    }
                    true
                });
                // Ends once the folder is there, its host cannot be asked, or the project is no longer
                // the open one.
                if found != Some(false) || !watched.unwrap_or(false) {
                    return;
                }
                cx.background_executor().timer(RECHECK).await;
                let path = path.clone();
                found = cx
                    .background_spawn(async move {
                        patchwork_client::local::core::projects::folder_found(&path)
                    })
                    .await;
            }
        })
        .detach();
    }

    /// Asks for a folder and points the open project at it.
    fn relocate_project(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.project(cx).map(|p| p.id.clone()) else {
            return;
        };
        let core = Arc::clone(&self.core);
        patchwork_design_tasks::pick_paths(
            cx,
            gpui::PathPromptOptions {
                files: false,
                directories: true,
                multiple: false,
                prompt: None,
            },
            move |_, paths, cx| {
                let Some(path) = paths.first().map(|p| p.to_string_lossy().into_owned()) else {
                    return;
                };
                patchwork_design_tasks::off_thread(
                    cx,
                    move || core.relocate_project(&id, &path),
                    move |this, moved, cx| {
                        if let Err(e) = moved {
                            AppState::set_error(cx, Some(e.to_string()));
                        }
                        AppState::update(cx, AppState::reload_settings);
                        this.folder_check = None;
                        this.reload(cx);
                    },
                );
            },
        );
    }
}

impl<W: ChatWindow> MissingFolderExt for W {}

pub fn missing_folder<W: ChatWindow>(w: &mut W, t: &Theme, cx: &mut Context<W>) -> Option<Div> {
    w.check_folder(cx);
    if !w.folder_missing(cx) {
        return None;
    }
    let path = w.project(cx)?.path.clone();
    Some(
        div()
            .mb_1p5()
            .overflow_hidden()
            .rounded(px(radius_sm()))
            .border_1()
            .border_color(t.border)
            .bg(t.bg_panel)
            .text_size(px(fs_sm()))
            .child(
                div()
                    .flex()
                    .h_9()
                    .min_w_0()
                    .items_center()
                    .gap_2()
                    // The strip's `overflow_hidden` clips to a rectangle, so the row rounds its
                    // own corners to match the strip's.
                    .rounded(px(radius_sm()))
                    .bg(t.bg_app)
                    .px_2p5()
                    .child(
                        icon(IconName::Folder, 13.)
                            .flex_none()
                            .text_color(t.text_subtle),
                    )
                    .child(
                        div()
                            .flex_none()
                            .whitespace_nowrap()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.text)
                            .child("Folder not found"),
                    )
                    .child(
                        div()
                            .id("missing-folder-path")
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(fs_xs()))
                            .text_color(t.text_muted)
                            .tooltip({
                                let path: gpui::SharedString = path.clone().into();
                                move |window, cx| {
                                    gpui::component::tooltip::Tooltip::new(path.clone())
                                        .build(window, cx)
                                }
                            })
                            .child(path),
                    )
                    .child(
                        strip_action("change-folder", "Change folder", t)
                            .on_click(cx.listener(|w, _, _, cx| w.relocate_project(cx))),
                    ),
            ),
    )
}
