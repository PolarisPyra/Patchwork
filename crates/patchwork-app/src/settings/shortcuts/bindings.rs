use std::collections::HashMap;
use std::rc::Rc;

use gpui::{Action, App, Global, KeyBinding, KeyBindingContextPredicate, Keystroke, NoAction};
use patchwork_client::local::core::Core;
use patchwork_ui::actions;

use super::chord::Chord;

pub(super) const STATE_KEY: &str = "keybindings";
pub(super) const PAGES: [&str; 8] = [
    "Main", "Editing", "Panes", "Panel", "Chat", "Sidebar", "Archive", "Composer",
];
const EDITING_KEYS: &[&str] = &["mod+c", "mod+x", "mod+v", "mod+z", "mod+y"];
const SKIP_SHELL: &[&str] = &[
    "terminal.toggle",
    "terminal.new",
    "panel.toggle",
    "output.toggle",
    "palette.toggle",
    "settings.open",
];

pub(super) struct Command {
    pub(super) id: &'static str,
    pub(super) page: &'static str,
    pub(super) title: &'static str,
    pub(super) desc: Option<&'static str>,
    pub(super) default_key: Option<&'static str>,
    pub(super) outside_text: bool,
    pub(super) fixed: bool,
    action: Option<fn() -> Box<dyn Action>>,
}

macro_rules! cmd {
    ($id:expr, $page:expr, $title:expr, $desc:expr, $key:expr, $outside:expr, $act:ident) => {
        Command {
            id: $id,
            page: $page,
            title: $title,
            desc: $desc,
            default_key: $key,
            outside_text: $outside,
            fixed: false,
            action: Some(|| Box::new(actions::$act)),
        }
    };
}

macro_rules! fixed_cmd {
    ($id:expr, $page:expr, $title:expr, $desc:expr, $key:expr, $outside:expr) => {
        Command {
            id: $id,
            page: $page,
            title: $title,
            desc: $desc,
            default_key: Some($key),
            outside_text: $outside,
            fixed: true,
            action: None,
        }
    };
}

