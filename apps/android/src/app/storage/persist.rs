//! Loads what the app saved at launch, and saves it again each time it changes: the preferences,
//! the HUD's setting and the pairing.

// Rust guideline compliant 2026-10-09

use std::path::PathBuf;

use gpui::App;
use patchwork_client::{Pairing, Session};
use patchwork_mobile_settings::hud::Hud;
use patchwork_mobile_shared::prefs::MobilePrefs;

use super::pairing as saved;

/// The file in the app's data folder that keeps the frame-rate HUD's setting.
const HUD_FILE: &str = "hud";
/// The file in the app's data folder that keeps mobile appearance and haptic preferences.
const PREFS_FILE: &str = "prefs";

/// Loads mobile appearance and haptic preferences kept in `dir`, and writes them back whenever
/// Settings changes them.
pub(crate) fn keep_prefs(dir: PathBuf, cx: &mut App) {
    let path = dir.join(PREFS_FILE);
    let kept = std::fs::read_to_string(&path)
        .map_or_else(|_| MobilePrefs::default(), |t| MobilePrefs::from_text(&t));
    MobilePrefs::set(kept, cx);
    let mut last = kept;
    cx.observe_global::<MobilePrefs>(move |cx| {
        let prefs = MobilePrefs::get(cx);
        if prefs == last {
            return;
        }
        last = prefs;
        if let Err(error) =
            std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&path, prefs.to_text()))
        {
            log::error!("failed to keep mobile preferences: {error:#}");
        }
    })
    .detach();
}

/// Loads the frame-rate HUD's setting kept in `dir`, and keeps it there each time it changes.
pub(crate) fn keep_hud(dir: PathBuf, cx: &mut App) {
    let path = dir.join(HUD_FILE);
    let kept =
        std::fs::read_to_string(&path).map_or_else(|_| Hud::default(), |t| Hud::from_text(&t));
    Hud::set(kept, cx);
    let mut last = kept;
    cx.observe_global::<Hud>(move |cx| {
        let hud = Hud::get(cx);
        if hud == last {
            return;
        }
        last = hud;
        if let Err(error) =
            std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&path, hud.to_text()))
        {
            log::error!("failed to keep the frame-rate HUD's setting: {error:#}");
        }
    })
    .detach();
}

/// Connects with the pairing kept in `dir`, when there is one, and keeps each new pairing there,
/// so the phone pairs once and not on every launch. Unpairing in Settings forgets it.
pub(crate) fn keep_pairing(dir: PathBuf, cx: &mut App) {
    // The pairing loaded counts as kept, so a token the Patchwork refuses on this first connect
    // is forgotten too.
    let mut kept = saved::load(&dir);
    if let Some((address, token)) = kept.clone() {
        Session::resume(address, token, cx);
    }
    cx.observe_global::<Session>(move |cx| {
        let connection = &Session::get(cx).connection;
        if connection.pairing == Pairing::Unpaired && kept.take().is_some() {
            if let Err(error) = saved::forget(&dir) {
                log::error!("failed to forget the pairing: {error:#}");
            }
            return;
        }
        let Some((address, token)) = connection.saved() else {
            return;
        };
        if kept
            .as_ref()
            .is_some_and(|(a, t)| a == address && t == token)
        {
            return;
        }
        match saved::store(&dir, address, token) {
            Ok(()) => kept = Some((address.to_string(), token.to_string())),
            Err(error) => log::error!("failed to keep the pairing: {error:#}"),
        }
    })
    .detach();
}
