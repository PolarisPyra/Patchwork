//! Which screen the phone shows, the app's menu sliding in from the left, and the moves between
//! them that the screens' events ask for.

// Rust guideline compliant 2026-10-09

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Instant;

use gpui::base::TextSelection;
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyView, App, AppContext as _, BackGestureEvent, BackGesturePhase, BoxShadow, Context,
    DispatchPhase, Entity, InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Point,
    Render, ScrollEvent, ScrollSource, StatefulInteractiveElement as _, Styled as _, TouchPhase,
    Window, canvas, div, point, px,
};
use patchwork_client::Session;
use patchwork_design_theme::{font_ui, fs_md, theme};
use patchwork_mobile::hud::Hud;
use patchwork_mobile::overlay;
use patchwork_mobile::{
    ApprovalsEvent, ApprovalsScreen, ArchivedEvent, ArchivedScreen, ChatEvent, ChatScreen,
    ChatsEvent, ChatsScreen, DrawerEvent, DrawerScreen, Overlay, PairingEvent, PairingScreen,
    ProjectsEvent, ProjectsScreen, SettingsEvent, SettingsScreen,
};

use crate::animation::drawer::{DrawerSlide, reach};
use crate::animation::page::{Frame, PARALLAX, PageSlide};
use crate::gesture::drawer_swipe::{DrawerSwipe, Step};
use crate::fps::FpsMeter;

