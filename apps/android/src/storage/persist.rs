//! Loads what the app saved at launch, and saves it again each time it changes: the preferences
//! and the pairing.

// Rust guideline compliant 2026-10-09

use std::path::{Path, PathBuf};

use gpui::App;
use patchwork_client::{Cache, Pairing, Session};
use patchwork_mobile::shared::prefs::MobilePrefs;

use super::pairing as saved;

/// The file in the app's data folder that keeps mobile appearance and haptic preferences.
const PREFS_FILE: &str = "prefs";

/// The file in the app's data folder that keeps what was last shown of the paired Patchwork.
const CACHE_FILE: &str = "cache.sqlite";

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

/// Shows the chats, projects and messages kept of the paired Patchwork before it connects, and
/// keeps them as they change.
pub(crate) fn keep_cache(dir: &Path, cx: &mut App) {
    match Cache::open(&dir.join(CACHE_FILE)) {
        Ok(cache) => {
            let pairing = saved::load(dir).map(|(address, _)| address);
            Session::keep_cache(cache, pairing.as_deref(), cx);
        }
        Err(error) => log::error!("failed to open the cache: {error:#}"),
    }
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