pub(super) const COMMANDS: &[Command] = &[
    cmd!(
        "palette.toggle",
        "Main",
        "Search",
        Some("Open or close search"),
        Some("mod+k"),
        false,
        TogglePalette
    ),
    cmd!(
        "chat.new",
        "Main",
        "New chat or task",
        Some("A chat, or a task in the current project"),
        Some("mod+t"),
        false,
        NewChat
    ),
    cmd!(
        "settings.open",
        "Main",
        "Open settings",
        None,
        Some("mod+,"),
        false,
        OpenSettings
    ),
    cmd!(
        "orchestrator.show",
        "Sidebar",
        "Show orchestrator",
        Some("Opens the Board page"),
        Some("mod+1"),
        false,
        ShowOrchestrator
    ),
    cmd!(
        "sidebar.showTasks",
        "Sidebar",
        "Show tasks",
        Some("Opens the sidebar on chats and tasks"),
        Some("mod+2"),
        false,
        ShowTasks
    ),
    cmd!(
        "sidebar.showChanges",
        "Sidebar",
        "Show source control",
        Some("Opens the sidebar on the project's changes and commits"),
        Some("mod+3"),
        false,
        ShowChanges
    ),
    cmd!(
        "git.switchBranch",
        "Sidebar",
        "Switch Git branch",
        Some("Search and switch Git branches in the current project"),
        Some("mod+shift+b"),
        false,
        SwitchBranch
    ),
    cmd!(
        "sidebar.showArchived",
        "Sidebar",
        "Show archived",
        Some("Opens the sidebar on archived chats and tasks"),
        Some("mod+5"),
        false,
        ShowArchived
    ),
    cmd!(
        "terminal.toggle",
        "Panel",
        "Toggle terminal",
        Some("Opens the panel on the terminal, starting one if none is open"),
        Some("mod+`"),
        false,
        ToggleTerminal
    ),
    cmd!(
        "terminal.new",
        "Panel",
        "New terminal",
        None,
        Some("mod+shift+~"),
        false,
        NewTerminal
    ),
    cmd!(
        "panel.toggle",
        "Panel",
        "Toggle panel",
        None,
        Some("mod+j"),
        false,
        TogglePanel
    ),
    cmd!(
        "output.toggle",
        "Panel",
        "Toggle output",
        None,
        Some("mod+shift+u"),
        false,
        ToggleOutput
    ),
    cmd!(
        "view.focusMode",
        "Panel",
        "Toggle focus mode",
        Some("Hides the sidebar and bottom panel, then restores them when toggled off"),
        Some("mod+alt+z"),
        false,
        ToggleFocusMode
    ),
    cmd!(
        "pane.splitRight",
        "Panes",
        "Split right",
        Some("Moves the open chat to a new pane on the right, or adds an empty one"),
        Some("mod+\\"),
        false,
        SplitPaneRight
    ),
    cmd!(
        "pane.splitDown",
        "Panes",
        "Split down",
        Some("Moves the open chat to a new pane below, or adds an empty one"),
        None,
        false,
        SplitPaneDown
    ),
    cmd!(
        "pane.focusLeft",
        "Panes",
        "Focus pane to the left",
        None,
        Some("mod+alt+left"),
        false,
        FocusPaneLeft
    ),
    cmd!(
        "pane.focusRight",
        "Panes",
        "Focus pane to the right",
        None,
        Some("mod+alt+right"),
        false,
        FocusPaneRight
    ),
    cmd!(
        "pane.focusUp",
        "Panes",
        "Focus pane above",
        None,
        Some("mod+alt+up"),
        false,
        FocusPaneUp
    ),
    cmd!(
        "pane.focusDown",
        "Panes",
        "Focus pane below",
        None,
        Some("mod+alt+down"),
        false,
        FocusPaneDown
    ),
    cmd!(
        "pane.focus1",
        "Panes",
        "Focus first pane",
        Some("Panes count in reading order, left to right and top to bottom"),
        Some("alt+1"),
        false,
        FocusPane1
    ),
    cmd!(
        "pane.focus2",
        "Panes",
        "Focus second pane",
        None,
        Some("alt+2"),
        false,
        FocusPane2
    ),
    cmd!(
        "pane.focus3",
        "Panes",
        "Focus third pane",
        None,
        Some("alt+3"),
        false,
        FocusPane3
    ),
    cmd!(
        "pane.focus4",
        "Panes",
        "Focus fourth pane",
        None,
        Some("alt+4"),
        false,
        FocusPane4
    ),
    cmd!(
        "pane.nextTab",
        "Panes",
        "Next tab",
        Some("The next tab in the focused pane"),
        Some("mod+tab"),
        false,
        NextTab
    ),
    cmd!(
        "pane.prevTab",
        "Panes",
        "Previous tab",
        Some("The previous tab in the focused pane"),
        Some("mod+shift+tab"),
        false,
        PrevTab
    ),
    cmd!(
        "pane.reopenTab",
        "Panes",
        "Reopen closed tab",
        Some("The tab closed last, if its chat is still listed"),
        Some("mod+shift+t"),
        false,
        ReopenTab
    ),
    cmd!(
        "pane.moveTabLeft",
        "Panes",
        "Move tab left",
        Some("To the pane on the left, splitting when there is none"),
        Some("mod+alt+shift+left"),
        false,
        MoveTabLeft
    ),
    cmd!(
        "pane.moveTabRight",
        "Panes",
        "Move tab right",
        Some("To the pane on the right, splitting when there is none"),
        Some("mod+alt+shift+right"),
        false,
        MoveTabRight
    ),
    cmd!(
        "pane.moveTabUp",
        "Panes",
        "Move tab up",
        Some("To the pane above, splitting when there is none"),
        Some("mod+alt+shift+up"),
        false,
        MoveTabUp
    ),
    cmd!(
        "pane.moveTabDown",
        "Panes",
        "Move tab down",
        Some("To the pane below, splitting when there is none"),
        Some("mod+alt+shift+down"),
        false,
        MoveTabDown
    ),
    cmd!(
        "pane.swapLeft",
        "Panes",
        "Swap with pane left",
        Some("Trades places with the pane on the left, keeping each place's size"),
        None,
        false,
        SwapPaneLeft
    ),
    cmd!(
        "pane.swapRight",
        "Panes",
        "Swap with pane right",
        Some("Trades places with the pane on the right, keeping each place's size"),
        None,
        false,
        SwapPaneRight
    ),
    cmd!(
        "pane.swapUp",
        "Panes",
        "Swap with pane above",
        Some("Trades places with the pane above, keeping each place's size"),
        None,
        false,
        SwapPaneUp
    ),
    cmd!(
        "pane.swapDown",
        "Panes",
        "Swap with pane below",
        Some("Trades places with the pane below, keeping each place's size"),
        None,
        false,
        SwapPaneDown
    ),
    cmd!(
        "pane.widen",
        "Panes",
        "Widen pane",
        None,
        None,
        false,
        WidenPane
    ),
    cmd!(
        "pane.narrow",
        "Panes",
        "Narrow pane",
        None,
        None,
        false,
        NarrowPane
    ),
    cmd!(
        "pane.heighten",
        "Panes",
        "Increase pane height",
        None,
        None,
        false,
        HeightenPane
    ),
    cmd!(
        "pane.shorten",
        "Panes",
        "Decrease pane height",
        None,
        None,
        false,
        ShortenPane
    ),
    cmd!(
        "pane.maximize",
        "Panes",
        "Maximize pane",
        Some("Shows only the focused pane, or every pane again"),
        Some("mod+shift+enter"),
        false,
        MaximizePane
    ),
    fixed_cmd!(
        "palette.close",
        "Main",
        "Close search",
        None,
        "escape",
        false
    ),
    fixed_cmd!(
        "settings.close",
        "Main",
        "Close settings",
        None,
        "escape",
        false
    ),
    fixed_cmd!(
        "canvas.close",
        "Main",
        "Close the file panel",
        None,
        "escape",
        false
    ),
    fixed_cmd!(
        "transcript.selectAll",
        "Chat",
        "Select all",
        Some("Selects the text of the chat shown, once you click in it"),
        "mod+a",
        true
    ),
    fixed_cmd!(
        "transcript.clearSelection",
        "Chat",
        "Clear highlight",
        Some("Unselects highlighted chat text"),
        "escape",
        false
    ),
    cmd!(
        "chat.find",
        "Chat",
        "Find in chat",
        None,
        Some("mod+f"),
        false,
        FindInChat
    ),
    cmd!(
        "chat.outline",
        "Chat",
        "Conversation outline",
        Some("Jump to prompts, file changes, and errors in the open chat"),
        Some("mod+shift+o"),
        false,
        ChatOutline
    ),
    cmd!(
        "chat.switchModel",
        "Chat",
        "Switch model",
        Some("Search and switch the composer's agent and model"),
        Some("mod+shift+m"),
        false,
        SwitchModel
    ),
    cmd!(
        "chat.promptHistory",
        "Chat",
        "Search prompt history",
        Some("Search and reuse previously sent prompts"),
        Some("ctrl+r"),
        false,
        PromptHistory
    ),
    cmd!(
        "chat.previousTurn",
        "Chat",
        "Previous message",
        Some("Scroll the chat to your previous message"),
        Some("alt+shift+up"),
        false,
        PreviousTurn
    ),
    cmd!(
        "chat.nextTurn",
        "Chat",
        "Next message",
        Some("Scroll the chat to your next message"),
        Some("alt+shift+down"),
        false,
        NextTurn
    ),
    #[cfg(feature = "voice")]
    cmd!(
        "chat.voice",
        "Chat",
        "Voice mode",
        Some("Start or end voice mode in the composer"),
        Some("mod+shift+space"),
        false,
        ToggleVoice
    ),
    cmd!(
        "chat.closeTab",
        "Chat",
        "Close tab",
        Some("Closes the open chat's tab, when it has one"),
        Some("mod+w"),
        false,
        CloseChatTab
    ),
    cmd!(
        "chat.back",
        "Chat",
        "Go back",
        Some("Opens the chat shown before this one"),
        Some("alt+left"),
        false,
        GoBack
    ),
    cmd!(
        "chat.forward",
        "Chat",
        "Go forward",
        Some("Opens the chat you went back from"),
        Some("alt+right"),
        false,
        GoForward
    ),
    cmd!(
        "chat.nextAttention",
        "Chat",
        "Next chat needing attention",
        Some("Opens the next chat waiting for approval, failed, or unread"),
        Some("alt+shift+u"),
        false,
        NextAttentionChat
    ),
    cmd!(
        "chat.attentionInbox",
        "Chat",
        "Needs attention",
        Some("Opens the unified inbox of approvals, questions, failures, and unread chats"),
        Some("mod+shift+i"),
        false,
        AttentionInbox
    ),
    fixed_cmd!(
        "sidebar.selectAll",
        "Sidebar",
        "Select all",
        Some("Every chat and task shown, once you click in the list"),
        "mod+a",
        true
    ),
    fixed_cmd!(
        "sidebar.clearSelection",
        "Sidebar",
        "Clear selection",
        Some("Unselects the picked chats and tasks"),
        "escape",
        false
    ),
    cmd!(
        "workspace.deleteChat",
        "Sidebar",
        "Delete",
        Some(
            "The picked chats and tasks, or the open chat if none; deletes them in the archive. Outside a text field"
        ),
        Some("delete"),
        true,
        DeleteChat
    ),
    fixed_cmd!(
        "sidebar.selectAllArchived",
        "Archive",
        "Select all",
        Some("Every archived chat, once you click in the list"),
        "mod+a",
        true
    ),
];