/// How dark the page under the open menu turns.
const DRAWER_SCRIM: f32 = 0.45;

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

    /// The screen back returns to, left on the history.
    fn peek(&self) -> Option<Screen> {
        self.0.last().copied()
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
            slide: DrawerSlide::default(),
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

    /// Goes where the menu's `event` asks. Each place the menu opens stands first, with the
    /// menu's button at its top left, as the Claude app's do; a project's chats stand over the
    /// project list, so back returns to it.
    fn go_to(&mut self, event: &DrawerEvent, window: &mut Window, cx: &mut Context<'_, Self>) {
        match event {
            DrawerEvent::NewChat(project) => self.new_chat(project.clone(), true, cx),
            DrawerEvent::OpenChat(chat_id) => {
                if Session::get(cx).chats.is_open(chat_id) && self.shown == Screen::Chat {
                    return;
                }
                self.leave_chat(cx);
                Session::open(chat_id.clone(), cx);
                self.restart(Screen::Chat, cx);
            }
            DrawerEvent::OpenProject(project) => {
                self.chats
                    .update(cx, |chats, cx| chats.show(project.clone(), window, cx));
                self.restart(Screen::Projects, cx);
                self.open(Screen::Chats, cx);
            }
            DrawerEvent::ShowProjects => self.restart(Screen::Projects, cx),
            DrawerEvent::ShowApprovals => self.restart(Screen::Approvals, cx),
            DrawerEvent::ShowArchived => self.restart(Screen::Archived, cx),
            DrawerEvent::ShowSettings => {
                // Match Claude Android: Settings pushes over the active screen with a Back arrow
                // and slide-in transition, preserving any open chat underneath.
                self.settings.update(cx, SettingsScreen::show);
                if self.shown != Screen::Settings {
                    self.open(Screen::Settings, cx);
                }
            }
        }
    }

    /// Begins a chat in `project`, or in none, and shows it: over the shown page, or with `first`
    /// as the first screen, as the menu's New chat does. The Patchwork makes the chat when its
    /// first message is sent, so one left empty leaves nothing behind.
    fn new_chat(&mut self, project: Option<String>, first: bool, cx: &mut Context<'_, Self>) {
        self.leave_chat(cx);
        if first {
            self.restart(Screen::Chat, cx);
        } else {
            self.open(Screen::Chat, cx);
        }
        Session::start_draft(project, cx);
    }

    /// Closes the open chat, or the one begun and not sent, as the chat page goes.
    fn leave_chat(&mut self, cx: &mut Context<'_, Self>) {
        if self.shown == Screen::Chat {
            Session::close(cx);
        }
    }

    /// Slides the app's menu open, putting the keyboard away.
    fn open_drawer(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if !self.can_open_drawer(cx) {
            return;
        }
        TextSelection::clear(window, cx);
        window.blur(cx);
        window.dismiss_virtual_keyboard();
        self.slide.open(f32::from(window.viewport_size().width));
        cx.notify();
    }

    /// Slides the app's menu shut, its search cleared.
    fn close_drawer(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.slide.close();
        self.drawer
            .update(cx, |drawer, cx| drawer.reset(window, cx));
        cx.notify();
    }

    /// Whether the menu can come out: on a first screen, past pairing, and not inside a Settings
    /// sub-page.
    fn can_open_drawer(&self, cx: &App) -> bool {
        self.shown != Screen::Pairing
            && !self.history.any()
            && !(self.shown == Screen::Settings && self.settings.read(cx).in_subpage())
    }

    /// Whether the system back button has a step to go back. With no page behind the shown one,
    /// no menu out and on pairing with no camera open, it has none, so it leaves the app as
    /// Android's back does.
    fn can_go_back(&self, window: &Window, cx: &App) -> bool {
        if overlay::is_open(cx)
            || TextSelection::touch_selection(window, cx).is_some()
            || self.slide.is_open()
        {
            return true;
        }
        match self.shown {
            Screen::Pairing => self.pairing.read(cx).scanning(),
            Screen::Settings => self.settings.read(cx).in_subpage() || self.history.any(),
            _ => self.history.any(),
        }
    }

    /// Goes back one step for the system back button: shuts a menu or the app's menu first,
    /// closes the camera on pairing, exits a Settings sub-page, else returns to the page the
    /// shown one was opened from.
    fn go_back(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if overlay::is_open(cx) {
            overlay::close(window, cx);
        } else if TextSelection::touch_selection(window, cx).is_some()
            || TextSelection::has_selection(window, cx)
        {
            TextSelection::clear(window, cx);
        } else if self.slide.is_open() {
            self.close_drawer(window, cx);
        } else if self.shown == Screen::Pairing {
            self.pairing
                .update(cx, |pairing, cx| pairing.back(window, cx));
        } else if self.shown == Screen::Settings && self.settings.read(cx).in_subpage() {
            self.settings.update(cx, SettingsScreen::go_back);
        } else {
            self.back(cx);
        }
    }

    /// Returns to the page the shown one was opened from, closing the chat when leaving it.
    fn back(&mut self, cx: &mut Context<'_, Self>) {
        let Some(previous) = self.history.back() else {
            return;
        };
        self.leave_chat(cx);
        self.show(previous, cx);
    }

    /// Opens `screen` over the shown one with a horizontal push slide, so back returns here.
    fn open(&mut self, screen: Screen, cx: &mut Context<'_, Self>) {
        if self.shown != screen {
            self.history.open(self.shown, screen);
            self.pull.enter();
            self.show(screen, cx);
        }
    }

    /// Shows `screen` with nothing behind it, closing the chat when leaving it.
    fn restart(&mut self, screen: Screen, cx: &mut Context<'_, Self>) {
        if screen != Screen::Chat {
            self.leave_chat(cx);
        }
        self.history.clear();
        self.pull.reset();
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
                    match event.phase {
                        BackGesturePhase::Started | BackGesturePhase::Progressed => {
                            let progress = event.progress.clamp(0., 1.);
                            let _ = nav.update(cx, |nav, cx| nav.scrub_back(progress, window, cx));
                            window.refresh();
                        }
                        BackGesturePhase::Cancelled => {
                            let _ = nav.update(cx, |nav, cx| nav.cancel_back(window, cx));
                            window.refresh();
                        }
                        BackGesturePhase::Committed => {
                            let _ = nav.update(cx, |nav, cx| nav.commit_back(window, cx));
                        }
                    }
                });
            },
        )
        .absolute()
        .size_0()
    }

    fn scrub_back(&mut self, progress: f32, window: &mut Window, cx: &mut Context<'_, Self>) {
        if progress <= 0. && !self.back_scrubbing {
            return;
        }
        if overlay::is_open(cx) {
            return;
        }
        self.back_scrubbing = true;
        if self.slide.is_open() {
            let width = f32::from(window.viewport_size().width);
            let target = (reach(width) * (1. - progress)).max(1.);
            self.slide.hold(target);
            cx.notify();
        } else if self.can_pull(cx) {
            self.pull.hold(progress);
            cx.notify();
        }
    }

    fn cancel_back(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if !std::mem::take(&mut self.back_scrubbing) {
            return;
        }
        if self.slide.is_open() {
            self.slide.open(f32::from(window.viewport_size().width));
            cx.notify();
        } else if self.can_pull(cx) {
            self.pull.cancel();
            cx.notify();
        }
    }

    fn commit_back(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.back_scrubbing = false;
        self.leave(window, cx);
    }

    /// Goes back for the system back button: a page slides off to the right first, so the move
    /// reads as going back.
    fn leave(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.can_pull(cx)
            && !overlay::is_open(cx)
            && TextSelection::touch_selection(window, cx).is_none()
            && !TextSelection::has_selection(window, cx)
        {
            self.pull.leave();
            cx.notify();
        } else {
            self.go_back(window, cx);
        }
    }

    /// Whether the shown page slides off to go back: any but pairing (or a Settings sub-page),
    /// with a page behind.
    fn can_pull(&self, cx: &App) -> bool {
        self.shown != Screen::Pairing
            && !(self.shown == Screen::Settings && self.settings.read(cx).in_subpage())
            && self.history.any()
    }

    /// Watches the pans over a first screen for a swipe sideways, which moves the app's menu with
    /// the finger, out from shut or back from open, and lets it go open or shut. Other pans go on
    /// to the page or the menu.
    fn swipe_listener(&self, cx: &mut Context<'_, Self>) -> gpui::AnyElement {
        let (nav, swipe, slide) = (
            cx.entity().downgrade(),
            Rc::clone(&self.swipe),
            self.slide.clone(),
        );
        // Where the pan has carried the finger, from where it began and the steps since. It
        // outlives the frame, as the pan does.
        let trail = Rc::clone(&self.trail);
        canvas(
            |_, _, _| {},
            move |bounds, (), window, _| {
                let (nav, swipe, slide, trail) = (
                    nav.clone(),
                    Rc::clone(&swipe),
                    slide.clone(),
                    Rc::clone(&trail),
                );
                window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                    if phase != DispatchPhase::Capture || event.source != ScrollSource::Touch {
                        return;
                    }
                    if TextSelection::touch_selection(window, cx)
                        .is_some_and(|selection| selection.dragging().is_some())
                    {
                        return;
                    }
                    let width = f32::from(bounds.size.width);
                    if event.touch_phase == TouchPhase::Started {
                        trail.set(event.position);
                    }
                    trail.set(trail.get() + event.delta.pixel_delta(px(1.)));
                    let at = finger(event, trail.get()).map(|p| (f32::from(p.x), f32::from(p.y)));
                    let samples = finger_samples();
                    let now = Instant::now();
                    let menu = slide.frame(now).0;
                    let mut swipe_guard = swipe.borrow_mut();
                    swipe_guard.set_slop(touch_slop());
                    let step = swipe_guard.pan_with_samples(
                        event.touch_phase,
                        at,
                        &samples,
                        menu,
                        reach(width),
                        now,
                    );
                    drop(swipe_guard);
                    match step {
                        Step::Pass => return,
                        Step::Swallow => {}
                        Step::Hold(offset) => {
                            if !slide.is_open() {
                                TextSelection::clear(window, cx);
                                window.blur(cx);
                                window.dismiss_virtual_keyboard();
                            }
                            slide.hold(offset);
                        }
                        Step::LetGo { open, speed } => {
                            slide.let_go(open, width, speed);
                            // The fling after the swipe moves nothing, so a tap needn't wait it out.
                            #[cfg(target_os = "android")]
                            patchwork_android_platform::absorb_fling();
                            if !open {
                                let _ = nav.update(cx, |nav, cx| {
                                    nav.drawer.update(cx, |drawer, cx| drawer.reset(window, cx));
                                });
                            }
                        }
                    }
                    cx.stop_propagation();
                    let _ = nav.update(cx, |_, cx| cx.notify());
                    window.refresh();
                });
            },
        )
        .absolute()
        .inset_0()
        .into_any_element()
    }

    /// The view of `screen`.
    fn view(&self, screen: Screen) -> AnyView {
        match screen {
            Screen::Pairing => self.pairing.clone().into(),
            Screen::Projects => self.projects.clone().into(),
            Screen::Chats => self.chats.clone().into(),
            Screen::Chat => self.chat.clone().into(),
            Screen::Approvals => self.approvals.clone().into(),
            Screen::Archived => self.archived.clone().into(),
            Screen::Settings => self.settings.clone().into(),
        }
    }

    /// Shows `screen`, and puts the keyboard away when it changes. A first screen's top left
    /// button opens the menu; any other's goes back.
    fn show(&mut self, screen: Screen, cx: &mut Context<'_, Self>) {
        self.hide_keyboard |= self.shown != screen;
        self.shown = screen;
        let menu = !self.history.any();
        self.chats.update(cx, |s, cx| s.set_menu(menu, cx));
        self.chat.update(cx, |s, cx| s.set_menu(menu, cx));
        self.approvals.update(cx, |s, cx| s.set_menu(menu, cx));
        self.archived.update(cx, |s, cx| s.set_menu(menu, cx));
        self.settings.update(cx, |s, cx| s.set_menu(menu, cx));
        cx.notify();
    }

    /// The app's menu standing `offset` out from the left edge of a window `width` wide, over a
    /// scrim that darkens the page as it comes and shuts it when tapped.
    fn drawer_layer(
        &self,
        offset: f32,
        width: f32,
        cx: &mut Context<'_, Self>,
    ) -> gpui::AnyElement {
        let t = theme(cx);
        let reach = reach(width);
        let share = (offset / reach.max(1.)).clamp(0., 1.);
        div()
            .absolute()
            .inset_0()
            .child(
                div()
                    .id("drawer-scrim")
                    .absolute()
                    .inset_0()
                    .occlude()
                    .bg(gpui::black().opacity(DRAWER_SCRIM * share))
                    .on_click(cx.listener(|nav, _, window, cx| nav.close_drawer(window, cx))),
            )
            .child(
                div()
                    .id("drawer")
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(px(offset - reach))
                    .w(px(reach))
                    .occlude()
                    .bg(t.bg_panel)
                    .border_r_1()
                    .border_color(t.border)
                    .shadow(vec![BoxShadow {
                        color: gpui::black().opacity(0.4 * share),
                        offset: point(px(0.), px(0.)),
                        blur_radius: px(24.),
                        spread_radius: px(0.),
                        inset: false,
                    }])
                    .child(self.drawer.clone()),
            )
            .child(canvas(
                |_, _, _| {},
                |_, (), _, _| clear_gesture_exclusion(),
            ))
            .into_any_element()
    }
}

