//! The controls every settings pane is drawn with: rows, headings, switches, segmented choices, steppers, alerts and chips.

use quilt::button::Button;
use quilt::button::ButtonVariants as _;
use quilt::Disableable as _;
use quilt::Selectable as _;
use quilt::Sizable as _;
use quilt::Tag;
use quilt::{Alert, AlertVariant};

use quilt::{
    Empty, EmptyContent, EmptyDescription, EmptyHeader, EmptyMedia, EmptyMediaVariant, EmptyTitle,
};
use std::rc::Rc;
use gpui::{
    AnyElement, Div, ElementId, FontWeight, Hsla, Role, SharedString, Stateful, div, prelude::*, px,
};
use quilt::menu::{PopupMenu, PopupMenuItem};
use crate::settings::SettingsDialog;
use patchwork_ui::icons::IconName;
use patchwork_ui::{font_mono, fs_md, fs_sm, fs_xs, radius, radius_sm, theme, Theme};
use super::found::anchored;
use patchwork_ui::icons::icon;
use patchwork_ui::switch;
use patchwork_domain::chats::AccessMode;

/// The access modes a chat can start with, and their names.
pub const ACCESS_MODES: [(AccessMode, &str); 4] = [
    (AccessMode::Supervised, "Supervised"),
    (AccessMode::AutoAcceptEdits, "Auto-accept edits"),
    (AccessMode::Auto, "Auto"),
    (AccessMode::FullAccess, "Full access"),
];

/// A letter on a colour picked from the name, so each row is easy to spot.
///
/// The colour is one of the theme's hues, so the badges follow light and dark.
pub fn letter_badge(name: &str, size: f32, t: &Theme) -> Div {
    let hues = t.hues;
    let ink = hues[badge_slot(name, hues.len())];
    let letter = name
        .chars()
        .find(char::is_ascii_alphanumeric)
        .map_or_else(|| "?".to_string(), |c| c.to_uppercase().to_string());
    div()
        .flex_none()
        .size(px(size))
        .flex()
        .items_center()
        .justify_center()
        .rounded_lg()
        .bg(ink.opacity(0.18))
        .text_color(ink)
        // The type scale's size nearest the badge's own.
        .text_size(px(if size >= 28. {
            fs_md()
        } else if size >= 22. {
            fs_sm()
        } else {
            fs_xs()
        }))
        .font_weight(FontWeight::SEMIBOLD)
        .child(letter)
}

/// Which of `slots` colours a name's badge takes: the same name always takes the same one.
fn badge_slot(name: &str, slots: usize) -> usize {
    let mut hash: u32 = 0;
    for c in name.encode_utf16() {
        hash = hash.wrapping_mul(31).wrapping_add(u32::from(c));
    }
    hash as usize % slots.max(1)
}

/// One setting in a section's card: its name on the left, and the control the caller adds on
/// the right.
pub fn token_row(title: impl Into<SharedString>, t: &Theme) -> Stateful<Div> {
    let title = title.into();
    let row = div().id(SharedString::from(format!("row-{title}")));
    anchored(row, &title)
        .role(Role::Group)
        .aria_label(title.clone())
        .flex()
        .items_center()
        .gap_6()
        .min_h_12()
        .px_4()
        .py_2p5()
        .child(
            div()
                .min_w_0()
                .flex_1()
                .text_size(px(fs_md()))
                .text_color(t.text)
                .child(title),
        )
}

/// A heading over a run of rows, as a section's heading, for a pane that lays out its own boxes.
pub fn section_heading(text: impl Into<SharedString>, first: bool, t: &Theme) -> Stateful<Div> {
    let text = text.into();
    let heading = div().id(SharedString::from(format!("heading-{text}")));
    anchored(heading, &text)
        .when(!first, gpui::Styled::mt_6)
        .mb_2()
        .text_size(px(fs_md()))
        .font_weight(FontWeight::MEDIUM)
        .text_color(t.text)
        .child(text)
}

