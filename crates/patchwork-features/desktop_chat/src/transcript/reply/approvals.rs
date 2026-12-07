//! A reply's approvals and questions. The banner for the request the agent waits on is
//! `above_composer/approval_banner.rs`.

// Rust guideline compliant 2026-11-28

use crate::prelude::*;
use patchwork_client::AppState;
use std::collections::HashMap;
use std::sync::Arc;

use gpui::{Anchor, AnyElement, Div, FontWeight, MouseButton, SharedString, div, prelude::*, px};
use gpui::component::menu::DropdownMenu as _;
use patchwork_design_theme::{Choice, fill_menu};
use patchwork_client::local::core::permissions::{
    Effect, PermissionRule, PermissionScope, PermissionKind, RuleRef,
};
use patchwork_services::platform::new_id;
use patchwork_client::local::core::chats::{Approval, ApprovalStatus, Message};
use patchwork_design_theme::icons::IconName;
use patchwork_design_theme::{font_mono, fs_sm, fs_xs, radius, radius_sm, Theme};
use gpui::component::button::{ButtonCustomVariant, ButtonVariants as _};
use patchwork_design_theme::icons::icon;
use patchwork_design_theme::text::markdown::markdown;
use patchwork_client::local::core::Core;

use crate::above_composer::secret_request::secret_card;

/// How the last request of a kind was allowed, which the Allow button offers first.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum AllowChoice {
    Once,
    Local,
    Everywhere,
}

/// A reply's approvals in order, each run of the same resolved request answered the same way
/// folded into its first one and counted.
///
/// A pending one is answered in the banner, and a secret in
/// its own card here.
pub fn approvals<W: ChatWindow>(
    w: &W,
    m: &Message,
    ids: &[&str],
    t: &Theme,
    cx: &mut Context<W>,
) -> Div {
    let mut groups: Vec<(&Approval, usize)> = Vec::new();
    for a in ids
        .iter()
        .filter_map(|id| m.approvals.iter().find(|a| a.id == *id))
    {
        let same = groups.last().is_some_and(|(last, _)| {
            a.status != ApprovalStatus::Pending
                && a.questions.is_empty()
                && a.secret.is_none()
                && last.status == a.status
                && last.title == a.title
                && last.detail == a.detail
                && last.auto == a.auto
        });
        match groups.last_mut() {
            Some((_, count)) if same => *count += 1,
            _ => groups.push((a, 1)),
        }
    }
    div()
        .flex()
        .flex_col()
        .gap_2p5()
        .pb_2()
        .children(groups.into_iter().map(|(a, count)| {
            if a.secret.is_some() {
                secret_card(w, a, t, cx)
            } else {
                approval(w, a, count, t, cx).into_any_element()
            }
        }))
}

pub fn approval<W: ChatWindow>(
    w: &W,
    a: &Approval,
    count: usize,
    t: &Theme,
    cx: &mut Context<W>,
) -> Div {
    if a.status == ApprovalStatus::Pending {
        let text = if a.questions.is_empty() && a.secret.is_none() {
            format!("Waiting for approval: {}", a.title)
        } else {
            "Waiting for your answer".to_string()
        };
        return div()
            .flex()
            .items_center()
            .gap_1p5()
            .px_1()
            .text_size(px(fs_sm()))
            .text_color(t.warning)
            .child(icon(IconName::ShieldWarning, 15.))
            .child(text);
    }
    let card = || {
        div()
            .flex()
            .flex_col()
            .rounded(px(radius()))
            .border_1()
            .border_color(t.border_strong)
            .bg(t.bg_panel)
            .px_3()
            .py_2()
            .text_size(px(fs_sm()))
    };
    if !a.questions.is_empty() {
        return card().gap_1p5().children(a.questions.iter().map(|q| {
            let answer = match a.status {
                ApprovalStatus::Denied => "Not answered".to_string(),
                ApprovalStatus::Expired => "Expired".to_string(),
                ApprovalStatus::Allowed | ApprovalStatus::Pending => a
                    .answers
                    .get(&q.id)
                    .map(|v| v.join(", "))
                    .unwrap_or_default(),
            };
            div()
                .flex()
                .flex_col()
                .gap_0p5()
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.text)
                        .child(markdown(
                            q.question.clone(),
                            format!("approval-q-{}-{}", a.id, q.id),
                        )),
                )
                .child(
                    div()
                        .text_color(t.text_muted)
                        .child(markdown(answer, format!("approval-a-{}-{}", a.id, q.id))),
                )
        }));
    }
    let mark = match a.status {
        ApprovalStatus::Allowed => icon(IconName::CheckCircle, 15.).text_color(t.success),
        ApprovalStatus::Expired => icon(IconName::Clock, 15.).text_color(t.text_muted),
        ApprovalStatus::Denied | ApprovalStatus::Pending => {
            icon(IconName::XCircle, 15.).text_color(t.danger)
        }
    };
    let outcome = match (a.status, a.auto, a.rule.is_some()) {
        (ApprovalStatus::Expired, _, _) => "Expired",
        (ApprovalStatus::Allowed, true, _) => "Auto-allowed",
        (ApprovalStatus::Allowed, false, true) => "Always allowed",
        (ApprovalStatus::Allowed, false, false) => "Allowed",
        (ApprovalStatus::Denied | ApprovalStatus::Pending, true, _) => "Auto-denied",
        (ApprovalStatus::Denied | ApprovalStatus::Pending, false, _) => "Denied",
    };
    let label = if count > 1 {
        format!("{outcome} ×{count}")
    } else {
        outcome.to_string()
    };
    let label = rule_menu(w, a, label, t, cx);
    if a.auto {
        return div()
            .flex()
            .min_w_0()
            .items_center()
            .gap_1p5()
            .px_1()
            .text_size(px(fs_sm()))
            .text_color(t.text_muted)
            .child(mark)
            .child(div().flex_none().text_color(t.text).child(a.title.clone()))
            .when(!a.detail.is_empty(), |row| {
                row.child(
                    div()
                        .min_w_0()
                        .truncate()
                        .font_family(font_mono())
                        .text_size(px(fs_xs()))
                        .child(a.detail.clone()),
                )
            })
            .child(div().ml_auto().flex_none().child(label));
    }
    card()
        .gap_2()
        .child(
            div()
                .flex()
                .items_center()
                .gap_1p5()
                .child(mark)
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.text)
                        .child(a.title.clone()),
                )
                .child(div().ml_auto().text_color(t.text_muted).child(label)),
        )
        .when(!a.detail.is_empty(), |c| c.child(code_block(&a.detail, t)))
}

