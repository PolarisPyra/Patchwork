//! The software keyboard's suggestions and spell checking.
//!
//! `NativeActivity` hands the app key presses alone, so a keyboard bound to it cannot read the
//! field and offers no suggestions. `PatchworkActivity` (apps/android/java) binds the keyboard to
//! an invisible view instead, which holds a copy of the focused field's text. The two copies stay
//! in step:
//!
//! - The keyboard's edits arrive here whole, as the new text and selection, and become the one
//!   replacement that turns GPUI's field into that text.
//! - Changes the app makes, such as clearing the composer after sending, go back to the view each
//!   frame. Each carries a generation number, and an edit the keyboard made before it saw the
//!   latest new text is dropped instead of undoing the app's change. A change to the selection
//!   alone drops nothing, and the view skips it while it has edits this has not taken yet, so
//!   typing quickly never loses a keystroke.

// Rust guideline compliant 2026-10-09

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

use android_activity::AndroidAppWaker;
use gpui::{Autocapitalize, FocusId, PlatformInputHandler, TextInputAction, TextInputConfiguration};
use jni::objects::{JClass, JObject, JString, JValue};
use jni::sys::jint;
use jni::{JNIEnv, NativeMethod};

use super::{app, java};
use crate::edit;

/// What the keyboard did, waiting for the main thread.
pub(crate) enum Message {
    /// The keyboard changed the field to `text`, with the selection from `start` to `end`,
    /// working on the state of `generation`. `number` counts the keyboard's edits.
    Edit {
        text: String,
        start: usize,
        end: usize,
        generation: i32,
        number: i32,
    },
    /// The keyboard's action key, such as Send or Done, was pressed.
    Action,
}

/// Messages from the keyboard, which Java sends on its UI thread.
static INBOX: Mutex<VecDeque<Message>> = Mutex::new(VecDeque::new());

/// Wakes the main thread's loop when a message arrives.
static WAKER: Mutex<Option<AndroidAppWaker>> = Mutex::new(None);

/// Whether the activity is `PatchworkActivity`, whose keyboard view this talks to.
static BRIDGED: AtomicBool = AtomicBool::new(false);

/// Connects the activity's keyboard view to this module. Call it once the activity is known.
pub(crate) fn register() {
    *WAKER.lock().unwrap_or_else(PoisonError::into_inner) = Some(app().create_waker());
    let result = java::with_activity(4, |env, activity| {
        let class = env.get_object_class(activity)?;
        env.register_native_methods(
            &class,
            &[
                NativeMethod {
                    name: "nativeEdit".into(),
                    sig: "(Ljava/lang/String;IIII)V".into(),
                    fn_ptr: native_edit as *mut c_void,
                },
                NativeMethod {
                    name: "nativeAction".into(),
                    sig: "()V".into(),
                    fn_ptr: native_action as *mut c_void,
                },
            ],
        )
    });
    match result {
        Ok(()) => BRIDGED.store(true, Ordering::Relaxed),
        Err(error) => log::warn!("the keyboard will offer no suggestions: {error}"),
    }
}

/// Takes the messages the keyboard sent since the last call, oldest first.
pub(crate) fn take() -> VecDeque<Message> {
    std::mem::take(&mut *INBOX.lock().unwrap_or_else(PoisonError::into_inner))
}

fn post(message: Message) {
    INBOX
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push_back(message);
    wake();
}

/// Wakes the main thread's loop, so it handles what Java just sent.
pub(crate) fn wake() {
    if let Some(waker) = WAKER
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()
    {
        waker.wake();
    }
}

/// `PatchworkActivity.nativeEdit`, on Java's UI thread.
extern "system" fn native_edit(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    text: JString<'_>,
    start: jint,
    end: jint,
    generation: jint,
    number: jint,
) {
    let text: String = match env.get_string(&text) {
        Ok(text) => text.into(),
        Err(error) => {
            log::warn!("could not read the keyboard's text: {error}");
            return;
        }
    };
    post(Message::Edit {
        text,
        start: usize::try_from(start).unwrap_or(0),
        end: usize::try_from(end).unwrap_or(0),
        generation,
        number,
    });
}