/// A small mark on the one row of a list that is picked, in the accent color: Quilt's [`Tag`].
pub fn accent_tag(text: impl Into<SharedString>, t: &Theme) -> Tag {
    Tag::custom(t.bg_accent_soft, t.accent_text, t.bg_accent_soft)
        .flex_none()
        .child(text.into())
}

/// A detail page's heading: Back, then the item's `logo` and `title`. Back runs `back`.
pub fn detail_header(
    id: &str,
    logo: impl IntoElement,
    title: impl Into<SharedString>,
    back: impl Fn(&mut SettingsDialog, &mut Context<SettingsDialog>) + 'static,
    cx: &mut Context<SettingsDialog>,
) -> Div {
    div()
        .flex()
        .items_center()
        .gap_3()
        .child(
            patchwork_ui::button(format!("{id}-back"))
                .ghost()
                .small()
                .icon(IconName::CaretLeft)
                .accessibility_label("Back")
                .on_click(cx.listener(move |d, _, _, cx| back(d, cx))),
        )
        .child(logo)
        .child(
            div()
                .id(SharedString::from(format!("{id}-title")))
                .role(Role::Heading)
                .text_size(px(patchwork_ui::fs_lg()))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title.into()),
        )
}

/// A search `field` at the right of a toolbar, with the glass at its left.
pub fn search_box(field: Div) -> Div {
    div().flex().items_center().ml_auto().child(field.w_full())
}

/// What a list shows when nothing is in it: Quilt's [`Empty`] with the reason as its title.
pub fn empty(text: impl Into<SharedString>, t: &Theme) -> Div {
    empty_frame(plain_header(text, t), None)
}

/// An [`empty`] list's placeholder with a button under the reason that adds the first item.
pub fn empty_action(text: impl Into<SharedString>, action: impl IntoElement, t: &Theme) -> Div {
    empty_frame(plain_header(text, t), Some(action.into_any_element()))
}

/// An [`empty`] list's placeholder with what to do about it under the reason.
pub fn empty_described(
    text: impl Into<SharedString>,
    description: impl Into<SharedString>,
    t: &Theme,
) -> Div {
    empty_frame(described_header(text, description, t), None)
}

/// An [`empty_described`] placeholder with a button under the description that does it.
pub fn empty_described_action(
    text: impl Into<SharedString>,
    description: impl Into<SharedString>,
    action: impl IntoElement,
    t: &Theme,
) -> Div {
    empty_frame(
        described_header(text, description, t),
        Some(action.into_any_element()),
    )
}

/// An [`empty`] list's placeholder with `glyph` in the kit's icon frame over the reason, and
/// a button under it that adds the first item.
pub fn empty_icon_action(
    glyph: IconName,
    text: impl Into<SharedString>,
    action: impl IntoElement,
    t: &Theme,
) -> Div {
    empty_frame(icon_header(glyph, text, t), Some(action.into_any_element()))
}
/// A row like [`token_row`] with a quiet second line under its name, for a row that names
/// something and says more of it, as a paired device and what it runs. `key` keeps two rows
/// of the same name apart.
pub fn described_token_row(
    key: impl Into<SharedString>,
    title: impl Into<SharedString>,
    detail: impl Into<SharedString>,
    t: &Theme,
) -> Stateful<Div> {
    let (title, detail) = (title.into(), detail.into());
    let row = div().id(SharedString::from(format!("row-{}", key.into())));
    anchored(row, &title)
        .role(Role::Group)
        .aria_label(format!("{title}, {detail}"))
        .flex()
        .items_center()
        .gap_6()
        .min_h_12()
        .px_4()
        .py_2p5()
        .child(
            div()
                .min_w_0()
                .flex_1()
                .flex()
                .flex_col()
                .gap_0p5()
                .child(
                    div()
                        .truncate()
                        .text_size(px(fs_md()))
                        .text_color(t.text)
                        .child(title),
                )
                .child(
                    div()
                        .truncate()
                        .text_size(px(fs_sm()))
                        .text_color(t.text_subtle)
                        .child(detail),
                ),
        )
}

