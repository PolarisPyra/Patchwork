use loom_core::{Context, Element, Event, EventKind, Propagation};
use loom_elements::{LayoutExt, button, heading, input, navigator, text, vstack};
use loom_navigation::{Detent, Navigator, Presentation};
use loom_style::{Color, Style, Typography};

/// A screen of the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    Chats,
    Chat(u32),
    Settings,
    Share(u32),
}

impl Route {
    #[must_use]
    pub fn title(self) -> String {
        match self {
            Self::Chats => "Chats".to_owned(),
            Self::Chat(id) => format!("Chat {id}"),
            Self::Settings => "Settings".to_owned(),
            Self::Share(_) => "Share".to_owned(),
        }
    }
}

/// Something a handler asks of the host, carried out once the event is over.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    Copy(String),
    Open(String),
}

pub const CHATS: u32 = 3;
pub const NAV: &str = "nav";
pub const DRAFT: &str = "draft";
pub const MESSAGES: &str = "messages";
pub const EFFECTS: &str = "effects";

fn nav(cx: &Context) -> Navigator<Route> {
    cx.get_or(NAV, Navigator::new(Route::Chats))
}

fn navigate(cx: &mut Context, f: impl FnOnce(&mut Navigator<Route>)) {
    cx.update(NAV, || Navigator::new(Route::Chats), f);
}

/// Takes the effects handlers have asked for since the last call.
pub fn take_effects(cx: &mut Context) -> Vec<Effect> {
    let mut taken = Vec::new();
    if cx
        .get::<Vec<Effect>>(EFFECTS)
        .is_some_and(|e| !e.is_empty())
    {
        cx.update(EFFECTS, Vec::new, |effects: &mut Vec<Effect>| {
            taken = std::mem::take(effects);
        });
    }
    taken
}

/// Goes back a step, returning whether there was anywhere to go.
pub fn go_back(cx: &mut Context) -> bool {
    if !nav(cx).can_go_back() {
        return false;
    }
    navigate(cx, |nav| {
        nav.back();
    });
    true
}

fn screen(route: Route, cx: &Context) -> Element {
    match route {
        Route::Chats => vstack()
            .gap(8.)
            .with_children((1..=CHATS).map(|id| {
                button(&format!("Chat {id}"), move |cx| {
                    navigate(cx, |nav| nav.push(Route::Chat(id)));
                })
                .with_key(format!("open-chat-{id}"))
            }))
            .with_child(
                button("Settings", |cx| {
                    navigate(cx, |nav| nav.push(Route::Settings));
                })
                .with_key("open-settings"),
            ),
        Route::Chat(id) => {
            let messages = cx.get_or::<Vec<String>>(MESSAGES, Vec::new());
            vstack()
                .gap(6.)
                .with_children(
                    messages
                        .iter()
                        .enumerate()
                        .map(|(i, m)| text(m).with_key(format!("message-{i}"))),
                )
                .with_child(
                    input(&cx.get_or(DRAFT, String::new()), "Message")
                        .with_key("draft")
                        .on(EventKind::Text, |event, cx| {
                            if let Event::Text(typed) = event {
                                cx.update(DRAFT, String::new, |draft| draft.push_str(typed));
                            }
                            Propagation::Stop
                        }),
                )
                .with_child(
                    button("Send", |cx| {
                        let draft: String = cx.get_or(DRAFT, String::new());
                        if !draft.trim().is_empty() {
                            cx.update(MESSAGES, Vec::new, |messages: &mut Vec<String>| {
                                messages.push(draft);
                            });
                            cx.set(DRAFT, String::new());
                        }
                    })
                    .with_key("send"),
                )
                .with_child(
                    button("Share", move |cx| {
                        navigate(cx, |nav| {
                            nav.present(Route::Share(id), Presentation::Sheet(Detent::Medium));
                        });
                    })
                    .with_key("share"),
                )
        }
        Route::Settings => vstack().with_child(
            button("Help", |cx| {
                cx.update(EFFECTS, Vec::new, |effects: &mut Vec<Effect>| {
                    effects.push(Effect::Open("https://patchwork.dev/help".to_owned()));
                });
            })
            .with_key("help"),
        ),
        Route::Share(id) => vstack().with_child(
            button("Copy link", move |cx| {
                cx.update(EFFECTS, Vec::new, |effects: &mut Vec<Effect>| {
                    effects.push(Effect::Copy(format!("https://patchwork.dev/chat/{id}")));
                });
                navigate(cx, |nav| {
                    nav.back();
                });
            })
            .with_key("copy-link"),
        ),
    }
}

/// The app's root: a title bar over the navigator, kept clear of the system's insets.
#[must_use]
pub fn root(cx: &Context, safe_top: f32) -> Element {
    let nav = nav(cx);
    let mut bar = vstack()
        .with_key("bar")
        .with_child(heading(&nav.visible().title(), 1).with_key("title"));
    if nav.can_go_back() {
        bar = bar.with_child(
            button("Back", |cx| {
                go_back(cx);
            })
            .with_key("back"),
        );
    }
    let surface = Style::new()
        .background(Color::from_u32(0xffff_ffff))
        .foreground(Color::from_u32(0x1c1c_1eff))
        .typography(Typography::body());
    surface.apply(
        vstack()
            .with_key("root")
            .with_prop("safe_top", safe_top)
            .with_child(bar)
            .with_child(
                navigator(&nav, |route| screen(*route, cx))
                    .with_key("navigator")
                    .grow(1.),
            ),
    )
}