/// `PatchworkActivity.nativeAction`, on Java's UI thread.
extern "system" fn native_action(_env: JNIEnv<'_>, _class: JClass<'_>) {
    post(Message::Action);
}

/// Shows the keyboard over the focused field.
pub(crate) fn show() {
    if !call("keyboardShow", "()V", &[]) {
        app().show_soft_input(true);
    }
}

/// Hides the keyboard.
pub(crate) fn hide() {
    if !call("keyboardHide", "()V", &[]) {
        app().hide_soft_input(false);
    }
}

/// Calls one of `PatchworkActivity`'s methods, returning whether it ran.
pub(super) fn call(method: &str, signature: &str, args: &[Argument<'_>]) -> bool {
    if !BRIDGED.load(Ordering::Relaxed) {
        return false;
    }
    let result = java::with_activity(4, |env, activity| {
        let strings = args
            .iter()
            .map(|arg| match arg {
                Argument::Text(text) => env.new_string(text).map(Some),
                Argument::Int(_) | Argument::Bool(_) => Ok(None),
            })
            .collect::<jni::errors::Result<Vec<_>>>()?;
        let null = JObject::null();
        let values: Vec<JValue<'_, '_>> = args
            .iter()
            .zip(&strings)
            .map(|(arg, string)| match (arg, string) {
                (_, Some(string)) => JValue::Object(string),
                (Argument::Int(value), None) => JValue::Int(*value),
                (Argument::Bool(value), None) => JValue::Bool(u8::from(*value)),
                (Argument::Text(_), None) => JValue::Object(&null),
            })
            .collect();
        env.call_method(activity, method, signature, &values)?;
        Ok(())
    });
    if let Err(error) = &result {
        log::warn!("PatchworkActivity.{method} failed: {error}");
    }
    result.is_ok()
}

/// One argument to a Java keyboard method.
pub(super) enum Argument<'a> {
    Text(&'a str),
    Int(i32),
    Bool(bool),
}

/// A field as the keyboard sees it: its text, and its selection's anchor and caret in UTF-16.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Field {
    text: String,
    start: usize,
    end: usize,
}

/// The keyboard's view of the window's focused field.
pub(crate) struct Keyboard {
    /// The keyboard's settings for the field, as Android's `inputType` and `imeOptions`.
    kind: Cell<(i32, i32)>,
    /// Whether a field that takes text is focused.
    active: Cell<bool>,
    /// Whether the keyboard must start over, on a new field or new settings.
    restart: Cell<bool>,
    /// The field the keyboard was last started on.
    focus: Cell<Option<FocusId>>,
    /// The field as the keyboard last saw it.
    known: RefCell<Option<Field>>,
    /// The number of the last state sent to the keyboard.
    generation: Cell<i32>,
    /// The number of the last state sent to the keyboard that gave it new text.
    replaced: Cell<i32>,
    /// The number of the keyboard's last edit this took.
    seen: Cell<i32>,
    bounds: Cell<Option<(i32, i32, i32, i32)>>,
}

impl Default for Keyboard {
    fn default() -> Self {
        Self {
            kind: Cell::new(kind(&TextInputConfiguration::default())),
            active: Cell::new(false),
            restart: Cell::new(true),
            focus: Cell::new(None),
            known: RefCell::new(None),
            generation: Cell::new(0),
            replaced: Cell::new(0),
            seen: Cell::new(0),
            bounds: Cell::new(None),
        }
    }
}

impl Keyboard {
    /// Takes the focused field's settings, such as suggestions and the action key.
    pub(crate) fn configure(&self, configuration: &TextInputConfiguration) {
        let kind = kind(configuration);
        if self.kind.replace(kind) != kind {
            self.restart.set(true);
        }
    }