pub(super) const FIXED_KEYS: &[(&str, &[&str], &str)] = &[
    ("Editing", &["Ctrl", "C"], "Copy"),
    ("Editing", &["Ctrl", "X"], "Cut"),
    ("Editing", &["Ctrl", "V"], "Paste"),
    ("Editing", &["Ctrl", "Z"], "Undo"),
    ("Editing", &["Ctrl", "Y"], "Redo"),
    ("Editing", &["Ctrl", "A"], "Select all"),
    ("Chat", &["Mouse back"], "Go back"),
    ("Chat", &["Mouse forward"], "Go forward"),
    ("Panel", &["Ctrl", "Shift", "C"], "Copy in the terminal"),
    ("Panel", &["Ctrl", "Shift", "V"], "Paste in the terminal"),
    (
        "Panel",
        &["Ctrl", "C"],
        "Copy the terminal's selection, or stop what runs",
    ),
    ("Panel", &["Ctrl", "V"], "Paste in the terminal"),
    (
        "Panel",
        &["Shift", "Insert"],
        "Paste the primary selection in the terminal",
    ),
    (
        "Panel",
        &["Ctrl", "Shift", "A"],
        "Select all in the terminal",
    ),
    ("Panel", &["Escape"], "Clear the terminal's selection"),
    (
        "Panel",
        &["Shift", "Page Up"],
        "Scroll the terminal up a page",
    ),
    (
        "Panel",
        &["Shift", "Page Down"],
        "Scroll the terminal down a page",
    ),
    (
        "Panel",
        &["Ctrl", "Shift", "Up"],
        "Scroll the terminal up a line",
    ),
    (
        "Panel",
        &["Ctrl", "Shift", "Down"],
        "Scroll the terminal down a line",
    ),
    (
        "Panel",
        &["Ctrl", "Home"],
        "Scroll to the top of the terminal",
    ),
    (
        "Panel",
        &["Ctrl", "End"],
        "Scroll to the bottom of the terminal",
    ),
    (
        "Panel",
        &["Ctrl", "Backspace"],
        "Delete the word before the cursor",
    ),
    (
        "Panel",
        &["Ctrl", "Delete"],
        "Delete the word after the cursor",
    ),
    (
        "Sidebar",
        &["Ctrl", "Click"],
        "Select or unselect a chat or task",
    ),
    (
        "Archive",
        &["Ctrl", "Click"],
        "Select or unselect an archived chat",
    ),
    ("Composer", &["Enter"], "Send the message"),
    ("Composer", &["Shift", "Enter"], "New line"),
    (
        "Composer",
        &["Up", "Down"],
        "Recall earlier messages from the first or last line",
    ),
    (
        "Composer",
        &["Alt", "Up"],
        "Edit the latest queued message, with an empty composer",
    ),
    (
        "Composer",
        &["Ctrl", "Enter"],
        "Steer with the queued message; the composer draft is not sent",
    ),
];

