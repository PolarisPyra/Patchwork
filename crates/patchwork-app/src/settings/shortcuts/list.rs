use std::collections::HashMap;

use quilt::Disableable as _;
use quilt::Sizable as _;
use patchwork_ui::editor::{Input, InputEvent, TextArea, Down, Up};
use quilt::ScrollableElement as _;
use quilt::Separator;
use quilt::tab::TabBar;
use gpui::{
    AnyElement, Entity, FontWeight, KeystrokeEvent, Role, ScrollHandle, SharedString, Subscription,
    Window, div, prelude::*, px,
};
use patchwork_ui::chat::sigils::SigilKind;
use patchwork_ui::icons::{IconName, icon};
use patchwork_ui::{Theme, fs_md, fs_sm, fs_xs, radius, radius_lg, radius_sm, theme};

use super::bindings::{
    COMMANDS, Command, Overrides, PAGES, STATE_KEY, bind_keys, clashes, command, format_key,
    key_from_keystroke, key_problem, keys_for, load, store_keys,
};
use super::chord::Chord;
use crate::settings::SettingsDialog;
use crate::settings::controls::{key_cap, tint};
use crate::settings::sigils::{self, SIGILS_PAGE};

const GROUP_GAP: f32 = 24.;
const ROW_H: f32 = 40.;
const FIELD_H: f32 = 32.;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(super) enum Chip {
    #[default]
    All,
    Page(&'static str),
    Sigils,
    Changed,
    Unassigned,
    Conflicts,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(super) enum Spot {
    #[default]
    None,
    Command(&'static str),
    Fixed(usize),
    Chord(Chord),
}

pub struct ShortcutsState {
    pub(super) chip: Chip,
    search: Option<Entity<TextArea>>,
    search_watch: Option<Subscription>,
    last_query: String,
    pub(super) overrides: Option<Overrides>,
    pub recording: Option<&'static str>,
    pub(super) slot: Option<usize>,
    pub recording_sigil: Option<SigilKind>,
    pub refused: Option<String>,
    pub(super) spot: Spot,
    list_scroll: ScrollHandle,
    listed: Vec<&'static Command>,
    listed_at: Vec<usize>,
    watches: Vec<Subscription>,
}

impl Default for ShortcutsState {
    fn default() -> Self {
        Self {
            chip: Chip::All,
            search: None,
            search_watch: None,
            last_query: String::new(),
            overrides: None,
            recording: None,
            slot: None,
            recording_sigil: None,
            refused: None,
            spot: Spot::None,
            list_scroll: ScrollHandle::new(),
            listed: Vec::new(),
            listed_at: Vec::new(),
            watches: Vec::new(),
        }
    }
}

impl ShortcutsState {
    pub(super) fn keys_of(&self, id: &str) -> Vec<String> {
        match &self.overrides {
            Some(o) => keys_for(o, id),
            None => super::bindings::default_keys(id),
        }
    }
}

pub(super) struct Index {
    pub(super) overrides: Overrides,
    keys: HashMap<&'static str, Vec<(String, Option<Chord>)>>,
    on: HashMap<Chord, Vec<&'static Command>>,
}

impl Index {
    pub(super) fn new(overrides: Overrides) -> Self {
        let mut keys = HashMap::new();
        let mut on: HashMap<Chord, Vec<&'static Command>> = HashMap::new();
        for c in COMMANDS {
            let parsed: Vec<(String, Option<Chord>)> = keys_for(&overrides, c.id)
                .into_iter()
                .map(|k| {
                    let chord = Chord::from_stored(&k);
                    (k, chord)
                })
                .collect();
            for chord in parsed.iter().filter_map(|(_, chord)| *chord) {
                on.entry(chord).or_default().push(c);
            }
            keys.insert(c.id, parsed);
        }
        Self {
            overrides,
            keys,
            on,
        }
    }

    pub(super) fn keys(&self, id: &str) -> &[(String, Option<Chord>)] {
        self.keys.get(id).map_or(&[], Vec::as_slice)
    }

    pub(super) fn on(&self, chord: Chord) -> &[&'static Command] {
        self.on.get(&chord).map_or(&[], Vec::as_slice)
    }

    pub(super) fn conflicts(&self, id: &str) -> Vec<(String, &'static Command)> {
        let mut found = Vec::new();
        for (key, chord) in self.keys(id) {
            let Some(chord) = chord else { continue };
            for other in self.on(*chord) {
                if clashes(id, other, key) {
                    found.push((key.clone(), *other));
                }
            }
        }
        found
    }

    pub(super) fn parts(&self, c: &'static Command) -> Vec<Vec<String>> {
        self.keys(c.id)
            .iter()
            .map(|(key, chord)| chord.map_or_else(|| format_key(key), Chord::parts))
            .collect()
    }

    fn has_chord(&self, c: &'static Command, query: Chord) -> bool {
        self.keys(c.id)
            .iter()
            .filter_map(|(_, ch)| *ch)
            .any(|ch| match query.key {
                None => ch.mods & query.mods == query.mods,
                Some(_) => ch == query,
            })
    }

    fn passes(&self, c: &'static Command, chip: Chip) -> bool {
        match chip {
            Chip::All => true,
            Chip::Page(p) => c.page == p,
            Chip::Sigils => false,
            Chip::Changed => self.overrides.contains_key(c.id),
            Chip::Unassigned => !c.fixed && self.keys(c.id).is_empty(),
            Chip::Conflicts => !self.conflicts(c.id).is_empty(),
        }
    }

    fn items() -> impl Iterator<Item = &'static Command> {
        PAGES
            .iter()
            .flat_map(|p| COMMANDS.iter().filter(move |c| c.page == *p && !c.fixed))
    }

    fn counts(&self) -> (usize, usize, usize) {
        COMMANDS.iter().fold((0, 0, 0), |mut acc, c| {
            acc.0 += usize::from(self.passes(c, Chip::Changed));
            acc.1 += usize::from(self.passes(c, Chip::Unassigned));
            acc.2 += usize::from(self.passes(c, Chip::Conflicts));
            acc
        })
    }
}

impl SettingsDialog {
    pub(crate) fn watch_keys(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity().downgrade();
        let ours = window.window_handle().window_id();
        let keys = cx.intercept_keystrokes(move |e, window, cx| {
            if window.window_handle().window_id() != ours {
                return;
            }
            if this
                .update(cx, |d, cx| d.key_pressed(e, cx))
                .unwrap_or(false)
            {
                cx.stop_propagation();
            }
        });
        self.shortcuts.watches = vec![keys];
    }

    fn key_pressed(&mut self, e: &KeystrokeEvent, cx: &mut Context<Self>) -> bool {
        if self.section != "shortcuts" {
            return false;
        }
        let Some(id) = self.shortcuts.recording else {
            return false;
        };
        let k = &e.keystroke;
        cx.notify();
        if k.key == "escape" && !k.modifiers.modified() {
            self.shortcuts.recording = None;
            self.shortcuts.refused = None;
            return true;
        }
        let Some(key) = key_from_keystroke(k) else {
            return true;
        };
        if let Some(problem) = key_problem(id, &key) {
            self.shortcuts.refused = Some(problem);
            return true;
        }
        let mut keys = self.shortcuts.keys_of(id);
        if keys.contains(&key) {
            self.shortcuts.refused = Some("That is already one of its keys".to_owned());
            return true;
        }
        match self.shortcuts.slot {
            Some(at) if at < keys.len() => keys[at] = key,
            _ => keys.push(key),
        }
        self.shortcuts.recording = None;
        self.shortcuts.refused = None;
        self.shortcuts.spot = Spot::Command(id);
        self.set_keys(id, &keys, cx);
        true
    }

    pub(super) fn save_keys(&mut self, overrides: Overrides, cx: &mut Context<Self>) {
        let json = serde_json::to_string(&overrides).unwrap_or_default();
        if let Err(e) = self.core.set_state(STATE_KEY, &json) {
            self.error = Some(e.to_string());
        }
        self.shortcuts.overrides = Some(overrides);
        bind_keys(&self.core, cx);
        cx.notify();
    }

    pub(super) fn set_keys(&mut self, id: &str, keys: &[String], cx: &mut Context<Self>) {
        let mut overrides = self.shortcuts.overrides.clone().unwrap_or_default();
        store_keys(&mut overrides, id, keys);
        self.save_keys(overrides, cx);
    }

    pub(in crate::settings) fn show_command(&mut self, id: &'static str, cx: &mut Context<Self>) {
        self.shortcuts.search = None;
        self.shortcuts.last_query.clear();
        self.shortcuts.chip = Chip::All;
        self.show_spot(Spot::Command(id), cx);
    }

    fn step_row(&mut self, step: isize, cx: &mut Context<Self>) {
        let s = &self.shortcuts;
        if s.listed.is_empty() {
            return;
        }
        let last = s.listed.len() as isize - 1;
        let to = match s.listed.iter().position(|c| Spot::Command(c.id) == s.spot) {
            Some(at) => (at as isize + step).clamp(0, last),
            None if step < 0 => last,
            None => 0,
        } as usize;
        let spot = Spot::Command(s.listed[to].id);
        if let Some(&child) = s.listed_at.get(to) {
            s.list_scroll.scroll_to_item(child);
        }
        self.show_spot(spot, cx);
    }

    pub(super) fn show_spot(&mut self, spot: Spot, cx: &mut Context<Self>) {
        let s = &mut self.shortcuts;
        s.spot = spot;
        s.recording = None;
        s.recording_sigil = None;
        s.refused = None;
        cx.notify();
    }

    pub(super) fn record(
        &mut self,
        id: &'static str,
        slot: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let s = &mut self.shortcuts;
        s.spot = Spot::Command(id);
        s.recording = Some(id);
        s.slot = slot;
        s.recording_sigil = None;
        s.refused = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }
}

pub fn kbd(parts: &[String]) -> gpui::Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap_1()
        .children(parts.iter().map(|p| key_cap(p)))
}

fn keys_or(keys: &[Vec<String>], t: &Theme) -> Vec<AnyElement> {
    let mut out = Vec::with_capacity(keys.len() * 2);
    for (at, parts) in keys.iter().enumerate() {
        if at > 0 {
            out.push(
                div()
                    .text_size(px(fs_xs()))
                    .text_color(t.text_subtle)
                    .child("or")
                    .into_any_element(),
            );
        }
        out.push(kbd(parts).into_any_element());
    }
    out
}

pub fn render(
    d: &mut SettingsDialog,
    window: &mut Window,
    cx: &mut Context<SettingsDialog>,
) -> AnyElement {
    let t = *theme(cx);
    if d.shortcuts.overrides.is_none() {
        d.shortcuts.overrides = Some(load(&d.core));
    }
    let search = search_field(d, window, cx);
    let raw_query = search.read(cx).value().trim().to_owned();
    let query = raw_query.to_lowercase();
    if query != d.shortcuts.last_query {
        d.shortcuts.last_query.clone_from(&query);
        d.shortcuts.spot = Spot::None;
    }
    let index = Index::new(d.shortcuts.overrides.clone().unwrap_or_default());
    let chip = d.shortcuts.chip;
    let query_chord = Chord::from_query(&raw_query);
    let items: Vec<&'static Command> = Index::items()
        .filter(|c| index.passes(c, chip))
        .filter(|c| {
            query.is_empty()
                || query_chord.is_some_and(|q| index.has_chord(c, q))
                || matches_text(&index, c, &query)
        })
        .collect();

    let none_changed = index.overrides.is_empty() && !d.sigils(cx).changed();
    let chips = chips(chip, index.counts(), &t, cx);
    let dir = if chip == Chip::Sigils {
        d.shortcuts.listed.clear();
        d.shortcuts.listed_at.clear();
        sigils::rows(d, SIGILS_PAGE, &query, &t, cx)
    } else {
        let sigil_rows = if chip == Chip::All && !query.is_empty() {
            sigils::rows(d, "", &query, &t, cx)
        } else {
            Vec::new()
        };
        directory(d, &items, &index, sigil_rows, &t, cx)
    };
    let inspector = super::inspector::render(d, &index, &t, cx);
    let reset_all = patchwork_ui::action_button("reset-all-shortcuts")
        .disabled(none_changed)
        .accessibility_label("Reset all shortcuts")
        .h(px(FIELD_H))
        .child("Reset all")
        .when(!none_changed, |b| {
            b.on_click(cx.listener(|d, _, _, cx| {
                d.show_spot(Spot::None, cx);
                d.save_keys(Overrides::new(), cx);
                d.save_sigils(patchwork_ui::chat::sigils::Sigils::default(), cx);
            }))
        });

    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .gap_3()
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .capture_action(cx.listener(|d, _: &Up, _, cx| {
                            d.step_row(-1, cx);
                            cx.stop_propagation();
                        }))
                        .capture_action(cx.listener(|d, _: &Down, _, cx| {
                            d.step_row(1, cx);
                            cx.stop_propagation();
                        }))
                        .child(
                            Input::new(&search)
                                .prefix(
                                    div()
                                        .text_color(t.text_subtle)
                                        .child(icon(IconName::MagnifyingGlass, 14.)),
                                )
                                .aria_label("Search shortcuts"),
                        ),
                )
                .child(reset_all),
        )
        .child(chips)
        .child(
            div()
                .flex()
                .flex_1()
                .min_h_0()
                .gap_3()
                .child(
                    div()
                        .relative()
                        .flex()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .id("shortcut-directory")
                                .role(Role::List)
                                .aria_label("Shortcuts")
                                .size_full()
                                .overflow_y_scroll()
                                .track_scroll(&d.shortcuts.list_scroll)
                                .pr_1()
                                .children(dir),
                        )
                        .vertical_scrollbar(&d.shortcuts.list_scroll),
                )
                .when_some(inspector, |row, inspector| {
                    row.child(
                        div()
                            .id("shortcut-inspector")
                            .min_w_0()
                            .flex_shrink(1.)
                            .w(px(300.))
                            .max_w(gpui::relative(0.45))
                            .overflow_y_scrollbar()
                            .rounded(px(radius()))
                            .border_1()
                            .border_color(t.border)
                            .bg(t.bg_panel)
                            .p_3()
                            .child(inspector),
                    )
                }),
        )
        .into_any_element()
}

