#[cfg(not(target_os = "windows"))]
use quilt_base::{GlobalState, InteractiveElementExt as _};
use quilt::window::{TITLE_BAR_HEIGHT, window_corner_radii};
use quilt::{Icon, Sizable as _, StyledExt as _};
#[cfg(not(target_os = "windows"))]
use gpui::{MouseButton, MouseMoveEvent};
use gpui::{
    AnyElement, App, Decorations, IntoElement, Pixels, Role, StyleRefinement, Window, WindowButton,
    WindowButtonLayout, WindowControlArea, div, prelude::*, px, rems,
};

#[cfg(target_os = "macos")]
const LEFT_PADDING: Pixels = px(80.);
#[cfg(not(target_os = "macos"))]
const LEFT_PADDING: Pixels = px(0.);
const FRAME_BORDER: Pixels = px(1.);

#[derive(IntoElement)]
pub(crate) struct TitleBar {
    style: StyleRefinement,
    children: Vec<AnyElement>,
}

impl TitleBar {
    pub(crate) fn new() -> Self {
        Self {
            style: StyleRefinement::default(),
            children: Vec::new(),
        }
    }
}

impl Styled for TitleBar {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for TitleBar {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

#[cfg(not(target_os = "windows"))]
struct DragState {
    should_move: bool,
    #[cfg(target_os = "linux")]
    _layout: gpui::Subscription,
}

#[cfg(not(target_os = "windows"))]
impl DragState {
    #[cfg(target_os = "linux")]
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            should_move: false,
            _layout: cx.observe_button_layout_changed(window, |_, _, cx| cx.notify()),
        }
    }

    #[cfg(not(target_os = "linux"))]
    fn new(_: &mut Window, _: &mut Context<Self>) -> Self {
        Self { should_move: false }
    }
}

