//! What shows over every screen: a row's menu beside the held row, the confirmation it asks
//! for, the field that renames a chat, and the short note at the bottom that says what was done,
//! with Undo.
//!
//! The app draws one [`Overlay`] over its screens; the screens reach it through [`menu`],
//! [`rename`] and [`toast`], so none of them holds it.

// Rust guideline compliant 2026-10-09

use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui::base::Sheet;
use gpui::component::button::{Button, ButtonCustomVariant, ButtonVariants};
use gpui::component::input::{Input, InputEvent, InputState};
use gpui::component::list::ListItem;
use gpui::component::{h_flex, v_flex};
use gpui::{
    Animation, AnimationExt as _, App, AppContext as _, Bounds, Context, Entity, FocusHandle,
    Focusable as _, FontWeight, Global, Image, ImageSource, InteractiveElement as _, IntoElement,
    ObjectFit, ParentElement as _, Pixels, Render, SharedString, Size, Styled as _,
    StyledImage as _, Subscription, Task, WeakEntity, Window, div, ease_out_quint, img,
    prelude::FluentBuilder as _, px,
};
use patchwork_client::Session;
use patchwork_design_icons::{IconName, icon};
use patchwork_design_theme::{Theme, fs_md, fs_sm, theme};

use crate::hold::Run;
use crate::{CONTROL_RADIUS, TOUCH, field_box};

/// How long the note at the bottom stays before it goes.
const TOAST: Duration = Duration::from_secs(4);
/// The corner radius of the confirmation and rename cards.
const SHEET_RADIUS: f32 = 20.;
/// The width of the menu beside a held row.
const POPOVER_WIDTH: f32 = 232.;
/// The height of one choice in that menu.
const POPOVER_ROW: f32 = 48.;
/// The space inside that menu, above its first choice and below its last.
const POPOVER_PAD: f32 = 6.;
/// The least room the menu keeps from the screen's edges.
const EDGE: f32 = 8.;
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
            if this.usage {
                cx.notify();
            }
        });
        Self {
            menu: None,
            rename: None,
            image: None,
            usage: false,
            usage_tick: None,
            toast: None,
            opened: 0,
            focus: cx.focus_handle(),
            _session: session,
        }
    }

    /// Whether a menu, the usage popup, or the rename field is up, which Back shuts first.
    #[must_use]
    pub fn is_open(&self) -> bool {
        self.menu.is_some() || self.rename.is_some() || self.image.is_some() || self.usage
    }

    /// Shuts the menu, the usage popup, or the rename field, and puts the keyboard away.
    pub fn close(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.rename.take().is_some() {
            window.dismiss_virtual_keyboard();
        }
        self.image = None;
        self.usage = false;
        self.usage_tick = None;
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
        this.menu = Some(menu);
        this.opened += 1;
        this.focus.focus(window, cx);
        window.refresh();
        cx.notify();
    });
}

pub(crate) fn image(
    title: impl Into<SharedString>,
    image: Arc<Image>,
    window: &mut Window,
    cx: &mut App,
) {
    let title = title.into();
    with(cx, |this, cx| {
        this.menu = None;
        this.rename = None;
        this.usage = false;
        this.usage_tick = None;
        this.image = Some(ImagePreview { title, image });
        this.opened += 1;
        this.focus.focus(window, cx);
        cx.notify();
    });
}

/// Opens the subscription usage popup over the screen and loads current limits from the host.
pub(crate) fn usage(window: &mut Window, cx: &mut App) {
    with(cx, |this, cx| {
        this.menu = None;
        this.rename = None;
        this.image = None;
        this.usage = true;
        this.usage_tick = None;
        this.opened += 1;
        this.focus.focus(window, cx);
        cx.notify();
    });
    Session::load_usage(false, None, cx);
}

