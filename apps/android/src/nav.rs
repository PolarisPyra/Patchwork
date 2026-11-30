//! Which screen the phone shows, and the moves between them that the screens' events ask for.

// Rust guideline compliant 2026-10-09

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyView, App, AppContext as _, BackGestureEvent, BackGesturePhase, Context, DispatchPhase,
    Entity, IntoElement, ParentElement as _, Render, Styled as _, Window, canvas, div,
};
use patchwork_client::Session;
use patchwork_design_theme::{font_ui, fs_md, theme};
use crate::fps::FpsMeter;
use patchwork_mobile::{
    ApprovalsEvent, ApprovalsScreen, ChatEvent, ChatScreen, ChatsEvent, ChatsScreen, PairingEvent,
    PairingScreen, ProjectsEvent, ProjectsScreen, SettingsEvent, SettingsScreen,
};

/// A screen the phone can show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Screen {
    Pairing,
    Projects,
    Chats,
    Chat,
    Approvals,
    Settings,
}

/// The screens passed through to reach the shown one, oldest first: where back returns.
#[derive(Debug, Default)]
struct History(Vec<Screen>);

impl History {
    /// Notes leaving `from` for `to`, so back from `to` returns to `from`.
    fn open(&mut self, from: Screen, to: Screen) {
        if from != to {
            self.0.push(from);
        }
    }

    /// The screen back returns to, taken off the history.
    fn back(&mut self) -> Option<Screen> {
        self.0.pop()
    }

    /// Whether there is a screen to go back to.
    fn any(&self) -> bool {
        !self.0.is_empty()
    }

    /// Forgets every screen, as when pairing starts the app over.
    fn clear(&mut self) {
        self.0.clear();
    }
}

/// The app's root view: every screen, and the one shown.
#[derive(Debug)]
pub struct Nav {
    shown: Screen,
    /// Where back goes: the screens the shown one was opened from.
    history: History,
    /// Set when the screen changes, so the next frame puts the keyboard away: the field that
    /// asked for it is gone.
    hide_keyboard: bool,
    /// Whether the keyboard was up at the last frame, to see it put away.
    keyboard_up: bool,
    pairing: Entity<PairingScreen>,
    projects: Entity<ProjectsScreen>,
    chats: Entity<ChatsScreen>,
    chat: Entity<ChatScreen>,
    approvals: Entity<ApprovalsScreen>,
    settings: Entity<SettingsScreen>,
    /// The frame rate readout, in the screens' bottom left corner.
    fps: Entity<FpsMeter>,
}

impl Nav {
    /// Makes the screens and answers their events. Starts on pairing.
    #[must_use]
    pub fn new(window: &mut Window, cx: &mut Context<'_, Self>) -> Self {
        let pairing = cx.new(|cx| PairingScreen::new(window, cx));
        let projects = cx.new(|cx| ProjectsScreen::new(window, cx));
        let chats = cx.new(|cx| ChatsScreen::new(window, cx));
        let chat = cx.new(|cx| ChatScreen::new(window, cx));
        let approvals = cx.new(ApprovalsScreen::new);
        let settings = cx.new(SettingsScreen::new);
        let fps = cx.new(FpsMeter::new);
        cx.subscribe(&pairing, |nav, _, event, cx| match event {
            PairingEvent::Paired(_) => nav.restart(Screen::Projects, cx),
            PairingEvent::Lost => nav.restart(Screen::Pairing, cx),
        })
        .detach();
        cx.subscribe_in(&projects, window, |nav, _, event, window, cx| match event {
            ProjectsEvent::Open(project) => {
                nav.chats
                    .update(cx, |chats, cx| chats.show(project.clone(), window, cx));
                nav.open(Screen::Chats, cx);
            }
            ProjectsEvent::New => {
                Session::create_chat(None, cx);
                nav.open(Screen::Chat, cx);
            }
            ProjectsEvent::ShowApprovals => nav.open(Screen::Approvals, cx),
            ProjectsEvent::ShowSettings => {
                nav.settings.update(cx, SettingsScreen::show);
                nav.open(Screen::Settings, cx);
            }
        })
        .detach();
        cx.subscribe(&chats, |nav, _, event, cx| match event {
            ChatsEvent::Open(chat_id) => {
                Session::open(chat_id.clone(), cx);
                nav.open(Screen::Chat, cx);
            }
            ChatsEvent::New(project) => {
                Session::create_chat(project.clone(), cx);
                nav.open(Screen::Chat, cx);
            }
            ChatsEvent::Back => nav.back(cx),
        })
        .detach();
        cx.subscribe(&chat, |nav, _, event, cx| match event {
            ChatEvent::Back => nav.back(cx),
        })
        .detach();
        cx.subscribe(&approvals, |nav, _, event, cx| match event {
            ApprovalsEvent::Back => nav.back(cx),
        })
        .detach();
        cx.subscribe(&settings, |nav, _, event, cx| match event {
            SettingsEvent::Back => nav.back(cx),
        })
        .detach();
        Self {
            shown: Screen::Pairing,
            history: History::default(),
            hide_keyboard: false,
            keyboard_up: false,
            pairing,
            projects,
            chats,
            chat,
            approvals,
            settings,
            fps,
        }
    }

