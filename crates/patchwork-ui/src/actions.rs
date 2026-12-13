//! The app's actions, which the keys are bound to and the menus and pages send, and the
//! window's title.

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

/// The window's title, marked on debug builds so they are not mistaken for the installed app.
pub const APP_TITLE: &str = if cfg!(debug_assertions) {
    "Patchwork (dev)"
} else {
    "Patchwork"
};