    /// Notes that a field that takes text gained or lost focus.
    pub(crate) fn set_active(&self, active: bool) {
        self.active.set(active);
        self.restart.set(true);
        self.known.replace(None);
        if !active && self.bounds.replace(None).is_some() {
            call(
                "keyboardBounds",
                "(IIII)V",
                &[
                    Argument::Int(0),
                    Argument::Int(0),
                    Argument::Int(0),
                    Argument::Int(0),
                ],
            );
        }
    }

    /// Applies the keyboard's edit `number` to `handler`'s field, unless the app changed the
    /// field's text since the keyboard last saw it.
    pub(crate) fn edit(
        &self,
        handler: &mut PlatformInputHandler,
        text: String,
        (start, end): (usize, usize),
        (generation, number): (i32, i32),
    ) {
        self.seen.set(number);
        if !self.active.get() {
            return;
        }
        if generation.wrapping_sub(self.replaced.get()) < 0 {
            self.known.replace(None);
            return;
        }
        let Some(field) = read(handler) else {
            return;
        };
        let old: Vec<u16> = field.text.encode_utf16().collect();
        let new: Vec<u16> = text.encode_utf16().collect();
        if let Some(splice) = edit::splice(&old, &new) {
            let inserted = String::from_utf16_lossy(&new[splice.new]);
            handler.replace_text_in_range(Some(splice.old), &inserted);
        }
        let (start, end) = (start.min(new.len()), end.min(new.len()));
        handler.set_selected_text_range(start.min(end)..start.max(end));
        // The field orders the selection its own way; record its order so the next frame does
        // not send it back.
        let (start, end) = read(handler).map_or((start, end), |field| (field.start, field.end));
        self.known.replace(Some(Field { text, start, end }));
    }

    /// Sends the keyboard any change to `handler`'s field it has not seen: a new field, new
    /// settings, or text or a selection the app changed.
    pub(crate) fn sync(&self, handler: &mut PlatformInputHandler, scale: f32) {
        let _ = self.sync_inner(handler, scale, false);
    }

    pub(crate) fn sync_and_show(&self, handler: &mut PlatformInputHandler, scale: f32) -> bool {
        self.sync_inner(handler, scale, true)
    }

    fn sync_bounds(
        &self,
        handler: &mut PlatformInputHandler,
        range: std::ops::Range<usize>,
        scale: f32,
    ) {
        let next = handler.bounds_for_range(range).map(|rect| {
            #[expect(clippy::cast_possible_truncation, reason = "screen pixel coordinate")]
            let px_i32 = |v: f32| (v * scale).round() as i32;
            (
                px_i32(f32::from(rect.origin.x)),
                px_i32(f32::from(rect.origin.y)),
                px_i32(f32::from(rect.right())),
                px_i32(f32::from(rect.bottom())),
            )
        });
        if self.bounds.replace(next) != next {
            let (l, t, r, b) = next.unwrap_or((0, 0, 0, 0));
            call(
                "keyboardBounds",
                "(IIII)V",
                &[
                    Argument::Int(l),
                    Argument::Int(t),
                    Argument::Int(r),
                    Argument::Int(b),
                ],
            );
        }
    }