impl Render for Nav {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        if std::mem::take(&mut self.hide_keyboard) {
            TextSelection::clear(window, cx);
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
        let width = f32::from(window.viewport_size().width);
        let offset = match self.pull.frame(Instant::now(), width) {
            Frame::At { offset, moving } => {
                if moving {
                    window.request_animation_frame();
                }
                offset
            }
            Frame::Gone => {
                self.go_back(window, cx);
                0.
            }
        };
        let (drawer_at, sliding) = self.slide.frame(Instant::now());
        if sliding {
            window.request_animation_frame();
        }
        let drawer = (drawer_at > 0.).then(|| self.drawer_layer(drawer_at, width, cx));
        // The swipe listens on a first screen, to draw the menu out or push it back, unless a
        // dialog or popover is up and has the touch.
        let swipe =
            (self.can_open_drawer(cx) && !overlay::is_open(cx)).then(|| self.swipe_listener(cx));
        let t = theme(cx);
        let under = self.history.peek().filter(|_| offset > 0.);
        let screen = self.view(self.shown);
        // The page sliding off, over the one it goes back to, which slides in from the left and
        // brightens as the page above leaves.
        let share = (offset / width.max(1.)).clamp(0., 1.);
        let stage = div()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_hidden()
            .children(under.map(|under| {
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .w_full()
                    .left(px(-(width - offset) * PARALLAX))
                    .child(self.view(under))
            }))
            .when(offset > 0., |stage| {
                stage.child(
                    div()
                        .id("back-scrim")
                        .absolute()
                        .inset_0()
                        .occlude()
                        .bg(gpui::black().opacity(0.45 * (1. - share))),
                )
            })
            .child(
                div()
                    .relative()
                    .size_full()
                    .left(px(offset))
                    .bg(t.bg_app)
                    .when(offset > 0., |page| {
                        page.shadow(vec![BoxShadow {
                            color: gpui::black().opacity(0.35 * (1. - share)),
                            offset: point(px(0.), px(0.)),
                            blur_radius: px(24.),
                            spread_radius: px(0.),
                            inset: false,
                        }])
                    })
                    .child(screen),
            )
            .children(drawer)
            .children(swipe);
        let can_go_back = self.can_go_back(window, cx);
        if self.shown != Screen::Chat {
            clear_gesture_exclusion();
        }
        #[cfg(target_os = "android")]
        patchwork_android_platform::set_back_enabled(can_go_back);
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
            .child(stage)
            .when(can_go_back, |root| root.child(Self::back_listener(cx)))
            .child(self.overlay.clone())
            .when(Hud::get(cx).shown, |root| root.child(self.fps.clone()))
    }
}

