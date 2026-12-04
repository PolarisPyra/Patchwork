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

/// What this phone is, read through JNI from `android.os.Build` in the app `app`.
#[cfg(target_os = "android")]
#[must_use]
pub fn this_phone(app: &patchwork_android_platform::android_activity::AndroidApp) -> DeviceAbout {
    use jni::JavaVM;
    use jni::objects::{JObject, JString, JValueGen};

    let read = || -> Option<[Option<String>; 3]> {
        // SAFETY: android-activity sets the VM before it starts the app and keeps it for the
        // process's life.
        let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr().cast()) }.ok()?;
        let mut env = vm.attach_current_thread().ok()?;
        let mut field = |class: &str, name: &str| -> Option<String> {
            let value = env
                .get_static_field(class, name, "Ljava/lang/String;")
                .and_then(JValueGen::l);
            let Ok(value) = value else {
                drop(env.exception_clear());
                return None;
            };
            if value.is_null() {
                return None;
            }
            let text = JString::from(value);
            let read: Option<String> = env.get_string(&text).ok().map(Into::into);
            drop(env.delete_local_ref(JObject::from(text)));
            read
        };
        Some([
            field("android/os/Build", "MANUFACTURER"),
            field("android/os/Build", "MODEL"),
            field("android/os/Build$VERSION", "RELEASE"),
        ])
    };
    let [maker, model, release] = read().unwrap_or_default();
    describe(maker.as_deref(), model.as_deref(), release.as_deref())
}

#[cfg(test)]
mod tests {
    use super::{VERSION, describe, model_name};

    #[test]
    fn the_maker_goes_before_a_model_without_it() {
        assert_eq!(
            model_name(Some("samsung"), Some("SM-S926U")).as_deref(),
            Some("Samsung SM-S926U")
        );
    }

    #[test]
    fn a_model_that_names_its_maker_keeps_its_own_name() {
        assert_eq!(
            model_name(Some("Google"), Some("Google Pixel 9")).as_deref(),
            Some("Google Pixel 9")
        );
    }

    #[test]
    fn what_java_did_not_say_stays_out() {
        let about = describe(None, None, None);
        assert_eq!(about.model, None);
        assert_eq!(about.os, None);
        assert_eq!(about.app_version.as_deref(), Some(VERSION));
    }

    #[test]
    fn the_release_is_named_as_android() {
        let about = describe(Some("samsung"), Some("SM-S926U"), Some("16"));
        assert_eq!(about.os.as_deref(), Some("Android 16"));
    }
}