    fn sync_inner(&self, handler: &mut PlatformInputHandler, scale: f32, show: bool) -> bool {
        if !self.active.get() {
            return false;
        }
        let Some(field) = read(handler) else {
            return false;
        };
        let range = field.start.min(field.end)..field.start.max(field.end);
        self.sync_bounds(handler, range, scale);
        let focus = handler.focus_id();
        let restart = self.restart.replace(false) | (self.focus.replace(focus) != focus);
        let replace = match self.known.borrow().as_ref() {
            Some(known) if !restart && *known == field => return false,
            Some(known) => restart || known.text != field.text,
            None => true,
        };
        let generation = self.generation.get().wrapping_add(1);
        self.generation.set(generation);
        if replace {
            self.replaced.set(generation);
        }
        let (start, end) = (int(field.start), int(field.end));
        let shown = if restart {
            let (input_type, ime_options) = self.kind.get();
            let method = if show {
                "keyboardStartAndShow"
            } else {
                "keyboardStart"
            };
            call(
                method,
                "(Ljava/lang/String;IIIII)V",
                &[
                    Argument::Text(&field.text),
                    Argument::Int(start),
                    Argument::Int(end),
                    Argument::Int(input_type),
                    Argument::Int(ime_options),
                    Argument::Int(generation),
                ],
            ) && show
        } else {
            call(
                "keyboardUpdate",
                "(Ljava/lang/String;IIIIZ)V",
                &[
                    Argument::Text(&field.text),
                    Argument::Int(start),
                    Argument::Int(end),
                    Argument::Int(generation),
                    Argument::Int(self.seen.get()),
                    Argument::Bool(replace),
                ],
            );
            false
        };
        self.known.replace(Some(field));
        shown
    }
}

fn int(offset: usize) -> i32 {
    i32::try_from(offset).unwrap_or(i32::MAX)
}

/// Reads `handler`'s whole field.
fn read(handler: &mut PlatformInputHandler) -> Option<Field> {
    let length = handler.text_length_utf16()?;
    let text = handler.text_for_range(0..length, &mut None)?;
    let selection = handler.selected_text_range(false)?;
    let range = selection.range;
    let (start, end) = if selection.reversed {
        (range.end, range.start)
    } else {
        (range.start, range.end)
    };
    Some(Field { text, start, end })
}

/// Android's `inputType` and `imeOptions` for a field's settings.
fn kind(configuration: &TextInputConfiguration) -> (i32, i32) {
    // From android.text.InputType and android.view.inputmethod.EditorInfo.
    const TYPE_CLASS_TEXT: i32 = 0x1;
    const CAP_CHARACTERS: i32 = 0x1000;
    const CAP_WORDS: i32 = 0x2000;
    const CAP_SENTENCES: i32 = 0x4000;
    const AUTO_CORRECT: i32 = 0x8000;
    const MULTI_LINE: i32 = 0x2_0000;
    const NO_SUGGESTIONS: i32 = 0x8_0000;
    const IME_ACTION_UNSPECIFIED: i32 = 0;
    const IME_ACTION_GO: i32 = 2;
    const IME_ACTION_SEARCH: i32 = 3;
    const IME_ACTION_SEND: i32 = 4;
    const IME_ACTION_NEXT: i32 = 5;
    const IME_ACTION_DONE: i32 = 6;
    const IME_ACTION_PREVIOUS: i32 = 7;
    const IME_FLAG_NO_ENTER_ACTION: i32 = 0x4000_0000;

    let mut input_type = TYPE_CLASS_TEXT
        | match configuration.autocapitalize {
            Autocapitalize::None => 0,
            Autocapitalize::Words => CAP_WORDS,
            Autocapitalize::Sentences => CAP_SENTENCES,
            Autocapitalize::Characters => CAP_CHARACTERS,
        };
    if configuration.autocorrect {
        input_type |= AUTO_CORRECT;
    }
    if !configuration.suggestions {
        input_type |= NO_SUGGESTIONS;
    }
    let ime_options = match configuration.input_action {
        // A field where Enter starts a new line: the key types it instead of acting.
        TextInputAction::Enter => {
            input_type |= MULTI_LINE;
            IME_ACTION_UNSPECIFIED | IME_FLAG_NO_ENTER_ACTION
        }
        TextInputAction::Unspecified => IME_ACTION_UNSPECIFIED,
        TextInputAction::Done => IME_ACTION_DONE,
        TextInputAction::Go => IME_ACTION_GO,
        TextInputAction::Next => IME_ACTION_NEXT,
        TextInputAction::Previous => IME_ACTION_PREVIOUS,
        TextInputAction::Search => IME_ACTION_SEARCH,
        TextInputAction::Send => IME_ACTION_SEND,
    };
    (input_type, ime_options)
}