fn search_field(
    d: &mut SettingsDialog,
    window: &mut Window,
    cx: &mut Context<SettingsDialog>,
) -> Entity<TextArea> {
    if let Some(search) = &d.shortcuts.search {
        return search.clone();
    }
    let search = cx.new(|cx| TextArea::input(cx).placeholder("Search"));
    let watch = cx.subscribe_in(
        &search,
        window,
        |d, _, event: &InputEvent, window, cx| match event {
            InputEvent::Change => cx.notify(),
            InputEvent::PressEnter { .. } => {
                if let Spot::Command(id) = d.shortcuts.spot
                    && command(id).is_some_and(|c| !c.fixed)
                {
                    d.record(id, None, window, cx);
                }
            }
        },
    );
    d.shortcuts.search_watch = Some(watch);
    d.shortcuts.search = Some(search.clone());
    search
}

fn matches_text(index: &Index, c: &'static Command, query: &str) -> bool {
    let keys = index
        .parts(c)
        .iter()
        .map(|p| p.join(" "))
        .collect::<Vec<_>>()
        .join(" ");
    [c.title, c.desc.unwrap_or_default(), c.page, &keys]
        .iter()
        .any(|x| x.to_lowercase().contains(query))
}

fn chips(
    chip: Chip,
    (changed, unassigned, conflicts): (usize, usize, usize),
    t: &Theme,
    cx: &mut Context<SettingsDialog>,
) -> AnyElement {
    let mut pages: Vec<(Chip, &'static str, Option<usize>)> = vec![(Chip::All, "All", None)];
    pages.extend(
        PAGES
            .iter()
            .filter(|p| COMMANDS.iter().any(|c| c.page == **p && !c.fixed))
            .map(|p| (Chip::Page(p), *p, None)),
    );
    pages.push((Chip::Sigils, SIGILS_PAGE, None));
    let filters = vec![
        (Chip::Changed, "Changed", Some(changed)),
        (Chip::Unassigned, "Unassigned", Some(unassigned)),
        (Chip::Conflicts, "Conflicts", Some(conflicts)),
    ];
    let dialog = cx.entity().downgrade();
    let bar = |id: &'static str, chips: Vec<(Chip, &'static str, Option<usize>)>| {
        let picked = chips.iter().position(|(c, _, _)| *c == chip);
        let tabs = chips.iter().enumerate().map(|(i, &(c, label, count))| {
            let warn = c == Chip::Conflicts && count.is_some_and(|n| n > 0);
            quilt::tab::tab(("filter", i))
                .cursor_pointer()
                .child(label)
                .when_some(count, |tab, n| {
                    tab.child(
                        div()
                            .text_size(px(fs_xs()))
                            .text_color(if warn { t.warning } else { t.text_subtle })
                            .child(n.to_string()),
                    )
                })
        });
        let dialog = dialog.clone();
        TabBar::new(id)
            .outline()
            .small()
            .children(tabs)
            .when_some(picked, TabBar::selected_index)
            .on_click(move |&at, _, cx| {
                let Some(&(c, _, _)) = chips.get(at) else {
                    return;
                };
                let _ = dialog.update(cx, |d, cx| {
                    d.shortcuts.chip = c;
                    d.show_spot(Spot::None, cx);
                    d.shortcuts
                        .list_scroll
                        .set_offset(gpui::point(px(0.), px(0.)));
                });
            })
    };
    div()
        .flex()
        .flex_wrap()
        .flex_none()
        .min_w_0()
        .items_center()
        .gap_1p5()
        .child(bar("shortcut-pages", pages))
        .child(Separator::vertical().h_4().mx_1())
        .child(bar("shortcut-filters", filters))
        .into_any_element()
}