/// Where the finger of a touch `event` is, `None` once it has let go. Android says where the
/// finger really is, which a pan locked to one way does not.
#[cfg(target_os = "android")]
fn finger(_event: &ScrollEvent, _trail: Point<Pixels>) -> Option<Point<Pixels>> {
    patchwork_android_platform::finger()
}

/// Where the finger of a touch `event` is, off Android: the pan's `trail`, until it ends.
#[cfg(not(target_os = "android"))]
fn finger(event: &ScrollEvent, trail: Point<Pixels>) -> Option<Point<Pixels>> {
    let ended = matches!(event.touch_phase, TouchPhase::Ended | TouchPhase::Cancelled);
    (!ended).then_some(trail)
}

#[cfg(target_os = "android")]
fn finger_samples() -> Vec<(Instant, (f32, f32))> {
    patchwork_android_platform::take_finger_samples()
        .into_iter()
        .map(|(at, p)| (at, (f32::from(p.x), f32::from(p.y))))
        .collect()
}

#[cfg(not(target_os = "android"))]
fn finger_samples() -> Vec<(Instant, (f32, f32))> {
    Vec::new()
}

#[cfg(target_os = "android")]
fn touch_slop() -> f32 {
    patchwork_android_platform::touch_slop()
}

#[cfg(not(target_os = "android"))]
fn touch_slop() -> f32 {
    12.
}