pub(super) type Overrides = HashMap<String, Option<String>>;

pub fn searchable() -> impl Iterator<Item = (&'static str, &'static str)> {
    COMMANDS
        .iter()
        .filter(|c| !c.fixed)
        .map(|c| (c.id, c.title))
}

pub(super) fn load(core: &Core) -> Overrides {
    let mut overrides: Overrides = core
        .state(STATE_KEY)
        .and_then(|json| serde_json::from_str(&json).ok())
        .unwrap_or_default();
    for dead in ["artifacts.show", "quilts.show", "sidebar.showIssues"] {
        overrides.remove(dead);
    }
    overrides
}

pub(super) fn command(id: &str) -> Option<&'static Command> {
    COMMANDS.iter().find(|c| c.id == id)
}

pub(super) fn default_keys(id: &str) -> Vec<String> {
    command(id)
        .and_then(|c| c.default_key)
        .map(|k| vec![k.to_owned()])
        .unwrap_or_default()
}

pub(super) fn keys_for(overrides: &Overrides, id: &str) -> Vec<String> {
    match overrides.get(id) {
        Some(Some(keys)) => keys.split_whitespace().map(str::to_owned).collect(),
        Some(None) => Vec::new(),
        None => default_keys(id),
    }
}

pub(super) fn store_keys(overrides: &mut Overrides, id: &str, keys: &[String]) {
    if keys == default_keys(id).as_slice() {
        overrides.remove(id);
    } else {
        let kept = (!keys.is_empty()).then(|| keys.join(" "));
        overrides.insert(id.to_owned(), kept);
    }
}

