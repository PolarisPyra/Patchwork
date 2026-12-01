//! Opening a link: Android's `ACTION_VIEW`, which hands a web address to the browser.

// Rust guideline compliant 2026-10-09

use jni::JNIEnv;
use jni::objects::{JObject, JValue};

use super::java;

/// Opens `url` in the app Android picks for it, the browser for a web address.
pub(crate) fn open(url: &str) {
    if let Err(error) = java::with_activity(8, |env, activity| view(env, activity, url)) {
        log::warn!("opening {url} failed: {error}");
    }
}

/// Starts `new Intent(Intent.ACTION_VIEW, Uri.parse(url))` from `activity`.
fn view(env: &mut JNIEnv<'_>, activity: &JObject<'_>, url: &str) -> jni::errors::Result<()> {
    let text = env.new_string(url)?;
    let uri = env
        .call_static_method(
            "android/net/Uri",
            "parse",
            "(Ljava/lang/String;)Landroid/net/Uri;",
            &[JValue::Object(&text)],
        )?
        .l()?;
    let action = env
        .get_static_field(
            "android/content/Intent",
            "ACTION_VIEW",
            "Ljava/lang/String;",
        )?
        .l()?;
    let intent = env.new_object(
        "android/content/Intent",
        "(Ljava/lang/String;Landroid/net/Uri;)V",
        &[JValue::Object(&action), JValue::Object(&uri)],
    )?;
    env.call_method(
        activity,
        "startActivity",
        "(Landroid/content/Intent;)V",
        &[JValue::Object(&intent)],
    )?;
    Ok(())
}
