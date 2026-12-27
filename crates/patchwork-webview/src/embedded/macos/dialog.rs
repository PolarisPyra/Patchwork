//! The questions a page stops for: its alerts, confirmations and prompts.

// Rust guideline compliant 2026-10-09

use std::rc::Rc;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly as _};
use objc2_app_kit::{NSAlert, NSAlertFirstButtonReturn, NSModalResponse, NSTextField, NSWindow};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString, ns_string};
use serde_json::json;

use super::Tab;

/// The size of the field a prompt is answered in, as the system's own dialogs have it.
const FIELD: NSSize = NSSize {
    width: 260.,
    height: 24.,
};

/// What a page asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Alert,
    Confirm,
    Prompt,
}

impl Kind {
    /// What the protocol calls it.
    fn name(self) -> &'static str {
        match self {
            Self::Alert => "alert",
            Self::Confirm => "confirm",
            Self::Prompt => "prompt",
        }
    }
}

/// Takes whether the answer was yes, and the text that came with it.
pub(super) type Decide = Box<dyn FnOnce(bool, Option<String>)>;

/// A question of a page, answered with no when nobody else does.
pub(super) struct Dialog {
    pub(super) kind: Kind,
    /// Where the page is from.
    pub(super) from: String,
    pub(super) message: String,
    /// What the answer is before anyone types.
    pub(super) text: String,
    pub(super) decide: Option<Decide>,
    pub(super) sheet: Option<Sheet>,
}

/// A question as the person sees it.
pub(super) struct Sheet {
    id: u64,
    alert: Retained<NSAlert>,
    field: Option<Retained<NSTextField>>,
    over: Retained<NSWindow>,
}

impl Drop for Dialog {
    /// `WebKit` must hear an answer to each question, also from a page that closes.
    fn drop(&mut self) {
        if let Some(sheet) = self.sheet.take() {
            sheet.over.endSheet(&sheet.alert.window());
        }
        if let Some(decide) = self.decide.take() {
            decide(false, None);
        }
    }
}

impl Tab {
    /// Takes in what the page asks.
    pub(super) fn ask(&self, dialog: Dialog) {
        let asked = json!({
            "url": self.url(),
            "message": dialog.message,
            "type": dialog.kind.name(),
            "defaultPrompt": dialog.text,
        });
        drop(self.dialog.replace(Some(dialog)));
        self.links.tell("Page.javascriptDialogOpening", &asked);
    }

    /// Answers what the page asks. Gives whether it asked anything.
    pub(super) fn decide(&self, accept: bool, text: Option<String>) -> bool {
        let Some(mut dialog) = self.dialog.take() else {
            return false;
        };
        let decide = dialog.decide.take();
        let text = text.unwrap_or_else(|| std::mem::take(&mut dialog.text));
        // Takes the sheet away first, as an answer can bring the next question.
        drop(dialog);
        if let Some(decide) = decide {
            decide(accept, Some(text));
        }
        self.links
            .tell("Page.javascriptDialogClosed", &json!({"result": accept}));
        true
    }

    /// Lets the person answer, in the window the page is shown in.
    pub(super) fn present(self: &Rc<Self>) {
        let (Some(main), Some(over)) = (MainThreadMarker::new(), self.view.window()) else {
            return;
        };
        let (alert, field) = {
            let dialog = self.dialog.borrow();
            let Some(dialog) = dialog.as_ref().filter(|dialog| dialog.sheet.is_none()) else {
                return;
            };
            let alert = NSAlert::new(main);
            alert.setMessageText(&NSString::from_str(&format!("{} says", dialog.from)));
            alert.setInformativeText(&NSString::from_str(&dialog.message));
            alert.addButtonWithTitle(ns_string!("OK"));
            if dialog.kind != Kind::Alert {
                alert.addButtonWithTitle(ns_string!("Cancel"));
            }
            let field = (dialog.kind == Kind::Prompt).then(|| {
                let room = NSRect::new(NSPoint::ZERO, FIELD);
                let field = NSTextField::initWithFrame(NSTextField::alloc(main), room);
                field.setStringValue(&NSString::from_str(&dialog.text));
                alert.setAccessoryView(Some(&field));
                alert.window().setInitialFirstResponder(Some(&field));
                field
            });
            (alert, field)
        };
        let id = self.dialog_seq.get().wrapping_add(1);
        self.dialog_seq.set(id);
        let this = Rc::downgrade(self);
        let ended = RcBlock::new(move |response: NSModalResponse| {
            if let Some(tab) = this.upgrade() {
                tab.answered(id, response == NSAlertFirstButtonReturn);
            }
        });
        alert.beginSheetModalForWindow_completionHandler(&over, Some(&ended));
        if let Some(dialog) = self.dialog.borrow_mut().as_mut() {
            dialog.sheet = Some(Sheet {
                id,
                alert,
                field,
                over,
            });
        }
    }

    /// Takes the person's answer. A sheet that was taken away or replaced has none.
    fn answered(&self, id: u64, accept: bool) {
        let sheet = {
            let mut dialog = self.dialog.borrow_mut();
            let Some(dialog) = dialog.as_mut() else {
                return;
            };
            if dialog.sheet.as_ref().is_none_or(|sheet| sheet.id != id) {
                return;
            }
            dialog.sheet.take()
        };
        if let Some(sheet) = sheet {
            let text = sheet.field.map(|field| field.stringValue().to_string());
            self.decide(accept, text);
        }
    }

    /// Takes the question off the window, to be asked again where the page is shown next.
    pub(super) fn withdraw(&self) {
        let sheet = self
            .dialog
            .borrow_mut()
            .as_mut()
            .and_then(|dialog| dialog.sheet.take());
        if let Some(sheet) = sheet {
            sheet.over.endSheet(&sheet.alert.window());
        }
    }
}