/// Shows `text` at the bottom for a few seconds, with Undo running `undo` when there is one.
pub(crate) fn toast(text: impl Into<SharedString>, undo: Option<Run>, cx: &mut App) {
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
pub(crate) fn held(cx: &App) -> Option<SharedString> {
    cx.try_global::<Current>()
        .and_then(|c| c.0.upgrade())
        .and_then(|overlay| overlay.read(cx).held().cloned())
}

/// Shuts the menu or the rename field, when one is up.
pub fn close(window: &mut Window, cx: &mut App) {
    with(cx, |this, cx| this.close(window, cx));
}

impl Render for Overlay {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let t = *theme(cx);
        let safe = window.insets().effective();
        let scrim = div().absolute().inset_0().bg(gpui::black().opacity(0.4));
        let shut = cx.listener(|this, _: &gpui::ClickEvent, window, cx| this.close(window, cx));
        let opened = self.opened;
        let sheet = if let Some(menu) = &self.menu {
            let (scrim, surface) = match &menu.look {
                // The held row stays clear and lit beside its menu, so nothing dims it.
                Look::Popover { anchor, .. } => {
                    let room = Room {
                        screen: window.viewport_size(),
                        top: f32::from(safe.top),
                        bottom: f32::from(safe.bottom),
                    };
                    let at = place(*anchor, menu.items.len(), room);
                    (
                        div().absolute().inset_0().into_any_element(),
                        popover(menu, at, &t, cx)
                            .with_animation(
                                ("overlay.menu.in", opened),
                                Animation::new(EASE_IN).with_easing(ease_out_quint()),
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
                            Animation::new(EASE_IN).with_easing(ease_out_quint()),
                            gpui::Styled::opacity,
                        )
                        .into_any_element(),
                    confirm_card(title, note, &menu.items, &t, cx)
                        .with_animation(
                            ("overlay.confirm.in", opened),
                            Animation::new(EASE_IN).with_easing(ease_out_quint()),
                            |card, delta| card.opacity(delta).pt(px(RISE * 2. * (1. - delta))),
                        )
                        .into_any_element(),
                ),
            };
            Some(
                Sheet::new(cx)
                    .focus_handle(self.focus.clone())
                    .overlay(scrim)
                    .surface(surface)
                    .on_close(shut),
            )
        } else if let Some(preview) = &self.image {
            let scrim = div()
                .absolute()
                .inset_0()
                .bg(gpui::black().opacity(0.85))
                .with_animation(
                    ("overlay.image.scrim.in", opened),
                    Animation::new(EASE_IN).with_easing(ease_out_quint()),
                    gpui::Styled::opacity,
                )
                .into_any_element();
            let surface = image_card(preview, f32::from(safe.top), f32::from(safe.bottom), &t, cx)
                .with_animation(
                    ("overlay.image.in", opened),
                    Animation::new(EASE_IN).with_easing(ease_out_quint()),
                    |card, delta| card.opacity(delta).pt(px(RISE * 2. * (1. - delta))),
                )
                .into_any_element();
            Some(
                Sheet::new(cx)
                    .focus_handle(self.focus.clone())
                    .overlay(scrim)
                    .surface(surface)
                    .on_close(shut),
            )
        } else if self.usage {
            let store = Session::get(cx).usage.clone();
            let now = crate::usage::now_ms();
            if crate::usage::has_rate_limit(&store, now) {
                self.ensure_usage_tick(cx);
            }
            let scrim = scrim
                .with_animation(
                    ("overlay.usage.scrim.in", opened),
                    Animation::new(EASE_IN).with_easing(ease_out_quint()),
                    gpui::Styled::opacity,
                )
                .into_any_element();
            let surface = crate::usage::card(
                &store,
                now,
                f32::from(safe.top),
                f32::from(safe.bottom),
                window,
                &t,
                cx,
            )
            .with_animation(
                ("overlay.usage.in", opened),
                Animation::new(EASE_IN).with_easing(ease_out_quint()),
                |card, delta| card.opacity(delta).mt(px(RISE * 2. * (1. - delta))),
            )
            .into_any_element();
            Some(
                Sheet::new(cx)
                    .focus_handle(self.focus.clone())
                    .overlay(scrim)
                    .surface(surface)
                    .on_close(shut),
            )
        } else {
            self.rename.as_ref().map(|rename| {
                Sheet::new(cx)
                    .focus_handle(rename.field.focus_handle(cx))
                    .overlay(scrim)
                    .surface(rename_card(rename, f32::from(safe.top), window, &t, cx))
                    .on_close(shut)
            })
        };
        let toast = self
            .toast
            .as_ref()
            .map(|toast| toast_bar(toast, f32::from(safe.bottom), &t, cx));
        div().absolute().inset_0().children(toast).children(sheet)
    }
}

/// The screen the menu beside a held row fits in: its size, and the bars at its top and
/// bottom that the menu keeps clear of.
#[derive(Debug, Clone, Copy)]
struct Room {
    screen: Size<Pixels>,
    top: f32,
    bottom: f32,
}

/// Where the top left corner of a menu of `items` choices goes beside the row at `anchor`: just
/// under the row, or above it when there is no room below, and always on the screen.
fn place(anchor: Bounds<Pixels>, items: usize, room: Room) -> (f32, f32) {
    #[expect(
        clippy::cast_precision_loss,
        reason = "a menu holds a handful of choices"
    )]
    let height = POPOVER_ROW * items as f32 + POPOVER_PAD * 2.;
    let (width, tall) = (f32::from(room.screen.width), f32::from(room.screen.height));
    let left = (f32::from(anchor.left()) + 16.)
        .min(width - POPOVER_WIDTH - EDGE)
        .max(EDGE);
    let below = f32::from(anchor.bottom()) + 4.;
    let floor = tall - room.bottom - EDGE;
    let top = if below + height <= floor {
        below
    } else {
        f32::from(anchor.top()) - height - 4.
    };
    (left, top.min(floor - height).max(room.top + EDGE))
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
    v_flex()
        .id("overlay.menu")
        .absolute()
        .left(px(at.0))
        .top(px(at.1))
        .w(px(POPOVER_WIDTH))
        .occlude()
        .p(px(POPOVER_PAD))
        .rounded(px(CONTROL_RADIUS + 6.))
        .bg(t.bg_elevated)
        .border_1()
        .border_color(t.border)
        .shadow_lg()
        .children(rows)
}

