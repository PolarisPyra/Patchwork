//! What this phone says about itself to the Patchwork it pairs with: its maker and model, its
//! Android version, and the app's version, read from `android.os.Build`.

// Rust guideline compliant 2026-10-09

use patchwork_client::DeviceAbout;

/// The app's version, the workspace's.
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// What this phone is, from its maker, model and Android release as `android.os.Build` has
/// them; each is None when Java could not be asked.
#[must_use]
pub fn describe(maker: Option<&str>, model: Option<&str>, release: Option<&str>) -> DeviceAbout {
    DeviceAbout {
        model: model_name(maker, model),
        os: release
            .map(str::trim)
            .filter(|r| !r.is_empty())
            .map(|r| format!("Android {r}")),
        app_version: Some(VERSION.to_string()),
    }
}

/// The phone's model as people say it: the maker, capitalized, before the model, unless the
/// model already starts with it, as `Pixel` does not and `Samsung SM-S926U` would.
fn model_name(maker: Option<&str>, model: Option<&str>) -> Option<String> {
    let model = model.map(str::trim).filter(|m| !m.is_empty());
    let maker = maker.map(str::trim).filter(|m| !m.is_empty());
    match (maker, model) {
        (Some(maker), Some(model)) if model.to_lowercase().starts_with(&maker.to_lowercase()) => {
            Some(model.to_string())
        }
        (Some(maker), Some(model)) => Some(format!("{} {model}", capitalized(maker))),
        (None, Some(model)) => Some(model.to_string()),
        (Some(maker), None) => Some(capitalized(maker)),
        (None, None) => None,
    }
}

/// `word` with its first letter in capitals, such as `Samsung` for `samsung`.
fn capitalized(word: &str) -> String {
    let mut chars = word.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// What this phone is, read from `android.os.Build`.
#[must_use]
pub fn this_phone() -> DeviceAbout {
    let maker = loom_android::static_string("android/os/Build", "MANUFACTURER");
    let model = loom_android::static_string("android/os/Build", "MODEL");
    let release = loom_android::static_string("android/os/Build$VERSION", "RELEASE");
    describe(maker.as_deref(), model.as_deref(), release.as_deref())
}