fn plain_header(text: impl Into<SharedString>, t: &Theme) -> EmptyHeader {
    EmptyHeader::new().title(empty_title(text, t))
}

fn described_header(
    text: impl Into<SharedString>,
    description: impl Into<SharedString>,
    t: &Theme,
) -> EmptyHeader {
    EmptyHeader::new().title(empty_title(text, t)).description(
        EmptyDescription::new()
            .text_size(px(fs_sm()))
            .text_color(t.text_subtle)
            .child(description.into()),
    )
}

fn icon_header(glyph: IconName, text: impl Into<SharedString>, t: &Theme) -> EmptyHeader {
    EmptyHeader::new()
        .media(
            EmptyMedia::new()
                .with_variant(EmptyMediaVariant::Icon)
                .child(icon(glyph, 16.)),
        )
        .title(empty_title(text, t))
}

fn empty_title(text: impl Into<SharedString>, t: &Theme) -> EmptyTitle {
    EmptyTitle::new()
        .text_size(px(fs_md()))
        .font_weight(FontWeight::NORMAL)
        .text_color(t.text_muted)
        .child(text.into())
}

/// The kit's [`Empty`] centered in the list, with `action` in its content slot under the header.
fn empty_frame(header: EmptyHeader, action: Option<AnyElement>) -> Div {
    div().py_2().flex().justify_center().child(
        Empty::new().header(header).when_some(action, |e, action| {
            e.content(EmptyContent::new().child(action))
        }),
    )
}

/// The row of buttons under a form, set off by a rule.
pub fn form_footer(t: &Theme) -> Div {
    div()
        .flex()
        .items_center()
        .gap_2()
        .border_t_1()
        .border_color(t.border)
        .pt_3()
}

/// A form's Remove button: once `confirm` is set it reads `sure`, in the danger color.
///
/// A click runs `click` with `confirm`, so the first click can ask and the second remove.
pub fn remove_button(
    id: &'static str,
    sure: &'static str,
    confirm: bool,
    busy: bool,
    click: impl Fn(&mut SettingsDialog, bool, &mut Context<SettingsDialog>) + 'static,
    cx: &mut Context<SettingsDialog>,
) -> Button {
    let label = if confirm { sure } else { "Remove" };
    patchwork_ui::action_button(id)
        .disabled(busy)
        .accessibility_label(label)
        .when(confirm, quilt::button::ButtonVariants::danger)
        .child(label)
        .when(!busy, |b| {
            b.on_click(cx.listener(move |d, _, _, cx| click(d, confirm, cx)))
        })
}

/// A row titled `title` with a switch named after it; a click runs `flip` with the new state.
pub fn switch_row(
    id: impl Into<SharedString>,
    title: &'static str,
    on: bool,
    flip: impl Fn(&mut SettingsDialog, bool, &mut Context<SettingsDialog>) + 'static,
    cx: &mut Context<SettingsDialog>,
) -> Stateful<Div> {
    let t = *theme(cx);
    token_row(title, &t)
        .child(switch(id, title, on, &t).on_click(cx.listener(move |d, _, _, cx| flip(d, !on, cx))))
}

/// The section that shares Patchwork's skills and MCP servers with a Claude Code or Codex started
/// outside Patchwork, shown on both pages it covers.
pub fn share_with_clis(d: &SettingsDialog, cx: &mut Context<SettingsDialog>) -> super::Section {
    super::Section::new("Outside Patchwork").child(switch_row(
        "share-with-clis",
        "Share skills and MCP servers with Claude Code and Codex",
        d.settings.share_with_clis,
        |d, on, cx| d.update(|s| s.share_with_clis = on, cx),
        cx,
    ))
}

