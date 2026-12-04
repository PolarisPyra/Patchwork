//! The composer's menus (`AddContext`, `EffortPicker`, `CompactPicker`, `AccessPicker`,
//! `AgentPicker`, `ProjectSelector`): what each offers. Each opens up from its button in
//! gpui-kit's menu.

// Rust guideline compliant 2026-11-28

use gpui::component::kbd::Kbd;
use gpui::{AnyElement, App, Keystroke, SharedString, Window, div, prelude::*, px};
use patchwork_client::local::core::extensions::agents::Agent;
use patchwork_model::provider::AgentKind;
use patchwork_model::chats::AccessMode;

use super::{Composer, Picks};
use patchwork_design_theme::icons::IconName;
use patchwork_design_theme::{Theme, fs_xs};
use patchwork_design_theme::text::{effort_label, format_tokens};

use patchwork_design_theme::Choice;

/// The chips that open a menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Menu {
    Model,
    Effort,
    Compact,
    Access,
    Agent,
    /// The Claude account the chat runs on.
    Account,
    /// The project the chats a request starts on the Orchestrator page go in.
    Project,
    /// Queue or steer, beside the send button while a turn runs.
    Send,
    /// The "+" in the footer: attaching files or a folder, starting a mention or an action, and
    /// the Markdown to put around the selection or at the start of the line.
    Attach,
}

/// What a menu row does when picked.
#[derive(Clone)]
pub enum Pick {
    Model(AgentKind, Option<String>),
    Effort(Option<String>),
    Compact(Option<u64>),
    CompactNow,
    Access(AccessMode),
    Role(Option<String>),
    /// The Claude account, by its id; None is Claude Code's own.
    Account(Option<String>),
    /// Shares the chat with that account.
    Invite(Option<String>),
    /// Whether the next send while a turn runs queues.
    SendMode(bool),
    /// The project for the chats a request starts, or none.
    Project(Option<String>),
    /// Opens the file picker for files, or for a folder when true.
    Attach(bool),
    /// The marks to put before and after the selection; with nothing after, the mark starts the
    /// line.
    Format(&'static str, &'static str),
    /// Text to type at the caret, as the "@" that starts a mention.
    Insert(&'static str),
}

/// Context sizes to compact at, each twice the one before; 0 leaves it to the agent.
const WINDOWS: [u64; 5] = [128_000, 200_000, 256_000, 512_000, 0];

/// The "+" menu's attach rows: whether it picks a folder, its label, and its icon.
const ATTACH: [(bool, &str, IconName); 2] = [
    (false, "Files", IconName::Paperclip),
    (true, "Folder", IconName::Folder),
];

/// The "+" menu's rows that start a menu in the editor: the text they type, their label, and the
/// glyph drawn in the icon's place, as the web's `At` and `Command` icons are not in the set.
const SIGILS: [(&str, &str); 2] = [("@", "Mentions"), ("/", "Actions")];

/// The format rows: label, icon, the marks put before and after the selection, and the keys that
/// do the same in the editor (`secondary` is Cmd on macOS and Ctrl elsewhere).
const FORMATS: [(&str, IconName, &str, &str, Option<&str>); 7] = [
    ("Bold", IconName::TextB, "**", "**", Some("secondary-b")),
    (
        "Italic",
        IconName::TextItalic,
        "*",
        "*",
        Some("secondary-i"),
    ),
    (
        "Strikethrough",
        IconName::TextStrikethrough,
        "~~",
        "~~",
        None,
    ),
    ("Inline code", IconName::Code, "`", "`", None),
    ("Code block", IconName::CodeBlock, "```\n", "\n```", None),
    ("Bulleted list", IconName::ListBullets, "- ", "", None),
    ("Numbered list", IconName::ListNumbers, "1. ", "", None),
];

#[must_use]
pub fn compact_label(window: u64) -> String {
    if window == 0 {
        "When full".into()
    } else {
        format_tokens(window)
    }
}

/// The agents a chat can be in the role of, once read for the open menu.
pub enum Roles {
    Loading,
    Loaded(Vec<Agent>),
}

/// A row's body: `lead` in the icon's place, muted, before `label`, and `hint` muted at the end.
fn lead_body(
    lead: &'static str,
    label: &'static str,
    hint: Option<&'static str>,
    t: &Theme,
) -> impl Fn(&mut Window, &mut App) -> AnyElement + 'static {
    let (muted, subtle) = (t.text_muted, t.text_subtle);
    move |_, _| {
        div()
            .flex()
            .items_center()
            .gap_2()
            .w_full()
            .child(
                div()
                    .w_3p5()
                    .flex()
                    .justify_center()
                    .text_color(muted)
                    .child(lead),
            )
            .child(label)
            .when_some(hint, |d, hint| {
                d.child(div().flex_1())
                    .child(div().text_size(px(fs_xs())).text_color(subtle).child(hint))
            })
            .into_any_element()
    }
}

