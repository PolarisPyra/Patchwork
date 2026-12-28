use gpui::Focusable as _;
use std::cell::Cell;
use std::rc::Rc;
use gpui::{App, ElementId, SharedString, Window, div, prelude::*};
use quilt_base::input::{Editor, EditorState};
use quilt::Sizable as _;
use quilt::button::ButtonVariants as _;
use quilt::overlay::DialogExt as _;
use crate::{Toast, button, icons::IconName, push_toast};

pub(super) fn expand(code: SharedString, language: SharedString, id: usize) -> impl IntoElement {
    button(ElementId::from(("expand-code", id)))
        .ghost()
        .xsmall()
        .icon(IconName::ArrowsOutSimple)
        .on_click(move |_, window, cx| open(code.clone(), language.clone(), window, cx))
}

fn open(code: SharedString, language: SharedString, window: &mut Window, cx: &mut App) {
    let state = cx.new(|cx| {
        EditorState::new(window, cx)
            .language(language.clone())
            .line_number(true)
            .soft_wrap(false)
            .searchable(true)
            .default_value(code.clone())
    });
    state.update(cx, |state, cx| state.set_readonly(true, cx));
    let focus = state.focus_handle(cx);
    let wrap = Rc::new(Cell::new(false));
    let numbers = Rc::new(Cell::new(true));
    window.open_dialog(cx, move |dialog, window, cx| {
        let size = window.viewport_size();
        let t = *crate::theme(cx);
        let wrap = Rc::clone(&wrap);
        let numbers = Rc::clone(&numbers);
        let editor = state.clone();
        let gutter = state.clone();
        let source = code.clone();
        let lang = language.clone();
        dialog
            .w(size.width * 0.9)
            .margin_top(size.height * 0.08)
            .title(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(language.clone())
                    .child(
                        button("code-wrap")
                            .ghost()
                            .small()
                            .label(if wrap.get() { "Unwrap" } else { "Wrap" })
                            .on_click(move |_, window, cx| {
                                wrap.set(!wrap.get());
                                editor.update(cx, |s, cx| s.set_soft_wrap(wrap.get(), window, cx));
                                window.refresh();
                            }),
                    )
                    .child(
                        button("code-numbers")
                            .ghost()
                            .small()
                            .label(if numbers.get() {
                                "Hide line numbers"
                            } else {
                                "Show line numbers"
                            })
                            .on_click(move |_, window, cx| {
                                numbers.set(!numbers.get());
                                gutter.update(cx, |s, cx| {
                                    s.set_line_number(numbers.get(), window, cx);
                                });
                                window.refresh();
                            }),
                    )
                    .child(
                        button("code-save")
                            .ghost()
                            .small()
                            .label("Save as…")
                            .on_click(move |_, window, cx| save(source.clone(), &lang, window, cx)),
                    )
                    .child(div().flex_1())
                    .child(
                        button("close-code-inspector")
                            .ghost()
                            .small()
                            .icon(IconName::X)
                            .accessibility_label("Close")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    ),
            )
            .child(
                div()
                    .id("inspector-source")
                    .font_family(crate::font_mono())
                    .text_size(gpui::px(crate::fs_md()))
                    .text_color(t.text)
                    .child(Editor::new(&state))
                    .aria_label("Code preview")
                    .h(size.height * 0.68),
            )
    });
    window.focus(&focus, cx);
}

fn save(code: SharedString, language: &str, window: &mut Window, cx: &mut App) {
    let extension = match language {
        "rust" => "rs",
        "python" => "py",
        "javascript" => "js",
        "typescript" => "ts",
        "markdown" => "md",
        "bash" => "sh",
        "rs" | "py" | "js" | "ts" | "tsx" | "jsx" | "cpp" | "c" | "go" | "java" | "html"
        | "css" | "json" | "toml" | "yaml" | "sql" | "sh" => language,
        _ => "txt",
    };
    let Some(dir) = dirs::home_dir().or_else(|| std::env::current_dir().ok()) else {
        push_toast(
            Toast::error("Couldn't open a folder to save to"),
            window,
            cx,
        );
        return;
    };
    let picked = cx.prompt_for_new_path(&dir, Some(&format!("snippet.{extension}")));
    let handle = window.window_handle();
    cx.spawn(async move |cx| {
        let error = match picked.await {
            Ok(Ok(Some(path))) => cx
                .background_spawn(async move { std::fs::write(path, code.as_bytes()) })
                .await
                .err(),
            Ok(Ok(None)) | Err(_) => return,
            Ok(Err(error)) => Some(std::io::Error::other(error)),
        };
        if let Some(error) = error {
            let _ = handle.update(cx, |_, window, cx| {
                push_toast(
                    Toast::error(format!("Couldn't save code. {error}")),
                    window,
                    cx,
                );
            });
        }
    })
    .detach();
}
