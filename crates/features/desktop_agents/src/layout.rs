//! An agent's home drawn: the agent's name over a conversation that starts with its greeting, the
//! starting points while it has no instructions, the message field, and its details beside.

// Rust guideline compliant 2026-11-28

use gpui::component::button::{Button, ButtonCustomVariant};
use gpui::component::button::ButtonVariants as _;
use gpui::component::Sizable as _;
use gpui::component::scroll::ScrollableElement as _;
use patchwork_design_icons::Spinner;
use patchwork_client::AppState;
use gpui::{Div, FontWeight, KeyDownEvent, Role, SharedString, Stateful, Window, div, prelude::*, px};
use patchwork_client::local::core::agents::STARTING_POINTS;
use gpui::component::avatar::Avatar;
use patchwork_design_icons::IconName;
use patchwork_design_theme::{
    InScheme, Theme, fs_lg, fs_md, fs_sm, radius, radius_lg, radius_sm, theme,
};
use patchwork_design_icons::icon;
use super::details::{choice_group, picked};
use super::home::{AgentPage, Layout};

/// The widest the conversation gets.
const COLUMN: f32 = 720.;

/// The key that picks the starting point at `index`: A, B, C and on.
fn start_key(index: usize) -> char {
    u8::try_from(index).map_or('?', |i| char::from(b'A' + i))
}

/// One of the header's buttons: a bordered panel-coloured surface with the header's shadow.
fn header_button(id: &'static str, label: &'static str, t: &Theme, cx: &gpui::App) -> Button {
    patchwork_design_theme::button(id)
        .custom(
            ButtonCustomVariant::new(cx)
                .color(t.border)
                .hover(t.bg_hover)
                .active(t.bg_hover),
        )
        .small()
        .accessibility_label(label)
        .flex_none()
        .rounded(px(radius()))
        .border_1()
        .bg(t.bg_panel)
        .shadow(vec![gpui::BoxShadow {
            color: t.shadow_soft(),
            offset: gpui::point(px(0.), px(1.)),
            blur_radius: px(3.),
            spread_radius: px(0.),
            inset: false,
        }])
}

impl Render for AgentPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.layout == Layout::BesideChat {
            // Drawn over the chat's background as the agent's page draws its details over its own.
            let scheme = self.host.scheme(None, cx);
            let _scope = scheme.map(InScheme::enter);
            let t = *theme(cx);
            let backdrop = self.host.backdrop(None, &t, cx);
            return div()
                .relative()
                .flex()
                .flex_none()
                .min_h_0()
                .bg(t.bg_editor)
                .children(backdrop)
                .child(self.details(window, cx))
                .into_any_element();
        }
        // Its own background, else the one every chat shares, drawn as a chat draws it.
        let background = self
            .agent
            .background
            .clone()
            .unwrap_or_else(|| AppState::get(cx).settings.chat_background.clone());
        let _scope = self.host.scheme(Some(&background), cx).map(InScheme::enter);
        let t = *theme(cx);
        let backdrop = self.host.backdrop(Some(&background), &t, cx);
        let details = self.details_open.then(|| self.details(window, cx));
        div()
            .id("agent-page")
            .relative()
            .track_focus(&self.focus)
            .role(Role::Main)
            .aria_label(format!("Conversation with {}", self.agent.name))
            .flex()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .bg(t.bg_editor)
            .children(backdrop)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .child(self.header(&t, cx))
                    .child(
                        div()
                            .id("agent-conversation")
                            .role(Role::Log)
                            .aria_label("Conversation")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scrollbar()
                            .px_8()
                            .py_4()
                            .child(
                                div()
                                    .mx_auto()
                                    .w_full()
                                    .max_w(px(COLUMN))
                                    .flex()
                                    .flex_col()
                                    .gap_4()
                                    .child(self.greeting(&t))
                                    .when(self.offers_start(), |d| {
                                        d.child(self.start_card(&t, cx))
                                    }),
                            ),
                    )
                    .child(self.composer(cx)),
            )
            .children(details)
            .into_any_element()
    }
}