    /// Whether the system back button has a step to go back. With no page behind the shown one,
    /// and on pairing with no camera open, it has none, so it leaves the app as Android's back
    /// does.
    fn can_go_back(&self, cx: &App) -> bool {
        match self.shown {
            Screen::Pairing => self.pairing.read(cx).scanning(),
            _ => self.history.any(),
        }
    }

    /// Goes back one step for the system back button: closes the camera on pairing, else returns
    /// to the page the shown one was opened from.
    fn go_back(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.shown == Screen::Pairing {
            self.pairing
                .update(cx, |pairing, cx| pairing.back(window, cx));
        } else {
            self.back(cx);
        }
    }

    /// Returns to the page the shown one was opened from, closing the chat when leaving it.
    fn back(&mut self, cx: &mut Context<'_, Self>) {
        let Some(previous) = self.history.back() else {
            return;
        };
        if self.shown == Screen::Chat {
            Session::close(cx);
        }
        self.show(previous, cx);
    }

    /// Opens `screen` over the shown one, so back returns here.
    fn open(&mut self, screen: Screen, cx: &mut Context<'_, Self>) {
        self.history.open(self.shown, screen);
        self.show(screen, cx);
    }

    /// Shows `screen` with nothing behind it.
    fn restart(&mut self, screen: Screen, cx: &mut Context<'_, Self>) {
        self.history.clear();
        self.show(screen, cx);
    }

    /// Takes the system back button, going back one step when it is let go.
    ///
    /// It listens on the window rather than through `on_back_gesture`: that one acts only while
    /// its element is hovered, and GPUI counts nothing as hovered once a key was typed, so after
    /// typing in the composer back went to Android and closed the app.
    fn back_listener(cx: &mut Context<'_, Self>) -> impl IntoElement {
        let nav = cx.entity().downgrade();
        canvas(
            |_, _, _| {},
            move |_, (), window, _| {
                let nav = nav.clone();
                window.on_mouse_event(move |event: &BackGestureEvent, phase, window, cx| {
                    if phase != DispatchPhase::Bubble {
                        return;
                    }
                    window.prevent_default();
                    cx.stop_propagation();
                    if event.phase == BackGesturePhase::Committed {
                        let _ = nav.update(cx, |nav, cx| nav.go_back(window, cx));
                    }
                });
            },
        )
        .absolute()
        .size_0()
    }

    /// Shows `screen`, and puts the keyboard away when it changes.
    fn show(&mut self, screen: Screen, cx: &mut Context<'_, Self>) {
        self.hide_keyboard |= self.shown != screen;
        self.shown = screen;
        cx.notify();
    }
}