/// An approval's outcome, which opens what can be done about the rule behind it: change or remove
/// the rule that answered it, or save one so the next request like it is not asked.
pub fn rule_menu<W: ChatWindow>(
    w: &W,
    a: &Approval,
    label: String,
    t: &Theme,
    cx: &mut Context<W>,
) -> AnyElement {
    let allowed = a.status == ApprovalStatus::Allowed;
    let saveable = allowed && a.rule.is_none() && a.kind.is_some() && !a.suggestions.is_empty();
    if a.rule.is_none() && !saveable {
        return label.into_any_element();
    }
    let permissions = &AppState::get(cx).settings.permissions;
    let found = a.rule.as_ref().and_then(|r| {
        let rules = match &r.scope {
            PermissionScope::Everywhere => &permissions.everywhere,
            PermissionScope::Chats => &permissions.chats,
            PermissionScope::Project(id) => permissions.projects.get(id)?,
        };
        let id = r.rule_id.as_deref()?;
        rules.rules.iter().find(|rule| rule.id == id).cloned()
    });
    let where_ = a
        .rule
        .as_ref()
        .map(|r| W::scope_name(&r.scope, &AppState::get(cx).settings.projects))
        .unwrap_or_default();
    let this = cx.entity().downgrade();
    let info = a.rule.as_ref().map(|r| match (&r.rule_id, &found) {
        (Some(_), Some(rule)) => format!(
            "{}: {} · {where_}",
            W::permission_label(rule.kind),
            shown_pattern(&rule.pattern)
        ),
        (Some(_), None) => format!("The rule was removed · {where_}"),
        (None, _) => format!(
            "Default for {} · {where_}",
            a.kind.map_or("this kind", W::permission_label)
        ),
    });
    let mut items = Vec::new();
    if let Some(r) = &a.rule {
        let (scope, rule_id) = (r.scope.clone(), found.as_ref().map(|f| f.id.clone()));
        let this = this.clone();
        items.push(Choice::new("Change in Settings…", move |window, cx| {
            let _ = this.update(cx, |w, cx| {
                w.open_rule(scope.clone(), rule_id.clone(), window, cx);
            });
        }));
    }
    if let (Some(r), Some(rule)) = (&a.rule, &found) {
        let (scope, rule_id) = (r.scope.clone(), rule.id.clone());
        let this = this.clone();
        items.push(Choice::new("Ask next time", move |_, cx| {
            let _ = this.update(cx, |w, cx| {
                w.save_rules(|s| s.remove_permission_rule(&scope, &rule_id), cx);
            });
        }));
    }
    if saveable {
        let (local, local_name) = w.chat_scope(cx);
        for (scope, label) in [
            (local, format!("Always allow in {local_name}")),
            (
                PermissionScope::Everywhere,
                "Always allow everywhere".to_string(),
            ),
        ] {
            let (approval, this) = (a.clone(), this.clone());
            items.push(Choice::new(label, move |_, cx| {
                let rules = suggested_rules(&approval);
                let scope = scope.clone();
                let _ = this.update(cx, |w, cx| {
                    w.save_rules(|s| s.save_permission_rules(&scope, rules), cx);
                });
            }));
        }
    }
    if let (Some(info), Some(first)) = (info, items.first_mut()) {
        *first = first.clone().heading(info);
    }
    let group = SharedString::from(format!("rule-menu-{}", a.id));
    div()
        .flex()
        .child(
            patchwork_design_theme::button(group.clone())
                .custom(ButtonCustomVariant::new(cx).foreground(t.text_muted))
                .accessibility_label(label.clone())
                .group(group.clone())
                .h_auto()
                .px_0()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_0p5()
                        .text_size(px(fs_sm()))
                        .group_hover(group, gpui::Styled::underline)
                        .child(label)
                        .child(icon(IconName::CaretDown, 11.)),
                )
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .dropdown_menu_with_anchor(Anchor::BottomRight, move |m, window, cx| {
                    fill_menu(m.min_w(px(200.)), &items, window, cx)
                }),
        )
        .into_any_element()
}