impl AgentPage {
    /// The agent's name in a chip at the top, and the button that shows its details.
    fn header(&self, t: &Theme, cx: &mut Context<Self>) -> Div {
        div()
            .relative()
            .flex_none()
            .h(px(52.))
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .id("agent-title")
                    .role(Role::Heading)
                    .aria_level(1)
                    .aria_label(self.agent.name.clone())
                    .flex()
                    .items_center()
                    .gap_2()
                    .h_9()
                    .pl_1p5()
                    .pr_4()
                    .rounded_full()
                    .bg(t.bg_hover)
                    .child(
                        Avatar::new()
                            .name(self.agent.name.clone())
                            .with_size(px(24.)),
                    )
                    .child(
                        div()
                            .text_size(px(fs_md()))
                            .font_weight(FontWeight::MEDIUM)
                            .child(self.agent.name.clone()),
                    ),
            )
            .child(
                div()
                    .absolute()
                    .right(px(12.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .children(self.find_button(t, cx))
                    .child(self.open_button(t, cx))
                    .child(self.details_button(t, cx)),
            )
    }

    /// The chat's search button, which finds in the agent's newest conversation. None while it
    /// has none.
    fn find_button(&self, t: &Theme, cx: &mut Context<Self>) -> Option<Button> {
        self.usage.as_ref()?.runs.first()?;
        Some(
            header_button("agent-find-toggle", "Find in conversation", t, cx)
                .icon(IconName::MagnifyingGlass)
                .tooltip("Find in conversation")
                .size_7()
                .on_click(cx.listener(|this, _, _, cx| this.find_in_newest(cx))),
        )
    }

    /// The button that shows and hides the agent's details, drawn like the header's others.
    fn details_button(&self, t: &Theme, cx: &mut Context<Self>) -> Button {
        header_button("agent-details-toggle", "Agent details", t, cx)
            .aria_expanded(self.details_open)
            .icon(IconName::GearSix)
            .tooltip("Agent details")
            .size_7()
            .on_click(cx.listener(|this, _, _, cx| this.toggle_details(cx)))
    }

    /// The chat's Open in editor button, which opens where the next run works.
    fn open_button(&self, t: &Theme, cx: &mut Context<Self>) -> Button {
        header_button("agent-open-in-editor", "Open in editor", t, cx)
            .h_7()
            .px_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .text_size(px(fs_sm()))
                    .child(icon(IconName::Code, 14.))
                    .child("Open in editor"),
            )
            .on_click(cx.listener(|this, _, _, cx| {
                let (core, id, place) = (
                    std::sync::Arc::clone(&this.core),
                    this.agent.id.clone(),
                    this.run_place(),
                );
                cx.spawn(async move |_, cx| {
                    let opened = cx
                        .background_spawn(async move {
                            core.open_agent_in_editor(&id, place.as_deref())
                        })
                        .await;
                    if let Err(e) = opened {
                        log::warn!(error:% = e; "could not open the editor: {{error}}");
                        // Said where the person looks, not only in the log.
                        cx.update(|cx| {
                            AppState::set_error(cx, Some(format!("Couldn't open the editor. {e}")));
                        });
                    }
                })
                .detach();
            }))
    }

    /// The agent saying hello, as the first message of the conversation.
    fn greeting(&self, t: &Theme) -> Div {
        div()
            .flex()
            .items_end()
            .gap_2()
            .child(
                Avatar::new()
                    .name(self.agent.name.clone())
                    .with_size(px(40.)),
            )
            .child(
                div()
                    .px_3()
                    .py_2()
                    .rounded(px(16.))
                    .bg(t.bubble)
                    .text_size(px(fs_md()))
                    .child(format!(
                        "Hi, I'm {}. What would you like me to do?",
                        self.agent.name
                    )),
            )
    }

