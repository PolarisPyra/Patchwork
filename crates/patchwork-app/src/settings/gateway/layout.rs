//! The pane itself: the general rows, a tile per chat app, and the pairings, or the page of
//! the chat app that is open.

use patchwork_ui::logos::platform_logo;
use std::collections::HashSet;

use gpui::{AnyElement, Window, div, prelude::*, px};
use patchwork_ui::fs_xs;
use patchwork_ui::icons::{IconName, icon};
use patchwork_client::local::core::gateway::{Platform, Status};

use super::general::general;
use super::paired::paired;
use super::platform::page;
use crate::settings::SettingsDialog;
use crate::settings::controls::{Section, alert, example, tile, tile_grid, token_row};
use patchwork_ui::theme;

/// How the personalities folder is laid out: one Markdown file per personality, named like it,
/// holding how it talks.
const PERSONALITIES_EXAMPLE: &str = "personalities/
├── Butler.md
└── Pirate.md

Pirate.md
Talk like a ship's first mate reporting to the captain: salty, cheerful
and short, with a little nautical slang (\"aye\", \"the hold\", \"smooth
sailing\"). Keep it readable: the slang never hides a file name, a
number or what is broken.";

/// One tile per chat app, with a dot for each one that is on; a click opens its settings.
fn tiles(d: &SettingsDialog, cx: &mut Context<SettingsDialog>) -> AnyElement {
    let t = *theme(cx);
    let gateway = &d.settings.gateway;
    let tiles = Platform::ALL.map(|platform| {
        let (id, label) = (platform.id(), platform.label());
        let enabled = gateway.platform(platform).enabled;
        let status = d
            .gateway
            .statuses
            .get(&platform)
            .cloned()
            .unwrap_or_default();
        let (state, dot) = match status {
            _ if !enabled => ("off", None),
            Status::Off => ("on", Some(t.border_strong)),
            Status::Locked => ("waiting for the vault", Some(t.border_strong)),
            Status::Connecting => ("connecting", Some(t.warning)),
            Status::Connected(_) => ("connected", Some(t.success)),
            Status::Error(_) => ("failed", Some(t.danger)),
        };
        let open = d.gateway.selected == Some(platform);
        tile(format!("gw-tile-{id}"), format!("{label}, {state}"))
            .aria_expanded(open)
            .border_color(if open { t.accent } else { t.border })
            .bg(t.bg_panel)
            .text_color(t.text)
            .children(dot.map(|dot| {
                div()
                    .absolute()
                    .top(px(8.))
                    .right(px(8.))
                    .size_2()
                    .rounded_full()
                    .bg(dot)
            }))
            .child(platform_logo(platform, 22.))
            .child(div().max_w_full().truncate().child(label))
            .on_click(cx.listener(move |d, _, _, cx| {
                d.gateway.selected = Some(platform);
                cx.notify();
            }))
    });
    tile_grid("Chat apps").children(tiles).into_any_element()
}

pub fn render(
    d: &mut SettingsDialog,
    window: &mut Window,
    cx: &mut Context<SettingsDialog>,
) -> AnyElement {
    let t = *theme(cx);
    if d.gateway.saved.is_none() {
        d.gateway.saved = Some(HashSet::new());
        d.read_credentials(cx);
    }
    if !d.gateway.polling {
        d.poll_gateway(cx);
    }
    if let Some(each) = d.gateway.selected {
        return page(d, each, window, cx);
    }
    let rows = general(d, window, cx);
    let apps = tiles(d, cx);
    let people = paired(d, cx);
    div()
        .flex()
        .flex_col()
        .children(
            d.gateway
                .error
                .clone()
                .map(|e| alert("gw-error", e).pt_0().pb_3()),
        )
        .child(Section::new("Chats from chat apps").children(rows))
        .child(Section::new("Chat apps").bare().child(apps))
        .child(Section::new("Pairings").bare().child(people))
        .child(Section::new("Personalities").child({
            let dir = d.core.personalities_dir().clone();
            let open = dir.clone();
            token_row("Folder", &t)
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(px(fs_xs()))
                        .text_color(t.text_muted)
                        .child(dir.display().to_string()),
                )
                .child(
                    patchwork_ui::action_button("personalities-open")
                        .accessibility_label("Open folder")
                        .child(icon(IconName::FolderSimple, 16.))
                        .child("Open")
                        .on_click(cx.listener(move |d, _, _, cx| d.open_folder(open.clone(), cx))),
                )
        }))
        .child(example(PERSONALITIES_EXAMPLE, &t).mt(px(-20.)))
        .into_any_element()
}
