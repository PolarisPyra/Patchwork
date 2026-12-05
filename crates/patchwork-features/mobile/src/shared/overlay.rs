//! What shows over every screen: a row's menu beside the held row, the confirmation it asks
//! for, the field that renames a chat, and the short note at the bottom that says what was done,
//! with Undo.
//!
//! The app draws one [`Overlay`] over its screens; the screens reach it through [`menu`],
//! [`rename`] and [`toast`], so none of them holds it.

// Rust guideline compliant 2026-10-09

use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::component::button::{Button, ButtonCustomVariant, ButtonVariants};
use gpui::component::input::{Input, InputEvent, InputState};
use gpui::component::list::ListItem;
use gpui::component::{h_flex, v_flex};
use gpui::{
    ScrollHandle, AnimationExt as _, App, AppContext as _, Bounds, Context, Entity, FocusHandle,
    Focusable as _, FontWeight, Global, Image, ImageSource, InteractiveElement as _, IntoElement,
    ObjectFit, ParentElement as _, Pixels, Render, SharedString, Styled as _, StyledImage as _,
    Subscription, Task, WeakEntity, Window, div, img, prelude::FluentBuilder as _, px,
};
use patchwork_client::Session;
use patchwork_design_theme::icons::{IconName, icon};
use patchwork_design_theme::{
    POPOVER_ROW, PopoverRoom, Theme, fs_md, fs_sm, modal_sheet, place_popover, popover_card, theme,
};

use crate::shared::hold::Run;
use crate::shared::models::{ModelSheet, ModelTarget};
use crate::shared::sheet_drag::{Frame, Redraw, SheetDrag};
use crate::shared::motion::presets::STANDARD;
use crate::shared::motion::scaled;
use crate::shared::{CONTROL_RADIUS, TOUCH, field_box};

/// How long the note at the bottom stays before it goes.
const TOAST: Duration = Duration::from_secs(4);
/// The corner radius of the confirmation and rename cards.
const SHEET_RADIUS: f32 = 20.;
/// How long a menu or confirmation takes to ease in.
const EASE_IN: Duration = Duration::from_millis(200);
/// How far a menu or confirmation rises as it eases in.
const RISE: f32 = 8.;

/// One choice in a menu.
pub(crate) struct Item {
    label: SharedString,
    glyph: IconName,
    /// Whether it loses something, drawn in red.
    danger: bool,
    run: Run,
}

impl Item {
    /// A choice named `label` with `glyph` before it, which runs `run` and shuts the menu.
    pub(crate) fn new(
        label: impl Into<SharedString>,
        glyph: IconName,
        run: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            label: label.into(),
            glyph,
            danger: false,
            run: Rc::new(run),
        }
    }

    /// The same choice in red, for one that loses something.
    pub(crate) fn danger(self) -> Self {
        Self {
            danger: true,
            ..self
        }
    }
}

/// How a menu shows.
enum Look {
    /// A card beside the held row, which stays lit while the card is up.
    Popover {
        /// Where the held row is on the screen.
        anchor: Bounds<Pixels>,
        /// The held row's key, which [`held`] reports so the row draws lit.
        held: SharedString,
    },
    /// A card in the middle that asks before something is lost: what it asks, why, and Cancel
    /// beside the menu's one choice. With no choice it is a warning, shut with OK.
    Confirm {
        title: SharedString,
        note: SharedString,
    },
}

/// A menu over the screen: its choices, and how it shows.
pub(crate) struct Menu {
    look: Look,
    items: Vec<Item>,
}

impl Menu {
    /// A menu of `items` beside the row at `anchor`, whose key `held` keeps it lit meanwhile.
    pub(crate) fn at(
        anchor: Bounds<Pixels>,
        held: impl Into<SharedString>,
        items: Vec<Item>,
    ) -> Self {
        Self {
            look: Look::Popover {
                anchor,
                held: held.into(),
            },
            items,
        }
    }

    /// A card asking `title`, with `note` saying why, Cancel, and `item` to go ahead.
    pub(crate) fn confirm(
        title: impl Into<SharedString>,
        note: impl Into<SharedString>,
        item: Item,
    ) -> Self {
        Self {
            look: Look::Confirm {
                title: title.into(),
                note: note.into(),
            },
            items: vec![item],
        }
    }
}