    /// The roles the agent can start in, each picked by a click or its letter.
    fn start_card(&self, t: &Theme, cx: &mut Context<Self>) -> Stateful<Div> {
        let mut list = div()
            .id("agent-starts")
            .role(Role::List)
            .aria_label("Starting points")
            .flex()
            .flex_col()
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| {
                let key = e.keystroke.key.to_ascii_uppercase();
                let mut chars = key.chars();
                let (Some(c), None) = (chars.next(), chars.next()) else {
                    return;
                };
                if let Some(index) = (0..STARTING_POINTS.len()).find(|&i| start_key(i) == c) {
                    cx.stop_propagation();
                    this.pick_start(index, window, cx);
                }
            }));
        for (index, point) in STARTING_POINTS.iter().enumerate() {
            let key = start_key(index);
            list = list.child(
                patchwork_design_theme::button(SharedString::from(format!("agent-start-{index}")))
                    .ghost()
                    .accessibility_label(format!("{}, {key}", point.label))
                    .role(Role::ListItem)
                    .h_9()
                    .px_2p5()
                    .rounded(px(radius_sm()))
                    .child(
                        div()
                            .size_full()
                            .flex()
                            .items_center()
                            .justify_between()
                            .text_size(px(fs_md()))
                            .child(point.label)
                            .child(
                                div()
                                    .text_size(px(fs_sm()))
                                    .text_color(t.text_muted)
                                    .child(key.to_string()),
                            ),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.pick_start(index, window, cx);
                    })),
            );
        }
        div()
            .id("agent-start")
            .role(Role::Region)
            .aria_label("Pick a starting point")
            .ml_9()
            .max_w(px(520.))
            .p_3()
            .rounded(px(radius_lg()))
            .bg(t.bg_panel)
            .border_1()
            .border_color(t.border)
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .pl_2p5()
                    .child(
                        div()
                            .text_size(px(fs_lg()))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Pick a starting point"),
                    )
                    .child(
                        patchwork_design_theme::button("agent-start-close")
                            .ghost()
                            .small()
                            .icon(IconName::X)
                            .accessibility_label("Close starting points")
                            .tooltip("Close starting points")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.close_start(window, cx);
                            })),
                    ),
            )
            .child(list)
    }

    /// Where the run works, when the agent may work in more than one project, over the composer
    /// every chat has, which starts the agent's runs here.
    fn composer(&mut self, cx: &mut Context<Self>) -> Div {
        let t = *theme(cx);
        let linked = self.linked_projects();
        let place = self.run_place();
        let picked_place = linked.iter().position(|(id, _)| place.as_ref() == Some(id));
        let ids: Vec<_> = linked.iter().map(|(id, _)| id.clone()).collect();
        let places = choice_group(
            "agent-run-in",
            linked.iter().map(|(id, name)| {
                (
                    SharedString::from(format!("agent-run-in-{id}")),
                    SharedString::from(name.clone()),
                )
            }),
            picked_place,
        )
        .on_click(cx.listener(move |this, checks: &Vec<bool>, _, cx| {
            if let Some(id) = picked(checks).and_then(|ix| ids.get(ix)) {
                this.set_run_in(Some(id.clone()), cx);
            }
        }));
        let composer = self.host.composer(cx);
        let starting = self.starting.then(|| {
            div()
                .id("agent-starting")
                .role(Role::Status)
                .aria_label("Starting the conversation")
                .flex()
                .items_center()
                .gap_2()
                .text_size(px(fs_sm()))
                .text_color(t.text_muted)
                .child(Spinner::new().with_size(gpui::px(14.)).color(t.text_muted))
                .child("Starting")
        });
        div()
            .w_full()
            .flex_none()
            .flex()
            .flex_col()
            .gap_2()
            .px_6()
            .pb_4()
            .when(linked.len() > 1, |d| d.child(places))
            .children(starting)
            .children(composer)
    }
}