pub(super) fn format_key(key: &str) -> Vec<String> {
    Chord::from_stored(key).map_or_else(
        || {
            key.split('+')
                .map(|p| match p {
                    "mod" => "Ctrl".to_string(),
                    "plus" => "+".to_string(),
                    other => patchwork_ui::text::display_title(other),
                })
                .collect()
        },
        Chord::parts,
    )
}

pub fn key_label(core: &Core, id: &str) -> Option<String> {
    keys_for(&load(core), id)
        .into_iter()
        .next()
        .map(|key| format_key(&key).join(" "))
}

pub(super) fn key_from_keystroke(k: &Keystroke) -> Option<String> {
    let name = k.key.as_str();
    if matches!(
        name,
        "control" | "shift" | "alt" | "platform" | "function" | "capslock"
    ) {
        return None;
    }
    let mut parts = Vec::new();
    if k.modifiers.control || k.modifiers.platform {
        parts.push("mod");
    }
    if k.modifiers.alt {
        parts.push("alt");
    }
    if k.modifiers.shift {
        parts.push("shift");
    }
    parts.push(if name == "+" { "plus" } else { name });
    Some(parts.join("+"))
}

pub(super) fn key_problem(id: &str, key: &str) -> Option<String> {
    if EDITING_KEYS.contains(&key) {
        return Some(format!(
            "{} copies, pastes or undoes everywhere and cannot be reassigned",
            format_key(key).join("+")
        ));
    }
    if COMMANDS
        .iter()
        .any(|c| c.fixed && c.default_key == Some(key))
    {
        return Some(format!(
            "{} is an app-wide shortcut and cannot be reassigned",
            format_key(key).join("+")
        ));
    }
    let parts: Vec<&str> = key.split('+').collect();
    let bare = parts.last().copied().unwrap_or_default();
    let printable = bare.chars().count() == 1 || bare == "space" || bare == "plus";
    let modified = parts.contains(&"mod") || parts.contains(&"alt");
    if !printable || modified {
        return None;
    }
    let outside_text = command(id).is_some_and(|c| c.outside_text);
    (!outside_text)
        .then(|| "This shortcut works while typing, so it needs Ctrl, Cmd or Alt".to_string())
}

