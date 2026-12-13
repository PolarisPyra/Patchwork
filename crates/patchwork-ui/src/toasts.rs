use std::any::TypeId;
use std::fmt;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use gpui::base::{
    Root, RootPlugin, Toast as BaseToast, ToastManager, ToastMotion, ToastOptions, ToastStack,
    ToastStackState, ToastTransitionStatus,
};
use gpui::component::button::{Button, ButtonVariants as _};
use gpui::component::{Icon, IconName as KitIconName, IconNamed, Sizable as _};
use gpui::{
    Anchor, Animation, AnimationExt as _, App, ClickEvent, ElementId, Entity, EventEmitter,
    FocusHandle, SharedString, Subscription, Task, Window, div, ease_out_quint, prelude::*, px,
    relative,
};

use crate::{STATUSBAR_H, fs, fs_sm, radius, theme};

const AUTO_HIDE: Duration = Duration::from_secs(5);
const ADVANCE_STEP: Duration = Duration::from_millis(50);
const ENTER_DURATION: Duration = Duration::from_millis(260);
const EXIT_DURATION: Duration = Duration::from_millis(160);
const SLIDE_OFFSET: f32 = 36.;
const MAX_VISIBLE: usize = 6;
const TOAST_WIDTH: f32 = 300.;

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum ToastKey {
    Type(TypeId),
    Unique(u64),
}

enum ActionLayout {
    Inline,
    Below,
}

type ActionBuilder = Rc<dyn Fn(&ToastDismiss, &mut Window, &mut App) -> Button>;
type CloseCallback = Rc<dyn Fn(&mut Window, &mut App)>;

type DismissCallback = Rc<dyn Fn(&mut Window, &mut App)>;

#[derive(Clone)]
pub struct ToastDismiss(DismissCallback);

impl fmt::Debug for ToastDismiss {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("ToastDismiss").finish_non_exhaustive()
    }
}

impl ToastDismiss {
    pub fn dismiss(&self, window: &mut Window, cx: &mut App) {
        (self.0)(window, cx);
    }
}

pub struct Toast {
    key: ToastKey,
    icon: Option<(Icon, bool)>,
    message: SharedString,
    autohide: bool,
    action: Option<(ActionLayout, ActionBuilder)>,
    on_close: Option<CloseCallback>,
}

impl fmt::Debug for Toast {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Toast")
            .field("key", &self.key)
            .field("message", &self.message)
            .field("autohide", &self.autohide)
            .finish_non_exhaustive()
    }
}

impl Toast {
    #[must_use]
    pub fn new(message: impl Into<SharedString>) -> Self {
        Self {
            key: ToastKey::Unique(NEXT_ID.fetch_add(1, Ordering::Relaxed)),
            icon: None,
            message: message.into(),
            autohide: true,
            action: None,
            on_close: None,
        }
    }

    #[must_use]
    pub fn error(message: impl Into<SharedString>) -> Self {
        Self::new(message).with_error_icon()
    }

    #[must_use]
    pub fn id<K: 'static>(mut self) -> Self {
        self.key = ToastKey::Type(TypeId::of::<K>());
        self
    }

    #[must_use]
    pub fn icon(mut self, icon: impl IconNamed) -> Self {
        self.icon = Some((Icon::new(icon).small(), false));
        self
    }

    #[must_use]
    fn with_error_icon(mut self) -> Self {
        self.icon = Some((Icon::new(KitIconName::CircleX).small(), true));
        self
    }

    #[must_use]
    pub fn autohide(mut self, autohide: bool) -> Self {
        self.autohide = autohide;
        self
    }

    #[must_use]
    pub fn action(
        mut self,
        builder: impl Fn(&ToastDismiss, &mut Window, &mut App) -> Button + 'static,
    ) -> Self {
        self.action = Some((ActionLayout::Inline, Rc::new(builder)));
        self.autohide = false;
        self
    }

    #[must_use]
    pub fn action_below(
        mut self,
        builder: impl Fn(&ToastDismiss, &mut Window, &mut App) -> Button + 'static,
    ) -> Self {
        self.action = Some((ActionLayout::Below, Rc::new(builder)));
        self.autohide = false;
        self
    }

    #[must_use]
    pub fn on_close(mut self, on_close: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_close = Some(Rc::new(on_close));
        self
    }
}

struct DismissRequest;

struct ToastView {
    toast: Toast,
    status: ToastTransitionStatus,
}

impl EventEmitter<DismissRequest> for ToastView {}

