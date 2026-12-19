//! The text and number fields of a settings pane: what each holds, saving it, and the dropdown a pane has open.

use std::rc::Rc;
use patchwork_ui::editor::{Backspace, Input, InputEvent, TextArea, Down, Up, Textarea};
use gpui::{
    AnyElement, App, Div, Entity, FocusHandle, Focusable, SharedString, Subscription, Window, div,
    prelude::*, px,
};
use crate::settings::SettingsDialog;
use quilt::Sizable as _;
use patchwork_ui::icons::{IconName, icon};
use patchwork_ui::font_mono;

/// What a text field does with its text when it is left or Enter is pressed.
pub type Save = Rc<dyn Fn(&mut SettingsDialog, String, &mut Context<SettingsDialog>)>;

/// What Backspace does in a field that is already empty.
pub(super) type Back = Rc<dyn Fn(&mut SettingsDialog, &mut Context<SettingsDialog>)>;

/// What Up (-1) and Down (1) do in a field.
pub(super) type Step = Rc<dyn Fn(&mut SettingsDialog, isize, &mut Context<SettingsDialog>)>;

/// The kit editor behind a field: one line, or several.
#[derive(Clone)]
enum Area {
    Line(Entity<TextArea>),
    Lines(Entity<TextArea>),
}

impl Area {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        match self {
            Self::Line(e) | Self::Lines(e) => e.read(cx).focus_handle(cx),
        }
    }

    fn text(&self, cx: &App) -> String {
        match self {
            Self::Line(e) | Self::Lines(e) => e.read(cx).value().to_string(),
        }
    }

    fn set_text(&self, text: &str, window: &mut Window, cx: &mut App) {
        let text = text.to_owned();
        match self {
            Self::Line(e) => e.update(cx, |f, cx| f.set_value(text, window, cx)),
            Self::Lines(e) => e.update(cx, |f, cx| f.set_value(text, window, cx)),
        }
    }

    fn set_placeholder(&self, text: SharedString, window: &mut Window, cx: &mut App) {
        match self {
            Self::Line(e) => e.update(cx, |f, cx| f.set_placeholder(text, window, cx)),
            Self::Lines(e) => e.update(cx, |f, cx| f.set_placeholder(text, window, cx)),
        }
    }
}

/// A change asked for while no window was at hand, made on the field's next draw.
#[derive(Default)]
struct Pending {
    text: Option<String>,
    masked: Option<bool>,
}

/// A text field of a pane: its editor, and the value it last showed from the settings.
pub struct Field {
    area: Area,
    shown: String,
    placeholder: SharedString,
    save: Save,
    /// What Enter does in a live field; without it, Enter leaves the field.
    submit: Option<Save>,
    /// What Backspace does in a live field that is empty.
    back: Option<Back>,
    /// What Up and Down do; without it, they move the caret.
    step: Option<Step>,
    pending: Pending,
    /// The dialog's subscriptions to the editor, kept as long as the field.
    _watch: Vec<Subscription>,
}

/// How a field draws and when it saves: on leaving it, or `live` at each change, as a form's
/// draft does.
#[derive(Clone, Copy, Debug, Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is a separate way to draw or save the field"
)]
pub struct FieldKind {
    pub masked: bool,
    pub live: bool,
    /// More than one line, as a system prompt.
    pub lines: bool,
    pub mono: bool,
    /// A search field: the kit's default height, with the magnifying glass inside at its left.
    pub search: bool,
}

/// Subscribes the dialog to a field's editor: a live field saves at each change and runs its
/// submit on Enter; any other field saves when it is left, and Enter leaves it.
///
/// Evaluates to the subscriptions, which the field keeps.
macro_rules! subscribe_field {
    ($cx:expr, $window:expr, $entity:expr, $key:expr, $live:expr, $lines:expr) => {{
        let k: SharedString = $key;
        // Enter in a field of several lines makes a new line; Ctrl+Enter submits it.
        let lines: bool = $lines;
        if $live {
            let changes = $cx.subscribe_in(
                $entity,
                $window,
                move |d, _, event: &InputEvent, window, cx| match event {
                    InputEvent::Change => d.commit_field(&k, cx),
                    InputEvent::PressEnter { secondary, .. } if !lines || *secondary => match d
                        .fields
                        .get(&k)
                        .map(|f| (f.submit.clone(), f.area.text(cx)))
                    {
                        Some((Some(submit), text)) => submit(d, text, cx),
                        _ => window.blur(cx),
                    },
                    _ => {}
                },
            );
            vec![changes]
        } else {
            let enter = $cx.subscribe_in(
                $entity,
                $window,
                move |_, _, event: &InputEvent, window, cx| {
                    if let InputEvent::PressEnter { secondary, .. } = event
                        && (!lines || *secondary)
                    {
                        window.blur(cx);
                    }
                },
            );
            let focus = $entity.read($cx).focus_handle($cx);
            let left = $cx.on_focus_out(&focus, $window, move |d, _, _, cx| d.commit_field(&k, cx));
            vec![enter, left]
        }
    }};
}

