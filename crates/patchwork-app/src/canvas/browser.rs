//! The canvas's Browser tab: the chat's own browser, the one its agent drives, shown live.
//!
//! The browser draws the page itself, in a part of the window that Patchwork only places. The page moves at the display's pace and the window is not drawn again for it.
//! The mouse and keys over the page go to it, so the user can watch a demo and take over from
//! the agent.

// Rust guideline compliant 2026-10-09

#[cfg_attr(target_os = "macos", path = "browser/view.rs")]
#[cfg_attr(target_os = "windows", path = "browser/pane.rs")]
#[cfg_attr(
    not(any(target_os = "macos", target_os = "windows")),
    path = "browser/surface.rs"
)]
mod shown;
#[cfg(not(target_os = "macos"))]
#[path = "browser/input.rs"]
mod input;

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use futures::StreamExt as _;
use futures::channel::mpsc::{UnboundedSender, unbounded};
use gpui::Focusable as _;
use gpui::component::button::ButtonVariants as _;
use gpui::component::input::{Input, InputEvent, InputState};
use gpui::component::{Disableable as _, Sizable as _};
use gpui::{
    Bounds, Entity, FocusHandle, Pixels, Role, Subscription, Task, Window, canvas, div, prelude::*,
    px,
};
use patchwork_client::AppState;
use patchwork_services::core::agent_tools::live::{self, LivePage, LiveView};
use patchwork_ui::icons::{IconName, Spinner};
use patchwork_ui::{fs_sm, theme};
use patchwork_webview::View;

use self::shown::Shown;

/// The most logical pixels left out at each side of the page to put it on whole device pixels.
const SNAP_LIMIT: u8 = 5;

/// What reaches the pane from the browser and from where the page is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Heard {
    /// The page, its pointer or something it copied changed.
    Changed,
    /// The mouse went down on the page.
    #[cfg(not(target_os = "macos"))]
    Pressed,
}

/// The chat's browser, as the canvas shows it.
pub struct BrowserPane {
    /// The chat whose browser this is.
    pub(super) chat_id: String,
    live: Option<Arc<LiveView>>,
    error: Option<String>,
    shown: Option<Shown>,
    page: LivePage,
    /// The address the field last showed, so it is only set when the page moves.
    shown_url: String,
    /// An address asked for before the browser was reached.
    pending: Option<String>,
    address: Entity<InputState>,
    focus: FocusHandle,
    /// The room the page was last given.
    sized: Rc<Cell<Option<View>>>,
    _address_events: Subscription,
    /// Takes the page off the window before the pane goes.
    _release: Subscription,
    /// Follows the browser; dropped with the pane, which stops it.
    pump: Option<Task<()>>,
}

impl std::fmt::Debug for BrowserPane {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BrowserPane")
            .field("chat_id", &self.chat_id)
            .field("page", &self.page)
            .finish_non_exhaustive()
    }
}

