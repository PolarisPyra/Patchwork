//! The chat's state on the window, and what the chat asks of the window that holds it.
//!
//! [`ChatUi`] is the open chat with its transcript view and the strips above the composer. The
//! desktop's window keeps one and derefs to it, and implements [`ChatWindow`] for what only it
//! can do: navigation, the other screens, dialogs and the panels around the chat.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{App, Context, Entity, FocusHandle};
use patchwork_client::AppState;
use patchwork_client::local::core::Core;
use patchwork_client::local::core::chats::{Chat, Message, Part, Parts};
use patchwork_client::local::core::projects::Project;
use patchwork_client::local::core::worktree::WorktreeMark;

use crate::chat::Composer;
use crate::window::Workspace;
use crate::chat::above_composer::agent_questions::{Answering, ChoiceForm};
use crate::chat::above_composer::proposed_plan::ProposedPlans;
use crate::chat::above_composer::queued_messages::ChatDrafts;
use crate::chat::above_composer::secret_request::SecretState;
use crate::chat::above_composer::worktree_status::WorktreeStrip;
use crate::chat::backdrop::Backgrounds;
use crate::chat::panes::{Layout, Node, PaneId};
use crate::chat::top_right::subagent_list::Lineage;
use crate::chat::transcript::view_state::TranscriptView;
use crate::chat::worktree_marks::{WorktreeMarksKey, WorktreeMarksPending};

/// What a running reply's head line adds about it until the reply's next output.
#[derive(Debug)]
pub enum ReplyNotice {
    /// The agent is retrying a model request: why, the attempt, and how many it makes (0 when
    /// unknown).
    Retrying(String, Option<u32>, Option<u32>),
    /// The agent has said nothing since this time (ms since epoch).
    Quiet(u64),
}

/// What a context menu the chat opens is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MenuTarget {
    /// A pane's tab strip.
    Pane(PaneId),
    /// The tabs of a project, or of chats without one.
    Tabs(Option<String>),
    /// The saved layouts.
    Layouts,
    /// A chat's tab.
    Chat(String),
}

/// The open chat and the chat's view state, kept on the window.
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is a separate piece of view state"
)]
pub struct ChatUi {
    pub core: Arc<Core>,
    /// The open chat, in full.
    pub chat: Option<Chat>,
    /// Each project's panes and their tabs, by project; `None` for chats without one.
    pub layouts: HashMap<Option<String>, Layout>,
    /// The last pane number given out.
    pub pane_seq: PaneId,
    /// The layouts as last kept in the app state.
    pub saved_layouts: String,
    /// Snapshot of the layouts last checked or kept, to skip serialization on unchanged frames.
    pub(crate) saved_layouts_state: Option<Vec<crate::chat::panes::saved::SavedProjectLayout>>,
    /// The chats whose tabs were closed, the latest last, for reopening.
    pub closed_tabs: Vec<String>,
    /// The tab a dragged tab is held over, waiting to show.
    pub spring_tab: Option<String>,
    /// The tab a dragged tab would land beside if dropped now, and whether after it instead of
    /// before.
    pub tab_drop: Option<(String, bool)>,
    /// Whether each message sent also goes to the chat every other pane shows.
    pub broadcasting: bool,
    /// The layouts the user named, in the order they were saved.
    pub named_layouts: Vec<(String, Node)>,
    /// The keyboard handles of the lines between panes, by split path and part.
    pub line_focus: HashMap<(Vec<usize>, usize), FocusHandle>,
    /// The chat closed to start a new one, whose tab the new chat takes.
    pub left_tab: Option<String>,
    /// The next chat opened gets a new tab rather than the open one's.
    pub new_tab: bool,
    /// The chats carried on in their agent's CLI in a terminal, not yet brought back.
    pub in_cli: HashSet<String>,
    /// The answers given to the agent's questions so far, the panel's highlighted row, the replies
    /// whose options were answered or put away, and the one whose options show now.
    pub answering: Option<Answering>,
    pub choice_form: Option<ChoiceForm>,
    pub dismissed_choices: lru::LruCache<String, ()>,
    pub shown_choice: Option<String>,
    /// The open task's worktree and the strip that offers merging it.
    pub worktree: Option<WorktreeStrip>,
    /// The strips of tasks switched away from while a step ran or had something to say, by task
    /// id, so coming back shows it.
    pub parked_worktrees: lru::LruCache<String, WorktreeStrip>,
    /// Whether the user was told where each project's tasks work, by project id; None while read.
    pub worktree_told: HashMap<String, Option<bool>>,
    /// What each task's worktree needs from the user, as the sidebar marks it.
    pub worktree_marks: HashMap<String, WorktreeMark>,
    /// Incremented whenever `worktree_marks` changes, so observers can check without cloning it.
    pub worktree_marks_version: u64,
    /// The tasks as they were when the marks were last read, so a change reads them again.
    pub worktree_marks_key: Option<WorktreeMarksKey>,
    /// Generation counter ensuring older background sweeps never overwrite newer worktree marks.
    pub worktree_marks_full_gen: u64,
    /// Queued targeted worktree refreshes accumulated while a targeted refresh is in flight.
    pub worktree_marks_pending: WorktreeMarksPending,
    /// A redraw is due in a second, for the elapsed times on screen.
    pub ticking: bool,
    pub chat_drafts: ChatDrafts,
    pub lineage: Lineage,
    /// Whether the open chat was opened from an orchestrator card, and shows as a peek.
    pub peeking: bool,
    pub composer: Entity<Composer>,
    /// Notices on running replies, by message id, with the chat each is in.
    pub notices: HashMap<String, (String, ReplyNotice)>,
    /// The open chat's transcript as drawn: its scroll, its rows, and what is open in it.
    pub transcript: TranscriptView,
    pub proposed: ProposedPlans,
    pub backgrounds: Backgrounds,
    pub secrets: SecretState,
    /// The project folder last looked for, and whether it was found once the look is done.
    pub folder_check: Option<(String, Option<bool>)>,
    /// When the open chat was chosen, which its transcript waits on for at most `OPEN_HOLD`.
    pub opened_at: Instant,
    /// Chats whose tool outputs are being read in off the UI thread.
    pub outputs_loading: HashSet<String>,
    pub focus: FocusHandle,
    /// What the reload of the chats already on its way draws again, when there is one.
    pub reload_queued: Option<Redraw>,
}