impl Menu {
    /// A card warning `title`, with `note` saying what to do, shut with OK.
    pub(crate) fn warning(title: impl Into<SharedString>, note: impl Into<SharedString>) -> Self {
        Self {
            look: Look::Confirm {
                title: title.into(),
                note: note.into(),
            },
            items: Vec::new(),
        }
    }
}

/// The note at the bottom, and what Undo does.
struct Toast {
    text: SharedString,
    undo: Option<Run>,
    /// Takes the note away when it has been up long enough; a new note replaces it.
    _timer: Task<()>,
}

/// The field renaming a chat.
struct Rename {
    chat_id: String,
    field: Entity<InputState>,
    _enter: Subscription,
}

struct ImagePreview {
    title: SharedString,
    image: Arc<Image>,
}

/// What shows over the screens. Make one with [`Overlay::new`] and draw it over them.
pub struct Overlay {
    menu: Option<Menu>,
    rename: Option<Rename>,
    image: Option<ImagePreview>,
    /// Whether the subscription usage popup is open.
    usage: bool,
    /// Redraws the usage popup every second while an agent is counting down a rate limit.
    usage_tick: Option<Task<()>>,
    /// The sheet that picks a chat's agent and model, while it is up.
    pub(crate) models: Option<ModelSheet>,
    /// The model sheet's drag down to put it away.
    drag: SheetDrag,
    /// Where the model sheet's list is scrolled to.
    models_scroll: ScrollHandle,
    toast: Option<Toast>,
    /// How many menus have opened, so each one eases in afresh, even one replacing another.
    opened: usize,
    /// The focus a sheet keeps while it is up, so it is the one that hears Escape and Back.
    focus: FocusHandle,
    /// Redraws the usage popup as [`Session::usage`] updates.
    _session: Subscription,
}

impl std::fmt::Debug for Overlay {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Overlay")
            .field("menu", &self.menu.as_ref().map(|m| m.items.len()))
            .field("renaming", &self.rename.as_ref().map(|r| &r.chat_id))
            .field("image", &self.image.as_ref().map(|i| &i.title))
            .field("usage", &self.usage)
            .field("toast", &self.toast.as_ref().map(|t| &t.text))
            .finish_non_exhaustive()
    }
}

/// Where the screens find the overlay.
struct Current(WeakEntity<Overlay>);

impl Global for Current {}

impl Overlay {
    /// Makes the overlay the screens' menus, renames and notes show in.
    #[must_use]
    pub fn new(cx: &mut Context<'_, Self>) -> Self {
        let current = Current(cx.weak_entity());
        cx.set_global(current);
        let session = cx.observe_global::<Session>(|this, cx| {
            if this.usage || this.models.is_some() {
                cx.notify();
            }
        });
        Self {
            menu: None,
            rename: None,
            image: None,
            usage: false,
            usage_tick: None,
            models: None,
            drag: SheetDrag::default(),
            models_scroll: ScrollHandle::new(),
            toast: None,
            opened: 0,
            focus: cx.focus_handle(),
            _session: session,
        }
    }

    /// Whether a menu, the usage popup, or the rename field is up, which Back shuts first.
    #[must_use]
    pub fn is_open(&self) -> bool {
        self.menu.is_some()
            || self.rename.is_some()
            || self.image.is_some()
            || self.usage
            || self.models.is_some()
    }

    /// Shuts the menu, the usage popup, or the rename field, and puts the keyboard away.
    pub fn close(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.rename.take().is_some() {
            window.dismiss_virtual_keyboard();
        }
        self.image = None;
        self.usage = false;
        self.usage_tick = None;
        self.models = None;
        // Lists light the row whose menu is up, so they draw again when it shuts.
        if self.menu.take().is_some() {
            window.refresh();
        }
        cx.notify();
    }