/// The card that asks before something is lost: `title`, `note` under it, then Cancel and the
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
                .child(
                    div()
                        .text_size(px(fs_sm()))
                        .text_color(t.text_muted)
                        .child(note.clone()),
                )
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
    use gpui::{Bounds, TestAppContext, point, px, size};
    use patchwork_design_theme::Theme;

    use super::{Menu, Overlay, menu};

    use super::{EDGE, POPOVER_PAD, POPOVER_ROW, POPOVER_WIDTH, Room, place};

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

    fn room() -> Room {
        Room {
            screen: size(px(400.), px(800.)),
            top: 24.,
            bottom: 16.,
        }
    }

    fn row(top: f32) -> Bounds<gpui::Pixels> {
        Bounds::new(point(px(0.), px(top)), size(px(400.), px(56.)))
    }

    #[test]
    fn the_menu_opens_under_the_held_row_when_it_fits() {
        assert_eq!(place(row(100.), 4, room()), (16., 160.));
    }

    #[test]
    fn the_menu_opens_above_a_row_near_the_bottom() {
        let height = POPOVER_ROW * 4. + POPOVER_PAD * 2.;
        assert_eq!(place(row(700.), 4, room()), (16., 700. - height - 4.));
    }

    #[test]
    fn the_menu_stays_on_a_narrow_screen() {
        let narrow = Room {
            screen: size(px(200.), px(800.)),
            ..room()
        };
        let (left, _) = place(row(100.), 2, narrow);
        assert_eq!(left, EDGE);
        assert!(
            left + POPOVER_WIDTH > 200. - EDGE,
            "too narrow to fit, so it keeps the left edge"
        );
    }
}