/// A row's body: `label`, and `keys` at the row's end drawn as the kit menu draws a shortcut, in
/// the platform's own notation.
fn keys_body(
    label: &'static str,
    keys: &'static str,
) -> impl Fn(&mut Window, &mut App) -> AnyElement + 'static {
    move |_, cx| {
        let keys = Keystroke::parse_with_os(keys, cx.platform_info().os).ok();
        div()
            .flex()
            .items_center()
            .gap_2()
            .w_full()
            .child(label)
            .child(div().flex_1())
            .children(keys.map(|keys| {
                Kbd::new(keys)
                    .p_0()
                    .border_0()
                    .bg(gpui::transparent_white())
            }))
            .into_any_element()
    }
}

/// A row's body: `label`, and `hint` muted at the row's end.
fn hint_body(
    label: &'static str,
    hint: &'static str,
    t: &Theme,
) -> impl Fn(&mut Window, &mut App) -> AnyElement + 'static {
    let subtle = t.text_subtle;
    move |_, _| {
        div()
            .flex()
            .items_center()
            .gap_2()
            .w_full()
            .child(label)
            .child(div().flex_1())
            .child(div().text_size(px(fs_xs())).text_color(subtle).child(hint))
            .into_any_element()
    }
}

impl Composer {
    /// A row that applies `pick` when picked.
    pub(super) fn pick_row(
        &self,
        pick: Pick,
        label: impl Into<SharedString>,
        cx: &Context<Self>,
    ) -> Choice {
        let composer = cx.entity().downgrade();
        Choice::new(label, move |window, cx| {
            let _ = composer.update(cx, |c, cx| c.apply(pick.clone(), window, cx));
        })
    }

