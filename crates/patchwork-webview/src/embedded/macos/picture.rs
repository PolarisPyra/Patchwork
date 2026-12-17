//! Pictures of a page.

// Rust guideline compliant 2026-10-09

use std::cell::Cell;

use base64::Engine as _;
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::{AnyThread as _, MainThreadMarker};
use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep, NSImage};
use objc2_foundation::{NSDictionary, NSError, NSNumber, NSPoint, NSRect, NSSize};
use objc2_web_kit::{WKSnapshotConfiguration, WKWebView};
use serde_json::{Value, json};

use super::script::{self, Answer};

/// How far the page is scrolled, and how large the whole of it is.
const MEASURE: &str = "(() => { const page = document.scrollingElement ?? document.documentElement;\
    return [scrollX, scrollY, page.scrollWidth, page.scrollHeight]; })()";

/// Takes the picture `Page.captureScreenshot` asks for with `params`.
pub(super) fn take(view: &Retained<WKWebView>, params: &Value, answer: Answer) {
    let clip = params.get("clip").cloned();
    if clip.is_none() && params["captureBeyondViewport"] != true {
        snap(view, None, answer);
        return;
    }
    let shown = view.clone();
    let measured = move |measured: Result<Value, String>| {
        let measured = match measured {
            Ok(said) => said["result"]["value"].clone(),
            Err(error) => return answer(Err(error)),
        };
        let number = |index: usize| measured[index].as_f64().unwrap_or_default();
        let (at, size, scale) = if let Some(clip) = clip {
            let part = |name: &str| clip[name].as_f64();
            (
                (part("x").unwrap_or_default(), part("y").unwrap_or_default()),
                (
                    part("width").unwrap_or_default(),
                    part("height").unwrap_or_default(),
                ),
                part("scale").unwrap_or(1.),
            )
        } else {
            ((0., 0.), (number(2), number(3)), 1.)
        };
        if size.0 < 1. || size.1 < 1. {
            return answer(Err("There is nothing there to take a picture of".into()));
        }
        // WebKit counts from what is in view, and the protocol from the top of the page.
        let part = NSRect::new(
            NSPoint::new(at.0 - number(0), at.1 - number(1)),
            NSSize::new(size.0, size.1),
        );
        snap(&shown, Some((part, size.0 * scale)), answer);
    };
    script::evaluate(view, MEASURE, true, Box::new(measured));
}

/// Takes a picture of `part` of what is in view, drawn at a width of its own, or of all of it.
fn snap(view: &WKWebView, part: Option<(NSRect, f64)>, answer: Answer) {
    let Some(main) = MainThreadMarker::new() else {
        return;
    };
    // SAFETY: the settings are new and only used here.
    let how = unsafe { WKSnapshotConfiguration::new(main) };
    if let Some((part, width)) = part {
        // SAFETY: as above.
        unsafe {
            how.setRect(part);
            how.setSnapshotWidth(Some(&NSNumber::new_f64(width)));
        }
    }
    let answer = Cell::new(Some(answer));
    let taken = RcBlock::new(move |image: *mut NSImage, error: *mut NSError| {
        let Some(answer) = answer.take() else {
            return;
        };
        // SAFETY: WebKit gives an object or nothing, which lives as long as this call.
        let (image, error) = unsafe { (image.as_ref(), error.as_ref()) };
        answer(
            image
                .and_then(png)
                .map(|png| json!({"data": png}))
                .ok_or_else(|| {
                    error.map_or_else(
                        || "The picture could not be written".into(),
                        |error| error.localizedDescription().to_string(),
                    )
                }),
        );
    });
    // SAFETY: the handler takes what it is given.
    unsafe { view.takeSnapshotWithConfiguration_completionHandler(Some(&how), &taken) };
}

/// `image` as a PNG, in the letters the protocol sends bytes in.
fn png(image: &NSImage) -> Option<String> {
    let bitmap =
        NSBitmapImageRep::initWithData(NSBitmapImageRep::alloc(), &*image.TIFFRepresentation()?)?;
    // SAFETY: there are no properties that could be of a wrong type.
    let png = unsafe {
        bitmap.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new())
    }?;
    Some(base64::engine::general_purpose::STANDARD.encode(png.to_vec()))
}