    /// Schedules a 1-second redraw while the usage popup shows a rate-limit countdown.
    fn ensure_usage_tick(&mut self, cx: &mut Context<'_, Self>) {
        if self.usage_tick.is_some() {
            return;
        }
        self.usage_tick = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(1)).await;
            let _ = this.update(cx, |this, cx| {
                this.usage_tick = None;
                if this.usage {
                    cx.notify();
                }
            });
        }));
    }

    /// Shows agent `agent`'s models in the model sheet, loading them when they are not yet.
    pub(crate) fn browse(&mut self, agent: String, cx: &mut Context<'_, Self>) {
        if let Some(sheet) = self.models.as_mut() {
            sheet.agent.clone_from(&agent);
            sheet.legacy_open = false;
        }
        Session::load_models(agent, cx);
        cx.notify();
    }

    /// Shows the legacy models of the agent in view on their own page.
    pub(crate) fn open_legacy(&mut self, cx: &mut Context<'_, Self>) {
        self.turn_page(true, cx);
    }

    /// Goes back from the legacy models to the agent's current ones.
    pub(crate) fn leave_legacy(&mut self, cx: &mut Context<'_, Self>) {
        self.turn_page(false, cx);
    }

    fn turn_page(&mut self, legacy: bool, cx: &mut Context<'_, Self>) {
        if let Some(sheet) = self.models.as_mut() {
            sheet.legacy_open = legacy;
            self.models_scroll.set_offset(gpui::point(px(0.), px(0.)));
            cx.notify();
        }
    }

    /// Goes back one step: from the legacy models to the rest, else shuts what is up.
    pub fn back(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.models.as_ref().is_some_and(|sheet| sheet.legacy_open) {
            self.leave_legacy(cx);
        } else {
            self.put_away(window, cx);
        }
    }

    /// The key of the row whose menu is up.
    fn held(&self) -> Option<&SharedString> {
        match &self.menu.as_ref()?.look {
            Look::Popover { held, .. } => Some(held),
            Look::Confirm { .. } => None,
        }
    }

    /// Saves the name typed for the chat being renamed, and shuts the field.
    fn save(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if let Some(rename) = &self.rename {
            let title = rename.field.read(cx).value();
            Session::rename_chat(rename.chat_id.clone(), &title, cx);
        }
        self.close(window, cx);
    }
}

/// Runs `change` on the overlay, when the app drew one.
fn with(cx: &mut App, change: impl FnOnce(&mut Overlay, &mut Context<'_, Overlay>)) {
    let Some(overlay) = cx.try_global::<Current>().and_then(|c| c.0.upgrade()) else {
        return;
    };
    overlay.update(cx, change);
}

/// Shows `menu` over the screen.
pub(crate) fn menu(menu: Menu, window: &mut Window, cx: &mut App) {
    with(cx, |this, cx| {
        this.rename = None;
        this.image = None;
        this.usage = false;
        this.usage_tick = None;
        this.models = None;
        this.menu = Some(menu);
        this.opened += 1;
        this.focus.focus(window, cx);
        window.refresh();
        cx.notify();
    });
}

pub fn image(title: impl Into<SharedString>, image: Arc<Image>, window: &mut Window, cx: &mut App) {
    let title = title.into();
    with(cx, |this, cx| {
        this.menu = None;
        this.rename = None;
        this.usage = false;
        this.usage_tick = None;
        this.models = None;
        this.image = Some(ImagePreview { title, image });
        this.drag.reset();
        this.opened += 1;
        this.focus.focus(window, cx);
        cx.notify();
    });
}

/// Opens the subscription usage popup over the screen and loads current limits from the host.
pub fn usage(window: &mut Window, cx: &mut App) {
    with(cx, |this, cx| {
        this.menu = None;
        this.rename = None;
        this.image = None;
        this.usage = true;
        this.usage_tick = None;
        this.drag.reset();
        this.opened += 1;
        this.focus.focus(window, cx);
        cx.notify();
    });
    Session::load_usage(false, None, cx);
}

/// Opens the sheet that picks the agent and model `target` runs on, now `agent` and `model`.
pub fn models(
    target: ModelTarget,
    agent: String,
    model: Option<String>,
    window: &mut Window,
    cx: &mut App,
) {
    if Session::get(cx).agents.list.is_empty() {
        Session::load_agents(cx);
    }
    with(cx, |this, cx| {
        this.menu = None;
        this.rename = None;
        this.image = None;
        this.usage = false;
        this.usage_tick = None;
        this.models = Some(ModelSheet {
            target,
            agent: agent.clone(),
            picked: (agent.clone(), model),
            legacy_open: false,
        });
        let from = match this.drag.height() {
            height if height > 0. => height,
            _ => f32::from(window.viewport_size().height) * 0.7,
        };
        this.drag
            .set_pace(crate::shared::animation_scale(cx).animator());
        this.drag.open(from, Instant::now());
        this.models_scroll.set_offset(gpui::point(px(0.), px(0.)));
        window.dismiss_virtual_keyboard();
        this.opened += 1;
        this.focus.focus(window, cx);
        this.browse(agent, cx);
    });
}

/// Shows `text` at the bottom for a few seconds, with Undo running `undo` when there is one.
pub fn toast(text: impl Into<SharedString>, undo: Option<Run>, cx: &mut App) {
    with(cx, |this, cx| {
        let timer = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(TOAST).await;
            let _ = this.update(cx, |this, cx| {
                this.toast = None;
                cx.notify();
            });
        });
        this.toast = Some(Toast {
            text: text.into(),
            undo,
            _timer: timer,
        });
        cx.notify();
    });
}