impl Render for Nav {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        if std::mem::take(&mut self.hide_keyboard) {
            window.dismiss_virtual_keyboard();
        }
        // The keyboard put away with the system's own button leaves the field typed in; take
        // its focus, so it hears Blur and its screen answers, as the search closing.
        let up = window.insets().ime.bottom > gpui::px(0.);
        if std::mem::replace(&mut self.keyboard_up, up) && !up {
            window.defer(cx, Window::blur);
        }
        // The status bar above and the gesture bar or keyboard below draw over the window; the
        // screens sit between them.
        let safe = window.insets().effective();
        let t = theme(cx);
        let screen: AnyView = match self.shown {
            Screen::Pairing => self.pairing.clone().into(),
            Screen::Projects => self.projects.clone().into(),
            Screen::Chats => self.chats.clone().into(),
            Screen::Chat => self.chat.clone().into(),
            Screen::Approvals => self.approvals.clone().into(),
            Screen::Settings => self.settings.clone().into(),
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .pt(safe.top)
            .pb(safe.bottom)
            .pl(safe.left)
            .pr(safe.right)
            .bg(t.bg_app)
            .text_color(t.text)
            .font_family(font_ui())
            .text_size(gpui::px(fs_md()))
            .relative()
            .child(screen)
            .when(self.can_go_back(cx), |root| {
                root.child(Self::back_listener(cx))
            })
            .child(
                div()
                    .absolute()
                    .bottom(safe.bottom + gpui::px(4.))
                    .left(safe.left + gpui::px(8.))
                    .child(self.fps.clone()),
            )
    }
}

#[cfg(test)]
mod tests {
    use gpui::{
        AnyWindowHandle, AppContext as _, BackGestureEvent, BackGesturePhase, Bounds,
        InputEvent as _, KeyDownEvent, Keystroke, Point, TestAppContext, WindowBounds,
        WindowOptions, point, px, size,
    };
    use patchwork_client::Session;
    use patchwork_design_theme::Theme;

    use super::{History, Nav, Screen};

    /// Sends the system back button, pressed and let go, to `window`. Returns whether the app
    /// took the press, which keeps Android from closing it.
    fn press_back(window: AnyWindowHandle, cx: &mut TestAppContext) -> bool {
        let back = |phase| {
            BackGestureEvent {
                phase,
                start_position: point(px(200.), px(300.)),
                progress: 0.,
            }
            .to_platform_input()
        };
        let taken = cx
            .update_window(window, |_, window, cx| {
                !window
                    .dispatch_event(back(BackGesturePhase::Started), cx)
                    .propagate
            })
            .expect("the window is open");
        cx.update_window(window, |_, window, cx| {
            window.dispatch_event(back(BackGesturePhase::Committed), cx);
        })
        .expect("the window is open");
        cx.run_until_parked();
        taken
    }

    #[gpui::test]
    fn back_still_works_after_typing(cx: &mut TestAppContext) {
        let (window, nav) = cx.update(|cx| {
            gpui::init(cx);
            cx.set_global(Theme::dark());
            Session::init(cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Point::default(),
                    size: size(px(400.), px(600.)),
                })),
                ..WindowOptions::default()
            };
            gpui::open_window(options, cx, |window, cx| cx.new(|cx| Nav::new(window, cx)))
                .expect("a test window")
        });
        nav.update(cx, |nav, cx| {
            nav.restart(Screen::Projects, cx);
            nav.open(Screen::Chats, cx);
        });
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| {
            window.draw(cx).clear(cx);
            let key = KeyDownEvent {
                keystroke: Keystroke::parse("a").expect("a keystroke"),
                is_held: false,
                prefer_character_input: false,
            };
            window.dispatch_event(key.to_platform_input(), cx);
        })
        .expect("the window is open");
        assert!(press_back(window, cx), "Android would have closed the app");
        assert_eq!(nav.read_with(cx, |nav, _| nav.shown), Screen::Projects);
    }

    /// Opens each screen of `path` in turn from the first.
    fn walk(path: &[Screen]) -> History {
        let mut history = History::default();
        for pair in path.windows(2) {
            history.open(pair[0], pair[1]);
        }
        history
    }

    #[test]
    fn back_from_a_chat_returns_through_the_pages_it_was_opened_from() {
        let mut history = walk(&[Screen::Projects, Screen::Chats, Screen::Chat]);
        assert_eq!(history.back(), Some(Screen::Chats));
        assert_eq!(history.back(), Some(Screen::Projects));
        assert_eq!(history.back(), None);
    }

    #[test]
    fn a_chat_started_from_the_projects_goes_back_to_them() {
        let mut history = walk(&[Screen::Projects, Screen::Chat]);
        assert_eq!(history.back(), Some(Screen::Projects));
        assert!(!history.any());
    }

    #[test]
    fn showing_the_same_screen_again_adds_no_step() {
        let mut history = History::default();
        history.open(Screen::Chats, Screen::Chats);
        assert!(!history.any());
    }
}
