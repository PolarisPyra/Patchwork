//! The pages of Settings, in the order the list shows them, with the words the search finds on
//! each and where the ids of the old panes land.

use patchwork_ui::icons::IconName;

#[derive(Clone, Copy)]
pub(super) enum Glyph {
    Pool(IconName),
}

impl From<Glyph> for quilt::Icon {
    fn from(glyph: Glyph) -> Self {
        match glyph {
            Glyph::Pool(name) => name.into(),
        }
    }
}

/// One page: its id, the group it is listed under, its name, its icons, the line under its
/// title, and the settings on it the search can find.
pub(super) struct Page {
    pub(super) id: &'static str,
    pub(super) group: &'static str,
    pub(super) label: &'static str,
    pub(super) icon: Glyph,
    /// The names of the rows and sections on the page. Each is a row's or heading's title as the
    /// page draws it, so a search result can scroll to it and light it.
    pub(super) words: &'static [&'static str],
}

/// Every page, grouped as the list shows them.
pub(super) const PAGES: &[Page] = &[
    Page {
        id: "general",
        group: "App",
        label: "General",
        icon: Glyph::Pool(IconName::GearSix),
        words: &[
            "Window",
            "Close to systray",
            "New chats",
            "Default agent",
            "Open tasks in",
            "Transcript",
            "Show thoughts",
            "Click answers twice to send",
            "Enter steers a running reply",
            "Granular chats",
            "Agents can start and message chats",
            "Tool step limit",
            "Token limit per turn",
            "Reply idle timeout",
            "Resume interrupted replies at launch",
        ],
    },
    Page {
        id: "terminal",
        group: "App",
        label: "Terminal",
        icon: Glyph::Pool(IconName::TerminalWindow),
        words: &[
            "Reset to defaults",
            "Shell",
            "Starting folder",
            "Environment variables",
            "Text",
            "Font size",
            "Line height",
            "Cursor",
            "Behavior",
            "Scrollback",
            "Copy on selection",
            "Right click",
            "Advanced",
            "Inherit environment",
            "UTF-8 locale",
            "Font weight",
            "Cursor width",
            "Contrast",
            "Alt-click moves the cursor",
            "Scroll speed",
        ],
    },
    Page {
        id: "appearance",
        group: "App",
        label: "Appearance",
        icon: Glyph::Pool(IconName::Palette),
        words: &[
            "Mode",
            "Accent",
            "Light palette",
            "Dark palette",
            "Palette",
            "Switch with",
            "Generate with",
            "Board theme",
            "Chat theme",
            "Interface",
            "Font",
            "Density",
            "Text size",
            "Reduce motion",
            "Blinking cursor",
            "Sync backgrounds",
            "App icon",
        ],
    },
    Page {
        id: "shortcuts",
        group: "App",
        label: "Shortcuts",
        icon: Glyph::Pool(IconName::Keyboard),
        words: &["Keyboard shortcuts", "Reset all"],
    },
    Page {
        id: "notifications",
        group: "App",
        label: "Notifications",
        icon: Glyph::Pool(IconName::Bell),
        words: &[
            "Desktop previews",
            "Asks something",
            "Finished",
            "Goal met",
            "Failed",
            "Usage runs out",
            "Update available",
            "Send to chat apps",
            "Away after",
            "Muted",
        ],
    },
    #[cfg(feature = "voice")]
    Page {
        id: "voice",
        group: "App",
        label: "Voice",
        icon: Glyph::Pool(IconName::Microphone),
        words: &[
            "Reply voice",
            "Voice",
            "Download voice packs",
            "Playback",
            "Speed",
            "Volume",
            "Speakers",
            "Read replies to typed messages aloud",
            "Conversation",
            "Microphone",
            "Send after a pause of",
            "Reduce background noise",
            "Keep listening after each reply",
            "Offline conversations",
            "Models",
            "Kokoro voices",
            "Speech recognition",
        ],
    },
    Page {
        id: "providers",
        group: "Agents",
        label: "Providers",
        icon: Glyph::Pool(IconName::Sparkle),
        words: &[
            "Agent CLIs",
            "API providers",
            "Add a provider",
            "Local providers",
        ],
    },
    Page {
        id: "models",
        group: "Agents",
        label: "Models",
        icon: Glyph::Pool(IconName::Cube),
        words: &[
            "Defaults for new chats and tasks",
            "Default provider",
            "Default model",
            "Default effort",
            "Models per provider",
            "Models for new tasks",
            "Titles",
            "Generate chat and task titles",
            "Write titles with",
            "Only local models write titles",
            "Handoffs",
            "Write handoffs with",
            "Only local models write handoffs",
            "Vision",
            "Vision model",
        ],
    },
    Page {
        id: "permissions",
        group: "Agents",
        label: "Permissions",
        icon: Glyph::Pool(IconName::ShieldCheck),
        words: &[
            "Rules",
            "Let the agent use the screen",
            "Let the agent see the screen",
            "Restore defaults",
        ],
    },
    Page {
        id: "agents",
        group: "Agents",
        label: "Agents",
        icon: Glyph::Pool(IconName::Robot),
        words: &["Custom agents", "New agent"],
    },
    Page {
        id: "skills",
        group: "Agents",
        label: "Skills",
        icon: Glyph::Pool(IconName::MagicWand),
        words: &["Skills", "SKILL.md"],
    },
    Page {
        id: "hooks",
        group: "Agents",
        label: "Hooks",
        icon: Glyph::Pool(IconName::Wrench),
        words: &["Hooks"],
    },
    Page {
        id: "mcp",
        group: "Agents",
        label: "MCP",
        icon: Glyph::Pool(IconName::PlugsConnected),
        words: &["MCP servers"],
    },
    Page {
        id: "projects",
        group: "Workspace",
        label: "Projects",
        icon: Glyph::Pool(IconName::FolderSimple),
        words: &[
            "Imports",
            "Run checks after every task",
            "Worktrees",
            "Give tasks their own worktree",
            "Fork into a new worktree",
            "Delete with deleted tasks",
            "Delete merged",
            "Delete inactive",
            "Delete archived",
            "Delete unchanged",
            "Keep when",
        ],
    },
    Page {
        id: "scheduled",
        group: "Workspace",
        label: "Scheduled",
        icon: Glyph::Pool(IconName::Clock),
        words: &["Scheduled tasks", "Weekly report"],
    },
    Page {
        id: "devices",
        group: "Workspace",
        label: "Devices",
        icon: Glyph::Pool(IconName::Devices),
        words: &[
            "This computer",
            "Address",
            "Token",
            "Let devices on my network connect",
            "Pair a device",
            "Paired devices",
        ],
    },
    Page {
        id: "ssh",
        group: "Workspace",
        label: "SSH hosts",
        icon: Glyph::Pool(IconName::HardDrives),
        words: &["SSH hosts"],
    },
    Page {
        id: "chat-apps",
        group: "Workspace",
        label: "Chat apps",
        icon: Glyph::Pool(IconName::Chats),
        words: &[
            "Access",
            "Telegram",
            "Discord",
            "Slack",
            "Matrix",
            "Mattermost",
            "Signal",
            "QQ",
            "Pairings",
        ],
    },
    Page {
        id: "usage",
        group: "Data",
        label: "Usage",
        icon: Glyph::Pool(IconName::ChartBar),
        words: &[
            "Saving tokens",
            "Show token counts",
            "Warn above",
            "Compacting",
            "Costs",
            "Spend",
            "Today",
            "Daily average",
            "All time",
            "Last 30 days",
            "This month",
            "By day",
            "By provider",
            "By model",
            "By project",
            "Most expensive chats",
            "By source",
            "Subagents",
            "Saved by cache",
            "Export CSV",
        ],
    },
    Page {
        id: "vault",
        group: "Data",
        label: "Vault",
        icon: Glyph::Pool(IconName::Fingerprint),
        words: &[
            "Protected by",
            "New password",
            "Saved secrets",
            "Old copies",
        ],
    },
    Page {
        id: "logs",
        group: "Data",
        label: "Logs",
        icon: Glyph::Pool(IconName::FileText),
        words: &["Log levels", "Open logs in chat menus", "Log folder"],
    },
    Page {
        id: "about",
        group: "Data",
        label: "About",
        icon: Glyph::Pool(IconName::ArrowCircleUp),
        words: &[
            "Version",
            "Platform",
            "Data folder",
            "Health",
            "Database",
            "Updates",
            "Update channel",
            "Check for updates every",
            "Release notes",
        ],
    },
];

