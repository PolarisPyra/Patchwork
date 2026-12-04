//! A plan the agent proposed in plan mode. A long plan shows its
//! start until expanded; the menu copies or saves it as Markdown.

// Rust guideline compliant 2026-11-29

use gpui::component::button::{ButtonCustomVariant, ButtonVariants as _};
use gpui::component::menu::DropdownMenu as _;
use gpui::component::Sizable as _;
use gpui::component::tag::Tag;
use crate::prelude::*;
use patchwork_client::AppState;
use std::collections::HashSet;
use std::sync::Arc;

use gpui::{
    Anchor, ClipboardItem, Div, FontWeight, SharedString, div, linear_color_stop, linear_gradient,
    prelude::*, px,
};

use patchwork_design_theme::text::markdown::markdown;
use super::plan_steps::plan_title;
use patchwork_design_theme::icons::IconName;
use patchwork_design_theme::{fs_md, radius_sm, Theme};
use patchwork_design_theme::{Choice, fill_menu};
use patchwork_design_theme::icons::icon;
use patchwork_design_theme::text::slug_file_name;

/// How tall a collapsed plan is drawn.
const COLLAPSED_HEIGHT: f32 = 416.;

/// The plans expanded, by card.
#[derive(Default)]
pub struct ProposedPlans {
    expanded: HashSet<String>,
}

/// The plan without its title heading, and without a "Summary" heading right after it.
fn plan_body(markdown: &str) -> String {
    let is_heading = |line: &str| {
        let rest = line.trim_start_matches(' ');
        let hashes = rest.len() - rest.trim_start_matches('#').len();
        line.len() - rest.len() <= 3
            && (1..=6).contains(&hashes)
            && rest[hashes..].starts_with([' ', '\t'])
    };
    let mut lines: Vec<&str> = markdown.trim().lines().collect();
    if lines.first().is_some_and(|l| is_heading(l)) {
        lines.remove(0);
    }
    if let Some(next) = lines.iter().position(|l| !l.trim().is_empty())
        && is_heading(lines[next])
        && lines[next]
            .trim()
            .trim_start_matches('#')
            .trim()
            .eq_ignore_ascii_case("summary")
    {
        lines.remove(next);
    }
    lines.join("\n").trim().to_string()
}

/// The window's proposed plan methods, for any [`ChatWindow`].
pub trait ProposedPlanExt: ChatWindow {
    /// Asks where to save the plan, and writes it there.
    fn download_plan(&mut self, title: &str, text: String, cx: &mut Context<Self>) {
        let home = patchwork_services::platform::files::paths::home_dir().unwrap_or_default();
        let picked = cx.prompt_for_new_path(&home, Some(&slug_file_name(title, "plan")));
        let core = Arc::clone(&self.core);
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(path))) = picked.await else {
                return;
            };
            let path = path.to_string_lossy().into_owned();
            let saved = cx
                .background_spawn(async move { core.save_text_file(&path, &text) })
                .await;
            if let Err(e) = saved {
                let _ = this.update(cx, |_, cx| {
                    AppState::set_error(cx, Some(e.to_string()));
                    cx.notify();
                });
            }
        })
        .detach();
        cx.notify();
    }
}

impl<W: ChatWindow> ProposedPlanExt for W {}

pub fn proposed_plan<W: ChatWindow>(
    w: &W,
    key: String,
    source: &str,
    t: &Theme,
    cx: &mut Context<W>,
) -> Div {
    let title = plan_title(source);
    let body = plan_body(source);
    let can_collapse = body.len() > 900 || body.split('\n').count() > 20;
    let expanded = w.proposed.expanded.contains(&key);
    let collapsed = can_collapse && !expanded;
    let preview = if collapsed {
        let mut lines: Vec<&str> = body
            .split('\n')
            .filter(|l| !l.trim().is_empty())
            .take(10)
            .collect();
        lines.extend(["", "…"]);
        lines.join("\n")
    } else {
        body
    };
    let full = format!("{}\n", source.trim_end());
    let actions = {
        // Muted at rest; the hover fill and full text on hover, the border kept.
        let look = ButtonCustomVariant::new(cx)
            .color(t.border)
            .foreground(t.text)
            .hover(t.bg_hover)
            .active(t.bg_hover);
        let items = plan_menu(title.clone(), full, cx);
        patchwork_design_theme::button(SharedString::from(format!("plan-actions-{key}")))
            .custom(look)
            .accessibility_label("Plan actions")
            .tooltip("Plan actions")
            .size_6()
            .px_0()
            .rounded(px(radius_sm()))
            .border_1()
            .border_color(t.border)
            .bg(gpui::transparent_black())
            .text_color(t.text_muted)
            .child(icon(IconName::DotsThree, 14.))
            .dropdown_menu_with_anchor(Anchor::TopRight, move |m, window, cx| {
                fill_menu(m.min_w(px(200.)), &items, window, cx)
            })
    };
    let panel = t.bg_panel;
    div()
        .rounded(px(16.))
        .border_1()
        .border_color(t.border)
        .bg(t.bg_panel)
        .p_4()
        .child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(Tag::secondary().child("Plan"))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(fs_md()))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.text)
                        .child(title),
                )
                .child(div().flex_none().child(actions)),
        )
        .child(
            div()
                .relative()
                .mt_4()
                .when(collapsed, |d| {
                    d.max_h(px(COLLAPSED_HEIGHT)).overflow_hidden()
                })
                .child(markdown(preview.clone(), format!("{key}-body")))
                .when(collapsed, |d| {
                    d.child(div().absolute().left_0().right_0().bottom_0().h_24().bg(
                        linear_gradient(
                            0.,
                            linear_color_stop(panel, 0.),
                            linear_color_stop(panel.opacity(0.), 1.),
                        ),
                    ))
                }),
        )
        .when(can_collapse, |d| {
            let label = if expanded {
                "Collapse plan"
            } else {
                "Expand plan"
            };
            d.child(
                div().mt_3().flex().justify_center().child(
                    patchwork_design_theme::button(SharedString::from(format!(
                        "plan-expand-{key}"
                    )))
                    .small()
                    .accessibility_label(label)
                    .aria_expanded(expanded)
                    .child(label)
                    .on_click(cx.listener(move |w, _, _, cx| {
                        if !w.proposed.expanded.remove(&key) {
                            w.proposed.expanded.insert(key.clone());
                        }
                        cx.notify();
                    })),
                ),
            )
        })
}

/// A plan's menu: copy it, or save it as Markdown where the user picks.
fn plan_menu<W: ChatWindow>(title: String, text: String, cx: &Context<W>) -> Vec<Choice> {
    let copy = text.clone();
    let this = cx.entity().downgrade();
    vec![
        Choice::new("Copy", move |_, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()));
        })
        .icon(IconName::Copy),
        Choice::new("Download as Markdown…", move |_, cx| {
            let _ = this.update(cx, |w, cx| w.download_plan(&title, text.clone(), cx));
        })
        .icon(IconName::Export),
    ]
}

#[cfg(test)]
mod tests {
    use super::plan_body;

    #[test]
    fn body_drops_the_title_and_a_summary_heading() {
        assert_eq!(
            plan_body("# Ship it\n\n## Summary\nDo the thing"),
            "Do the thing"
        );
    }

    #[test]
    fn body_keeps_later_headings_and_untitled_plans() {
        assert_eq!(plan_body("# Ship it\n## Steps\n- one"), "## Steps\n- one");
        assert_eq!(plan_body("No heading\n\ntext"), "No heading\n\ntext");
    }
}
