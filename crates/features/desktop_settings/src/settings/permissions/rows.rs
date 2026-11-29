//! A rule drawn as a row, and the row that adds one.

// Rust guideline compliant 2026-10-09

use gpui::component::button::ButtonVariants as _;
use gpui::component::Disableable as _;
use gpui::component::Sizable as _;
use super::rules::ADD_FIELD;
use super::rules::PERMISSION_KINDS;
use super::rules::EFFECTS;
use super::rules::kind_label;
use gpui::{Div, SharedString, Window, div, prelude::*, px};
use patchwork_model::permissions::{PermissionRule, PermissionScope};
use crate::settings::SettingsDialog;
use crate::settings::controls::{FieldKind, choice, segmented};
use gpui::component::menu::DropdownMenu as _;
use patchwork_design_icons::IconName;
use patchwork_design_theme::{font_mono, radius_sm, theme};

pub(super) fn rule_row(
    d: &mut SettingsDialog,
    rule: &PermissionRule,
    placeholder: &str,
    targets: &[(PermissionScope, String)],
    window: &mut Window,
    cx: &mut Context<SettingsDialog>,
) -> Div {
    let t = *theme(cx);
    let scope = d.permissions.scope.clone();
    let id = rule.id.clone();
    let picked = d.permissions.picked.as_deref() == Some(id.as_str());
    let field = d.field(
        format!("perm-rule-{id}"),
        format!("{} rule", kind_label(rule.kind)),
        &rule.pattern,
        placeholder,
        FieldKind {
            mono: true,
            ..Default::default()
        },
        {
            let (scope, id) = (scope.clone(), id.clone());
            move |d, text, cx| {
                let pattern = text.trim().to_string();
                if !pattern.is_empty() {
                    d.change_rule(&scope, &id, |r| r.pattern = pattern, cx);
                }
            }
        },
        window,
        cx,
    );
    let effect = segmented(
        &format!("perm-effect-{id}"),
        format!("What {} gets", rule.pattern),
        rule.effect,
        &EFFECTS,
        &t,
        {
            let (scope, id) = (scope.clone(), id.clone());
            move |d, effect, cx| d.change_rule(&scope, &id, |r| r.effect = effect, cx)
        },
        cx,
    );
    let dialog = cx.entity().downgrade();
    let targets = targets.to_vec();
    let move_scope = scope.clone();
    let move_id = id.clone();
    let move_button = patchwork_design_theme::button(SharedString::from(format!("perm-move-{id}")))
        .ghost()
        .small()
        .icon(IconName::DotsThree)
        .accessibility_label(format!("Move {}", rule.pattern))
        .tooltip(format!("Move {}", rule.pattern))
        .text_color(t.text_muted)
        .dropdown_menu(move |menu, _, _| {
            targets.iter().fold(menu, |menu, (to, name)| {
                let (scope, to, id) = (move_scope.clone(), to.clone(), move_id.clone());
                menu.item(choice(
                    dialog.clone(),
                    format!("Move to {name}"),
                    false,
                    move |d, cx| {
                        d.move_rule(&scope, &to, &id, cx);
                    },
                ))
            })
        });
    let delete = patchwork_design_theme::button(SharedString::from(format!("perm-delete-{id}")))
        .ghost()
        .small()
        .icon(IconName::X)
        .accessibility_label(format!("Delete {}", rule.pattern))
        .tooltip(format!("Delete {}", rule.pattern))
        .on_click(cx.listener(move |d, _, _, cx| {
            d.change_scope(&scope, |s| s.rules.retain(|r| r.id != id), cx);
        }));
    div()
        .flex()
        .items_center()
        .gap_1p5()
        .mx(px(-6.))
        .rounded(px(radius_sm()))
        .px_1p5()
        .py_0p5()
        .when(picked, |row| row.bg(t.bg_selected_muted))
        .child(field.flex_1())
        .child(effect)
        .child(move_button)
        .child(delete)
}

/// A row that adds an allow rule (`AddRule`).
pub(super) fn add_rule_row(
    d: &mut SettingsDialog,
    window: &mut Window,
    cx: &mut Context<SettingsDialog>,
) -> Div {
    let kind = d.permissions.kind;
    let placeholder = PERMISSION_KINDS
        .iter()
        .find(|(k, ..)| *k == kind)
        .map_or("", |(.., p)| p);
    let pattern = d.permissions.pattern.clone();
    let field = d.field(
        ADD_FIELD,
        "Pattern",
        &pattern,
        placeholder,
        FieldKind {
            live: true,
            mono: true,
            ..Default::default()
        },
        |d, text, cx| {
            d.permissions.pattern = text;
            cx.notify();
        },
        window,
        cx,
    );
    d.on_submit(ADD_FIELD, |d, _, cx| d.add_rule(cx));
    let key = "perm-kind";
    let options = PERMISSION_KINDS
        .iter()
        .map(|&(k, label, _)| (k, label.into()))
        .collect();
    let set = |d: &mut SettingsDialog, k, cx: &mut Context<SettingsDialog>| {
        d.permissions.kind = k;
        cx.notify();
    };
    let select = d
        .select(
            key,
            "Kind of rule",
            kind_label(kind),
            options,
            &kind,
            set,
            window,
            cx,
        )
        .w_40();
    let empty = pattern.trim().is_empty();
    div()
        .flex()
        .items_center()
        .gap_1p5()
        .px_4()
        .py_2p5()
        .child(select)
        .child(field.flex_1().font_family(font_mono()))
        .child(
            patchwork_design_theme::button("perm-add-rule")
                .small()
                .disabled(empty)
                .label("Add rule")
                .when(!empty, |b| {
                    b.on_click(cx.listener(|d, _, _, cx| d.add_rule(cx)))
                }),
        )
}
