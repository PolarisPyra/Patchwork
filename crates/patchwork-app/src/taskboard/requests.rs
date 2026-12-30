use patchwork_client::AppState;
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use gpui::{App, AppContext as _, Context, Entity, SharedString, Subscription, Window};

use crate::chat::{ChatEvent, Composer};
use crate::taskboard::host::{OrchestratorEvent, PageHost};
use patchwork_ui::backgrounds::Flight;

pub struct Orchestrator {
    pub(super) composer: Entity<Composer>,
    /// Where the butterfly is, kept between frames.
    pub(super) flight: Rc<RefCell<Flight>>,
    /// The picture last drawn behind the page, under the one drawn now.
    pub(super) pictures: [Option<PathBuf>; 2],
    pub(super) tickets: Vec<patchwork_client::local::core::board::Task>,
    pub(super) collapsed_groups: std::collections::BTreeSet<String>,
    pub(super) board_project: Option<String>,
    pub(super) board_error: Option<SharedString>,
    pub(super) branches: std::collections::HashMap<String, String>,
    pub(super) visible: bool,
    pub(super) loaded_key: Option<(String, u64)>,
    pub(super) in_flight_key: Option<(String, u64)>,
    pub(super) reloaded: Option<std::time::Instant>,
    pub(super) reload_pending: bool,
    pub(super) showing_activity: bool,
    pub(super) dragging: Option<super::tickets::Dragging>,
    pub(super) folder_aim: Option<super::tickets::FolderAim>,
    pub(super) card_width: Rc<std::cell::Cell<gpui::Pixels>>,
    _subscriptions: [Subscription; 3],
}

impl std::fmt::Debug for Orchestrator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Orchestrator")
            .field("tickets", &self.tickets.len())
            .finish_non_exhaustive()
    }
}

impl Orchestrator {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let host = Rc::new(PageHost(cx.weak_entity()));
        let composer = cx.new(|cx| Composer::new(host, window, cx));
        let subscriptions = [
            cx.subscribe(&composer, |_, _, event: &ChatEvent, cx| {
                if let ChatEvent::OpenSettings(page) = event {
                    cx.emit(OrchestratorEvent::OpenSettings(page));
                }
            }),
            AppState::observe(cx, |this, cx| {
                if this.visible {
                    cx.notify();
                }
            }),
            // An agent changes the board through its tools, so any step of its work may have.
            cx.observe_global::<AppState>(Self::reload_tickets_soon),
        ];
        let mut page = Self {
            composer,
            flight: Rc::default(),
            pictures: [None, None],
            tickets: Vec::new(),
            collapsed_groups: std::collections::BTreeSet::new(),
            board_project: None,
            board_error: None,
            branches: std::collections::HashMap::new(),
            visible: false,
            loaded_key: None,
            in_flight_key: None,
            reloaded: None,
            reload_pending: false,
            dragging: None,
            folder_aim: None,
            card_width: Rc::default(),
            showing_activity: false,
            _subscriptions: subscriptions,
        };
        page.import_old_ideas(cx);
        page
    }

    pub(super) fn project_id(&self, cx: &App) -> Option<String> {
        let settings = &AppState::get(cx).settings;
        settings
            .window
            .active_project_id
            .clone()
            .filter(|id| settings.projects.iter().any(|p| &p.id == id))
    }
}