pub(super) fn clashes(id: &str, other: &Command, key: &str) -> bool {
    let cur = command(id);
    let both_fixed = other.fixed && cur.is_some_and(|c| c.fixed);
    let own_lists = other.outside_text && cur.is_some_and(|c| c.outside_text) && key == "mod+a";
    other.id != id && !both_fixed && !own_lists
}

fn gpui_key(key: &str) -> String {
    key.split('+')
        .map(|p| match p {
            "mod" => "ctrl",
            "plus" => "+",
            p => p,
        })
        .collect::<Vec<_>>()
        .join("-")
}

#[must_use]
pub fn page_commands(page: &str) -> Vec<(&'static str, &'static str)> {
    COMMANDS
        .iter()
        .filter(|c| c.page == page && c.action.is_some())
        .map(|c| (c.id, c.title))
        .collect()
}

#[must_use]
pub fn command_action(id: &str) -> Option<Box<dyn Action>> {
    command(id).and_then(|c| c.action).map(|f| f())
}

struct KitKeys(Vec<KeyBinding>);
impl Global for KitKeys {}

pub fn bind_keys(core: &Core, cx: &mut App) {
    let overrides = load(core);
    if !cx.has_global::<KitKeys>() {
        let kit = cx.key_bindings().borrow().bindings().cloned().collect();
        cx.set_global(KitKeys(kit));
    }
    let kit = cx.global::<KitKeys>().0.clone();
    cx.clear_key_bindings();
    cx.bind_keys(kit);
    cx.bind_keys([
        KeyBinding::new("tab", actions::FocusNext, None),
        KeyBinding::new("shift-tab", actions::FocusPrev, None),
        KeyBinding::new("ctrl-q", actions::Quit, None),
        KeyBinding::new("super-q", actions::Quit, None),
        KeyBinding::new("tab", NoAction, Some("Terminal")),
        KeyBinding::new("shift-tab", NoAction, Some("Terminal")),
        KeyBinding::new("tab", NoAction, Some("WebPage")),
        KeyBinding::new("shift-tab", NoAction, Some("WebPage")),
        KeyBinding::new("ctrl-a", NoAction, Some("WebPage")),
        KeyBinding::new("escape", NoAction, Some("WebPage")),
    ]);
    let terminal = KeyBindingContextPredicate::parse("Terminal")
        .ok()
        .map(Rc::new);
    let mut bindings = Vec::new();
    for c in COMMANDS {
        let Some(make) = c.action else { continue };
        for key in keys_for(&overrides, c.id) {
            let k = gpui_key(&key);
            match KeyBinding::load(&k, make(), None, false, None, cx) {
                Ok(binding) => bindings.push(binding),
                Err(e) => log::warn!(
                    key:%, command:% = c.id, error:% = e;
                    "could not bind {{key}} to {{command}}: {{error}}"
                ),
            }
            if !SKIP_SHELL.contains(&c.id)
                && let Ok(binding) =
                    KeyBinding::load(&k, Box::new(NoAction), terminal.clone(), false, None, cx)
            {
                bindings.push(binding);
            }
        }
    }
    cx.bind_keys(bindings);
    cx.bind_keys(patchwork_ui::editor::bindings());
    cx.bind_keys(patchwork_ui::text::selection::bindings());
}
