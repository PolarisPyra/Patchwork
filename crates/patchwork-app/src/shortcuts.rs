//! What the window's shortcuts and menus do: search, settings, rules, and the theme.

use patchwork_client::AppState;
use std::sync::Arc;
use std::time::Duration;

use futures::StreamExt;
use quilt::overlay::DialogExt as _;
use gpui::{Focusable as _, Window, prelude::*, px};
use patchwork_services::core::permissions::PermissionScope;
use crate::search::{Action, Palette, Picked};
use patchwork_ui::theme;
use crate::window::Workspace;

impl Workspace {
    /// Opens search, or closes it when it is open.
    pub fn toggle_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.dialogs.read(cx).palette.is_some() {
            window.close_dialog(cx);
            return self.close_palette(None, window, cx);
        }
        // The dialog gives focus back to what had it, so the window has it when nothing did.
        if window.focused(cx).is_none() {
            window.focus(&self.focus, cx);
        }
        let items = crate::screens::search::items(self, cx);
        let palette = cx.new(|cx| Palette::new(items, window, cx));
        if let Some(project) = self.project(cx).map(|p| p.id.clone()) {
            let chat = self.chat.as_ref().map(|chat| chat.id.clone());
            palette.update(cx, |p, cx| {
                p.load_files(Arc::clone(&self.core), project, chat, cx);
            });
        }
        cx.subscribe_in(&palette, window, |this, _, picked: &Picked, window, cx| {
            window.close_dialog(cx);
            this.close_palette(Some(picked.0.clone()), window, cx);
        })
        .detach();
        let workspace = cx.entity().downgrade();
        let margin_top = window.viewport_size().height * 0.15;
        let body = palette.clone();
        window.open_dialog(cx, move |dialog, _, cx| {
            let (back, closed) = (body.clone(), workspace.clone());
            dialog
                .w(px(crate::search::WIDTH))
                .p_0()
                .overflow_hidden()
                .margin_top(margin_top)
                .bg(theme(cx).bg_elevated)
                .child(body.clone())
                // Escape with nothing typed, or a press outside: naming a layout goes back to
                // searching, and searching closes.
                .on_cancel(move |_, window, cx| back.update(cx, |p, cx| p.back_out(window, cx)))
                .on_close(move |_, window, cx| {
                    let _ = closed.update(cx, |this, cx| this.close_palette(None, window, cx));
                })
        });
        window.focus(&palette.focus_handle(cx), cx);
        self.dialogs_mut(cx, |d| d.palette = Some(palette));
        cx.notify();
    }

    /// Opens `dialog` elevated over the window, clearing its dialog slot when it closes.
    fn open_elevated_dialog<D: gpui::Render + 'static>(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        width: f32,
        margin_ratio: f32,
        dialog: &gpui::Entity<D>,
        clear: fn(&mut Self, &mut Context<Self>),
    ) {
        let workspace = cx.entity().downgrade();
        let margin_top = window.viewport_size().height * margin_ratio;
        let body = dialog.clone();
        window.open_dialog(cx, move |dialog, _, cx| {
            let closed = workspace.clone();
            dialog
                .w(px(width))
                .p_0()
                .overflow_hidden()
                .margin_top(margin_top)
                .bg(theme(cx).bg_elevated)
                .child(body.clone())
                .on_close(move |_, _, cx| {
                    let _ = closed.update(cx, |this, cx| {
                        clear(this, cx);
                        cx.notify();
                    });
                })
        });
    }

    pub fn toggle_branch_switcher(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.dialogs.read(cx).branch_switcher.is_some() {
            window.close_dialog(cx);
            self.dialogs_mut(cx, |d| d.branch_switcher = None);
            cx.notify();
            return;
        }
        let Some(project) = self.project(cx).cloned() else {
            return;
        };
        let chat_id = self.chat.as_ref().map(|t| t.id.clone());
        let root = match self.core.source_root(&project.id, chat_id.as_deref()) {
            Ok(root) => root,
            Err(e) => {
                AppState::set_error(cx, Some(format!("Couldn't open branch switcher. {e}")));
                cx.notify();
                return;
            }
        };
        if window.focused(cx).is_none() {
            window.focus(&self.focus, cx);
        }
        let project_id = project.id.clone();
        let dialog_view = cx.new(|cx| {
            crate::dialogs::branch_switcher::BranchSwitcherDialog::new(
                project.name.clone(),
                root,
                window,
                cx,
            )
        });
        cx.subscribe_in(
            &dialog_view,
            window,
            move |this, _, event: &crate::dialogs::branch_switcher::BranchEvent, window, cx| {
                window.close_dialog(cx);
                this.dialogs_mut(cx, |d| d.branch_switcher = None);
                if let crate::dialogs::branch_switcher::BranchEvent::Checkout(name) = event {
                    this.checkout_branch(project_id.clone(), chat_id.clone(), name.clone(), cx);
                }
                cx.notify();
            },
        )
        .detach();
        self.open_elevated_dialog(
            window,
            cx,
            crate::dialogs::branch_switcher::WIDTH,
            0.14,
            &dialog_view,
            |this, cx| this.dialogs_mut(cx, |d| d.branch_switcher = None),
        );
        dialog_view.update(cx, |d, cx| d.focus_search(window, cx));
        self.dialogs_mut(cx, |d| d.branch_switcher = Some(dialog_view));
        cx.notify();
    }

    fn checkout_branch(
        &mut self,
        project_id: String,
        chat_id: Option<String>,
        name: String,
        cx: &mut Context<Self>,
    ) {
        let core = Arc::clone(&self.core);
        let task = cx.background_spawn(async move {
            core.repo_action(
                &project_id,
                chat_id.as_deref(),
                patchwork_services::core::source_control::RepoAction::Checkout {
                    name,
                    detached: false,
                },
            )
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                if let Err(e) = result {
                    AppState::set_error(cx, Some(format!("Couldn't switch branch. {e}")));
                }
                this.load_git(cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub fn toggle_chat_outline(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.dialogs.read(cx).chat_outline.is_some() {
            window.close_dialog(cx);
            self.dialogs_mut(cx, |d| d.chat_outline = None);
            cx.notify();
            return;
        }
        let Some(chat) = self.chat.clone() else {
            return;
        };
        if window.focused(cx).is_none() {
            window.focus(&self.focus, cx);
        }
        let dialog_view =
            cx.new(|cx| crate::dialogs::chat_outline::ChatOutlineDialog::new(&chat, window, cx));
        cx.subscribe_in(
            &dialog_view,
            window,
            |this, _, event: &crate::dialogs::chat_outline::OutlineEvent, window, cx| {
                window.close_dialog(cx);
                this.dialogs_mut(cx, |d| d.chat_outline = None);
                if let crate::dialogs::chat_outline::OutlineEvent::Jump(row) = event {
                    this.jump_to_row(*row, window, cx);
                }
                cx.notify();
            },
        )
        .detach();
        self.open_elevated_dialog(
            window,
            cx,
            crate::dialogs::chat_outline::WIDTH,
            0.14,
            &dialog_view,
            |this, cx| this.dialogs_mut(cx, |d| d.chat_outline = None),
        );
        dialog_view.update(cx, |d, cx| d.focus_search(window, cx));
        self.dialogs_mut(cx, |d| d.chat_outline = Some(dialog_view));
        cx.notify();
    }

    pub fn open_attention_inbox(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.dialogs.read(cx).attention_inbox.is_some() {
            window.close_dialog(cx);
            self.dialogs_mut(cx, |d| d.attention_inbox = None);
            cx.notify();
            return;
        }
        if window.focused(cx).is_none() {
            window.focus(&self.focus, cx);
        }
        let inbox =
            cx.new(|cx| crate::dialogs::attention_inbox::AttentionInboxDialog::new(window, cx));
        let inbox_refresh = inbox.downgrade();
        cx.subscribe_in(
            &inbox,
            window,
            move |this,
                  _,
                  event: &crate::dialogs::attention_inbox::AttentionInboxEvent,
                  window,
                  cx| {
                match event {
                    crate::dialogs::attention_inbox::AttentionInboxEvent::OpenChat(id) => {
                        let id = id.clone();
                        window.close_dialog(cx);
                        this.dialogs_mut(cx, |d| d.attention_inbox = None);
                        this.reveal_chat(&id, cx);
                        cx.notify();
                    }
                    crate::dialogs::attention_inbox::AttentionInboxEvent::RespondApproval {
                        chat_id,
                        approval_id,
                        allow,
                    } => {
                        let core = Arc::clone(&this.core);
                        let chat_id = chat_id.clone();
                        let approval_id = approval_id.clone();
                        let allow = *allow;
                        let inbox_refresh = inbox_refresh.clone();
                        let task = cx.background_spawn(async move {
                            core.chats().answer(
                                &chat_id,
                                &approval_id,
                                allow,
                                std::collections::HashMap::new(),
                                None,
                            )
                        });
                        cx.spawn(async move |this, cx| {
                            let outcome = task.await;
                            let _ = this.update(cx, |this, cx| {
                                if let Err(e) = outcome {
                                    AppState::set_error(
                                        cx,
                                        Some(format!("Could not answer the request. {e}")),
                                    );
                                    log::warn!(error:% = e; "could not answer the approval: {{error}}");
                                }
                                this.reload(cx);
                                let _ = inbox_refresh.update(
                                    cx,
                                    crate::dialogs::attention_inbox::AttentionInboxDialog::refresh,
                                );
                            });
                        })
                        .detach();
                    }
                }
            },
        )
        .detach();
        self.open_elevated_dialog(
            window,
            cx,
            crate::dialogs::attention_inbox::WIDTH,
            0.12,
            &inbox,
            |this, cx| this.dialogs_mut(cx, |d| d.attention_inbox = None),
        );
        window.focus(&inbox.focus_handle(cx), cx);
        self.dialogs_mut(cx, |d| d.attention_inbox = Some(inbox));
        cx.notify();
    }

    pub fn open_model_switcher(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.composer_shown() {
            return;
        }
        if self.dialogs.read(cx).model_switcher.is_some() {
            window.close_dialog(cx);
            self.dialogs_mut(cx, |d| d.model_switcher = None);
            cx.notify();
            return;
        }
        if window.focused(cx).is_none() {
            window.focus(&self.focus, cx);
        }
        let (rows, favorites, current_agent, current_model) =
            self.composer.read(cx).model_catalog(cx);
        let switcher = cx.new(|cx| {
            crate::dialogs::model_switcher::ModelSwitcherDialog::new(
                rows,
                favorites,
                current_agent,
                current_model,
                window,
                cx,
            )
        });
        cx.subscribe_in(
            &switcher,
            window,
            |this, _, event: &crate::dialogs::model_switcher::ModelSwitcherEvent, window, cx| {
                match event {
                    crate::dialogs::model_switcher::ModelSwitcherEvent::Selected {
                        kind,
                        model,
                    } => {
                        let kind = *kind;
                        let model = model.clone();
                        this.composer
                            .update(cx, |c, cx| c.select_model(kind, model, cx));
                        window.close_dialog(cx);
                        this.dialogs_mut(cx, |d| d.model_switcher = None);
                        cx.notify();
                    }
                    crate::dialogs::model_switcher::ModelSwitcherEvent::ToggleFavorite(key) => {
                        let key = key.clone();
                        this.composer
                            .update(cx, |c, cx| c.toggle_favorite(&key, cx));
                    }
                }
            },
        )
        .detach();
        self.open_elevated_dialog(
            window,
            cx,
            crate::dialogs::model_switcher::WIDTH,
            0.15,
            &switcher,
            |this, cx| this.dialogs_mut(cx, |d| d.model_switcher = None),
        );
        window.focus(&switcher.focus_handle(cx), cx);
        self.dialogs_mut(cx, |d| d.model_switcher = Some(switcher));
        cx.notify();
    }

    /// Opens Settings → Permissions on `scope`, with `rule_id` picked out.
    pub fn open_rule(
        &mut self,
        scope: PermissionScope,
        rule_id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_settings(Some("permissions"), window, cx);
        if let Some(dialog) = self.settings_dialog(cx) {
            dialog.update(cx, |d, _| d.focus_rule(scope, rule_id));
        }
    }

    /// Opens Settings on the section `section`, by id.
    pub fn open_settings(
        &mut self,
        section: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.dialogs.read(cx).settings.is_some() {
            return;
        }
        let core = Arc::clone(&self.core);
        let dialog = cx.new(|cx| crate::settings::SettingsDialog::new(core, section, window, cx));
        let open = self.chat.as_ref().map(|t| t.id.clone());
        dialog.update(cx, |d, _| d.set_open_chat(open));
        cx.subscribe_in(&dialog, window, |this, _, event, window, cx| match event {
            crate::settings::SettingsEvent::Changed => {
                AppState::update(cx, AppState::reload_settings);
                patchwork_ui::text::markdown::set_copy_as_plain_text(
                    AppState::get(cx).settings.copy_as_plain_text,
                    cx,
                );
                // "Run setup again" leaves Settings for the setup.
                if !AppState::get(cx).settings.onboarded {
                    this.dialogs_mut(cx, |d| d.settings = None);
                }
                // A picture added or removed in Settings changes the ones a chat can show.
                this.backgrounds.reload();
                this.sync_panel(cx);
                this.apply_theme(window, cx);
            }
            crate::settings::SettingsEvent::ChatsChanged => this.reload(cx),
            crate::settings::SettingsEvent::GenerateTheme(prompt, pick) => {
                this.generate_theme(prompt.clone(), pick.as_ref(), cx);
            }
            crate::settings::SettingsEvent::OpenChat(id) => {
                this.dialogs_mut(cx, |d| d.settings = None);
                this.open_chat(id, cx);
                window.focus(&this.focus, cx);
                cx.notify();
            }
            crate::settings::SettingsEvent::RunInTerminal {
                program,
                args,
                cwd,
                env,
                name,
            } => {
                this.dialogs_mut(cx, |d| d.settings = None);
                let launch = patchwork_services::core::terminal::Launch {
                    shell: program.clone(),
                    args: args.clone(),
                    cwd: cwd.clone(),
                    env: env.iter().cloned().collect(),
                    host: None,
                };
                this.show_in_terminal(launch, name.clone(), cx);
            }
            crate::settings::SettingsEvent::RestartToUpdate => {
                crate::updates::restart_to_update(&this.core, window, cx);
            }
            crate::settings::SettingsEvent::Closed => {
                this.dialogs_mut(cx, |d| d.settings = None);
                window.focus(&this.focus, cx);
                cx.notify();
            }
        })
        .detach();
        self.dialogs_mut(cx, |d| d.settings = Some(dialog));
        cx.notify();
    }

    pub(crate) fn close_palette(
        &mut self,
        action: Option<Action>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The dialog has closed and given focus back to what had it.
        self.dialogs_mut(cx, |d| d.palette = None);
        match action {
            Some(Action::NewChat) => self.new_chat_in(None, None, window, cx),
            Some(Action::NewTask(id)) => self.new_chat_in(Some(id), None, window, cx),
            Some(Action::NewWorktreeTask(id)) => self.new_task_in_worktree(id, window, cx),
            Some(Action::RunChecks(id)) => self.rerun_checks(id, cx),
            // These dialogs read the workspace as they open, which panics while it is still
            // being updated here, so they open once this update has ended.
            Some(Action::PrepareHandoff) => {
                let workspace = cx.entity().downgrade();
                window.defer(cx, move |window, cx| {
                    crate::dialogs::handoff::open_handoff(workspace, window, cx);
                });
            }
            Some(Action::ActivityReplay) => {
                let workspace = cx.entity().downgrade();
                window.defer(cx, move |window, cx| {
                    crate::dialogs::activity_replay::open_activity_replay(workspace, window, cx);
                });
            }
            Some(Action::Workflows) => {
                crate::dialogs::workflows::open_workflows(cx.entity().downgrade(), window, cx);
            }
            Some(Action::ChatBackground(id)) => self.open_background_dialog(&id, window, cx),
            Some(Action::SwitchBranch) => self.toggle_branch_switcher(window, cx),
            Some(Action::ChatOutline) => self.toggle_chat_outline(window, cx),
            Some(Action::AttentionInbox) => self.open_attention_inbox(window, cx),
            Some(Action::SwitchModel) => self.open_model_switcher(window, cx),
            Some(Action::ToggleCompactTools) => self.toggle_compact_tools(cx),
            Some(Action::ExportChatMarkdown(id)) => self.export_chat(&id, cx),
            Some(Action::CopyChatMarkdown(id)) => self.copy_chat_markdown(&id, cx),
            Some(Action::ToggleTheme) => self.toggle_theme(window, cx),
            Some(Action::OpenSettings) => self.open_settings(None, window, cx),
            Some(Action::PromptHistory) => self.open_prompt_history(window, cx),
            Some(Action::Setting(hit)) => {
                self.open_settings(None, window, cx);
                if let Some(dialog) = self.settings_dialog(cx) {
                    dialog.update(cx, |dialog, cx| dialog.open_destination(hit, window, cx));
                }
            }
            Some(Action::OpenFolder) => self.open_folder(window, cx),
            Some(Action::PromptTemplates) => {
                let project_name = self
                    .chat
                    .as_ref()
                    .and_then(|chat| chat.project_id.as_deref())
                    .and_then(|id| {
                        patchwork_client::AppState::get(cx)
                            .settings
                            .projects
                            .iter()
                            .find(|p| p.id == id)
                            .map(|p| p.name.clone())
                    })
                    .unwrap_or_default();
                crate::dialogs::prompt_studio::open_prompt_studio(
                    cx.entity().downgrade(),
                    project_name,
                    window,
                    cx,
                );
            }
            Some(Action::OpenChat(id)) => self.reveal_chat(&id, cx),
            Some(Action::OpenProject(id)) => self.select_project(&id, cx),
            Some(Action::Command(id)) => {
                if let Some(action) = crate::settings::command_action(id) {
                    window.dispatch_action(action, cx);
                }
            }
            Some(Action::OpenFile {
                project,
                chat,
                root,
                path,
            }) => {
                if self.project(cx).is_some_and(|p| p.id == project)
                    && self.chat.as_ref().map(|c| &c.id) == chat.as_ref()
                {
                    self.open_canvas_at(
                        &path,
                        root,
                        None,
                        crate::canvas::CanvasTab::Code,
                        window,
                        cx,
                    );
                }
            }
            Some(Action::Preset(at)) => {
                if let Some(preset) = crate::chat::panes::Preset::ALL.get(at) {
                    self.apply_preset(*preset, cx);
                }
            }
            Some(Action::Layout(name)) => self.apply_named_layout(&name, cx),
            Some(Action::SaveLayout(name)) => self.save_named_layout(&name, cx),
            Some(Action::RemoveLayout(name)) => self.remove_named_layout(&name, cx),
            None => {}
        }
        cx.notify();
    }

    pub(crate) fn open_prompt_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use crate::dialogs::prompt_history::{PromptHistoryDialog, PromptHistoryEvent};
        let current = self.chat.as_ref().map(|c| c.id.clone());
        let dialog = cx.new(|cx| PromptHistoryDialog::new(current.as_deref(), window, cx));
        cx.subscribe_in(
            &dialog,
            window,
            |this, _, event: &PromptHistoryEvent, window, cx| {
                window.close_dialog(cx);
                match event {
                    PromptHistoryEvent::Replace(text, attachments) => {
                        this.composer.update(cx, |c, cx| {
                            c.set_draft(text, attachments.clone(), cx);
                            c.focus(window, cx);
                        });
                    }
                    PromptHistoryEvent::Append(text) => {
                        this.composer.update(cx, |c, cx| {
                            let (existing, attachments) = c.draft(cx);
                            let combined = if existing.trim().is_empty() {
                                text.clone()
                            } else {
                                format!("{}\n\n{text}", existing.trim_end())
                            };
                            c.set_draft(&combined, attachments, cx);
                            c.focus(window, cx);
                        });
                    }
                    PromptHistoryEvent::Close => {}
                }
                cx.notify();
            },
        )
        .detach();
        let body = dialog.clone();
        window.open_dialog(cx, move |d, _, cx| {
            d.w(px(680.))
                .p_0()
                .overflow_hidden()
                .bg(theme(cx).bg_elevated)
                .child(body.clone())
        });
        dialog.update(cx, |d, cx| d.focus_search(window, cx));
    }

    pub(crate) fn toggle_compact_tools(&mut self, cx: &mut Context<Self>) {
        let next = !AppState::get(cx).settings.compact_tools;
        AppState::update(cx, |state| {
            state.settings.make_mut().compact_tools = next;
        });
        if let Err(e) = self.core.update_settings(|s| s.compact_tools = next) {
            log::warn!(error:% = e; "could not save compact tool activity: {{error}}");
        }
        cx.notify();
    }

    /// Light when the window is dark, else dark. A picked theme gives way to it.
    pub(crate) fn toggle_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use patchwork_services::core::settings::Theme as ThemeSetting;
        let setting = if theme(cx).is_dark() {
            ThemeSetting::Light
        } else {
            ThemeSetting::Dark
        };
        AppState::update(cx, |state| {
            let settings = state.settings.make_mut();
            settings.theme = setting;
            settings.theme_id = None;
        });
        let saved = self.core.update_settings(|s| {
            s.theme = setting;
            s.theme_id = None;
        });
        if let Err(e) = saved {
            log::warn!(error:% = e; "could not save the theme: {{error}}");
        }
        self.apply_theme(window, cx);
    }

    /// Starts a chat with `prompt`, which has its agent write a theme. Settings stays open and
    /// is told when the chat could not be started.
    fn generate_theme(
        &mut self,
        prompt: String,
        pick: Option<&patchwork_services::core::chats::AgentPick>,
        cx: &mut Context<Self>,
    ) {
        use patchwork_services::core::orchestration::Target;
        let new = self
            .composer
            .read(cx)
            .new_chat(None, &AppState::get(cx).settings);
        let mut new = match pick {
            Some(pick) => new.picked(pick, &AppState::get(cx).settings),
            None => new,
        };
        // The effort is the one picked in Settings, never the one left in the composer.
        new.effort = pick.and_then(|pick| pick.effort.clone());
        let core = Arc::clone(&self.core);
        let sent =
            cx.background_spawn(
                async move { core.dispatch_to(&prompt, &Target::New(None), &new, &[]) },
            );
        cx.spawn(async move |this, cx| {
            let sent = sent.await;
            let _ = this.update(cx, |this, cx| {
                if let Err(e) = sent {
                    log::warn!(error:% = e; "could not start the chat for a theme: {{error}}");
                    if let Some(dialog) = this.settings_dialog(cx) {
                        dialog.update(cx, |d, cx| d.theme_failed(e.to_string(), cx));
                    }
                }
                this.reload(cx);
            });
        })
        .detach();
    }

    /// Draws the app again whenever a file in the theme folders changes, and has the open
    /// settings list what can be picked again.
    pub(crate) fn watch_themes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (sender, mut received) = futures::channel::mpsc::unbounded::<()>();
        let core = Arc::clone(&self.core);
        cx.background_spawn(async move {
            let watched = core.watch_themes(move || {
                let _ = sender.unbounded_send(());
            });
            if let Err(e) = watched {
                log::warn!(error:% = e; "couldn't watch the theme folders: {{error}}");
            }
        })
        .detach();
        cx.spawn_in(window, async move |this, cx| {
            while received.next().await.is_some() {
                let applied = this.update_in(cx, |this, window, cx| {
                    this.apply_theme(window, cx);
                    if let Some(dialog) = this.settings_dialog(cx) {
                        dialog.update(cx, crate::settings::SettingsDialog::themes_changed);
                    }
                });
                if applied.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    /// Draws the app in what the theme settings come to. The theme's file is read off the UI
    /// thread.
    pub(crate) fn apply_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let core = Arc::clone(&self.core);
        let project = AppState::get(cx).settings.window.active_project_id.clone();
        cx.spawn_in(window, async move |this, cx| {
            let applied = cx
                .background_spawn(async move { core.applied_theme_for(project.as_deref()) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                let was = patchwork_ui::applied(cx);
                let reset = was.text_size != applied.text_size || was.ui_font != applied.ui_font;
                patchwork_ui::apply(applied, window.appearance(), cx);
                if reset {
                    // Every row of the transcript is another height in another font or size.
                    this.transcript.list.remeasure();
                }
                cx.refresh_windows();
                this.await_theme_switch(window, cx);
            });
        })
        .detach();
    }

    /// Draws the theme anew when the clock or the sun next changes it. The wait is cut into
    /// short ones, so a computer that slept still switches soon after it wakes.
    pub(crate) fn await_theme_switch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(wait) = patchwork_ui::applied(cx).switch_in else {
            self.theme_switch = None;
            return;
        };
        let wait = wait.min(Duration::from_secs(300)) + Duration::from_secs(1);
        self.theme_switch = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let _ = this.update_in(cx, Self::apply_theme);
        }));
    }

    /// Draws the app in the open project's look once another project is the open one.
    pub(crate) fn follow_project_look(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.themed_project == AppState::get(cx).settings.window.active_project_id {
            return;
        }
        self.themed_project
            .clone_from(&AppState::get(cx).settings.window.active_project_id);
        if !AppState::get(cx).settings.project_looks.is_empty() {
            self.apply_theme(window, cx);
        }
    }
}