#[cfg(target_os = "android")]
fn clear_gesture_exclusion() {
    patchwork_android_platform::set_gesture_exclusion(None);
}

#[cfg(not(target_os = "android"))]
fn clear_gesture_exclusion() {}

#[cfg(test)]
mod tests {
    use gpui::{
        AnyWindowHandle, AppContext as _, BackGestureEvent, BackGesturePhase, Bounds,
        InputEvent as _, KeyDownEvent, Keystroke, Point, TestAppContext, TouchEvent, TouchId,
        TouchPhase, WindowBounds, WindowOptions, point, px, size,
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
        // The page slides off first, then the one behind it shows.
        assert_eq!(nav.read_with(cx, |nav, _| nav.shown), Screen::Chats);
        std::thread::sleep(std::time::Duration::from_millis(350));
        cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx))
            .expect("the window is open");
        assert_eq!(nav.read_with(cx, |nav, _| nav.shown), Screen::Projects);
    }

    #[gpui::test]
    fn settings_pushes_over_active_screen_and_slides_back(cx: &mut TestAppContext) {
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
        nav.update(cx, |nav, cx| nav.restart(Screen::Chat, cx));
        cx.update_window(window, |_, window, cx| {
            nav.update(cx, |nav, cx| {
                nav.go_to(&patchwork_mobile::DrawerEvent::ShowSettings, window, cx);
            });
            window.draw(cx).clear(cx);
        })
        .expect("the window is open");
        // Push-in slide is active immediately after opening Settings over Chat.
        assert_eq!(nav.read_with(cx, |nav, _| nav.shown), Screen::Settings);
        assert_eq!(
            nav.read_with(cx, |nav, _| nav.history.peek()),
            Some(Screen::Chat)
        );
        assert!(matches!(
            nav.read_with(cx, |nav, _| nav.pull.frame(std::time::Instant::now(), 400.)),
            super::Frame::At { offset, moving: true } if offset > 0.
        ));
        // Settle the push-in slide, then press Back to slide Settings off back to the Chat.
        std::thread::sleep(std::time::Duration::from_millis(350));
        cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx))
            .expect("the window is open");
        cx.run_until_parked();
        assert!(matches!(
            nav.read_with(cx, |nav, _| nav.pull.frame(std::time::Instant::now(), 400.)),
            super::Frame::At { offset, moving: false } if offset == 0.
        ));
        assert!(press_back(window, cx));
        assert_eq!(nav.read_with(cx, |nav, _| nav.shown), Screen::Settings);
        std::thread::sleep(std::time::Duration::from_millis(350));
        cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx))
            .expect("the window is open");
        assert_eq!(nav.read_with(cx, |nav, _| nav.shown), Screen::Chat);
    }

    #[gpui::test]
    fn back_shuts_the_menu_before_it_leaves_the_app(cx: &mut TestAppContext) {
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
        nav.update(cx, |nav, cx| nav.restart(Screen::Projects, cx));
        cx.update_window(window, |_, window, cx| {
            nav.update(cx, |nav, cx| nav.open_drawer(window, cx));
            window.draw(cx).clear(cx);
        })
        .expect("the window is open");
        assert!(nav.read_with(cx, |nav, _| nav.slide.is_open()));
        assert!(press_back(window, cx), "Android would have closed the app");
        std::thread::sleep(std::time::Duration::from_millis(300));
        cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx))
            .expect("the window is open");
        nav.read_with(cx, |nav, _| {
            assert!(!nav.slide.is_open());
            assert_eq!(nav.shown, Screen::Projects);
        });
        // With the menu shut and nothing behind the first screen, back is Android's.
        assert!(!press_back(window, cx));
    }

    #[gpui::test]
    fn predictive_back_scrubs_cancels_and_commits_page_slide(cx: &mut TestAppContext) {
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
        std::thread::sleep(std::time::Duration::from_millis(320));
        cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx))
            .expect("the window is open");

        let send = |phase, progress, cx: &mut TestAppContext| {
            cx.update_window(window, |_, window, cx| {
                let event = BackGestureEvent {
                    phase,
                    start_position: point(px(12.), px(300.)),
                    progress,
                };
                window.dispatch_event(event.to_platform_input(), cx);
            })
            .expect("the window is open");
            cx.run_until_parked();
        };

        send(BackGesturePhase::Started, 0.0, cx);
        send(BackGesturePhase::Progressed, 0.45, cx);
        assert!(matches!(
            nav.read_with(cx, |nav, _| nav.pull.frame(std::time::Instant::now(), 400.)),
            super::Frame::At { offset, moving: false } if (offset - 180.).abs() < 1.
        ));
        send(BackGesturePhase::Cancelled, 0.0, cx);
        std::thread::sleep(std::time::Duration::from_millis(200));
        cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx))
            .expect("the window is open");
        assert_eq!(nav.read_with(cx, |nav, _| nav.shown), Screen::Chats);
        assert!(matches!(
            nav.read_with(cx, |nav, _| nav.pull.frame(std::time::Instant::now(), 400.)),
            super::Frame::At { offset, moving: false } if offset == 0.
        ));

        send(BackGesturePhase::Started, 0.0, cx);
        send(BackGesturePhase::Progressed, 0.5, cx);
        send(BackGesturePhase::Committed, 1.0, cx);
        std::thread::sleep(std::time::Duration::from_millis(220));
        cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx))
            .expect("the window is open");
        assert_eq!(nav.read_with(cx, |nav, _| nav.shown), Screen::Projects);
    }

    /// Touches the window at `x`, `y` with one finger, in `phase`.
    fn touch(window: AnyWindowHandle, cx: &mut TestAppContext, phase: TouchPhase, x: f32, y: f32) {
        cx.update_window(window, |_, window, cx| {
            let event = TouchEvent {
                id: TouchId(1),
                phase,
                position: point(px(x), px(y)),
                predicted_position: None,
                force: None,
            };
            window.dispatch_event(event.to_platform_input(), cx);
        })
        .expect("the window is open");
        cx.run_until_parked();
    }

    #[gpui::test]
    fn a_swipe_rightward_on_a_first_screen_opens_the_menu(cx: &mut TestAppContext) {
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
        nav.update(cx, |nav, cx| nav.restart(Screen::Projects, cx));
        cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx))
            .expect("the window is open");
        touch(window, cx, TouchPhase::Started, 40., 300.);
        for x in [70., 120., 200., 300.] {
            touch(window, cx, TouchPhase::Moved, x, 304.);
            cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx))
                .expect("the window is open");
        }
        assert!(nav.read_with(cx, |nav, _| nav.slide.frame(std::time::Instant::now()).0) > 0.);
        touch(window, cx, TouchPhase::Ended, 300., 304.);
        std::thread::sleep(std::time::Duration::from_millis(350));
        cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx))
            .expect("the window is open");
        assert!(nav.read_with(cx, |nav, _| nav.slide.is_open()));
        // Its button, its scrim and back shut it.
        cx.update_window(window, |_, window, cx| {
            nav.update(cx, |nav, cx| nav.close_drawer(window, cx));
        })
        .expect("the window is open");
        std::thread::sleep(std::time::Duration::from_millis(350));
        cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx))
            .expect("the window is open");
        assert!(!nav.read_with(cx, |nav, _| nav.slide.is_open()));
    }

    #[gpui::test]
    fn a_swipe_leftward_on_the_open_menu_shuts_it(cx: &mut TestAppContext) {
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
        nav.update(cx, |nav, cx| nav.restart(Screen::Projects, cx));
        cx.update_window(window, |_, window, cx| {
            nav.update(cx, |nav, cx| nav.open_drawer(window, cx));
            window.draw(cx).clear(cx);
        })
        .expect("the window is open");
        std::thread::sleep(std::time::Duration::from_millis(300));
        cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx))
            .expect("the window is open");
        let open = nav.read_with(cx, |nav, _| nav.slide.frame(std::time::Instant::now()).0);
        assert!(open > 0.);
        touch(window, cx, TouchPhase::Started, 300., 300.);
        for x in [270., 220., 150., 60.] {
            touch(window, cx, TouchPhase::Moved, x, 304.);
            cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx))
                .expect("the window is open");
        }
        let held = nav.read_with(cx, |nav, _| nav.slide.frame(std::time::Instant::now()).0);
        assert!(held < open, "the menu follows the finger back");
        touch(window, cx, TouchPhase::Ended, 60., 304.);
        std::thread::sleep(std::time::Duration::from_millis(350));
        cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx))
            .expect("the window is open");
        assert!(!nav.read_with(cx, |nav, _| nav.slide.is_open()));
    }

    #[gpui::test]
    fn a_pan_up_or_down_leaves_the_menu_shut(cx: &mut TestAppContext) {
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
        nav.update(cx, |nav, cx| nav.restart(Screen::Projects, cx));
        cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx))
            .expect("the window is open");
        touch(window, cx, TouchPhase::Started, 200., 400.);
        for y in [370., 320., 250.] {
            touch(window, cx, TouchPhase::Moved, 206., y);
        }
        touch(window, cx, TouchPhase::Ended, 206., 250.);
        std::thread::sleep(std::time::Duration::from_millis(350));
        assert!(!nav.read_with(cx, |nav, _| nav.slide.is_open()));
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
