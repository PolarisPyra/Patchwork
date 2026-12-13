use gpui::component::input::{Input, InputEvent, InputState, MoveDown, MoveUp};
use gpui::{
    App, Entity, EventEmitter, FocusHandle, Focusable, FontWeight, MouseButton, ScrollHandle,
    Window, div, prelude::*, px,
};
use patchwork_domain::provider::AgentKind;
use patchwork_ui::icons::{IconName, icon};
use patchwork_ui::logos::{agent_label, api_model_place, api_provider_name};
use patchwork_ui::{fs_sm, fs_xs, radius, radius_sm, roomy, theme};

use crate::chat::composer::model_picker::rows::ModelRow;

pub(crate) const WIDTH: f32 = 540.;

pub(crate) enum ModelSwitcherEvent {
    Selected {
        kind: AgentKind,
        model: Option<String>,
    },
    ToggleFavorite(String),
}

pub(crate) struct ModelSwitcherDialog {
    rows: Vec<ModelRow>,
    favorites: Vec<String>,
    current_agent: AgentKind,
    current_model: Option<String>,
    filtered: Vec<usize>,
    selected: usize,
    search: Entity<InputState>,
    scroll: ScrollHandle,
}

impl EventEmitter<ModelSwitcherEvent> for ModelSwitcherDialog {}

impl Focusable for ModelSwitcherDialog {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.search.read(cx).focus_handle(cx)
    }
}

impl ModelSwitcherDialog {
    pub(crate) fn new(
        rows: Vec<ModelRow>,
        favorites: Vec<String>,
        current_agent: AgentKind,
        current_model: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search models"));
        cx.subscribe_in(
            &search,
            window,
            |this, _, event: &InputEvent, _, cx| match event {
                InputEvent::Change => {
                    this.rebuild_filter(cx);
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => {
                    this.confirm_selected(cx);
                }
                _ => {}
            },
        )
        .detach();
        let mut dialog = Self {
            rows,
            favorites,
            current_agent,
            current_model,
            filtered: Vec::new(),
            selected: 0,
            search,
            scroll: ScrollHandle::new(),
        };
        dialog.rebuild_filter(cx);
        dialog
    }

    fn rebuild_filter(&mut self, cx: &App) {
        let query = self.search.read(cx).value().trim().to_lowercase();
        let terms: Vec<&str> = query.split_whitespace().collect();
        let mut starred = Vec::new();
        let mut rest = Vec::new();
        for (idx, row) in self.rows.iter().enumerate() {
            let matches = if terms.is_empty() {
                true
            } else {
                let haystack = format!(
                    "{} {} {} {}",
                    row.item.label,
                    row.item.id.as_deref().unwrap_or_default(),
                    agent_label(row.kind),
                    provider_detail(row).unwrap_or_default()
                )
                .to_lowercase();
                terms.iter().all(|term| haystack.contains(term))
            };
            if matches {
                if self.favorites.contains(&row.key) {
                    starred.push(idx);
                } else {
                    rest.push(idx);
                }
            }
        }
        starred.extend(rest);
        self.filtered = starred;
        if let Some(active) = self.filtered.iter().position(|&idx| {
            let row = &self.rows[idx];
            row.kind == self.current_agent && row.item.id == self.current_model
        }) {
            self.selected = active;
        } else {
            self.selected = 0;
        }
    }

    fn step(&mut self, delta: isize, cx: &mut Context<Self>) {
        if self.filtered.is_empty() {
            return;
        }
        let len = self.filtered.len() as isize;
        self.selected = (self.selected as isize + delta).rem_euclid(len) as usize;
        self.scroll.scroll_to_item(self.selected);
        cx.notify();
    }

    fn confirm_selected(&mut self, cx: &mut Context<Self>) {
        let Some(&idx) = self.filtered.get(self.selected) else {
            return;
        };
        let row = &self.rows[idx];
        cx.emit(ModelSwitcherEvent::Selected {
            kind: row.kind,
            model: row.item.id.clone(),
        });
    }

    fn toggle_star(&mut self, key: String, cx: &mut Context<Self>) {
        if let Some(pos) = self.favorites.iter().position(|k| k == &key) {
            self.favorites.remove(pos);
        } else {
            self.favorites.push(key.clone());
        }
        cx.emit(ModelSwitcherEvent::ToggleFavorite(key));
        self.rebuild_filter(cx);
        cx.notify();
    }
}

fn format_context_window(tokens: u64) -> String {
    if tokens >= 1_000_000 {
        let m = tokens as f64 / 1_000_000.0;
        if (m - m.round()).abs() < 0.05 {
            format!("{}M", m.round() as u64)
        } else {
            format!("{m:.1}M")
        }
    } else if tokens >= 1_000 {
        format!("{}k", tokens / 1_000)
    } else {
        tokens.to_string()
    }
}

fn provider_detail(row: &ModelRow) -> Option<String> {
    let mut parts = Vec::new();
    if row.kind == AgentKind::Api {
        if let Some(id) = row.item.id.as_deref() {
            parts.push(api_provider_name(id).unwrap_or_else(|| "API".to_string()));
            if let Some(place) = api_model_place(id) {
                parts.push(place);
            }
        } else {
            parts.push("API".to_string());
        }
    } else {
        parts.push(agent_label(row.kind).to_string());
    }
    if let Some(ctx) = row.item.context_window {
        parts.push(format_context_window(ctx));
    }
    if row.item.is_legacy {
        parts.push("Legacy".to_string());
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join(" · "))
    }
}