/// What a reload of the chats draws again. The larger wins when several are asked for at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Redraw {
    /// The chats on screen, when they changed, and the lists that would look different.
    Chats,
    /// The whole window.
    Window,
}

impl ChatUi {
    /// The chat's state with nothing open, over `core`, sending with `composer`, and handing the
    /// keys back to `focus`.
    pub fn new(
        core: Arc<Core>,
        composer: Entity<Composer>,
        focus: FocusHandle,
        cx: &mut App,
    ) -> Self {
        Self {
            core,
            chat: None,
            layouts: HashMap::new(),
            pane_seq: 0,
            saved_layouts: String::new(),
            saved_layouts_state: None,
            closed_tabs: Vec::new(),
            spring_tab: None,
            tab_drop: None,
            broadcasting: false,
            named_layouts: Vec::new(),
            line_focus: HashMap::new(),
            left_tab: None,
            new_tab: false,
            in_cli: HashSet::new(),
            answering: None,
            choice_form: None,
            dismissed_choices: lru::LruCache::new(std::num::NonZeroUsize::MIN.saturating_add(255)),
            shown_choice: None,
            worktree: None,
            parked_worktrees: lru::LruCache::new(std::num::NonZeroUsize::MIN.saturating_add(31)),
            worktree_told: HashMap::new(),
            worktree_marks: HashMap::new(),
            worktree_marks_version: 0,
            worktree_marks_key: None,
            worktree_marks_full_gen: 0,
            worktree_marks_pending: WorktreeMarksPending::default(),
            ticking: false,
            chat_drafts: ChatDrafts::default(),
            lineage: Lineage::default(),
            peeking: false,
            composer,
            notices: HashMap::new(),
            transcript: TranscriptView::new(cx),
            proposed: ProposedPlans::default(),
            backgrounds: Backgrounds::default(),
            secrets: SecretState::default(),
            folder_check: None,
            opened_at: Instant::now(),
            outputs_loading: HashSet::new(),
            focus,
            reload_queued: None,
        }
    }
}

impl Workspace {
    pub(crate) fn composer_shown(&self) -> bool {
        !self.peeking && self.chat.as_ref().is_none_or(|t| t.parent.is_none())
    }

    pub(crate) fn project<'a>(&'a self, cx: &'a App) -> Option<&'a Project> {
        let id = match &self.chat {
            Some(chat) => chat.project_id.as_ref(),
            None => AppState::get(cx).settings.window.active_project_id.as_ref(),
        }?;
        AppState::get(cx)
            .settings
            .projects
            .iter()
            .find(|p| &p.id == id)
    }

    pub(crate) fn message(&self, id: &str) -> Option<&Message> {
        self.chat
            .as_ref()?
            .messages
            .iter()
            .find(|m| m.id == id)
            .map(Arc::as_ref)
    }

    /// Draws the chats again in a second, for the times they count.
    pub(crate) fn tick_each_second(&mut self, cx: &mut Context<Self>) {
        if self.ticking {
            return;
        }
        self.ticking = true;
        patchwork_ui::tasks::after(cx, Duration::from_secs(1), |this, cx| {
            this.ticking = false;
            this.redraw_chats(cx);
        });
    }

    /// Keeps the time a running reply shows counting, in the chat now in place.
    pub(crate) fn count_reply_time(&mut self, cx: &mut Context<Self>) {
        if self
            .chat
            .as_ref()
            .is_some_and(patchwork_domain::chats::Chat::is_replying)
        {
            self.tick_each_second(cx);
        }
    }
}

/// The open chat's message `id`, to change.
pub fn message_mut<'a>(chat: &'a mut Chat, id: &str) -> Option<&'a mut Message> {
    chat.messages
        .iter_mut()
        .find(|m| m.id == id)
        .map(Arc::make_mut)
}

/// Ends the reasoning block still streaming, if any, as the next step starts.
pub fn end_thinking(parts: &mut Parts) {
    if let Some(Part::Thinking { ended_at, .. }) = parts.last_mut()
        && ended_at.is_none()
    {
        *ended_at = Some(patchwork_services::platform::now_ms());
    }
}