/// Opens a field holding chat `chat_id`'s `title` to rename it, with the keyboard up.
pub(crate) fn rename(chat_id: String, title: &str, window: &mut Window, cx: &mut App) {
    let title = SharedString::from(title.to_string());
    with(cx, |this, cx| {
        let field = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Chat name")
                .default_value(title)
        });
        let enter = cx.subscribe_in(&field, window, |this, _, event, window, cx| {
            if let InputEvent::PressEnter { .. } = event {
                this.save(window, cx);
            }
        });
        field.update(cx, |field, cx| {
            field.focus(window, cx);
            field.select_all(window, cx);
        });
        window.request_virtual_keyboard();
        this.menu = None;
        this.image = None;
        this.usage = false;
        this.usage_tick = None;
        this.models = None;
        this.rename = Some(Rename {
            chat_id,
            field,
            _enter: enter,
        });
        cx.notify();
    });
}

/// Whether a menu or the rename field is up.
#[must_use]
pub fn is_open(cx: &App) -> bool {
    cx.try_global::<Current>()
        .and_then(|c| c.0.upgrade())
        .is_some_and(|overlay| overlay.read(cx).is_open())
}

/// The key of the row whose menu is up, which the lists draw lit.
#[must_use]
pub fn held(cx: &App) -> Option<SharedString> {
    cx.try_global::<Current>()
        .and_then(|c| c.0.upgrade())
        .and_then(|overlay| overlay.read(cx).held().cloned())
}

/// Shuts the menu or the rename field, when one is up.
pub fn close(window: &mut Window, cx: &mut App) {
    with(cx, |this, cx| this.close(window, cx));
}

/// Goes back one step in what is up, as the system back button does.
pub fn back(window: &mut Window, cx: &mut App) {
    with(cx, |this, cx| this.back(window, cx));
}

impl Overlay {
    fn drag_offset(&self, window: &mut Window, cx: &mut Context<'_, Self>) -> (f32, f32) {
        self.drag
            .set_pace(crate::shared::animation_scale(cx).animator());
        let offset = match self.drag.frame(Instant::now()) {
            Frame::At { offset, moving } => {
                if moving {
                    window.request_animation_frame();
                }
                offset
            }
            Frame::Gone => {
                cx.defer_in(window, Overlay::close);
                return (f32::from(window.viewport_size().height), 0.);
            }
        };
        let scale = window.scale_factor();
        let offset = (offset * scale).round() / scale;
        (
            offset,
            1. - (offset / self.drag.height().max(1.)).clamp(0., 1.),
        )
    }

    /// Puts away what is up, sliding a sheet off the bottom edge first.
    pub(crate) fn put_away(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let slides = self.models.is_some() || self.image.is_some() || self.usage;
        if slides && self.drag.dismiss(Instant::now()) {
            cx.notify();
        } else {
            self.close(window, cx);
        }
    }

    fn redraw(cx: &mut Context<'_, Self>) -> Redraw {
        let this = cx.weak_entity();
        Rc::new(move |_, cx| {
            let _ = this.update(cx, |_, cx| cx.notify());
        })
    }
}

