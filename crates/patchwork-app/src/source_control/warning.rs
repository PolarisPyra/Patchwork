use gpui::component::Sizable as _;
use gpui::component::button::ButtonVariants as _;
use gpui::{ClipboardItem, Div, Role, SharedString, Stateful, div, prelude::*, px};
use patchwork_services::git::warning_message;
use patchwork_ui::{Theme, fs_sm};

pub(crate) fn git_warning(id: &'static str, detail: String, t: &Theme) -> Stateful<Div> {
    let message: SharedString = warning_message(&detail).into();
    div()
        .id(id)
        .role(Role::Alert)
        .aria_label(message.clone())
        .min_w_0()
        .flex()
        .flex_col()
        .gap_1()
        .text_size(px(fs_sm()))
        .child(div().text_color(t.warning).child(message))
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    patchwork_ui::button((id, 0_usize))
                        .ghost()
                        .small()
                        .label("Open Git log")
                        .on_click(|_, window, cx| {
                            window.dispatch_action(Box::new(patchwork_ui::actions::OpenGitLog), cx);
                        }),
                )
                .child(
                    patchwork_ui::button((id, 1_usize))
                        .ghost()
                        .small()
                        .label("Copy details")
                        .on_click(move |_, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(detail.clone()));
                        }),
                ),
        )
}
