//! The form's fields: a text field, the list of models, and the extra headers.

use quilt::ScrollableElement as _;
use quilt::button::ButtonVariants as _;
use quilt::Disableable as _;
use quilt::Sizable as _;
use quilt::Checkbox;
use patchwork_ui::icons::Spinner;
use gpui::{AnyElement, Div, Role, SharedString, Window, div, prelude::*, px};
use patchwork_domain::provider::api::Header;

use crate::settings::SettingsDialog;
use crate::settings::controls::{FieldKind, alert};
use patchwork_ui::icons::IconName;
use patchwork_ui::{font_mono, fs_sm, radius_sm, theme};
use patchwork_ui::icons::icon;
use super::layout::{label_text};
use super::fields::{Form};

impl SettingsDialog {
    /// A live field of the form, saved into it by `set`.
    #[expect(
        clippy::too_many_arguments,
        reason = "each argument is a separate piece of what it draws"
    )]
    pub(super) fn form_field(
        &mut self,
        name: &str,
        label: &str,
        value: &str,
        placeholder: &str,
        kind: FieldKind,
        set: impl Fn(&mut Form, String) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        self.form_field_with(name, label, value, placeholder, kind, None, set, window, cx)
    }

    /// A form field as `form_field`, with `suffix`, such as a button, inside its box.
    #[expect(
        clippy::too_many_arguments,
        reason = "each argument is a separate piece of what it draws"
    )]
    pub(super) fn form_field_with(
        &mut self,
        name: &str,
        label: &str,
        value: &str,
        placeholder: &str,
        kind: FieldKind,
        suffix: Option<AnyElement>,
        set: impl Fn(&mut Form, String) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let Some(key) = self.providers.form.as_ref().map(|f| f.field(name)) else {
            return div();
        };
        self.field_with(
            key,
            label.to_string(),
            value,
            placeholder,
            FieldKind { live: true, ..kind },
            suffix,
            move |d, text, cx| {
                if let Some(f) = d.form_mut() {
                    set(f, text);
                }
                cx.notify();
            },
            window,
            cx,
        )
        .w_full()
    }

    pub(super) fn models_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let t = *theme(cx);
        let Some(form) = &self.providers.form else {
            return div();
        };
        let (loading, base_empty, fetched) = (
            form.loading,
            form.draft.base_url.trim().is_empty(),
            form.remote.is_some(),
        );
        let chosen: Vec<String> = form.draft.models.iter().map(|m| m.id.clone()).collect();
        let placeholder = if chosen.is_empty() {
            "Add a model id, then Enter"
        } else {
            "Add a model"
        };
        let models_error = form.models_error.clone();
        let remote = form.remote.clone();
        let typed_query = form.query.clone();
        let query = form.query.trim().to_lowercase();
        let add_key = form.field("add-model");
        let add = self.form_field(
            "add-model",
            "Add model id",
            "",
            placeholder,
            FieldKind {
                mono: true,
                ..Default::default()
            },
            |f, text| {
                // A comma ends an id, as Enter does.
                if let Some(id) = text.strip_suffix(',') {
                    f.add_model(id);
                }
            },
            window,
            cx,
        );
        if self
            .field_text(&add_key, cx)
            .is_some_and(|text| text.ends_with(','))
        {
            self.clear_field(&add_key, cx);
        }
        let clear_key = add_key.clone();
        self.on_submit(&add_key, move |d, text, cx| {
            if let Some(f) = d.form_mut() {
                f.add_model(&text);
            }
            d.clear_field(&clear_key, cx);
            cx.notify();
        });
        // Backspace in the empty field takes back the last model added.
        self.on_back(&add_key, |d, cx| {
            if let Some(f) = d.form_mut() {
                f.draft.models.pop();
            }
            cx.notify();
        });
        let search = remote.as_ref().filter(|r| r.len() > 8).map(|r| {
            let n = r.len();
            self.form_field(
                "search-models",
                "Search models",
                &typed_query,
                &format!("Search {n} models"),
                FieldKind {
                    search: true,
                    ..Default::default()
                },
                |f, text| f.query = text,
                window,
                cx,
            )
        });
        let muted = t.text_muted;
        let chips: Vec<_> = chosen
            .iter()
            .map(|id| {
                let model_id = id.clone();
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .h_6()
                    .rounded(px(radius_sm()))
                    .bg(t.bg_selected)
                    .pl_2()
                    .pr_0p5()
                    .font_family(font_mono())
                    .text_size(px(fs_sm()))
                    .child(id.clone())
                    .child(
                        patchwork_ui::button(SharedString::from(format!("remove-model-{id}")))
                            .ghost()
                            .accessibility_label(format!("Remove {id}"))
                            .size_5()
                            .p_0()
                            .rounded(px(radius_sm()))
                            .text_color(muted)
                            .child(icon(IconName::X, 11.))
                            .on_click(cx.listener(move |d, _, _, cx| {
                                if let Some(f) = d.form_mut() {
                                    f.draft.models.retain(|m| m.id != model_id);
                                }
                                cx.notify();
                            })),
                    )
            })
            .collect();
        let dialog = cx.entity().downgrade();
        let list = remote.map(|remote| {
            let rows: Vec<_> = remote
                .into_iter()
                .filter(|m| query.is_empty() || m.id.to_lowercase().contains(&query))
                .map(|m| {
                    let on = chosen.contains(&m.id);
                    let id = m.id.clone();
                    let label = m.id.clone();
                    let dialog = dialog.clone();
                    Checkbox::new(SharedString::from(format!("model-{id}")))
                        .cursor_pointer()
                        .checked(on)
                        .label(label)
                        .w_full()
                        .px_2()
                        .py_1()
                        .font_family(font_mono())
                        .text_size(px(fs_sm()))
                        .on_click(move |_, _, cx| {
                            let _ = dialog.update(cx, |d, cx| {
                                if let Some(f) = d.form_mut() {
                                    if f.draft.models.iter().any(|existing| existing.id == id) {
                                        f.draft.models.retain(|existing| existing.id != id);
                                    } else {
                                        f.add_api_model(m.clone());
                                    }
                                }
                                cx.notify();
                            });
                        })
                })
                .collect();
            let empty = rows.is_empty();
            div()
                .flex()
                .flex_col()
                .overflow_hidden()
                .rounded(px(radius_sm()))
                .border_1()
                .border_color(t.border)
                .children(search.map(|s| {
                    div()
                        .border_b_1()
                        .border_color(t.border)
                        .p_2()
                        .child(s.w_full())
                }))
                .child(
                    div()
                        .id("remote-models")
                        .role(Role::List)
                        .aria_label("Models the endpoint serves")
                        .max_h(px(180.))
                        .overflow_y_scrollbar()
                        .when(empty, |l| {
                            l.child(
                                div()
                                    .px_2()
                                    .py_1p5()
                                    .text_size(px(fs_sm()))
                                    .text_color(muted)
                                    .child("No models"),
                            )
                        })
                        .children(rows),
                )
        });
        div()
            .flex()
            .flex_col()
            .gap_1p5()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(label_text("Models", &t))
                    .child(
                        patchwork_ui::action_button("fetch-models")
                            .disabled(loading || base_empty)
                            .accessibility_label("Fetch models")
                            .child(if loading {
                                Spinner::new()
                                    .with_size(gpui::px(16.))
                                    .color(t.text_muted)
                                    .into_any_element()
                            } else {
                                icon(IconName::ArrowsClockwise, 16.).into_any_element()
                            })
                            .child(if fetched {
                                "Refresh list"
                            } else {
                                "Fetch models"
                            })
                            .when(!loading && !base_empty, |b| {
                                b.on_click(cx.listener(|d, _, _, cx| d.fetch_models(cx)))
                            }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_1p5()
                    .rounded(px(radius_sm()))
                    .border_1()
                    .border_color(t.border_strong)
                    .bg(t.bg_editor)
                    .p_1p5()
                    .children(chips)
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(140.))
                            .child(add.border_0().bg(gpui::transparent_black()).px_1().h_6()),
                    ),
            )
            .children(models_error.map(|e| alert("models-error", e)))
            .children(list)
    }

    pub(super) fn headers_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let headers: Vec<Header> = self
            .providers
            .form
            .as_ref()
            .map(|f| f.draft.headers.clone())
            .unwrap_or_default();
        let mut rows = Vec::new();
        for (i, h) in headers.iter().enumerate() {
            let name = self.form_field(
                &format!("header-{i}-name"),
                &format!("Header {} name", i + 1),
                &h.name,
                "Header",
                FieldKind {
                    mono: true,
                    ..Default::default()
                },
                move |f, text| {
                    if let Some(h) = f.draft.headers.get_mut(i) {
                        h.name = text;
                    }
                },
                window,
                cx,
            );
            let value = self.form_field(
                &format!("header-{i}-value"),
                &format!("Header {} value", i + 1),
                &h.value,
                "Value",
                FieldKind {
                    mono: true,
                    ..Default::default()
                },
                move |f, text| {
                    if let Some(h) = f.draft.headers.get_mut(i) {
                        h.value = text;
                    }
                },
                window,
                cx,
            );
            let label = if h.name.is_empty() {
                (i + 1).to_string()
            } else {
                h.name.clone()
            };
            rows.push(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .child(name)
                    .child(value)
                    .child(
                        patchwork_ui::button(SharedString::from(format!("remove-header-{i}")))
                            .ghost()
                            .small()
                            .icon(IconName::X)
                            .accessibility_label(format!("Remove header {label}"))
                            .on_click(cx.listener(move |d, _, _, cx| {
                                if let Some(f) = d.form_mut()
                                    && i < f.draft.headers.len()
                                {
                                    f.draft.headers.remove(i);
                                }
                                cx.notify();
                            })),
                    ),
            );
        }
        div().flex().flex_col().gap_1p5().children(rows).child(
            div().flex().child(
                patchwork_ui::action_button("add-header")
                    .accessibility_label("Add header")
                    .child(icon(IconName::Plus, 16.))
                    .child("Add header")
                    .on_click(cx.listener(|d, _, _, cx| {
                        if let Some(f) = d.form_mut() {
                            f.draft.headers.push(Header {
                                name: String::new(),
                                value: String::new(),
                            });
                        }
                        cx.notify();
                    })),
            ),
        )
    }
}