impl ToastView {
    fn new(toast: Toast) -> Self {
        Self {
            toast,
            status: ToastTransitionStatus::Starting,
        }
    }

    fn complete_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(on_close) = self.toast.on_close.take() {
            on_close(window, cx);
        }
    }
}

impl Render for ToastView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *theme(cx);
        let closing = self.status == ToastTransitionStatus::Ending;
        let weak = cx.entity().downgrade();
        let dismiss = ToastDismiss(Rc::new(move |_, cx| {
            let _ = weak.update(cx, |_, cx| cx.emit(DismissRequest));
        }));
        let inline_action = match &self.toast.action {
            Some((ActionLayout::Inline, build)) => Some(build(&dismiss, window, cx)),
            _ => None,
        };
        let below_action = match &self.toast.action {
            Some((ActionLayout::Below, build)) => Some(build(&dismiss, window, cx)),
            _ => None,
        };
        let icon = self.toast.icon.as_ref().map(|(icon, danger)| {
            let color = if *danger { t.danger } else { t.text_muted };
            div()
                .flex_none()
                .pt(px(2.))
                .child(icon.clone().text_color(color))
        });

        let body = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .text_size(px(fs_sm()))
                    .line_height(relative(1.35))
                    .text_color(t.text)
                    .child(self.toast.message.clone()),
            )
            .when_some(below_action, |col, btn| col.child(div().flex().child(btn)));

        let row = div()
            .w_full()
            .min_w_0()
            .flex()
            .items_start()
            .gap_2()
            .pr_5()
            .children(icon)
            .child(body)
            .when_some(inline_action, |row, btn| {
                row.items_center().child(div().flex_none().child(btn))
            });

        BaseToast::new("patchwork-toast")
            .transition_status(self.status)
            .group("")
            .occlude()
            .relative()
            .w_full()
            .border_1()
            .border_color(t.border)
            .bg(t.bg_elevated)
            .rounded(px(radius()))
            .shadow_md()
            .py_2()
            .px_3()
            .child(row)
            .child(
                div()
                    .absolute()
                    .top_1()
                    .right_1()
                    .invisible()
                    .group_hover("", gpui::Styled::visible)
                    .child(
                        crate::button("toast-close")
                            .icon(crate::icons::IconName::X)
                            .accessibility_label("Close")
                            .ghost()
                            .xsmall()
                            .on_click(cx.listener(|_, _, _, cx| {
                                cx.stop_propagation();
                                cx.emit(DismissRequest);
                            })),
                    ),
            )
            .on_aux_click(cx.listener(|_, event: &ClickEvent, _, cx| {
                if event.is_middle_click() {
                    cx.emit(DismissRequest);
                }
            }))
            .with_animation(
                ElementId::NamedInteger("patchwork-toast-motion".into(), u64::from(closing)),
                Animation::new(if closing {
                    EXIT_DURATION
                } else {
                    ENTER_DURATION
                })
                .with_easing(ease_out_quint()),
                move |el, delta| {
                    if closing {
                        el.opacity(1. - delta).top(px(delta * SLIDE_OFFSET))
                    } else {
                        el.opacity(delta).top(px((1. - delta) * SLIDE_OFFSET))
                    }
                },
            )
    }
}

struct ToastEntry {
    view: Entity<ToastView>,
    _sub: Subscription,
}

struct ToastOverlay {
    manager: ToastManager<ToastKey, ToastEntry>,
    stack: ToastStackState,
    focus_handle: FocusHandle,
    tick: Option<Task<()>>,
}

impl ToastOverlay {
    fn new(_window: &mut Window, cx: &mut Context<Self>) -> Self {
        let motion = ToastMotion {
            duration: ENTER_DURATION,
            exit_duration: EXIT_DURATION,
            ..ToastMotion::sonner()
        };
        Self {
            manager: ToastManager::new(motion),
            stack: ToastStackState::default(),
            focus_handle: cx.focus_handle().tab_stop(false),
            tick: None,
        }
    }

    fn push(&mut self, toast: Toast, window: &mut Window, cx: &mut Context<Self>) {
        let key = toast.key.clone();
        let timeout = toast.autohide.then_some(AUTO_HIDE);
        let view = cx.new(|_| ToastView::new(toast));
        let sub_key = key.clone();
        let sub = cx.subscribe_in(
            &view,
            window,
            move |this, _, _: &DismissRequest, window, cx| {
                this.dismiss(&sub_key, window, cx);
            },
        );
        let now = cx.background_executor().now();
        let replaced = self.manager.push(
            key,
            ToastEntry { view, _sub: sub },
            ToastOptions { timeout },
            now,
        );
        if let Some(old) = replaced {
            old.view.update(cx, |v, cx| v.complete_close(window, cx));
        }
        self.ensure_tick(window, cx);
        cx.notify();
    }