#[cfg(not(target_os = "windows"))]
impl Render for DragState {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

#[cfg(target_os = "linux")]
fn button_layout(cx: &App) -> WindowButtonLayout {
    cx.button_layout()
        .unwrap_or_else(WindowButtonLayout::linux_default)
}

#[cfg(not(target_os = "linux"))]
fn button_layout(_: &App) -> WindowButtonLayout {
    WindowButtonLayout {
        left: [None; gpui::MAX_BUTTONS_PER_SIDE],
        right: [
            Some(WindowButton::Minimize),
            Some(WindowButton::Maximize),
            Some(WindowButton::Close),
        ],
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    Left,
    Right,
}

fn window_controls(
    buttons: [Option<WindowButton>; gpui::MAX_BUTTONS_PER_SIDE],
    side: Side,
    window: &Window,
    cx: &App,
) -> Option<AnyElement> {
    if cfg!(target_os = "macos") || cfg!(target_family = "wasm") {
        return None;
    }
    if cfg!(target_os = "linux")
        && !matches!(window.window_decorations(), Decorations::Client { .. })
    {
        return None;
    }
    let supported = window.window_controls();
    let shown: Vec<WindowButton> = buttons
        .into_iter()
        .flatten()
        .filter(|button| match button {
            WindowButton::Minimize => supported.minimize,
            WindowButton::Maximize => supported.maximize,
            WindowButton::Close => true,
        })
        .collect();
    let radii = window_corner_radii(window);
    let corner = |radius: Pixels| (radius - FRAME_BORDER).max(px(0.));
    let outer = match side {
        Side::Left => 0,
        Side::Right => shown.len().saturating_sub(1),
    };
    #[cfg(target_os = "windows")]
    let win_visual = crate::win32_chrome::visual_state(window);
    #[cfg(target_os = "windows")]
    let maximized = win_visual.maximized;
    #[cfg(not(target_os = "windows"))]
    let maximized = window.is_maximized();
    let theme = patchwork_ui::theme(cx);
    let row = div()
        .id(match side {
            Side::Left => "window-controls-start",
            Side::Right => "window-controls",
        })
        .flex()
        .flex_row()
        .items_center()
        .flex_shrink_0()
        .h_full()
        .occlude()
        .children(shown.into_iter().enumerate().map(|(i, button)| {
            let close = button == WindowButton::Close;
            let (hover_fill, press_fill, hover_text) = if close {
                (
                    theme.danger,
                    theme.danger.opacity(0.85),
                    theme.text_on_accent,
                )
            } else {
                (theme.bg_hover, theme.bg_selected, theme.text)
            };
            let (id, label, icon, area) = match button {
                WindowButton::Minimize => (
                    "minimize",
                    "Minimize",
                    "icons/window-minimize.svg",
                    WindowControlArea::Min,
                ),
                WindowButton::Maximize if maximized => (
                    "restore",
                    "Restore",
                    "icons/window-restore.svg",
                    WindowControlArea::Max,
                ),
                WindowButton::Maximize => (
                    "maximize",
                    "Maximize",
                    "icons/window-maximize.svg",
                    WindowControlArea::Max,
                ),
                WindowButton::Close => (
                    "close",
                    "Close",
                    "icons/window-close.svg",
                    WindowControlArea::Close,
                ),
            };
            let control = div()
                .id(id)
                .role(Role::Button)
                .aria_label(label)
                .flex()
                .w(TITLE_BAR_HEIGHT)
                .h_full()
                .flex_shrink_0()
                .justify_center()
                .items_center()
                .when(i == outer && side == Side::Left, |b| {
                    b.rounded_tl(corner(radii.top_left))
                })
                .when(i == outer && side == Side::Right, |b| {
                    b.rounded_tr(corner(radii.top_right))
                });
            #[cfg(target_os = "windows")]
            {
                let caption_button = match button {
                    WindowButton::Minimize => crate::win32_chrome::CaptionButton::Minimize,
                    WindowButton::Maximize => crate::win32_chrome::CaptionButton::Maximize,
                    WindowButton::Close => crate::win32_chrome::CaptionButton::Close,
                };
                let is_pressed =
                    win_visual.pressed == Some(caption_button) && win_visual.pressed_inside;
                let is_hovered =
                    win_visual.pressed.is_none() && win_visual.hovered == Some(caption_button);
                let rest_text = if win_visual.active {
                    theme.text
                } else {
                    theme.text_muted
                };
                let control = control
                    .text_color(if is_pressed || is_hovered {
                        hover_text
                    } else {
                        rest_text
                    })
                    .when(is_pressed, |b| b.bg(press_fill))
                    .when(!is_pressed && is_hovered, |b| b.bg(hover_fill))
                    .window_control_area(area)
                    .child(Icon::new(icon, None).small());
                crate::win32_chrome::track_caption_button(caption_button, control)
            }
            #[cfg(not(target_os = "windows"))]
            {
                let _ = area;
                control
                    .cursor_pointer()
                    .text_color(theme.text)
                    .hover(|style| style.bg(hover_fill).text_color(hover_text))
                    .active(|style| style.bg(press_fill).text_color(hover_text))
                    .when(cfg!(target_os = "linux"), |b| {
                        b.on_mouse_down(MouseButton::Left, |_, window, cx| {
                            window.prevent_default();
                            cx.stop_propagation();
                        })
                        .on_click(move |_, window, cx| {
                            cx.stop_propagation();
                            match button {
                                WindowButton::Minimize => window.minimize_window(),
                                WindowButton::Maximize => window.zoom_window(),
                                WindowButton::Close => {
                                    if crate::is_resident(cx) {
                                        window.minimize_window();
                                    } else {
                                        window.remove_window();
                                    }
                                }
                            }
                        })
                    })
                    .child(Icon::new(icon, None).small())
                    .into_any_element()
            }
        }));
    Some(row.into_any_element())
}

impl RenderOnce for TitleBar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        #[cfg(not(target_os = "windows"))]
        let client = matches!(window.window_decorations(), Decorations::Client { .. });
        #[cfg(not(target_os = "windows"))]
        let linux = cfg!(target_os = "linux");
        #[cfg(not(target_os = "windows"))]
        let state = window.use_state(cx, DragState::new);
        let radii = window_corner_radii(window);
        let layout = button_layout(cx);
        let start = window_controls(layout.left, Side::Left, window, cx);
        let end = window_controls(layout.right, Side::Right, window, cx);
        let drag_bar = div()
            .id("bar")
            .flex()
            .flex_row()
            .items_center()
            .h_full()
            .justify_between()
            .min_w_0()
            .overflow_hidden()
            .flex_1()
            .when(!cfg!(target_family = "wasm"), |bar| {
                bar.window_control_area(WindowControlArea::Drag)
                    .when(window.is_fullscreen(), |bar| bar.pl(rems(0.75)))
            });
        #[cfg(not(target_os = "windows"))]
        let drag_bar = drag_bar.when(linux && client, |bar| {
            bar.child(div().absolute().top_0().left_0().size_full().on_mouse_down(
                MouseButton::Right,
                |event, window, _| {
                    window.show_window_menu(event.position);
                },
            ))
        });
        let drag_bar = drag_bar.children(self.children);
        #[cfg(target_os = "windows")]
        let drag_bar = crate::win32_chrome::track_drag_area(drag_bar);

        let bar = div()
            .id("title-bar")
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .h(TITLE_BAR_HEIGHT)
            .pl(LEFT_PADDING)
            .rounded_tl(radii.top_left)
            .rounded_tr(radii.top_right)
            .border_b_1()
            .border_color(patchwork_ui::theme(cx).border)
            .bg(patchwork_ui::theme(cx).bg_panel)
            .refine_style(&self.style);
        #[cfg(not(target_os = "windows"))]
        let bar = bar
            .when(linux, |bar| {
                bar.on_double_click(|_, window, _| window.zoom_window())
            })
            .when(cfg!(target_os = "macos"), |bar| {
                bar.on_double_click(|_, window, _| window.titlebar_double_click())
            })
            .on_mouse_down_out(window.listener_for(&state, |state, _, _, _| {
                state.should_move = false;
            }))
            .on_mouse_down(
                MouseButton::Left,
                window.listener_for(&state, |state, _, window, cx| {
                    state.should_move = !window.default_prevented();
                    GlobalState::suppress_text_selection(cx);
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                window.listener_for(&state, |state, _, _, _| {
                    state.should_move = false;
                }),
            )
            .on_mouse_move(window.listener_for(
                &state,
                |state, event: &MouseMoveEvent, window, cx| {
                    if event.pressed_button != Some(MouseButton::Left) {
                        state.should_move = false;
                        return;
                    }
                    if state.should_move {
                        state.should_move = false;
                        quilt_base::TextSelection::end(window, cx);
                        cx.stop_active_drag(window);
                        window.start_window_move();
                    }
                },
            ));
        let bar = bar.children(start).child(drag_bar).children(end);
        #[cfg(target_os = "windows")]
        {
            crate::win32_chrome::track_title_bar(bar)
        }
        #[cfg(not(target_os = "windows"))]
        {
            bar.into_any_element()
        }
    }
}