fn directory(
    d: &mut SettingsDialog,
    items: &[&'static Command],
    index: &Index,
    sigil_rows: Vec<AnyElement>,
    t: &Theme,
    cx: &mut Context<SettingsDialog>,
) -> Vec<AnyElement> {
    let headed = !matches!(d.shortcuts.chip, Chip::Page(_));
    let mut out: Vec<AnyElement> = Vec::with_capacity(items.len() + PAGES.len());
    let mut listed_at = Vec::with_capacity(items.len());
    let mut page = "";
    for (at, &c) in items.iter().enumerate() {
        let first = at == 0 || (headed && c.page != page);
        let last = items
            .get(at + 1)
            .is_none_or(|next| headed && next.page != c.page);
        if headed && c.page != page {
            page = c.page;
            out.push(heading(page, out.is_empty(), t));
        }
        listed_at.push(out.len());
        out.push(row(d, c, at, (first, last), index, t, cx));
    }
    d.shortcuts.listed = items.to_vec();
    d.shortcuts.listed_at = listed_at;
    let empty = out.is_empty() && sigil_rows.is_empty();
    if !sigil_rows.is_empty() {
        out.push(heading(SIGILS_PAGE, out.is_empty(), t));
        out.extend(sigil_rows);
    }
    if empty {
        let msg = match d.shortcuts.chip {
            Chip::Changed => "No shortcut has been changed",
            Chip::Unassigned => "Every command has a key",
            Chip::Conflicts => "No two commands share a key",
            _ => "No shortcuts match",
        };
        out.push(crate::settings::controls::empty(msg, t).into_any_element());
    }
    out
}

fn heading(page: &'static str, first: bool, t: &Theme) -> AnyElement {
    div()
        .mt(px(if first { 0. } else { GROUP_GAP }))
        .mb_2()
        .text_size(px(fs_md()))
        .font_weight(FontWeight::MEDIUM)
        .text_color(t.text)
        .child(page)
        .into_any_element()
}

fn row(
    d: &SettingsDialog,
    c: &'static Command,
    at: usize,
    (first, last): (bool, bool),
    index: &Index,
    t: &Theme,
    cx: &mut Context<SettingsDialog>,
) -> AnyElement {
    let spot = Spot::Command(c.id);
    let selected = d.shortcuts.spot == spot;
    let clash = !index.conflicts(c.id).is_empty();
    let changed = index.overrides.contains_key(c.id);
    let parts = index.parts(c);
    let recording = d.shortcuts.recording == Some(c.id);
    let dialog = cx.entity().downgrade();
    let content = div()
        .w_full()
        .flex()
        .items_center()
        .gap_2p5()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .gap_1()
                .text_color(t.text)
                .child(div().truncate().child(c.title))
                .when(changed, |r| {
                    r.child(
                        div()
                            .id(("shortcut-changed", at))
                            .flex_none()
                            .size(px(5.))
                            .rounded_full()
                            .bg(t.accent),
                    )
                }),
        )
        .when(clash, |r| {
            r.child(
                div()
                    .id(("shortcut-clash", at))
                    .flex_none()
                    .flex()
                    .items_center()
                    .text_color(t.warning)
                    .child(icon(IconName::Warning, 13.)),
            )
        })
        .child(div().flex().flex_none().items_center().gap_1p5().map(|r| {
            if recording {
                r.child(
                    div()
                        .px_1p5()
                        .py_0p5()
                        .rounded(px(radius_sm()))
                        .border_1()
                        .border_color(t.accent)
                        .bg(t.bg_accent_soft)
                        .text_size(px(fs_sm()))
                        .text_color(t.accent_text)
                        .child("Press keys…"),
                )
            } else if parts.is_empty() {
                r.child(
                    div()
                        .text_size(px(fs_sm()))
                        .text_color(t.text_subtle)
                        .child("Unassigned"),
                )
            } else {
                r.children(keys_or(&parts, t))
            }
        }));
    div()
        .flex()
        .items_center()
        .w_full()
        .id(("shortcut-row", at))
        .aria_label(SharedString::from(c.title))
        .role(Role::ListItem)
        .aria_selected(selected)
        .tab_index(0)
        .cursor_pointer()
        .h(px(ROW_H))
        .py_0()
        .px_4()
        .text_color(t.text)
        .border_x_1()
        .border_t_1()
        .border_color(t.border)
        .when(first, |r| r.rounded_t(px(radius_lg())))
        .when(last, |r| r.border_b_1().rounded_b(px(radius_lg())))
        .bg(if selected { t.bg_selected } else { tint(t) })
        .on_click(move |_, _, cx| {
            let _ = dialog.update(cx, |d, cx| d.show_spot(spot, cx));
        })
        .child(content)
        .into_any_element()
}
