//! The app's actions, which the keys are bound to and the menus and pages send, and the
//! window's title.

use std::sync::OnceLock;

use gpui::actions;

actions!(
    patchwork,
    [
        FocusNext,
        FocusPrev,
        Quit,
        TogglePalette,
        NewChat,
        FindInChat,
        ChatOutline,
        SwitchModel,
        PromptHistory,
        PreviousTurn,
        NextTurn,
        ToggleVoice,
        CloseChatTab,
        OpenSettings,
        ShowOrchestrator,
        ShowTasks,
        ShowChanges,
        ShowArchived,
        ToggleTerminal,
        NewTerminal,
        TogglePanel,
        ToggleOutput,
        ToggleFocusMode,
        OpenGitLog,
        SwitchBranch,
        DeleteChat,
        GoBack,
        GoForward,
        NextAttentionChat,
        AttentionInbox,
        SplitPaneRight,
        SplitPaneDown,
        FocusPaneLeft,
        FocusPaneRight,
        FocusPaneUp,
        FocusPaneDown,
        FocusPane1,
        FocusPane2,
        FocusPane3,
        FocusPane4,
        NextTab,
        PrevTab,
        ReopenTab,
        MoveTabLeft,
        MoveTabRight,
        MoveTabUp,
        MoveTabDown,
        SwapPaneLeft,
        SwapPaneRight,
        SwapPaneUp,
        SwapPaneDown,
        WidenPane,
        NarrowPane,
        HeightenPane,
        ShortenPane,
        MaximizePane
    ]
);

/// The app's name, without any instance label.
pub const APP_NAME: &str = "Patchwork";

/// The environment variable that labels a temporary or isolated instance.
///
/// `_tools/isolated-run.sh` sets it, so a test window is never mistaken for the installed app.
pub const INSTANCE_LABEL_VAR: &str = "PATCHWORK_INSTANCE_LABEL";

/// What marks this instance apart from the installed app, if anything.
///
/// The label from [`INSTANCE_LABEL_VAR`] when it is set, otherwise "dev" on a debug build.
#[must_use]
pub fn instance_label() -> Option<&'static str> {
    static LABEL: OnceLock<Option<String>> = OnceLock::new();
    LABEL
        .get_or_init(|| {
            std::env::var(INSTANCE_LABEL_VAR)
                .ok()
                .map(|label| label.trim().to_owned())
                .filter(|label| !label.is_empty())
                .or_else(|| cfg!(debug_assertions).then(|| "dev".to_owned()))
        })
        .as_deref()
}

/// The window's title: the app's name, followed by the instance label when there is one.
#[must_use]
pub fn app_title() -> &'static str {
    static TITLE: OnceLock<String> = OnceLock::new();
    TITLE.get_or_init(|| match instance_label() {
        Some(label) => format!("{APP_NAME} ({label})"),
        None => APP_NAME.to_owned(),
    })
}