/// Where the ids of the panes before the redesign land: the page, and the section on it to
/// scroll to when the pane became one section of a larger page. Callers outside Settings, and
/// the agent's `open_settings` tool, still pass these.
const OLD_IDS: &[(&str, &str, Option<&str>)] = &[
    ("chat", "general", None),
    ("themes", "appearance", None),
    ("code-theme", "appearance", None),
    ("orchestrator-background", "appearance", Some("Board theme")),
    ("chat-background", "appearance", Some("Chat theme")),
    ("interface", "appearance", Some("Interface")),
    ("tokens", "usage", None),
    ("titles", "models", Some("Titles")),
    ("handoffs", "models", Some("Handoffs")),
    ("vision", "models", Some("Vision")),
    ("costs", "usage", Some("Costs")),
    ("extensions", "agents", None),
    ("worktrees", "projects", Some("Worktrees")),
    ("updates", "about", Some("Updates")),
    ("security", "vault", None),
    ("gateway", "chat-apps", None),
];

/// The page with the id `id`.
pub(super) fn page(id: &str) -> Option<&'static Page> {
    PAGES.iter().find(|p| p.id == id)
}

/// The page `id` names, by its own id or an old pane's, with the section to scroll to; None
/// when it names neither.
pub(super) fn resolve(id: &str) -> Option<(&'static Page, Option<&'static str>)> {
    if let Some(page) = page(id) {
        return Some((page, None));
    }
    let &(_, to, section) = OLD_IDS.iter().find(|(old, _, _)| *old == id)?;
    Some((page(to)?, section))
}