impl SettingsDialog {
    /// A text field that saves when it loses focus or on Enter (`TextField`). `key` names it
    /// across renders; the settings' value replaces what it shows whenever it changes while the
    /// field is not being edited.
    #[expect(
        clippy::too_many_arguments,
        reason = "each argument is a separate piece of what it draws"
    )]
    pub fn text_field(
        &mut self,
        key: impl Into<SharedString>,
        label: impl Into<SharedString>,
        value: &str,
        placeholder: &str,
        width: Option<f32>,
        save: impl Fn(&mut Self, String, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.field(
            key,
            label,
            value,
            placeholder,
            FieldKind::default(),
            save,
            window,
            cx,
        )
        .map(|d| match width {
            Some(w) => d.w(px(w)).flex_none(),
            None => d.w_full(),
        })
        .into_any_element()
    }

    /// A field as `text_field`, drawn and saved as `kind` says.
    #[expect(
        clippy::too_many_arguments,
        reason = "each argument is a separate piece of what it draws"
    )]
    pub fn field(
        &mut self,
        key: impl Into<SharedString>,
        label: impl Into<SharedString>,
        value: &str,
        placeholder: &str,
        kind: FieldKind,
        save: impl Fn(&mut Self, String, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        self.field_with(key, label, value, placeholder, kind, None, save, window, cx)
    }

    /// A field as `field`, with `suffix`, such as a button, inside its box after the text.
    #[expect(
        clippy::too_many_arguments,
        reason = "each argument is a separate piece of what it draws"
    )]
    pub fn field_with(
        &mut self,
        key: impl Into<SharedString>,
        label: impl Into<SharedString>,
        value: &str,
        placeholder: &str,
        kind: FieldKind,
        suffix: Option<AnyElement>,
        save: impl Fn(&mut Self, String, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let key = key.into();
        let label = label.into();
        let save: Save = Rc::new(save);
        let placeholder = SharedString::from(placeholder.to_string());
        if !self.fields.contains_key(&key) {
            let watch;
            let area = if kind.lines {
                let e = cx.new(|cx| {
                    TextArea::multi_line(cx)
                        .auto_grow(3, 40)
                        .placeholder(placeholder.clone())
                });
                watch = subscribe_field!(cx, window, &e, key.clone(), kind.live, true);
                Area::Lines(e)
            } else {
                let e = cx.new(|cx| {
                    TextArea::input(cx)
                        .masked(kind.masked)
                        .placeholder(placeholder.clone())
                });
                watch = subscribe_field!(cx, window, &e, key.clone(), kind.live, false);
                Area::Line(e)
            };
            area.set_text(value, window, cx);
            self.fields.insert(
                key.clone(),
                Field {
                    area,
                    shown: value.to_string(),
                    placeholder: placeholder.clone(),
                    save: Rc::clone(&save),
                    submit: None,
                    back: None,
                    step: None,
                    pending: Pending::default(),
                    _watch: watch,
                },
            );
        }
        let Some(field) = self.fields.get_mut(&key) else {
            return div();
        };
        field.save = save;
        let area = field.area.clone();
        let focused = area.focus_handle(cx).is_focused(window);
        if let Some(text) = field.pending.text.take() {
            area.set_text(&text, window, cx);
        }
        if let (Some(masked), Area::Line(e)) = (field.pending.masked.take(), &area) {
            e.update(cx, |f, cx| f.set_masked(masked, window, cx));
        }
        if !focused && field.shown != value {
            field.shown = value.to_string();
            area.set_text(value, window, cx);
        }
        if field.placeholder != placeholder {
            field.placeholder = placeholder.clone();
            area.set_placeholder(placeholder, window, cx);
        }
        let (back, step) = (field.back.is_some(), field.step.is_some());
        let editor = match &area {
            Area::Line(e) if kind.search => Input::new(e)
                .prefix(
                    div()
                        .text_color(patchwork_ui::theme(cx).text_muted)
                        .child(icon(IconName::MagnifyingGlass, 14.)),
                )
                .aria_label(label)
                .into_any_element(),
            Area::Line(e) => {
                let input = Input::new(e).aria_label(label);
                // A field with a button inside is a size taller, so the button fits in its box.
                match suffix {
                    Some(suffix) => input.suffix(suffix).into_any_element(),
                    None => input.small().into_any_element(),
                }
            }
            Area::Lines(e) => Textarea::new(e).into_any_element(),
        };
        let k = key.clone();
        let (up, down) = (key.clone(), key);
        div()
            .flex()
            .items_center()
            .min_w_0()
            .when(kind.mono, |d| d.font_family(font_mono()))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    // A form field passes Backspace on when it is empty.
                    .when(back, |d| {
                        d.on_action(cx.listener(move |d, _: &Backspace, _, cx| {
                            let field = d.fields.get(&k);
                            let empty = field.is_some_and(|f| f.area.text(cx).is_empty());
                            if let Some(back) = field.and_then(|f| f.back.clone())
                                && empty
                            {
                                back(d, cx);
                            }
                        }))
                    })
                    .when(step, |d| {
                        d.capture_action(cx.listener(move |d, _: &Up, _, cx| {
                            if let Some(step) = d.fields.get(&up).and_then(|f| f.step.clone()) {
                                step(d, -1, cx);
                                cx.stop_propagation();
                            }
                        }))
                        .capture_action(cx.listener(
                            move |d, _: &Down, _, cx| {
                                if let Some(step) = d.fields.get(&down).and_then(|f| f.step.clone())
                                {
                                    step(d, 1, cx);
                                    cx.stop_propagation();
                                }
                            },
                        ))
                    })
                    .child(editor),
            )
    }

    /// The focus of the field named `key`, once it has been drawn.
    #[must_use]
    pub fn field_focus(&self, key: &str, cx: &App) -> Option<FocusHandle> {
        self.fields.get(key).map(|f| f.area.focus_handle(cx))
    }

    /// What the field named `key` holds, once it has been drawn.
    #[must_use]
    pub fn field_text(&self, key: &str, cx: &App) -> Option<String> {
        self.fields.get(key).map(|f| f.area.text(cx))
    }

    /// Empties the field named `key` on its next draw.
    pub fn clear_field(&mut self, key: &str, cx: &mut Context<Self>) {
        if let Some(field) = self.fields.get_mut(key) {
            field.pending.text = Some(String::new());
            cx.notify();
        }
    }

    /// Hides or shows what is typed in the field named `key`, from its next draw.
    pub fn mask_field(&mut self, key: &str, masked: bool, cx: &mut Context<Self>) {
        if let Some(field) = self.fields.get_mut(key) {
            field.pending.masked = Some(masked);
            cx.notify();
        }
    }

    /// Gives the live field named `key` what Enter does.
    pub fn on_submit(
        &mut self,
        key: &str,
        submit: impl Fn(&mut Self, String, &mut Context<Self>) + 'static,
    ) {
        if let Some(field) = self.fields.get_mut(key) {
            field.submit = Some(Rc::new(submit));
        }
    }

    /// Gives the live field named `key` what Backspace does when it is empty.
    pub fn on_back(&mut self, key: &str, back: impl Fn(&mut Self, &mut Context<Self>) + 'static) {
        if let Some(field) = self.fields.get_mut(key) {
            field.back = Some(Rc::new(back));
        }
    }

    /// Forgets the fields whose names start with `prefix`, so a form opened again starts from its
    /// values.
    /// Whether the text cursor is in one of the page's fields or the page search.
    pub(crate) fn typing(&self, window: &Window, cx: &App) -> bool {
        self.fields
            .values()
            .any(|f| f.area.focus_handle(cx).contains_focused(window, cx))
            || self
                .search
                .as_ref()
                .is_some_and(|s| s.read(cx).focus_handle(cx).contains_focused(window, cx))
    }

    pub fn drop_fields(&mut self, prefix: &str) {
        self.fields.retain(|key, _| !key.starts_with(prefix));
    }

    /// Saves a field's text when it differs from what the settings hold.
    pub(crate) fn commit_field(&mut self, key: &SharedString, cx: &mut Context<Self>) {
        let Some(field) = self.fields.get(key) else {
            return;
        };
        let text = field.area.text(cx);
        if text == field.shown {
            return;
        }
        let save = Rc::clone(&field.save);
        if let Some(field) = self.fields.get_mut(key) {
            field.shown.clone_from(&text);
        }
        save(self, text, cx);
        cx.notify();
    }

    /// A number field that saves a valid number when it loses focus or on Enter.
    #[expect(
        clippy::too_many_arguments,
        reason = "each argument is a separate piece of what it draws"
    )]
    pub fn number_field(
        &mut self,
        key: impl Into<SharedString>,
        label: impl Into<SharedString>,
        value: f64,
        step: f64,
        min: Option<f64>,
        max: Option<f64>,
        save: impl Fn(&mut Self, f64, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let shown = if value.fract() == 0. {
            format!("{}", value as i64)
        } else {
            format!("{value}")
        };
        self.text_field(
            key,
            label,
            &shown,
            "",
            Some(80.),
            move |d, text, cx| {
                let Ok(n) = text.trim().parse::<f64>() else {
                    return;
                };
                if !n.is_finite() {
                    return;
                }
                let n = n.clamp(min.unwrap_or(f64::MIN), max.unwrap_or(f64::MAX));
                save(d, if step >= 1. { n.round() } else { n }, cx);
            },
            window,
            cx,
        )
    }
}