/// Two to five choices side by side, as the theme picker: Quilt buttons, one
/// selected at a time. A click runs `pick` with the choice's value.
pub fn segmented<T: Copy + PartialEq + 'static>(
    id: &str,
    label: impl Into<SharedString>,
    value: T,
    options: &[(T, impl Into<SharedString> + Clone)],
    t: &Theme,
    pick: impl Fn(&mut SettingsDialog, T, &mut Context<SettingsDialog>) + 'static,
    cx: &mut Context<SettingsDialog>,
) -> Stateful<Div> {
    let composer_pair = matches!(id, "composer-width" | "composer-density");
    // The Themes header sizes its action to the buttons, so it needs no row label allowance.
    let theme_header = id == "theme-kind";
    let values: Vec<T> = options.iter().map(|(option, _)| *option).collect();
    let (fg, muted) = (t.text, t.text_muted);
    let group = quilt::button_group(
        SharedString::from(format!("{id}-buttons")),
        options.iter().enumerate().map(|(i, (option, text))| {
            let text: SharedString = text.clone().into();
            let checked = *option == value;
            patchwork_ui::button(SharedString::from(format!("{id}-{i}")))
                .label(text.clone())
                .accessibility_label(text)
                .selected(checked)
                .h_7()
                .flex_none()
                .min_w_16()
                .when(composer_pair, gpui::Styled::w_32)
                .when(theme_header, gpui::Styled::w_24)
                .px_4()
                .text_size(px(fs_sm()))
                .text_color(if checked { fg } else { muted })
        }),
        cx.listener(move |d, &i: &usize, _, cx| pick(d, values[i], cx)),
    )
    .when(!theme_header, gpui::Styled::flex_wrap)
    .justify_end()
    .gap_2();
    div()
        .id(SharedString::from(format!("{id}-group")))
        .role(Role::RadioGroup)
        .aria_label(label.into())
        .flex_none()
        .when(!theme_header, |row| row.max_w(gpui::relative(0.8)))
        .child(group)
}

/// A grid of tiles, such as the providers to add or the chat apps to answer on.
pub fn tile_grid(label: &'static str) -> Stateful<Div> {
    div()
        .id(label)
        .role(Role::Group)
        .aria_label(label)
        .flex()
        .flex_wrap()
        .gap_2()
        .w_full()
        .py_2p5()
}

/// One tile of a grid: a mark over a name.
pub fn tile(id: impl Into<SharedString>, label: impl Into<SharedString>) -> Tile {
    Tile {
        button: patchwork_ui::button(id.into())
            .ghost()
            .accessibility_label(label)
            .relative()
            .h(px(72.))
            .w(px(110.))
            .max_w_full()
            .min_w_0()
            .p_0()
            .rounded(px(radius()))
            .border_1(),
        children: Vec::new(),
    }
}

/// A tile of a grid, which stacks what it is given in a column.
#[derive(IntoElement)]
pub struct Tile {
    button: Button,
    children: Vec<AnyElement>,
}

impl Tile {
    /// Runs `handler` when the tile is pressed.
    #[must_use]
    pub fn on_click(
        mut self,
        handler: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
    ) -> Self {
        self.button = self.button.on_click(handler);
        self
    }

    /// Tells assistive tech whether what the tile opens is shown.
    #[must_use]
    pub fn aria_expanded(mut self, expanded: bool) -> Self {
        self.button = self.button.aria_expanded(expanded);
        self
    }
}

impl Styled for Tile {
    fn style(&mut self) -> &mut gpui::StyleRefinement {
        self.button.style()
    }
}