impl BrowserPane {
    /// Opens chat `chat_id`'s browser and, given `url`, goes there unless it is already shown.
    pub fn new(
        chat_id: String,
        url: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let address =
            cx.new(|cx| InputState::new(window, cx).placeholder("Search or enter an address"));
        let address_events = cx.subscribe_in(
            &address,
            window,
            |this: &mut Self, state, event: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { .. } = event {
                    let typed = state.read(cx).value().trim().to_string();
                    if !typed.is_empty() {
                        this.navigate(typed, window, cx);
                        this.focus_page(window, cx);
                    }
                }
            },
        );
        let mut this = Self {
            chat_id,
            live: None,
            error: None,
            shown: None,
            page: LivePage::default(),
            shown_url: String::new(),
            pending: url,
            address,
            focus: cx.focus_handle(),
            sized: Rc::default(),
            _address_events: address_events,
            _release: cx.on_release_in(window, |this, window, _| this.hide(window)),
            pump: None,
        };
        this.connect(window, cx);
        this
    }

    /// The page shown: its title, address and whether it is loading.
    pub fn page(&self) -> &LivePage {
        &self.page
    }

    /// Shows `url`, unless the browser is already there.
    pub fn show(&mut self, url: String) {
        match &self.live {
            Some(view) => view.send(live::Input::Show(url)),
            None => self.pending = Some(url),
        }
    }

    /// Goes to the address or search the user `typed`.
    fn navigate(&mut self, typed: String, window: &mut Window, cx: &mut Context<Self>) {
        match &self.live {
            Some(view) => view.send(live::Input::Navigate(typed)),
            None => self.start_at(typed, window, cx),
        }
    }

    /// Goes to `url` once the browser is reached, starting again one that ended.
    fn start_at(&mut self, url: String, window: &mut Window, cx: &mut Context<Self>) {
        self.pending = Some(url);
        if self.error.is_some() {
            self.connect(window, cx);
            cx.notify();
        }
    }

    /// Loads the page again, in a new browser when the last one ended.
    fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match &self.live {
            Some(view) => view.send(live::Input::Reload),
            None => self.start_at(self.page.url.clone(), window, cx),
        }
    }

    fn send(&self, input: live::Input) {
        if let Some(view) = &self.live {
            view.send(input);
        }
    }

    /// Reaches the browser off the main thread, shows its page and follows it.
    fn connect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.hide(window);
        self.error = None;
        self.live = None;
        let chat_id = self.chat_id.clone();
        let url = self.pending.take();
        let (tell, mut told) = unbounded();
        let changed = tell.clone();
        let opened = cx.background_spawn(async move {
            LiveView::open(&chat_id, url.as_deref(), move || {
                let _ = changed.unbounded_send(Heard::Changed);
            })
        });
        self.pump = Some(cx.spawn_in(window, async move |this, cx| {
            let opened = opened.await;
            let ready = this.update_in(cx, |this, window, cx| {
                match opened.map_err(|error| error.to_string()).and_then(|view| {
                    this.put_up(&view, &tell, window, cx)?;
                    Ok(view)
                }) {
                    Ok(view) => {
                        if let Some(url) = this.pending.take() {
                            view.send(live::Input::Show(url));
                        }
                        this.live = Some(Arc::new(view));
                    }
                    Err(error) => this.error = Some(error),
                }
                cx.notify();
            });
            // The senders left are the view's and the surface's, which end with them.
            drop(tell);
            if ready.is_err() {
                return;
            }
            while let Some(heard) = told.next().await {
                if this
                    .update_in(cx, |this, window, cx| this.hear(heard, window, cx))
                    .is_err()
                {
                    return;
                }
            }
        }));
    }

    /// Puts `view`'s page in `window`.
    fn put_up(
        &mut self,
        view: &LiveView,
        tell: &UnboundedSender<Heard>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let display = view
            .display()
            .ok_or("This window cannot show web pages on this system.")?;
        let shown = Shown::new(display, tell, window, cx).map_err(|error| {
            log::error!("Could not show the browser in the window: {error:#}");
            format!("The browser could not be shown: {error}")
        })?;
        self.shown = Some(shown);
        Ok(())
    }

    /// Takes the page off `window`.
    fn hide(&mut self, window: &Window) {
        if let Some(shown) = self.shown.take() {
            shown.remove(window);
        }
        self.sized.set(None);
    }

    fn hear(&mut self, heard: Heard, window: &mut Window, cx: &mut Context<Self>) {
        match heard {
            Heard::Changed => self.pull(window, cx),
            #[cfg(not(target_os = "macos"))]
            Heard::Pressed => {
                self.focus_page(window, cx);
                // As a press anywhere else in the window does, so a copy is the page's.
                patchwork_ui::text::selection::clear(window, cx);
                #[cfg(target_os = "linux")]
                if let Some(shown) = &self.shown {
                    shown.offer_copied(cx);
                }
            }
        }
    }

    /// Takes what the browser has to say: the page and anything that was copied from it.
    fn pull(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.live.clone() else {
            return;
        };
        let copied = view.take_copied();
        #[cfg(target_os = "linux")]
        let copied = copied.or_else(|| view.display()?.take_copied());
        if let Some(text) = copied {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
        }
        #[cfg(not(target_os = "linux"))]
        if let Some(shown) = &mut self.shown
            && let Err(error) = shown.renew(window, cx)
        {
            log::error!("Could not show the page in front: {error:#}");
        }
        let page = view.page();
        if page != self.page {
            self.page = page;
            cx.emit(PageChanged);
        }
        self.error = view.error();
        if self.error.is_some() {
            self.hide(window);
            self.live = None;
            self.page.loading = false;
        }
        cx.notify();
    }

    /// Adds the page to the user's message: a link to it, and a picture of it as shown.
    fn add_to_chat(&mut self, cx: &mut Context<Self>) {
        let Some(view) = self.live.clone() else {
            return;
        };
        let text = mention(&self.page);
        let dir = AppState::get(cx)
            .core()
            .chat_dir(&self.chat_id)
            .join("browser");
        cx.spawn(async move |this, cx| {
            let picture = cx
                .background_spawn(async move { save_picture(&view.picture()?, &dir) })
                .await;
            let _ = this.update(cx, |_, cx| cx.emit(AddToChat { text, picture }));
        })
        .detach();
    }

    fn toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let page = &self.page;
        let ready = self.live.is_some();
        let url = page.url.clone();
        let shown = self.shown.is_some() && !page.url.is_empty();
        let nav = |id: &'static str, icon: IconName, label: &'static str, enabled: bool| {
            patchwork_ui::button(id)
                .ghost()
                .small()
                .icon(icon)
                .accessibility_label(label)
                .tooltip(label)
                .disabled(!ready || !enabled)
        };
        div()
            .flex()
            .items_center()
            .gap_1()
            .flex_none()
            .px_3()
            .py_1p5()
            .child(
                nav("browser-back", IconName::ArrowLeft, "Back", page.can_back)
                    .on_click(cx.listener(|this, _, _, _| this.send(live::Input::Back))),
            )
            .child(
                nav(
                    "browser-forward",
                    IconName::ArrowRight,
                    "Forward",
                    page.can_forward,
                )
                .on_click(cx.listener(|this, _, _, _| this.send(live::Input::Forward))),
            )
            .child(if page.loading {
                nav("browser-stop", IconName::X, "Stop", true)
                    .on_click(cx.listener(|this, _, _, _| this.send(live::Input::Stop)))
            } else {
                nav("browser-reload", IconName::ArrowClockwise, "Reload", true)
                    .disabled(!ready && self.error.is_none())
                    .on_click(cx.listener(|this, _, window, cx| this.reload(window, cx)))
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(Input::new(&self.address).small()),
            )
            .child(
                nav(
                    "browser-add",
                    IconName::Paperclip,
                    "Add page to chat",
                    shown,
                )
                .on_click(cx.listener(|this, _, _, cx| this.add_to_chat(cx))),
            )
            .child(
                nav(
                    "browser-external",
                    IconName::ArrowSquareOut,
                    "Open in your browser",
                    url.starts_with("http"),
                )
                .on_click(move |_, _, cx| cx.open_url(&url)),
            )
    }

    fn page_view(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = *theme(cx);
        if let Some(error) = self.error.clone() {
            return div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_3()
                .child(
                    div()
                        .id("browser-error")
                        .role(Role::Alert)
                        .max_w(px(420.))
                        .text_center()
                        .text_size(px(fs_sm()))
                        .text_color(t.text_muted)
                        .child(error),
                )
                .child(
                    patchwork_ui::button("browser-retry")
                        .small()
                        .label("Try again")
                        .on_click(cx.listener(|this, _, window, cx| this.reload(window, cx))),
                )
                .into_any_element();
        }
        let sized = Rc::clone(&self.sized);
        let live = self.live.clone();
        let frame = self.shown.as_ref().map(Shown::frame);
        // Puts the page on whole device pixels inside its area and gives it that room, so the
        // page's own pixels are the screen's.
        let page = canvas(
            move |area, window, cx| {
                let (page, view) = page_area(area, window.scale_factor());
                let (Some(frame), Some(live)) = (frame, live) else {
                    return None;
                };
                if sized.replace(Some(view)) != Some(view) {
                    live.resize(view);
                }
                Some(frame.place(page, window, cx))
            },
            |_, placed, window, cx| {
                if let Some(placed) = placed {
                    placed.paint(window, cx);
                }
            },
        )
        .absolute()
        .inset_0()
        .size_full();
        div()
            .id("browser-page")
            .role(Role::Document)
            .aria_label(if self.page.title.is_empty() {
                "Web page".to_string()
            } else {
                self.page.title.clone()
            })
            .track_focus(&self.focus)
            // Keys with a use in web pages go to the page; see the app's key bindings.
            .key_context("WebPage")
            .relative()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .bg(t.bg_app)
            .child(page)
            .map(|d| match self.shown {
                Some(_) => d,
                None => d.child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(Spinner::new().with_size(px(18.)).color(t.text_muted)),
                ),
            })
            .on_key_down(cx.listener(Self::key_down))
            .into_any_element()
    }
}

