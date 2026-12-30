//! The pairing code sent to a bot, and the pairings it has made.

use quilt::button::ButtonVariants as _;
use quilt::Sizable as _;
use gpui::{AnyElement, FontWeight, Role, SharedString, div, prelude::*, px};
use patchwork_domain::platform::Platform;
use patchwork_services::platform::now_ms;

use crate::settings::SettingsDialog;
use crate::settings::controls::{list_box, token_row};
use patchwork_ui::icons::IconName;
use patchwork_ui::{font_mono, fs_sm, roomy, tabular_figures, theme};

use patchwork_ui::icons::icon;

/// The milliseconds in a minute, for the pairing code's time left.
const MINUTE_MS: u64 = 60_000;

/// How many whole minutes remain before a pairing code expires, or `None` once it has.
pub(super) fn pairing_minutes_left(code: Option<&(String, u64)>, now: u64) -> Option<u64> {
    code.filter(|(_, until)| *until > now)
        .map(|(_, until)| until.saturating_sub(now).div_ceil(MINUTE_MS))
}

/// The one-time code sent to a bot to make a pairing, the button that makes one, and who has
/// paired on `platform`.
pub(super) fn pairing_row(
    d: &SettingsDialog,
    platform: Platform,
    cx: &mut Context<SettingsDialog>,
) -> AnyElement {
    let t = *theme(cx);
    let now = now_ms();
    let shown = pairing_minutes_left(d.gateway.code.as_ref(), now)
        .zip(d.gateway.code.as_ref().map(|(code, _)| code.clone()))
        .map(|(minutes, code)| {
            div()
                .id("gw-code")
                .role(Role::Status)
                .aria_label(format!("Pairing code {code}, {minutes} min left"))
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .font_family(font_mono())
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(code),
                )
                .child(
                    div()
                        .text_size(px(fs_sm()))
                        .text_color(t.text_muted)
                        .font_features(tabular_figures())
                        .child(format!("{minutes} min")),
                )
        });
    let pairing = token_row("Pairing code", &t).children(shown).child(
        patchwork_ui::action_button("gw-new-code")
            .label("New code")
            .on_click(cx.listener(|d, _, _, cx| d.new_pairing_code(cx))),
    );
    let names: Vec<&str> = d
        .gateway
        .pairings
        .iter()
        .filter(|u| u.platform == platform)
        .map(|u| u.name.as_str())
        .collect();
    let paired = (!names.is_empty()).then(|| {
        let text = format!("Paired with {}", names.join(", "));
        div()
            .id("gw-paired-now")
            .role(Role::Status)
            .aria_label(text.clone())
            .flex()
            .items_center()
            .gap_1p5()
            .py(px(roomy(10.)))
            .text_color(t.success)
            .child(icon(IconName::CheckCircle, 15.).text_color(t.success))
            .child(text)
    });
    div()
        .flex()
        .flex_col()
        .child(pairing)
        .children(paired)
        .into_any_element()
}

/// The pairings, each with the button that unpairs it.
pub(super) fn paired(d: &SettingsDialog, cx: &mut Context<SettingsDialog>) -> AnyElement {
    let t = *theme(cx);
    if d.gateway.pairings.is_empty() {
        return crate::settings::controls::empty("No pairings", &t).into_any_element();
    }
    let rows = d
        .gateway
        .pairings
        .iter()
        .map(|paired| {
            let (platform, id) = (paired.platform, paired.id.clone());
            let name = format!("{} on {}", paired.name, platform.label());
            div()
                .flex()
                .items_center()
                .gap_3()
                .px_3()
                .py_2()
                .child(div().min_w_0().flex_1().truncate().child(name.clone()))
                .child(
                    patchwork_ui::button(SharedString::from(format!(
                        "gw-unpair-{}-{}",
                        platform.id(),
                        paired.id
                    )))
                    .ghost()
                    .small()
                    .icon(IconName::X)
                    .accessibility_label(format!("Remove {name}"))
                    .on_click(cx.listener(move |d, _, _, cx| {
                        d.remove_paired(platform, id.clone(), cx);
                    })),
                )
                .into_any_element()
        })
        .collect();
    div()
        .id("gw-paired")
        .role(Role::List)
        .aria_label("Pairings")
        .child(list_box(rows, &t))
        .into_any_element()
}