    fn dismiss(&mut self, key: &ToastKey, window: &mut Window, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        if self.manager.dismiss(key, now) {
            if let Some(entry) = self.manager.get(key) {
                entry.view.update(cx, |v, cx| {
                    v.status = ToastTransitionStatus::Ending;
                    cx.notify();
                });
            }
            self.ensure_tick(window, cx);
            cx.notify();
        }
    }

    fn ensure_tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tick.is_some() || self.manager.is_empty() {
            return;
        }
        self.tick = Some(cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(ADVANCE_STEP).await;
                let keep = this.update_in(cx, Self::advance).unwrap_or(false);
                if !keep {
                    break;
                }
            }
        }));
    }

    fn advance(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let now = cx.background_executor().now();
        let paused = self.stack.is_expanded();
        let step = self.manager.advance(now, paused);
        for key in step.presented {
            if let Some(entry) = self.manager.get(&key) {
                entry.view.update(cx, |v, cx| {
                    v.status = ToastTransitionStatus::Present;
                    cx.notify();
                });
            }
        }
        for key in step.ending {
            if let Some(entry) = self.manager.get(&key) {
                entry.view.update(cx, |v, cx| {
                    v.status = ToastTransitionStatus::Ending;
                    cx.notify();
                });
            }
        }
        for (_, entry) in step.removed {
            entry.view.update(cx, |v, cx| v.complete_close(window, cx));
        }
        if step.changed {
            cx.notify();
        }
        if self.manager.is_empty() {
            self.tick = None;
            return false;
        }
        true
    }
}

impl RootPlugin for ToastOverlay {}

impl Render for ToastOverlay {
    fn render(&mut self, window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        if self.manager.is_empty() {
            return div().into_any_element();
        }
        let max_h = window.fully_visible_bounds().size.height;
        let width = px(fs(TOAST_WIDTH));
        let stack = self
            .manager
            .visible(MAX_VISIBLE)
            .fold(
                ToastStack::new("patchwork-toasts", self.stack.clone()),
                |stack, (key, entry, _)| stack.item(format!("{key:?}"), entry.view.clone()),
            )
            .placement(Anchor::BottomRight)
            .focus_handle(self.focus_handle.clone())
            .flex()
            .flex_col()
            .w(width)
            .max_h(max_h)
            .absolute()
            .bottom(px(STATUSBAR_H + 12.))
            .right(px(16.));
        div()
            .id("patchwork-toast-layer")
            .absolute()
            .inset_0()
            .child(stack)
            .into_any_element()
    }
}

pub fn init_toasts(cx: &mut App) {
    Root::register_plugin::<ToastOverlay>(cx, ToastOverlay::new);
}

pub fn push_toast(toast: Toast, window: &mut Window, cx: &mut App) {
    let Some(overlay) = window
        .root::<Root>()
        .flatten()
        .and_then(|root| root.read(cx).plugin::<ToastOverlay>())
    else {
        return;
    };
    overlay.update(cx, |overlay, cx| overlay.push(toast, window, cx));
}

pub fn remove_toast<K: 'static>(window: &mut Window, cx: &mut App) {
    let Some(overlay) = window
        .root::<Root>()
        .flatten()
        .and_then(|root| root.read(cx).plugin::<ToastOverlay>())
    else {
        return;
    };
    let key = ToastKey::Type(TypeId::of::<K>());
    overlay.update(cx, |overlay, cx| overlay.dismiss(&key, window, cx));
}

pub fn undo_toast<K: 'static>(
    message: impl Into<SharedString>,
    id: impl Into<ElementId>,
    undo: impl Fn(&mut Window, &mut App) + 'static,
) -> Toast {
    let id = id.into();
    let undo = Rc::new(undo);
    Toast::new(message)
        .id::<K>()
        .action(move |dismiss, _, _| {
            let undo = Rc::clone(&undo);
            let dismiss = dismiss.clone();
            crate::button(id.clone())
                .small()
                .label("Undo")
                .on_click(move |_, window, cx| {
                    undo(window, cx);
                    dismiss.dismiss(window, cx);
                })
        })
        .autohide(true)
}