impl ParentElement for Tile {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for Tile {
    fn render(self, _: &mut gpui::Window, _: &mut gpui::App) -> impl IntoElement {
        self.button.child(
            div()
                .size_full()
                .min_w_0()
                .px_2()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_2()
                .text_size(px(fs_sm()))
                .children(self.children),
        )
    }
}

/// A menu row that runs `pick` on the dialog, marked when it is the current choice.
pub fn choice(
    dialog: gpui::WeakEntity<SettingsDialog>,
    label: impl Into<SharedString>,
    checked: bool,
    pick: impl Fn(&mut SettingsDialog, &mut Context<SettingsDialog>) + 'static,
) -> PopupMenuItem {
    PopupMenuItem::new(label)
        .checked(checked)
        .on_click(move |_, _, cx| {
            let _ = dialog.update(cx, |d, cx| pick(d, cx));
        })
}

/// A menu row named `label`, marked with `icon` when it has one, that opens a submenu of `items`.
pub fn submenu(
    label: impl Into<SharedString>,
    icon: Option<IconName>,
    items: Vec<PopupMenuItem>,
    window: &mut gpui::Window,
    cx: &mut gpui::App,
) -> PopupMenuItem {
    let menu = PopupMenu::build(window, cx, |menu, _, _| {
        items
            .into_iter()
            .fold(menu.max_h(px(360.)).scrollable(true), PopupMenu::item)
    });
    PopupMenuItem::submenu(label, menu).when_some(icon, PopupMenuItem::icon)
}

/// The minutes between update checks that the stepper offers.
pub(super) const CHECK_MINUTES: [u32; 6] = [10, 20, 30, 40, 50, 60];

/// Steps through `CHECK_MINUTES` (`MinutesStepper`).
pub fn minutes_stepper(
    label: &str,
    value: u32,
    t: &Theme,
    change: impl Fn(&mut SettingsDialog, u32, &mut Context<SettingsDialog>) + 'static,
    cx: &mut Context<SettingsDialog>,
) -> Stateful<Div> {
    let at = CHECK_MINUTES.iter().position(|&m| m == value).unwrap_or(0);
    let change = Rc::new(change);
    let step = |id: &'static str, name: &'static str, glyph: IconName, to: Option<usize>| {
        let change = Rc::clone(&change);
        patchwork_ui::button(id)
            .ghost()
            .xsmall()
            .icon(glyph)
            .accessibility_label(name)
            .size_6()
            .rounded_none()
            .disabled(to.is_none())
            .when_some(to, |b, to| {
                b.on_click(cx.listener(move |d, _, _, cx| change(d, CHECK_MINUTES[to], cx)))
            })
    };
    let shown = if CHECK_MINUTES[at] == 60 {
        "1 hr".to_string()
    } else {
        format!("{} min", CHECK_MINUTES[at])
    };
    div()
        .id("minutes-stepper")
        .role(Role::Group)
        .aria_label(label.to_string())
        .flex()
        .flex_none()
        .items_center()
        .overflow_hidden()
        .rounded(px(radius_sm()))
        .border_1()
        .border_color(t.border_strong)
        // The stepper clips to a rectangle, so its end buttons round their own outer corners.
        .child(
            step(
                "less-often",
                "Less often",
                IconName::Minus,
                at.checked_sub(1),
            )
            .rounded_l(px(radius_sm())),
        )
        .child(
            div()
                .w(px(56.))
                .border_x_1()
                .border_color(t.border_strong)
                .text_center()
                .text_size(px(fs_sm()))
                .child(shown),
        )
        .child(
            step(
                "more-often",
                "More often",
                IconName::Plus,
                (at + 1 < CHECK_MINUTES.len()).then_some(at + 1),
            )
            .rounded_r(px(radius_sm())),
        )
}

/// What failed, under the thing that failed: Quilt’s error [`Alert`] (`role="alert"`).
pub fn alert(id: impl Into<SharedString>, text: impl Into<SharedString>) -> Stateful<Div> {
    tone_alert(id, text, AlertVariant::Error)
}

/// A caution in a warning [`Alert`], for what works but not fully.
pub fn warning_alert(id: impl Into<SharedString>, text: impl Into<SharedString>) -> Stateful<Div> {
    tone_alert(id, text, AlertVariant::Warning)
}

/// What just worked, in a success [`Alert`].
pub fn success_alert(id: impl Into<SharedString>, text: impl Into<SharedString>) -> Stateful<Div> {
    tone_alert(id, text, AlertVariant::Success)
}

/// An [`Alert`] of `variant`, set off from what is above it; callers change the gap.
fn tone_alert(
    id: impl Into<SharedString>,
    text: impl Into<SharedString>,
    variant: AlertVariant,
) -> Stateful<Div> {
    let id = id.into();
    div()
        .id(SharedString::from(format!("{id}-gap")))
        .pt_2()
        .child(
            Alert::new(ElementId::Name(id), text.into())
                .with_variant(variant)
                // The kit pins a plain alert's icon 5px down, which misses the middle of our smaller
                // text; the banner layout centers it, and the corners and border come back here.
                .banner()
                .rounded(px(radius()))
                .small()
                .text_size(px(fs_sm())),
        )
}

/// A field with its label above it.
pub fn labeled(label: &'static str, field: Div, muted: Hsla) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .text_size(px(fs_sm()))
                .font_weight(FontWeight::MEDIUM)
                .text_color(muted)
                .child(label),
        )
        .child(field)
}