    /// The rows of the open menu, in order.
    pub(super) fn rows(
        &self,
        menu: Menu,
        picks: &Picks,
        can_compact: bool,
        t: &Theme,
        cx: &Context<Self>,
    ) -> Vec<Choice> {
        let row = |pick: Pick, label: String, checked: bool| {
            self.pick_row(pick, label, cx).radio(checked)
        };
        match menu {
            Menu::Model | Menu::Project | Menu::Agent | Menu::Access | Menu::Account => Vec::new(),
            Menu::Attach => {
                let attach = ATTACH
                    .iter()
                    .enumerate()
                    .map(|(i, &(folder, label, name))| {
                        let row = self.pick_row(Pick::Attach(folder), label, cx).icon(name);
                        if i == 0 {
                            row.heading("Add context")
                                .body(hint_body(label, "attach", t))
                        } else {
                            row
                        }
                    });
                let sigils = SIGILS.iter().map(|&(sigil, label)| {
                    self.pick_row(Pick::Insert(sigil), label, cx)
                        .body(lead_body(sigil, label, None, t))
                });
                let formats =
                    FORMATS
                        .iter()
                        .enumerate()
                        .map(|(i, &(label, name, before, after, keys))| {
                            let row = self
                                .pick_row(Pick::Format(before, after), label, cx)
                                .icon(name);
                            let row = match keys {
                                Some(keys) => row.body(keys_body(label, keys)),
                                None => row,
                            };
                            if i == 0 {
                                row.separated().heading("Format")
                            } else {
                                row
                            }
                        });
                attach.chain(sigils).chain(formats).collect()
            }
            Menu::Effort => {
                let levels = picks
                    .agent
                    .model_efforts(picks.model.as_deref(), self.models_of(picks.agent));
                let current = picks.effort.as_ref().filter(|e| levels.contains(e));
                std::iter::once(row(Pick::Effort(None), "Auto".into(), current.is_none()))
                    .chain(levels.iter().map(|e| {
                        row(
                            Pick::Effort(Some(e.clone())),
                            effort_label(e),
                            current == Some(e),
                        )
                    }))
                    .collect()
            }
            Menu::Compact => {
                let mut rows: Vec<Choice> = std::iter::once(row(
                    Pick::Compact(None),
                    format!("Default ({})", compact_label(picks.fallback_window)),
                    picks.compact.is_none(),
                ))
                .chain(WINDOWS.iter().map(|&w| {
                    row(
                        Pick::Compact(Some(w)),
                        compact_label(w),
                        picks.compact == Some(w),
                    )
                }))
                .collect();
                if can_compact {
                    rows.push(row(Pick::CompactNow, "Compact now".into(), false).separated());
                }
                rows
            }
            Menu::Send => {
                let queue_next = self.queues;
                let subtle = t.text_subtle;
                let mode = |queue: bool, label: &'static str, description: &'static str| {
                    self.pick_row(Pick::SendMode(queue), label, cx)
                        .radio(queue == queue_next)
                        .body(move |_, _| {
                            div()
                                .flex()
                                .flex_col()
                                .items_start()
                                .gap_0p5()
                                .min_w_48()
                                .child(label)
                                .child(
                                    div()
                                        .text_size(px(fs_xs()))
                                        .text_color(subtle)
                                        .child(description),
                                )
                                .into_any_element()
                        })
                };
                vec![
                    mode(
                        false,
                        "Steer current turn",
                        "Send the next message into the active turn",
                    ),
                    mode(
                        true,
                        "Queue for next turn",
                        "Wait until the active turn finishes",
                    ),
                ]
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{FORMATS, compact_label};
    use gpui::component::kbd::Kbd;
    use gpui::{Keystroke, OperatingSystem};

    #[test]
    fn format_keys_parse_on_every_desktop() {
        for os in [
            OperatingSystem::Mac,
            OperatingSystem::Linux,
            OperatingSystem::Windows,
        ] {
            for (label, _, _, _, keys) in FORMATS {
                if let Some(keys) = keys {
                    assert!(
                        Keystroke::parse_with_os(keys, os).is_ok(),
                        "{label}: {keys} on {os:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn format_keys_are_cmd_on_mac_and_ctrl_elsewhere() {
        let mac = Keystroke::parse_with_os("secondary-b", OperatingSystem::Mac).expect("parses");
        assert!(mac.modifiers.platform && !mac.modifiers.control);
        let linux =
            Keystroke::parse_with_os("secondary-b", OperatingSystem::Linux).expect("parses");
        assert!(linux.modifiers.control && !linux.modifiers.platform);
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn bold_shows_as_ctrl_b() {
        let bold = Keystroke::parse_with_os("secondary-b", OperatingSystem::Linux).expect("parses");
        assert_eq!(Kbd::format(&bold), "Ctrl+B");
    }

    #[test]
    fn compact_at_zero_is_when_full() {
        assert_eq!(compact_label(0), "When full");
        assert_ne!(compact_label(200_000), "When full");
    }
}
