//! Which screen the phone shows, the app's menu sliding in from the left, and the moves between
//! them that the screens' events ask for.

// Rust guideline compliant 2026-10-09

mod back;
mod drawer;
mod render;
mod routes;
mod touch;
#[cfg(test)]
mod tests;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui::base::TextSelection;
use gpui::{AppContext as _, Context, Entity, Pixels, Point, Styled as _, Window};
use loom_input::drawer::DrawerSwipe;
use loom_motion::sheet::DrawerSlide;
use loom_motion::transition::PageSlide;
use loom_navigation::History as NavigationHistory;
use patchwork_client::Session;
use patchwork_mobile_chat::{ApprovalsEvent, ApprovalsScreen, ChatEvent, ChatScreen};
use patchwork_mobile_drawer::{
    ArchivedEvent, ArchivedScreen, ChatsEvent, ChatsScreen, DrawerScreen, ProjectsEvent,
    ProjectsScreen,
};
use patchwork_mobile_pairing::{PairingEvent, PairingScreen};
use patchwork_mobile_settings::hud::Hud;
use patchwork_mobile_settings::{SettingsEvent, SettingsScreen};
use patchwork_mobile_shared::Overlay;

use super::fps::FpsMeter;

/// A screen the phone can show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Screen {
    Pairing,
    Projects,
    Chats,
    Chat,
    Approvals,
    Archived,
    Settings,
}

type History = NavigationHistory<Screen>;

/// The app's root view: every screen, the one shown, and the menu over them.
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
    /// The slide of the shown page off to the right, which goes back.
    pull: PageSlide,
    back_scrubbing: bool,
    /// The slide of the app's menu in from the left.
    slide: DrawerSlide,
    /// The swipe rightward that draws the app's menu out, shared with its listener.
    swipe: Rc<RefCell<DrawerSwipe>>,
    /// Where the swipe's pan has carried the finger, for a platform that cannot say.
    trail: Rc<Cell<Point<Pixels>>>,
    pairing: Entity<PairingScreen>,
    projects: Entity<ProjectsScreen>,
    chats: Entity<ChatsScreen>,
    chat: Entity<ChatScreen>,
    approvals: Entity<ApprovalsScreen>,
    archived: Entity<ArchivedScreen>,
    settings: Entity<SettingsScreen>,
    /// The app's menu: search, the places, and the chats running, pinned and recent.
    drawer: Entity<DrawerScreen>,
    /// The menus, the rename field and the notes with Undo, over every screen.
    overlay: Entity<Overlay>,
    /// The frame-rate HUD, shown when Settings turns it on.
    fps: Entity<FpsMeter>,
}

impl Nav {
    /// Makes the screens and answers their events. Starts on pairing.
    #[must_use]
    pub fn new(window: &mut Window, cx: &mut Context<'_, Self>) -> Self {
        let pairing = cx.new(|cx| PairingScreen::new(window, cx));
        let projects = cx.new(ProjectsScreen::new);
        let chats = cx.new(|cx| ChatsScreen::new(window, cx));
        let chat = cx.new(|cx| ChatScreen::new(window, cx));
        let approvals = cx.new(ApprovalsScreen::new);
        let archived = cx.new(ArchivedScreen::new);
        let settings = cx.new(SettingsScreen::new);
        let drawer = cx.new(|cx| DrawerScreen::new(window, cx));
        let overlay = cx.new(Overlay::new);
        let fps = cx.new(FpsMeter::new);
        cx.observe_global::<Hud>(|_, cx| cx.notify()).detach();
        let nav_weak = cx.weak_entity();
        TextSelection::observe_touch_selection(window, cx, move |cx| {
            let _ = nav_weak.update(cx, |_, cx| cx.notify());
        })
        .detach();
        cx.observe_window_appearance(window, |_, window, cx| {
            patchwork_design_theme::follow(window.appearance(), cx);
        })
        .detach();
        cx.subscribe(&pairing, |nav, _, event, cx| match event {
            // As in the Claude app, the app opens on a new chat, with the menu at its top left.
            PairingEvent::Paired(_) => nav.new_chat(None, true, cx),
            PairingEvent::Lost => nav.restart(Screen::Pairing, cx),
        })
        .detach();
        cx.subscribe_in(&projects, window, |nav, _, event, window, cx| match event {
            ProjectsEvent::Open(project) => {
                nav.chats
                    .update(cx, |chats, cx| chats.show(project.clone(), window, cx));
                nav.open(Screen::Chats, cx);
            }
            ProjectsEvent::New(project) => nav.new_chat(project.clone(), false, cx),
            ProjectsEvent::Menu => nav.open_drawer(window, cx),
        })
        .detach();
        cx.subscribe_in(&chats, window, |nav, _, event, window, cx| match event {
            ChatsEvent::Open(chat_id) => {
                Session::open(chat_id.clone(), cx);
                nav.open(Screen::Chat, cx);
            }
            ChatsEvent::New(project) => nav.new_chat(project.clone(), false, cx),
            ChatsEvent::Back => nav.leave(window, cx),
            ChatsEvent::Menu => nav.open_drawer(window, cx),
        })
        .detach();
        cx.subscribe_in(&chat, window, |nav, _, event, window, cx| match event {
            ChatEvent::Back => nav.leave(window, cx),
            ChatEvent::Menu => nav.open_drawer(window, cx),
        })
        .detach();
        cx.subscribe_in(
            &approvals,
            window,
            |nav, _, event, window, cx| match event {
                ApprovalsEvent::Back => nav.leave(window, cx),
                ApprovalsEvent::Menu => nav.open_drawer(window, cx),
                ApprovalsEvent::Open(chat_id) => {
                    Session::open(chat_id.clone(), cx);
                    nav.open(Screen::Chat, cx);
                }
            },
        )
        .detach();
        cx.subscribe_in(&archived, window, |nav, _, event, window, cx| match event {
            ArchivedEvent::Back => nav.leave(window, cx),
            ArchivedEvent::Menu => nav.open_drawer(window, cx),
            ArchivedEvent::Open(chat_id) => {
                Session::open(chat_id.clone(), cx);
                nav.open(Screen::Chat, cx);
            }
        })
        .detach();
        cx.subscribe_in(&settings, window, |nav, _, event, window, cx| match event {
            SettingsEvent::Back => nav.leave(window, cx),
            SettingsEvent::Menu => nav.open_drawer(window, cx),
        })
        .detach();
        cx.subscribe_in(&drawer, window, |nav, _, event, window, cx| {
            nav.close_drawer(window, cx);
            nav.go_to(event, window, cx);
        })
        .detach();
        Self {
            shown: Screen::Pairing,
            history: History::default(),
            hide_keyboard: false,
            keyboard_up: false,
            pull: PageSlide::default(),
            back_scrubbing: false,
            slide: {
                let slide = DrawerSlide::default();
                slide.set_scale(patchwork_mobile_shared::animation_scale(cx));
                slide
            },
            swipe: Rc::default(),
            trail: Rc::default(),
            pairing,
            projects,
            chats,
            chat,
            approvals,
            archived,
            settings,
            drawer,
            overlay,
            fps,
        }
    }
}

fn full() -> gpui::StyleRefinement {
    gpui::StyleRefinement::default().size_full()
}