/// What a pane that saves secrets says when neither the system keychain nor a password locks
/// them: they need a password set, wait for the password, or cannot be unlocked this run.
pub fn vault_notice(id: impl Into<SharedString>) -> Option<Stateful<Div>> {
    use patchwork_client::local::core::vault::{Method, Status, status};
    match status() {
        Status::Locked(why) => Some(alert(
            id,
            format!("Saved secrets are locked, and new ones cannot be saved: {why}"),
        )),
        Status::Open(Method::File) => Some(warning_alert(
            id,
            "No system keychain: set a password in Settings, under Vault, to lock saved secrets",
        )),
        Status::Unset => Some(alert(
            id,
            "No system keychain: set a password in Settings, under Vault, to save secrets",
        )),
        Status::Waiting => Some(alert(
            id,
            "Saved secrets are locked until the password is entered in Settings, under Vault",
        )),
        Status::Open(Method::Keychain | Method::Password) | Status::Closed => None,
    }
}

/// A filter chip, a kit [`Button`] that reads as pressed when it is the one showing. The
/// caller adds what it shows.
pub fn chip(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    on: bool,
    t: &Theme,
) -> Button {
    patchwork_ui::button(ElementId::Name(id.into()))
        .outline()
        .small()
        .selected(on)
        .toggled(on)
        .accessibility_label(label.into())
        .flex_none()
        .rounded_full()
        .px_2p5()
        .whitespace_nowrap()
        .text_size(px(fs_sm()))
        .text_color(t.text)
        .when(on, |b| b.border_color(t.accent).bg(t.bg_accent_soft))
}

/// The rows of a list in one card, a line between each.
pub fn list_box(rows: Vec<AnyElement>, t: &Theme) -> Div {
    super::section::card(rows, t)
}

/// `~/…` for a path under the home folder.
pub fn tildify(path: &str) -> String {
    let home = patchwork_services::platform::files::paths::home_dir()
        .map(|home| home.to_string_lossy().into_owned());
    match home {
        // Only at a folder's edge: `/home/ann` is not the start of `/home/anna`.
        Some(home)
            if !home.is_empty()
                && path.strip_prefix(&home).is_some_and(|rest| {
                    rest.is_empty() || rest.starts_with(std::path::is_separator)
                }) =>
        {
            format!("~{}", &path[home.len()..])
        }
        _ => path.to_string(),
    }
}

/// How a folder is laid out, under an "Example" heading.
pub fn example(text: &'static str, t: &Theme) -> Div {
    div()
        .child(
            div()
                .mt_5()
                .mb_1p5()
                .font_weight(FontWeight::SEMIBOLD)
                .child("Example"),
        )
        .child(
            div()
                .rounded(px(radius_sm()))
                .border_1()
                .border_color(t.border_strong)
                .bg(t.bg_editor)
                .px_3()
                .py_2p5()
                .font_family(font_mono())
                .text_size(px(fs_xs()))
                .line_height(gpui::relative(1.6))
                .text_color(t.text_muted)
                .children(
                    text.lines()
                        .map(|line| div().whitespace_nowrap().child(line.to_string())),
                ),
        )
}