impl Render for Overlay {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        crate::shared::pwperf(2);
        let t = *theme(cx);
        let safe = window.insets().effective();
        let scrim = patchwork_design_theme::scrim(0.4);
        let shut = cx.listener(|this, _: &gpui::ClickEvent, window, cx| this.put_away(window, cx));
        let opened = self.opened;
        let scale = crate::shared::animation_scale(cx);
        let sheet = if let Some(menu) = &self.menu {
            let (scrim, surface) = match &menu.look {
                // The held row stays clear and lit beside its menu, so nothing dims it.
                Look::Popover { anchor, .. } => {
                    let room = PopoverRoom {
                        screen: window.viewport_size(),
                        top: f32::from(safe.top),
                        bottom: f32::from(safe.bottom),
                    };
                    let at = place_popover(*anchor, menu.items.len(), room);
                    (
                        div().absolute().inset_0().into_any_element(),
                        popover(menu, at, &t, cx)
                            .with_animation(
                                ("overlay.menu.in", opened),
                                scaled(scale, EASE_IN, STANDARD),
                                move |card, delta| {
                                    card.opacity(delta).top(px(at.1 + RISE * (1. - delta)))
                                },
                            )
                            .into_any_element(),
                    )
                }
                // The scrim darkens as the card rises into the middle.
                Look::Confirm { title, note } => (
                    scrim
                        .with_animation(
                            ("overlay.scrim.in", opened),
                            scaled(scale, EASE_IN, STANDARD),
                            gpui::Styled::opacity,
                        )
                        .into_any_element(),
                    confirm_card(title, note, &menu.items, &t, cx)
                        .with_animation(
                            ("overlay.confirm.in", opened),
                            scaled(scale, EASE_IN, STANDARD),
                            |card, delta| card.opacity(delta).pt(px(RISE * 2. * (1. - delta))),
                        )
                        .into_any_element(),
                ),
            };
            Some(modal_sheet(self.focus.clone(), scrim, surface, shut, cx))
        } else if let Some(preview) = &self.image {
            let (offset, fade) = self.drag_offset(window, cx);
            let scrim = patchwork_design_theme::scrim(0.85)
                .with_animation(
                    ("overlay.image.scrim.in", opened),
                    scaled(scale, EASE_IN, STANDARD),
                    move |scrim, delta| scrim.opacity(delta * fade),
                )
                .into_any_element();
            let changed = Self::redraw(cx);
            let surface = image_card(preview, f32::from(safe.top), f32::from(safe.bottom), &t, cx)
                .child(self.drag.listener(None, changed))
                .with_animation(
                    ("overlay.image.in", opened),
                    scaled(scale, EASE_IN, STANDARD),
                    move |card, delta| {
                        card.opacity(delta)
                            .pt(px(RISE * 2. * (1. - delta)))
                            .top(px(offset))
                            .bottom(px(-offset))
                    },
                )
                .into_any_element();
            Some(modal_sheet(self.focus.clone(), scrim, surface, shut, cx))
        } else if let Some(sheet) = &self.models {
            let (offset, fade) = self.drag_offset(window, cx);
            let scrim = scrim.opacity(fade).into_any_element();
            let viewport = f32::from(window.viewport_size().height);
            let surface = crate::shared::models::card(
                sheet,
                f32::from(safe.top),
                f32::from(safe.bottom),
                viewport,
                &self.drag,
                &self.models_scroll,
                &t,
                cx,
            )
            .top(px(offset))
            .bottom(px(-offset))
            .into_any_element();
            Some(modal_sheet(self.focus.clone(), scrim, surface, shut, cx))
        } else if self.usage {
            let store = Session::get(cx).usage.clone();
            let now = crate::shared::usage::now_ms();
            if crate::shared::usage::has_rate_limit(&store, now) {
                self.ensure_usage_tick(cx);
            }
            let (offset, fade) = self.drag_offset(window, cx);
            let scrim = scrim
                .with_animation(
                    ("overlay.usage.scrim.in", opened),
                    scaled(scale, EASE_IN, STANDARD),
                    move |scrim, delta| scrim.opacity(delta * fade),
                )
                .into_any_element();
            let changed = Self::redraw(cx);
            let surface = crate::shared::usage::card(
                &store,
                now,
                f32::from(safe.top),
                f32::from(safe.bottom),
                self.drag.listener(None, changed),
                window,
                &t,
                cx,
            )
            .with_animation(
                ("overlay.usage.in", opened),
                scaled(scale, EASE_IN, STANDARD),
                move |card, delta| {
                    card.opacity(delta)
                        .mt(px(RISE * 2. * (1. - delta)))
                        .top(px(offset))
                        .bottom(px(-offset))
                },
            )
            .into_any_element();
            Some(modal_sheet(self.focus.clone(), scrim, surface, shut, cx))
        } else {
            self.rename.as_ref().map(|rename| {
                let focus = rename.field.focus_handle(cx);
                let surface =
                    rename_card(rename, f32::from(safe.top), window, &t, cx).into_any_element();
                modal_sheet(focus, scrim, surface, shut, cx)
            })
        };
        let toast = self
            .toast
            .as_ref()
            .map(|toast| toast_bar(toast, f32::from(safe.bottom), &t, cx));
        div().absolute().inset_0().children(toast).children(sheet)
    }
}