/// The page the Browser tab shows changed: its title, address or loading state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PageChanged;

impl gpui::EventEmitter<PageChanged> for BrowserPane {}

/// The user asked to add the page the Browser tab shows to their message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddToChat {
    /// A link to the page, or its title when its address is the whole page.
    pub text: String,
    /// A picture of the page as it was shown, when one could be saved.
    pub picture: Option<PathBuf>,
}

impl gpui::EventEmitter<AddToChat> for BrowserPane {}

/// What the message says about `page`: a Markdown link to it, or its title alone when the
/// address holds the page itself, as a `data:` address the agent wrote does.
fn mention(page: &LivePage) -> String {
    let title = page.title.trim().replace(['[', ']'], "");
    let title = if title.is_empty() {
        page.url.clone()
    } else {
        title
    };
    if page.url.is_empty() || page.url.starts_with("data:") {
        format!("Page: {title}")
    } else {
        format!("[{title}]({})", page.url)
    }
}

/// The page's place inside `area` on a display of `scale` device pixels to each logical one,
/// and the room that is.
///
/// The page covers whole logical pixels that are also whole device pixels, where the window
/// system puts a surface without stretching it. A few pixels at the sides may be left out for it.
fn page_area(area: Bounds<Pixels>, scale: f32) -> (Bounds<Pixels>, View) {
    // The fewest logical pixels that are whole device pixels: 4 of them at a scale of 1.25.
    let step = (1..=SNAP_LIMIT)
        .map(f32::from)
        .find(|step| (step * scale - (step * scale).round()).abs() < 1e-3)
        .unwrap_or(1.);
    let within = |from: Pixels, to: Pixels| {
        let from = (f32::from(from) / step).ceil() * step;
        let to = (f32::from(to) / step).floor() * step;
        (from, (to - from).max(step))
    };
    let (left, width) = within(area.left(), area.right());
    let (top, height) = within(area.top(), area.bottom());
    let page = Bounds {
        origin: gpui::point(px(left), px(top)),
        size: gpui::size(px(width), px(height)),
    };
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "whole, positive and window sized"
    )]
    let view = View {
        width: width as u32,
        height: height as u32,
        scale: f64::from(scale),
    };
    (page, view)
}

