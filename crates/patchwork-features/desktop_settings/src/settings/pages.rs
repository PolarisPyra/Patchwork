//! The pages of Settings, in the order the list shows them, with the words the search finds on
//! each and where the ids of the old panes land.

// Rust guideline compliant 2026-10-09

use patchwork_design_theme::icons::IconName;

/// One page: its id, the group it is listed under, its name, its icons, the line under its
/// title, and the settings on it the search can find.
pub(super) struct Page {
    pub(super) id: &'static str,
    pub(super) group: &'static str,
    pub(super) label: &'static str,
    pub(super) icon: IconName,
    /// The filled icon shown while the page is open; the plain one when there is no filled one.
    pub(super) icon_on: IconName,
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
        icon: IconName::GearSix,
        icon_on: IconName::GearSixFill,
        words: &[
            "New chats",
            "Default agent",
            "Open tasks in",
            "Transcript",
            "Show thoughts",
            "Click answers twice to send",
            "Enter steers a running reply",
            "Granular chats",
            "Agents can start and message chats",
            "Stop agent after 200 tool steps",
            "Token limit per turn",
            "Resume interrupted replies at launch",
            "Terminal",
            "Starting folder",
            "Inherit environment",
            "UTF-8 locale",
            "Environment variables",
            "Terminal text",
            "Font size",
            "Font weight",
            "Bold font weight",
            "Line height",
            "Letter spacing",
            "Cursor",
            "Cursor blinking",
            "Cursor width",
            "Minimum contrast ratio",
            "Bold text in bright colors",
            "Terminal behavior",
            "Scrollback",
            "Copy on selection",
            "Right click",
            "Alt-click moves the cursor",
            "Option is Meta",
            "Smooth scrolling",
            "Scroll speed",
            "Fast scroll speed",
        ],
    },
    Page {
        id: "appearance",
        group: "App",
        label: "Appearance",
        icon: IconName::Palette,
        icon_on: IconName::PaletteFill,
        words: &[
            "Mode",
            "Accent",
            "Light palette",
            "Dark palette",
            "Palette",
            "Switch with",
            "Generate with",
            "Orchestrator theme",
            "Chat theme",
            "Interface",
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
        icon: IconName::Keyboard,
        icon_on: IconName::KeyboardFill,
        words: &["Keyboard shortcuts", "Reset all"],
    },
    Page {
        id: "notifications",
        group: "App",
        label: "Notifications",
        icon: IconName::Bell,
        icon_on: IconName::Bell,
        words: &[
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
    Page {
        id: "providers",
        group: "Agents",
        label: "Providers",
        icon: IconName::Sparkle,
        icon_on: IconName::SparkleFill,
        words: &[
            "Agent CLIs",
            "API providers",
            "Vision model",
            "Add a provider",
            "Local providers",
        ],
    },
    Page {
        id: "permissions",
        group: "Agents",
        label: "Permissions",
        icon: IconName::ShieldCheck,
        icon_on: IconName::ShieldCheckFill,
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
        icon: IconName::Robot,
        icon_on: IconName::RobotFill,
        words: &["Custom agents", "New agent"],
    },
    Page {
        id: "skills",
        group: "Agents",
        label: "Skills",
        icon: IconName::MagicWand,
        icon_on: IconName::MagicWandFill,
        words: &["Skills", "SKILL.md"],
    },
    Page {
        id: "hooks",
        group: "Agents",
        label: "Hooks",
        icon: IconName::Wrench,
        icon_on: IconName::WrenchFill,
        words: &["Hooks"],
    },
    Page {
        id: "mcp",
        group: "Agents",
        label: "MCP",
        icon: IconName::PlugsConnected,
        icon_on: IconName::PlugsConnectedFill,
        words: &["MCP servers"],
    },
    Page {
        id: "projects",
        group: "Workspace",
        label: "Projects",
        icon: IconName::FolderSimple,
        icon_on: IconName::FolderSimpleFill,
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
        icon: IconName::Clock,
        icon_on: IconName::ClockFill,
        words: &["Scheduled tasks", "Weekly report"],
    },
    Page {
        id: "devices",
        group: "Workspace",
        label: "Devices",
        icon: IconName::Devices,
        icon_on: IconName::DevicesFill,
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
        icon: IconName::HardDrives,
        icon_on: IconName::HardDrivesFill,
        words: &["SSH hosts"],
    },
    Page {
        id: "chat-apps",
        group: "Workspace",
        label: "Chat apps",
        icon: IconName::Chats,
        icon_on: IconName::ChatsFill,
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
        icon: IconName::ChartBar,
        icon_on: IconName::ChartBarFill,
        words: &[
            "Ask before resuming a large task",
            "Generate chat and task titles",
            "Only local models write titles",
            "Show token counts",
            "Warn above",
            "Write titles with",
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
        icon: IconName::Fingerprint,
        icon_on: IconName::FingerprintFill,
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
        icon: IconName::FileText,
        icon_on: IconName::FileTextFill,
        words: &["Log levels", "Open logs in chat menus", "Log folder"],
    },
    Page {
        id: "about",
        group: "Data",
        label: "About",
        icon: IconName::ArrowCircleUp,
        icon_on: IconName::ArrowCircleUpFill,
        words: &[
            "Version",
            "Platform",
            "Data folder",
            "Updates",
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
    ("terminal", "general", Some("Terminal")),
    ("themes", "appearance", None),
    ("code-theme", "appearance", None),
    (
        "orchestrator-background",
        "appearance",
        Some("Orchestrator theme"),
    ),
    ("chat-background", "appearance", Some("Chat theme")),
    ("interface", "appearance", Some("Interface")),
    ("tokens", "usage", None),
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
