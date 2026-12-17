//! Running scripts in a page, and what comes back from them.

// Rust guideline compliant 2026-10-09

use std::cell::Cell;

use block2::RcBlock;
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_foundation::{
    NSArray, NSError, NSJSONSerialization, NSJSONWritingOptions, NSString, ns_string,
};
use objc2_web_kit::{WKContentWorld, WKErrorCode, WKWebView};
use serde_json::{Value, json};

/// Takes what a call of the protocol comes to.
pub(super) type Answer = Box<dyn FnOnce(Result<Value, String>)>;

/// Runs in every page before its own scripts.
pub(super) const PAGE: &str = include_str!("page.js");

/// Where a page keeps the value a later call names.
const HELD: &str = "window[Symbol.for('patchwork.held')]";

/// Clicks the file field the page holds.
pub(super) const CLICK_HELD: &str = "(() => {
    const field = window[Symbol.for('patchwork.held')];
    if (field?.type !== 'file') throw new Error('Node is not a file input element');
    field.click();
})()";

/// Gives back the value as it is.
const BY_VALUE: &str = "return JSON.stringify({ result: { type: typeof value, value } });";

/// What a script can fail with.
enum Failure {
    /// The script is not one `WebKit` can read, so nothing of it ran.
    Unreadable,
    /// The page did not answer, or the script threw.
    Other(String),
}

/// What `WebKit` says of `error`.
fn reason(error: &NSError) -> String {
    error
        .userInfo()
        .objectForKey(ns_string!("WKJavaScriptExceptionMessage"))
        .and_then(|said| said.downcast::<NSString>().ok())
        .map_or_else(
            || error.localizedDescription().to_string(),
            |said| said.to_string(),
        )
}

/// Runs `body`, that of an asynchronous function which returns text.
fn run(view: &WKWebView, body: &str, done: impl FnOnce(Result<String, Failure>) + 'static) {
    let Some(main) = MainThreadMarker::new() else {
        return;
    };
    let done = Cell::new(Some(done));
    let handler = RcBlock::new(move |value: *mut AnyObject, error: *mut NSError| {
        let Some(done) = done.take() else {
            return;
        };
        // SAFETY: WebKit gives an object or nothing, which lives as long as this call.
        let (value, error) = unsafe { (value.as_ref(), error.as_ref()) };
        done(match error {
            // The body catches what it throws, so this is the body itself.
            Some(error) if error.code() == WKErrorCode::JavaScriptExceptionOccurred.0 => {
                Err(Failure::Unreadable)
            }
            Some(error) => Err(Failure::Other(reason(error))),
            None => value
                .and_then(|value| value.downcast_ref::<NSString>())
                .map(ToString::to_string)
                .ok_or_else(|| Failure::Other("the page said nothing".into())),
        });
    });
    // SAFETY: there are no arguments of a wrong type, and the handler takes what it is given.
    unsafe {
        view.callAsyncJavaScript_arguments_inFrame_inContentWorld_completionHandler(
            &NSString::from_str(body),
            None,
            None,
            &WKContentWorld::pageWorld(main),
            Some(&handler),
        );
    }
}

/// Runs `expression` as `Runtime.evaluate` does, keeping its value in the page unless `by_value`.
pub(super) fn evaluate(view: &WKWebView, expression: &str, by_value: bool, answer: Answer) {
    let give = if by_value {
        BY_VALUE.to_string()
    } else {
        format!(
            "{HELD} = value;\
             return JSON.stringify({{ result: {{ type: typeof value, objectId: 'held' }} }});"
        )
    };
    let expression = expression.trim_end_matches(|c: char| c == ';' || c.is_whitespace());
    let body = format!(
        "try {{ const value = await (\n{expression}\n); {give} }} catch (error) {{\
           const description = error?.stack === undefined ? String(error)\
             : error.name + ': ' + error.message + '\\n' + error.stack;\
           return JSON.stringify({{ result: {{}}, exceptionDetails: {{\
             text: 'Uncaught', exception: {{ description }} }} }});\
         }}"
    );
    let (again, statements) = (Retained::from(view), expression.to_string());
    run(view, &body, move |said| match said {
        Ok(said) => answer(serde_json::from_str(&said).map_err(|error| error.to_string())),
        Err(Failure::Other(error)) => answer(Err(error)),
        // It is not an expression, so it is read as a script.
        Err(Failure::Unreadable) => perform(&again, &statements, answer),
    });
}

/// Runs `script` as a page's own would, and answers with the value of its last statement.
fn perform(view: &WKWebView, script: &str, answer: Answer) {
    let answer = Cell::new(Some(answer));
    let handler = RcBlock::new(move |value: *mut AnyObject, error: *mut NSError| {
        let Some(answer) = answer.take() else {
            return;
        };
        // SAFETY: WebKit gives an object or nothing, which lives as long as this call.
        let (value, error) = unsafe { (value.as_ref(), error.as_ref()) };
        answer(Ok(match (value, error) {
            (_, Some(error)) => json!({
                "result": {},
                "exceptionDetails": {
                    "text": "Uncaught",
                    "exception": {"description": reason(error)},
                },
            }),
            (Some(value), None) => json!({"result": {"value": plain(value)}}),
            (None, None) => json!({"result": {"type": "undefined"}}),
        }));
    });
    // SAFETY: the handler takes what it is given.
    unsafe {
        view.evaluateJavaScript_completionHandler(&NSString::from_str(script), Some(&handler));
    }
}

/// What a script gave, or nothing for a value the protocol has no word for, as a date.
fn plain(value: &AnyObject) -> Value {
    let list = NSArray::from_slice(&[value]);
    // SAFETY: the list is what the call asks about, and it is written only when it can be.
    let said = unsafe {
        if !NSJSONSerialization::isValidJSONObject(&list) {
            return Value::Null;
        }
        NSJSONSerialization::dataWithJSONObject_options_error(&list, NSJSONWritingOptions::empty())
    };
    said.ok()
        .and_then(|said| serde_json::from_slice::<Value>(&said.to_vec()).ok())
        .map_or(Value::Null, |list| list[0].clone())
}