/// The rules "Always allow" saves for an approval, one allow rule per suggested pattern.
#[must_use]
pub fn suggested_rules(a: &Approval) -> Vec<PermissionRule> {
    let Some(kind) = a.kind else {
        return Vec::new();
    };
    a.suggestions
        .iter()
        .map(|pattern| PermissionRule {
            id: new_id(),
            kind,
            pattern: pattern.clone(),
            effect: Effect::Allow,
        })
        .collect()
}

/// The command or paths being approved, in a sunken mono box.
#[must_use]
pub fn code_block(text: &str, t: &Theme) -> Div {
    div()
        .rounded(px(radius_sm()))
        .bg(t.bg_editor)
        .px_2()
        .py_1p5()
        .font_family(font_mono())
        .text_color(t.text)
        .child(text.to_string())
}

/// How a pattern reads in the menu: `*` is anything, `.` the chat's own folder.
#[must_use]
pub fn shown_pattern(pattern: &str) -> &str {
    match pattern {
        "*" => "Anything",
        "." => "Its own folder",
        p => p,
    }
}

/// The window's approvals methods, for any [`ChatWindow`].
pub trait ApprovalsExt: ChatWindow {
    /// The permission requests the open chat's agent is waiting on, oldest first.
    fn pending_permissions(&self) -> Vec<&Approval> {
        self.chat.as_ref().map_or_else(Vec::new, |th| {
            th.messages
                .iter()
                .flat_map(|m| &m.approvals)
                .filter(|a| {
                    a.status == ApprovalStatus::Pending
                        && a.secret.is_none()
                        && a.questions.is_empty()
                })
                .collect()
        })
    }

    /// The open chat's own scope, and its name: its project's, or "Chats".
    fn chat_scope(&self, cx: &gpui::App) -> (PermissionScope, String) {
        let project = self.chat.as_ref().and_then(|th| th.project_id.clone());
        match project {
            Some(id) => {
                let name = AppState::get(cx)
                    .settings
                    .projects
                    .iter()
                    .find(|p| p.id == id)
                    .map_or_else(|| "Removed project".to_string(), |p| p.name.clone());
                (PermissionScope::Project(id), name)
            }
            None => (PermissionScope::Chats, "Chats".to_string()),
        }
    }

    /// Answers a permission request; `always` also saves its suggested rules there, after the
    /// answer, so the core answers the other waiting requests they cover rather than this one.
    fn respond_permission(
        &mut self,
        approval_id: &str,
        allow: bool,
        always: Option<PermissionScope>,
        cx: &mut Context<Self>,
    ) {
        let Some(chat_id) = self.chat.as_ref().map(|th| th.id.clone()) else {
            return;
        };
        let Some(approval) = self
            .pending_permissions()
            .into_iter()
            .find(|a| a.id == approval_id)
            .cloned()
        else {
            return;
        };
        let rules = match always {
            Some(_) => suggested_rules(&approval),
            None => Vec::new(),
        };
        let rule = always.clone().zip(rules.first()).map(|(scope, r)| RuleRef {
            scope,
            rule_id: Some(r.id.clone()),
        });
        if let Err(e) =
            self.core
                .chats()
                .answer(&chat_id, &approval.id, allow, HashMap::new(), rule)
        {
            log::warn!(error:% = e; "could not answer the approval: {{error}}");
            return;
        }
        if let Some(scope) = always.filter(|_| !rules.is_empty()) {
            self.save_rules(|core| core.save_permission_rules(&scope, rules), cx);
        }
        cx.notify();
    }

    /// Saves a change to the permission rules, and shows the rules as saved.
    fn save_rules(
        &mut self,
        change: impl FnOnce(&Arc<Core>) -> Result<(), patchwork_client::local::core::Error>,
        cx: &mut Context<Self>,
    ) {
        if let Err(e) = change(&self.core) {
            log::warn!(error:% = e; "could not save the rule: {{error}}");
        }
        AppState::update(cx, AppState::reload_settings);
        cx.notify();
    }

    fn allow(
        &mut self,
        approval_id: &str,
        kind: Option<PermissionKind>,
        choice: AllowChoice,
        cx: &mut Context<Self>,
    ) {
        if let Some(kind) = kind {
            self.allow_choices.insert(kind, choice);
        }
        let always = match choice {
            AllowChoice::Once => None,
            AllowChoice::Local => Some(self.chat_scope(cx).0),
            AllowChoice::Everywhere => Some(PermissionScope::Everywhere),
        };
        self.respond_permission(approval_id, true, always, cx);
    }
}

impl<W: ChatWindow> ApprovalsExt for W {}