pub(super) fn search_term(query: &str) -> &str {
    match query {
        "hotkeys" | "hotkey" | "keybindings" | "key bindings" | "keybinds" => "shortcuts",
        "light mode" | "dark mode" | "system theme" => "mode",
        "compact" | "roomy" | "comfortable" | "ui spacing" => "density",
        "typeface" | "ui font" | "font family" => "font",
        "ui size" | "zoom" | "ui scale" | "ui font size" => "text size",
        "animation" | "animations" | "reduced motion" => "reduce motion",
        "caret" | "cursor blink" => "blinking cursor",
        "colour" | "color" | "accent color" | "accent colour" => "accent",
        "mic" | "audio input" | "recording device" => "microphone",
        "dictation" | "speech to text" | "stt" => "speech recognition",
        "text to speech" | "tts" => "reply voice",
        "noise suppression" | "noise cancellation" => "reduce background noise",
        "alerts" | "desktop notifications" => "notifications",
        "billing" | "spending" | "pricing" => "costs",
        "tokens" | "token usage" => "token counts",
        "scheduled tasks" | "automation" | "cron" => "scheduled",
        "mobile" | "android" | "pair phone" => "pair a device",
        "env" | "env vars" => "environment variables",
        "terminal history" => "scrollback",
        "fast scroll" | "fast scroll speed" | "mouse wheel" => "scroll speed",
        "bold font weight" | "font weight bold" => "font weight",
        "minimum contrast ratio" | "bright colors" | "bold text in bright colors" => "contrast",
        "cursor blinking" | "cursor style" => "cursor",
        "shell" | "console" => "terminal",
        "title model" | "commit message model" => "write titles with",
        "handoff" | "handoff model" | "summary model" | "chat summary" => "write handoffs with",
        "image model" | "images" => "vision model",
        "default model" | "model for new tasks" => "models for new tasks",
        "approvals" | "sandbox" => "permissions",
        "reasoning" | "thinking" => "show thoughts",
        "recovery" | "auto resume" => "resume interrupted replies",
        "systray" | "tray" | "system tray" | "minimize to tray" => "close to systray",
        _ => query,
    }
}
