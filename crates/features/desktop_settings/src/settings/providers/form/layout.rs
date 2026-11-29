//! The API provider form drawn.

// Rust guideline compliant 2026-11-28

use gpui::component::button::ButtonCustomVariant;
use gpui::component::button::ButtonVariants as _;
use gpui::component::Disableable as _;
use gpui::component::Sizable as _;
use gpui::component::collapsible::Collapsible;
use gpui::{AnyElement, Div, FontWeight, Role, Window, div, prelude::*, px};
use patchwork_model::provider::api::KeyStore;

use crate::settings::SettingsDialog;
use crate::settings::controls::{FieldKind, alert, form_footer, remove_button, vault_notice};
use patchwork_design_icons::IconName;
use patchwork_design_theme::{fs_sm, radius_sm, Theme, theme};
use patchwork_design_icons::icon;
use patchwork_views_logos::provider_logo;

/// A field's name over it.
pub(super) fn label_text(text: &str, t: &Theme) -> Div {
    div()
        .text_size(px(fs_sm()))
        .font_weight(FontWeight::MEDIUM)
        .text_color(t.text_muted)
        .child(text.to_string())
}

pub fn render(
    d: &mut SettingsDialog,
    window: &mut Window,
    cx: &mut Context<SettingsDialog>,
) -> AnyElement {
    let t = *theme(cx);
    let Some(form) = &d.providers.form else {
        return div().into_any_element();
    };
    let draft = form.draft.clone();
    let (use_env, show_key, has_key, clear_key, advanced, busy, confirm) = (
        form.use_env,
        form.show_key,
        form.has_key,
        form.clear_key,
        form.advanced,
        form.busy,
        form.confirm_remove,
    );
    let key_value = form.key.clone();
    let typed_key = !form.key.is_empty();
    let error = form.error.clone();
    let saved = !draft.id.is_empty();
    let key_placeholder = if clear_key {
        "Key will be removed"
    } else {
        match (has_key, draft.key_store) {
            (true, Some(_))
                if patchwork_client::local::core::vault::status()
                    == patchwork_client::local::core::vault::Status::Open(
                        patchwork_client::local::core::vault::Method::Password,
                    ) =>
            {
                "Saved, locked by your password"
            }
            (true, Some(KeyStore::Keychain)) => "Saved, locked by the system keychain",
            (true, Some(KeyStore::File)) => "Saved, locked by a key file",
            _ => "sk-…",
        }
    };
    let env_placeholder = format!(
        "{}_API_KEY",
        if draft.preset == "custom" {
            "API".to_string()
        } else {
            draft.preset.to_uppercase().replace('-', "_")
        }
    );

    let name = d.form_field(
        "name",
        "Name",
        &draft.name,
        "",
        FieldKind::default(),
        |f, text| f.draft.name = text,
        window,
        cx,
    );
    let base = d.form_field(
        "base-url",
        "Base URL",
        &draft.base_url,
        "https://example.com/v1",
        FieldKind::default(),
        |f, text| f.draft.base_url = text,
        window,
        cx,
    );
    let key_field = if use_env {
        d.form_field(
            "key-env",
            "API key environment variable",
            draft.key_env.as_deref().unwrap_or_default(),
            &env_placeholder,
            FieldKind {
                mono: true,
                ..Default::default()
            },
            |f, text| f.draft.key_env = Some(text),
            window,
            cx,
        )
    } else {
        d.form_field(
            "key",
            "API key",
            &key_value,
            key_placeholder,
            FieldKind {
                mono: true,
                masked: !show_key,
                ..Default::default()
            },
            |f, text| {
                f.key = text;
                f.clear_key = false;
            },
            window,
            cx,
        )
    };
    let models = d.models_editor(window, cx);
    let headers = advanced.then(|| d.headers_editor(window, cx));
    let (hover, muted, fg) = (t.bg_hover, t.text_muted, t.text);
    let can_save = !busy && !draft.name.trim().is_empty() && !draft.base_url.trim().is_empty();

    let mark = if draft.preset == "custom" {
        let logo = draft.logo.clone();
        div()
            .group("logo")
            .relative()
            .flex_none()
            .child(
                // The dashed border is drawn inside, as the kit's hover repaints a button's own.
                patchwork_design_theme::button("choose-logo")
                    .custom(ButtonCustomVariant::new(cx).foreground(muted))
                    .accessibility_label(if logo.is_some() {
                        "Change logo"
                    } else {
                        "Choose logo"
                    })
                    .group("choose-logo")
                    .size_8()
                    .p_0()
                    .rounded(px(radius_sm()))
                    .child(
                        div()
                            .size_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(radius_sm()))
                            .border_1()
                            .border_dashed()
                            .border_color(if logo.is_some() {
                                gpui::transparent_black()
                            } else {
                                t.border_strong
                            })
                            .text_color(muted)
                            .group_hover("choose-logo", move |s| {
                                s.border_color(t.accent).text_color(fg)
                            })
                            .child(match &logo {
                                Some(logo) => provider_logo("custom", Some(logo), 20.),
                                None => icon(IconName::Image, 16.).into_any_element(),
                            }),
                    )
                    .on_click(cx.listener(|d, _, _, cx| d.choose_logo(cx))),
            )
            .when(logo.is_some(), |m| {
                m.child(
                    patchwork_design_theme::button("remove-logo")
                        .custom(
                            ButtonCustomVariant::new(cx)
                                .foreground(muted)
                                .hover(t.bg_elevated)
                                .active(t.bg_elevated),
                        )
                        .accessibility_label("Remove logo")
                        .group("remove-logo")
                        .absolute()
                        .top(px(-6.))
                        .right(px(-6.))
                        .size_4()
                        .p_0()
                        .rounded_full()
                        .border_1()
                        .border_color(t.border_strong)
                        .bg(t.bg_elevated)
                        .opacity(0.)
                        .group_hover("logo", |s| s.opacity(1.))
                        .focus(|s| s.opacity(1.))
                        .child(
                            div()
                                .text_color(muted)
                                .group_hover("remove-logo", move |s| s.text_color(fg))
                                .child(icon(IconName::X, 9.)),
                        )
                        .on_click(cx.listener(|d, _, _, cx| {
                            if let Some(f) = d.form_mut() {
                                f.draft.logo = None;
                            }
                            cx.notify();
                        })),
                )
            })
            .into_any_element()
    } else {
        provider_logo(&draft.preset, None, 20.)
    };

    div()
        .id("provider-form")
        .role(Role::Form)
        .aria_label(if draft.name.is_empty() {
            "New provider".to_string()
        } else {
            draft.name.clone()
        })
        .flex()
        .flex_col()
        .gap_3()
        .py_2p5()
        .child(
            div().flex().items_center().gap_2().child(mark).child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(if draft.name.is_empty() {
                        "New provider".to_string()
                    } else {
                        draft.name.clone()
                    }),
            ),
        )
        .child(
            div()
                .grid()
                .grid_cols(2)
                .gap_3()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(label_text("Name", &t))
                        .child(name),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(label_text("Base URL", &t))
                        .child(base),
                ),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(label_text(
                            if use_env {
                                "Environment variable"
                            } else {
                                "API key"
                            },
                            &t,
                        ))
                        .child(
                            patchwork_design_theme::button("key-source")
                                .text()
                                .group("key-source")
                                .child(
                                    div()
                                        .text_size(px(fs_sm()))
                                        .text_color(t.accent)
                                        .group_hover("key-source", gpui::Styled::underline)
                                        .child(if use_env {
                                            "Enter a key instead"
                                        } else {
                                            "Use an environment variable"
                                        }),
                                )
                                .accessibility_label(if use_env {
                                    "Enter a key instead"
                                } else {
                                    "Use an environment variable"
                                })
                                .on_click(cx.listener(|d, _, _, cx| {
                                    if let Some(f) = d.form_mut() {
                                        f.use_env = !f.use_env;
                                    }
                                    cx.notify();
                                })),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(key_field)
                        .when(!use_env, |r| {
                            r.child(
                                patchwork_design_theme::button("show-key")
                                    .ghost()
                                    .small()
                                    .icon(if show_key {
                                        IconName::EyeSlash
                                    } else {
                                        IconName::Eye
                                    })
                                    .accessibility_label("Show key")
                                    .tooltip("Show key")
                                    .toggled(show_key)
                                    .on_click(cx.listener(|d, _, _, cx| d.toggle_show_key(cx))),
                            )
                            .when(
                                has_key && draft.key_store.is_some() && !typed_key,
                                |r| {
                                    r.child(
                                        patchwork_design_theme::button("clear-key")
                                            .ghost()
                                            .small()
                                            .icon(IconName::X)
                                            .accessibility_label("Remove saved key")
                                            .tooltip("Remove saved key")
                                            .toggled(clear_key)
                                            .when(clear_key, |b| b.bg(hover).text_color(t.danger))
                                            .on_click(cx.listener(|d, _, _, cx| {
                                                if let Some(f) = d.form_mut() {
                                                    f.clear_key = !f.clear_key;
                                                }
                                                cx.notify();
                                            })),
                                    )
                                },
                            )
                        }),
                ),
        )
        .child(models)
        .child(
            Collapsible::new()
                .open(advanced)
                .gap_3()
                .child(
                    patchwork_design_theme::button("headers-toggle")
                        .text()
                        .accessibility_label("Headers")
                        .aria_expanded(advanced)
                        .self_start()
                        .text_color(muted)
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .text_size(px(fs_sm()))
                                .child(icon(
                                    if advanced {
                                        IconName::CaretDown
                                    } else {
                                        IconName::CaretRight
                                    },
                                    12.,
                                ))
                                .child("Headers"),
                        )
                        .on_click(cx.listener(|d, _, _, cx| {
                            if let Some(f) = d.form_mut() {
                                f.advanced = !f.advanced;
                            }
                            cx.notify();
                        })),
                )
                .when_some(headers, Collapsible::content),
        )
        .children(vault_notice("form-vault"))
        .children(error.map(|e| alert("form-error", e)))
        .child(
            form_footer(&t)
                .child(
                    patchwork_design_theme::button("form-save")
                        .primary()
                        .small()
                        .disabled(!can_save)
                        .accessibility_label("Save")
                        .loading(busy)
                        .label("Save")
                        .when(can_save, |b| {
                            b.on_click(cx.listener(|d, _, _, cx| d.save_form(cx)))
                        }),
                )
                .child(
                    patchwork_design_theme::button("form-cancel")
                        .small()
                        .disabled(busy)
                        .label("Cancel")
                        .when(!busy, |b| {
                            b.on_click(cx.listener(|d, _, _, cx| d.close_form(false, cx)))
                        }),
                )
                .when(saved, |r| {
                    let click =
                        |d: &mut SettingsDialog, confirm, cx: &mut Context<SettingsDialog>| {
                            if confirm {
                                d.remove_provider(cx);
                            } else if let Some(f) = d.form_mut() {
                                f.confirm_remove = true;
                            }
                            cx.notify();
                        };
                    let sure = "Remove provider and key";
                    r.child(div().flex_1()).child(remove_button(
                        "form-remove",
                        sure,
                        confirm,
                        busy,
                        click,
                        cx,
                    ))
                }),
        )
        .into_any_element()
}