impl Render for ModelSwitcherDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *theme(cx);
        let pad = roomy(12.);

        let list_body = if self.filtered.is_empty() {
            div()
                .px(px(pad + 6.))
                .py(px(pad * 2.))
                .text_size(px(fs_sm()))
                .text_color(t.text_muted)
                .child("No matching models")
                .into_any_element()
        } else {
            let mut list = div()
                .id("model-switcher-list")
                .flex()
                .flex_col()
                .gap(px(2.))
                .max_h(px(360.))
                .overflow_y_scroll()
                .track_scroll(&self.scroll)
                .px(px(pad - 2.))
                .pb(px(pad - 2.));

            for (pos, &idx) in self.filtered.iter().enumerate() {
                let row = &self.rows[idx];
                let is_active = row.kind == self.current_agent && row.item.id == self.current_model;
                let is_highlighted = pos == self.selected;
                let is_starred = self.favorites.contains(&row.key);
                let detail = provider_detail(row);
                let kind = row.kind;
                let model = row.item.id.clone();
                let key = row.key.clone();

                list = list.child(
                    div()
                        .id(("model-switcher-row", idx))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.))
                        .px(px(10.))
                        .py(px(7.))
                        .rounded(px(radius()))
                        .cursor_pointer()
                        .when(is_highlighted, |d| d.bg(t.bg_hover))
                        .hover(move |s| s.bg(t.bg_hover))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(ModelSwitcherEvent::Selected {
                                kind,
                                model: model.clone(),
                            });
                        }))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .min_w_0()
                                .flex_1()
                                .child(div().w(px(14.)).flex().items_center().when(
                                    is_active,
                                    |d| {
                                        d.child(
                                            icon(IconName::Check, 13.).text_color(t.accent_text),
                                        )
                                    },
                                ))
                                .child(
                                    div()
                                        .text_size(px(fs_sm()))
                                        .font_weight(if is_active {
                                            FontWeight::BOLD
                                        } else {
                                            FontWeight::NORMAL
                                        })
                                        .text_color(t.text)
                                        .truncate()
                                        .child(row.item.label.clone()),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(10.))
                                .flex_none()
                                .when_some(detail, |d, text| {
                                    d.child(
                                        div()
                                            .text_size(px(fs_xs()))
                                            .text_color(t.text_muted)
                                            .child(text),
                                    )
                                })
                                .child(
                                    div()
                                        .id(("model-switcher-star", idx))
                                        .p(px(4.))
                                        .rounded(px(radius_sm()))
                                        .cursor_pointer()
                                        .text_color(if is_starred {
                                            t.accent_text
                                        } else {
                                            t.text_subtle
                                        })
                                        .hover(move |s| s.text_color(t.text))
                                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                            cx.stop_propagation();
                                        })
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.toggle_star(key.clone(), cx);
                                        }))
                                        .child(icon(
                                            if is_starred {
                                                IconName::StarFill
                                            } else {
                                                IconName::Star
                                            },
                                            13.,
                                        )),
                                ),
                        ),
                );
            }
            list.into_any_element()
        };

        div()
            .flex()
            .flex_col()
            .w_full()
            .bg(t.bg_elevated)
            .capture_action(cx.listener(|this, _: &MoveUp, _, cx| {
                this.step(-1, cx);
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|this, _: &MoveDown, _, cx| {
                this.step(1, cx);
                cx.stop_propagation();
            }))
            .child(
                div().p(px(pad)).child(
                    Input::new(&self.search)
                        .prefix(
                            div()
                                .text_color(t.text_subtle)
                                .child(icon(IconName::MagnifyingGlass, 14.)),
                        )
                        .aria_label("Search models"),
                ),
            )
            .child(list_body)
    }
}