/// Saves the PNG `picture` in `dir`, giving its path, or `None` when it cannot.
fn save_picture(picture: &[u8], dir: &Path) -> Option<PathBuf> {
    std::fs::create_dir_all(dir).ok()?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    let path = dir.join(format!("page-{stamp}.png"));
    std::fs::write(&path, picture).ok()?;
    Some(path)
}

impl Render for BrowserPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The field follows the page while the user is not typing in it.
        if self.page.url != self.shown_url && !self.address.focus_handle(cx).is_focused(window) {
            self.shown_url.clone_from(&self.page.url);
            let url = self.shown_url.clone();
            self.address
                .update(cx, |state, cx| state.set_value(url, window, cx));
        }
        div()
            .id("browser")
            .size_full()
            .flex()
            .flex_col()
            .child(self.toolbar(cx))
            .child(self.page_view(cx))
    }
}

impl super::open_file::Canvas {
    /// Shows the Browser tab, at `url` when one is given.
    pub fn show_browser(&mut self, url: Option<String>, cx: &mut Context<Self>) {
        self.tab = super::open_file::CanvasTab::Browser;
        if let Some(url) = url {
            if let Some(pane) = &self.browser
                && pane.read(cx).error.is_none()
                && self.host.chat_id(cx).as_ref() == Some(&pane.read(cx).chat_id)
            {
                pane.update(cx, |pane, _| pane.show(url));
            } else {
                // A closed tab has no worker to receive Show. Reopen it for this chat.
                self.browser = None;
                self.browser_events.clear();
                self.browser_url = Some(url);
            }
        }
        cx.notify();
    }