/// The menu beside a held row: a card of choices at `at`, each with its icon, a lost one in red.
fn popover(
    menu: &Menu,
    at: (f32, f32),
    t: &Theme,
    cx: &mut Context<'_, Overlay>,
) -> gpui::Stateful<gpui::Div> {
    let rows = menu.items.iter().enumerate().map(|(ix, item)| {
        let run = Rc::clone(&item.run);
        let color = if item.danger { t.danger } else { t.text };
        ListItem::new(("overlay.item", ix))
            .h(px(POPOVER_ROW))
            .px_3()
            .rounded(px(CONTROL_RADIUS))
            .child(
                h_flex()
                    .w_full()
                    .gap_3()
                    .child(icon(item.glyph, 20.).text_color(color))
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(fs_md()))
                            .text_color(color)
                            .child(item.label.clone()),
                    ),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.close(window, cx);
                run(window, cx);
            }))
    });
    popover_card("overlay.menu", at, CONTROL_RADIUS + 6., t).children(rows)
}

/// The card that asks before something is lost: `title`, `note` under it when it has one, then Cancel and the
/// one choice in `items`, in red.
fn confirm_card(
    title: &SharedString,
    note: &SharedString,
    items: &[Item],
    t: &Theme,
    cx: &mut Context<'_, Overlay>,
) -> gpui::Div {
    let go = items.iter().enumerate().map(|(ix, item)| {
        let run = Rc::clone(&item.run);
        let button = Button::new(("overlay.confirm.go", ix))
            .flex_1()
            .h(px(TOUCH))
            .rounded_full()
            .label(item.label.clone());
        let button = if item.danger {
            button.danger()
        } else {
            button.primary()
        };
        button.on_click(cx.listener(move |this, _, window, cx| {
            this.close(window, cx);
            run(window, cx);
        }))
    });
    div()
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .px_6()
        .child(
            v_flex()
                .id("overlay.confirm")
                .occlude()
                .w_full()
                .max_w(px(360.))
                .p_5()
                .gap_2()
                .rounded(px(SHEET_RADIUS))
                .bg(t.bg_elevated)
                .border_1()
                .border_color(t.border)
                .shadow_lg()
                .child(
                    div()
                        .text_size(px(fs_md()))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.text)
                        .child(title.clone()),
                )
                .children((!note.is_empty()).then(|| {
                    div()
                        .text_size(px(fs_sm()))
                        .text_color(t.text_muted)
                        .child(note.clone())
                }))
                .child(
                    h_flex()
                        .pt_3()
                        .gap_3()
                        .child(
                            Button::new("overlay.confirm.cancel")
                                .flex_1()
                                .h(px(TOUCH))
                                .rounded_full()
                                // A warning has nothing to go ahead with: OK only shuts it.
                                .when(items.is_empty(), ButtonVariants::primary)
                                .label(if items.is_empty() { "OK" } else { "Cancel" })
                                .debug_selector(|| "overlay.confirm.cancel".into())
                                .on_click(
                                    cx.listener(|this, _, window, cx| this.close(window, cx)),
                                ),
                        )
                        .children(go),
                ),
        )
}

/// The rename card near the top, clear of the keyboard: the field, then Cancel and Save.
fn rename_card(
    rename: &Rename,
    top: f32,
    window: &Window,
    t: &Theme,
    cx: &mut Context<'_, Overlay>,
) -> impl IntoElement {
    let focused = rename.field.focus_handle(cx).is_focused(window);
    v_flex()
        .id("overlay.rename")
        .absolute()
        .left_4()
        .right_4()
        .top(px(top + 72.))
        .occlude()
        .p_4()
        .gap_4()
        .rounded(px(SHEET_RADIUS))
        .bg(t.bg_panel)
        .border_1()
        .border_color(t.border)
        .child(
            div()
                .text_size(px(fs_md()))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.text)
                .child("Rename chat"),
        )
        .child(
            field_box(focused, t).child(
                Input::new(&rename.field)
                    .appearance(false)
                    .px_0()
                    .text_size(px(fs_md())),
            ),
        )
        .child(
            h_flex()
                .gap_3()
                .child(
                    Button::new("overlay.rename.cancel")
                        .flex_1()
                        .h(px(TOUCH))
                        .rounded_full()
                        .label("Cancel")
                        .on_click(cx.listener(|this, _, window, cx| this.close(window, cx))),
                )
                .child(
                    Button::new("overlay.rename.save")
                        .primary()
                        .flex_1()
                        .h(px(TOUCH))
                        .rounded_full()
                        .label("Save")
                        .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
                ),
        )
}

