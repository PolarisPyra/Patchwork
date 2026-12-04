//! Settings → Providers → Claude Desktop windows: the windows that can join shared chats.

use gpui::{SharedString, div, prelude::*, px};
use patchwork_client::local::core::desktop;
use patchwork_design_theme::{fs_sm, theme};

use crate::settings::SettingsDialog;
use crate::settings::controls::{Section, tildify, token_row};

/// The windows, None when Claude Desktop isn't there.
pub(super) fn render(cx: &mut Context<SettingsDialog>) -> Option<Section> {
    let windows = desktop::windows();
    if windows.is_empty() {
        return None;
    }
    let t = *theme(cx);
    let muted = || div().text_size(px(fs_sm())).text_color(t.text_muted);
    let mut rows = Vec::new();
    for window in windows {
        let (name, connect) = (window.name.clone(), !window.connected);
        rows.push(
            token_row(window.name.clone(), &t)
                .child(muted().child(tildify(&window.profile.to_string_lossy())))
                .child(
                    patchwork_design_theme::action_button(SharedString::from(format!(
                        "desktop-connect-{}",
                        window.name
                    )))
                    .label(if connect { "Connect" } else { "Disconnect" })
                    .on_click(cx.listener(move |d, _, _, cx| {
                        let done = d.core.connect_desktop(&name, connect);
                        d.accounts_changed(done.map_err(|e| e.to_string()), cx);
                    })),
                )
                .into_any_element(),
        );
    }
    rows.push(
        muted()
            .px_4()
            .py_2p5()
            .child(
                "A connected window can read and post in the shared chats you invite it to, and \
                 use their task boards. Quit the window before connecting it, from its tray icon, \
                 and open it again after: it reads this as it starts. Then invite it from a \
                 chat's account menu.",
            )
            .into_any_element(),
    );
    Some(Section::new("Claude Desktop windows").children(rows))
}