    /// The Browser tab's body: the open chat's browser.
    pub(super) fn browser_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = *theme(cx);
        let Some(chat_id) = self.host.chat_id(cx) else {
            return div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(fs_sm()))
                .text_color(t.text_muted)
                .child("Open a chat to use its browser")
                .into_any_element();
        };
        // Another chat's browser is not this one's.
        if self
            .browser
            .as_ref()
            .is_some_and(|pane| pane.read(cx).chat_id != chat_id)
        {
            self.browser = None;
            self.browser_events.clear();
        }
        if let Some(pane) = &self.browser {
            return pane.clone().into_any_element();
        }
        let url = self.browser_url.take();
        let pane = cx.new(|cx| BrowserPane::new(chat_id, url, window, cx));
        self.browser_events = vec![
            cx.subscribe(&pane, |_, _, _: &PageChanged, cx| cx.notify()),
            cx.subscribe(&pane, |_, _, added: &AddToChat, cx| {
                cx.emit(super::CanvasEvent::AddPage {
                    text: added.text.clone(),
                    picture: added.picture.clone(),
                });
            }),
        ];
        self.browser = Some(pane.clone());
        pane.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use patchwork_services::core::agent_tools::live::LivePage;

    use gpui::{Bounds, point, px, size};

    use super::{mention, page_area};

    /// The page covers whole logical and whole device pixels inside its area, at whole and
    /// fractional scales, and leaves out only a few at the sides.
    #[test]
    fn pages_lie_on_whole_device_pixels() {
        let area = Bounds {
            origin: point(px(300.5), px(81.3)),
            size: size(px(901.7), px(610.2)),
        };
        for scale in [1., 1.2, 1.25, 1.5, 1.75, 2.] {
            let (page, view) = page_area(area, scale);
            for side in [page.left(), page.top(), page.right(), page.bottom()] {
                let side = f32::from(side);
                assert!((side - side.round()).abs() < 1e-3, "scale {scale}");
                let device = side * scale;
                assert!((device - device.round()).abs() < 1e-2, "scale {scale}");
            }
            assert!(page.left() >= area.left() && page.top() >= area.top());
            assert!(page.right() <= area.right() && page.bottom() <= area.bottom());
            assert!(page.size.width > area.size.width - px(10.), "scale {scale}");
            #[expect(clippy::cast_precision_loss, reason = "small test sizes")]
            let room = size(px(view.width as f32), px(view.height as f32));
            assert_eq!(room, page.size);
        }
        let (page, view) = page_area(area, 2.);
        assert_eq!((view.width, view.height), (901, 609));
        assert_eq!(page.size, size(px(901.), px(609.)));
    }

    #[test]
    fn pages_become_links() {
        let page = |title: &str, url: &str| LivePage {
            title: title.into(),
            url: url.into(),
            ..LivePage::default()
        };
        assert_eq!(
            mention(&page("Sign [up]", "https://example.com/")),
            "[Sign up](https://example.com/)"
        );
        assert_eq!(
            mention(&page("", "file:///tmp/a.html")),
            "[file:///tmp/a.html](file:///tmp/a.html)"
        );
        assert_eq!(
            mention(&page("Live check", "data:text/html,<p>hi</p>")),
            "Page: Live check"
        );
    }
}