fn image_card(
    preview: &ImagePreview,
    top: f32,
    bottom: f32,
    t: &Theme,
    cx: &mut Context<'_, Overlay>,
) -> gpui::Div {
    let close = Button::new("overlay.image.close")
        .custom(
            ButtonCustomVariant::new(cx)
                .foreground(t.text)
                .hover(t.bg_hover)
                .active(t.bg_hover),
        )
        .bg(t.bg_elevated)
        .border_1()
        .border_color(t.border)
        .icon(IconName::X)
        .size(px(TOUCH))
        .rounded_full()
        .accessibility_label("Close preview")
        .debug_selector(|| "overlay.image.close".into())
        .on_click(cx.listener(|this, _, window, cx| this.close(window, cx)));
    v_flex()
        .absolute()
        .inset_0()
        .pt(px(top + 12.))
        .pb(px(bottom + 16.))
        .px_4()
        .gap_3()
        .child(
            h_flex()
                .flex_none()
                .w_full()
                .items_center()
                .gap_3()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(fs_md()))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(gpui::white())
                        .child(preview.title.clone()),
                )
                .child(close),
        )
        .child(
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .id("overlay.image.frame")
                        .occlude()
                        .max_w_full()
                        .max_h_full()
                        .overflow_hidden()
                        .rounded(px(CONTROL_RADIUS))
                        .child(
                            img(ImageSource::Image(Arc::clone(&preview.image)))
                                .max_w_full()
                                .max_h_full()
                                .object_fit(ObjectFit::Contain),
                        ),
                ),
        )
}

/// The note at the bottom: what was done, and Undo when it can be.
fn toast_bar(
    toast: &Toast,
    bottom: f32,
    t: &Theme,
    cx: &mut Context<'_, Overlay>,
) -> impl IntoElement {
    let undo = toast.undo.clone().map(|undo| {
        Button::new("overlay.toast.undo")
            .custom(
                ButtonCustomVariant::new(cx)
                    .foreground(t.accent_text)
                    .hover(t.bg_hover)
                    .active(t.bg_hover),
            )
            .h(px(36.))
            .rounded_full()
            .label("Undo")
            .on_click(cx.listener(move |this, _, window, cx| {
                this.toast = None;
                cx.notify();
                undo(window, cx);
            }))
    });
    div()
        .absolute()
        .left_4()
        .right_4()
        .bottom(px(bottom + 16.))
        .child(
            h_flex()
                .id("overlay.toast")
                .occlude()
                .min_h(px(TOUCH + 4.))
                .pl_4()
                .pr_1()
                .gap_2()
                .rounded(px(CONTROL_RADIUS + 4.))
                .bg(t.bg_elevated)
                .border_1()
                .border_color(t.border_strong)
                .shadow_lg()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(fs_sm()))
                        .text_color(t.text)
                        .child(toast.text.clone()),
                )
                .children(undo),
        )
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;
    use patchwork_design_theme::Theme;

    use super::{Menu, Overlay, menu};

    #[gpui::test]
    fn a_warning_shuts_with_its_one_button(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui::init(cx);
            cx.set_global(Theme::dark());
        });
        let (overlay, cx) = cx.add_window_view(|_, cx| Overlay::new(cx));
        cx.update(|window, cx| {
            menu(
                Menu::warning("Update this app", "It has to match the computer."),
                window,
                cx,
            );
        });
        cx.run_until_parked();
        assert!(overlay.read_with(cx, |o, _| o.is_open()));
        let ok = cx
            .debug_bounds("overlay.confirm.cancel")
            .expect("the warning's button is drawn");
        cx.simulate_click(ok.center(), gpui::Modifiers::none());
        cx.run_until_parked();
        assert!(!overlay.read_with(cx, |o, _| o.is_open()));
    }
}
