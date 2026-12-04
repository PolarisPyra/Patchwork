use gpui::{
    AnyWindowHandle, AppContext as _, BackGestureEvent, BackGesturePhase, Bounds, InputEvent as _,
    KeyDownEvent, Keystroke, Point, TestAppContext, TouchEvent, TouchId, TouchPhase, WindowBounds,
    WindowOptions, point, px, size,
};
use patchwork_client::Session;
use patchwork_design_theme::Theme;

use loom_motion::transition::Frame;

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
            nav.go_to(
                &patchwork_mobile_drawer::DrawerEvent::ShowSettings,
                window,
                cx,
            );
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
        Frame::At { offset, moving: true } if offset > 0.
    ));
    // Settle the push-in slide, then press Back to slide Settings off back to the Chat.
    std::thread::sleep(std::time::Duration::from_millis(350));
    cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx))
        .expect("the window is open");
    cx.run_until_parked();
    assert!(matches!(
        nav.read_with(cx, |nav, _| nav.pull.frame(std::time::Instant::now(), 400.)),
        Frame::At { offset, moving: false } if offset == 0.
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
        Frame::At { offset, moving: false } if (offset - 180.).abs() < 1.
    ));
    send(BackGesturePhase::Cancelled, 0.0, cx);
    std::thread::sleep(std::time::Duration::from_millis(200));
    cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx))
        .expect("the window is open");
    assert_eq!(nav.read_with(cx, |nav, _| nav.shown), Screen::Chats);
    assert!(matches!(
        nav.read_with(cx, |nav, _| nav.pull.frame(std::time::Instant::now(), 400.)),
        Frame::At { offset, moving: false } if offset == 0.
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
fn a_drag_at_the_open_limit_can_move_back_and_release(cx: &mut TestAppContext) {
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
    for x in [120., 250., 395., 398., 399.] {
        touch(window, cx, TouchPhase::Moved, x, 300.);
        cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx))
            .expect("the window is open");
    }
    let at_limit = nav.read_with(cx, |nav, _| nav.slide.frame(std::time::Instant::now()).0);
    touch(window, cx, TouchPhase::Moved, 250., 300.);
    let moved_back = nav.read_with(cx, |nav, _| nav.slide.frame(std::time::Instant::now()).0);
    assert!(moved_back < at_limit);
    touch(window, cx, TouchPhase::Ended, 250., 300.);
    cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx))
        .expect("the window is open");
    assert!(nav.read_with(cx, |nav, _| nav.slide.frame(std::time::Instant::now()).1));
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
