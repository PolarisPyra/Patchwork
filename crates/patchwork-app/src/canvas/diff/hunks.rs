//! The diff drawn with a virtual list: its notes as the viewer's annotations, and each
//! change's actions in a menu on the change's first line.

use super::parse::{Kind, Parsed, Row};
use super::review::{Draft, Review, ReviewNote, anchored_at, note_for};
use quilt::Disableable as _;
use quilt::Sizable as _;
use quilt::button::ButtonVariants as _;
use quilt::ScrollableElement as _;
use super::view::{Line, cell, DiffMode};
use patchwork_ui::editor::Textarea;
use quilt::menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenu, PopupMenuItem};
use std::rc::Rc;

use crate::canvas::Canvas;
use gpui::{
    AnyElement, App, Focusable, FontWeight, Role, SharedString, WeakEntity, Window, div,
    prelude::*, px, relative,
};
use patchwork_client::local::core::source_control::HunkAction;
use patchwork_ui::icons::{IconName, icon};
use patchwork_ui::{Theme, border_focus, font_ui, fs_sm, radius_sm, theme};

impl Canvas {
    /// The diff of the open file in a virtual list, which draws only the lines in view and
    /// scrolls itself. Notes whose lines have left the diff show above it.
    pub(crate) fn diff_view(
        &mut self,
        path: &str,
        t: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(parsed) = self.diff_rows.clone().filter(|p| !p.rows.is_empty()) else {
            return crate::canvas::body::centered(div())
                .child(crate::canvas::body::empty_state(
                    "No changes in this file",
                    t,
                ))
                .into_any_element();
        };
        let rows = &parsed.rows;
        let notes = self.notes_on(path, cx);
        let orphans: Vec<AnyElement> = notes
            .iter()
            .filter(|n| !rows.iter().any(|r| anchored_at(n, r)))
            .map(|n| self.note_card(n, t, window, cx))
            .collect();

        let query = self.diff_find.read(cx).value().trim().to_owned();
        let count = self.diff_state.update_find(&query);
        let toolbar = self.diff_toolbar(count, t, cx);
        let notable = self.revision.is_none() && self.since.is_none();
        let viewer = gpui::list(
            self.diff_state.list.clone(),
            cx.processor(move |this, i: usize, window, cx| {
                let state = &this.diff_state;
                let Some(&line) = state.lines.get(i) else {
                    return div().into_any_element();
                };
                let rows = &parsed.rows;
                let t = *theme(cx);
                let mut group = quilt::v_flex().w_full();
                let mut cells = quilt::h_flex().items_start().w_full();
                let mut anchors = Vec::new();
                match line {
                    Line::Fold(count) => {
                        return patchwork_ui::button(("expand", i))
                            .ghost()
                            .label(format!("Show {count} unchanged lines"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.diff_state.context = None;
                                this.diff_state.rebuild();
                                cx.notify();
                            }))
                            .into_any_element();
                    }
                    Line::Single(index, peer) => {
                        let row = &rows[index];
                        if row.kind == Kind::Hunk && notable {
                            let h = row.hunk;
                            cells = cells.child(hunk_menu(
                                format!("Change {}", h + 1).into(),
                                h,
                                this.busy,
                                this.staged.get(h).copied().unwrap_or(false),
                                Rc::clone(&parsed),
                                cx.weak_entity(),
                            ));
                        }
                        let draw = || {
                            cell(
                                index,
                                row,
                                peer.map(|j| (j, &rows[j])),
                                state,
                                &query,
                                this.diff_wrap,
                                &t,
                            )
                        };
                        cells = cells.child(draw());
                        if state.mode == DiffMode::Split && row.kind == Kind::Ctx {
                            let mut old = div().flex_1().min_w_0().flex();
                            old = old.child(cell(
                                index,
                                &Row {
                                    new_no: row.old_no,
                                    ..row.clone()
                                },
                                None,
                                state,
                                &query,
                                this.diff_wrap,
                                &t,
                            ));
                            cells = quilt::h_flex()
                                .items_start()
                                .w_full()
                                .child(old)
                                .child(draw());
                        }
                        anchors.push(index);
                    }
                    Line::Pair(left, right) => {
                        for (index, peer) in [(left, right), (right, left)] {
                            if let Some(index) = index {
                                anchors.push(index);
                                cells = cells.child(cell(
                                    index,
                                    &rows[index],
                                    peer.map(|j| (j, &rows[j])),
                                    state,
                                    &query,
                                    this.diff_wrap,
                                    &t,
                                ));
                            } else {
                                cells = cells.child(div().flex_1());
                            }
                        }
                    }
                }
                let line_drafts: Vec<Draft> = if notable {
                    anchors
                        .iter()
                        .filter(|&&idx| rows[idx].kind != Kind::Hunk)
                        .filter_map(|&idx| note_for(rows, idx, idx))
                        .collect()
                } else {
                    Vec::new()
                };
                let canvas = cx.weak_entity();
                let line_el = div()
                    .id(("diff-line", i))
                    .when(this.diff_hover, |el| el.hover(move |el| el.opacity(0.82)))
                    .child(cells);
                let line_el = if line_drafts.is_empty() {
                    line_el.into_any_element()
                } else {
                    line_el
                        .context_menu(move |mut menu, _, _| {
                            for draft in &line_drafts {
                                let canvas = canvas.clone();
                                let draft = draft.clone();
                                let label = format!("Note on {}…", draft.place);
                                menu = menu.item(PopupMenuItem::new(label).on_click(
                                    move |_, window, cx| {
                                        let _ = canvas.update(cx, |this, cx| {
                                            this.start_draft(draft.clone(), window, cx);
                                        });
                                    },
                                ));
                            }
                            menu
                        })
                        .into_any_element()
                };
                group = group.child(line_el);
                for index in anchors {
                    for note in notes.iter().filter(|note| anchored_at(note, &rows[index])) {
                        group = group.child(this.note_card(note, &t, window, cx));
                    }
                    if let Some(draft) = &this.draft
                        && draft.row == index
                    {
                        group = group.child(this.note_editor(&draft.place, false, &t, window, cx));
                    }
                }
                group.into_any_element()
            }),
        )
        .size_full();
        let char_w = fs_sm() * 0.62;
        let min_w = if self.diff_wrap || self.diff_state.widest_chars == 0 {
            None
        } else {
            let line_w = self.diff_state.widest_chars as f32 * char_w + 96.;
            Some(if self.diff_state.mode == DiffMode::Split {
                line_w * 2.
            } else {
                line_w
            })
        };
        let list_area = if let Some(min_w) = min_w {
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .child(
                    div()
                        .id("diff-x-scroll")
                        .size_full()
                        .overflow_x_scroll()
                        // The list scrolls down on its own; without this the wheel also
                        // scrolls this sideways and the view drifts diagonally.
                        .restrict_scroll_to_axis()
                        .track_scroll(&self.diff_x_scroll)
                        .child(div().h_full().min_w_full().min_w(px(min_w)).child(viewer)),
                )
                .scrollbar(&self.diff_x_scroll, quilt::ScrollbarAxis::Horizontal)
                .into_any_element()
        } else {
            div().flex_1().min_h_0().child(viewer).into_any_element()
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap_3()
            .p_3()
            .child(toolbar)
            .when(!orphans.is_empty(), |d| {
                d.child(div().flex_none().flex().flex_col().children(orphans))
            })
            .child(list_area)
            .into_any_element()
    }

    /// The review notes on the file at `path`.
    fn notes_on(&self, path: &str, cx: &App) -> Vec<ReviewNote> {
        cx.try_global::<Review>()
            .map(|r| {
                r.notes(&self.project_id)
                    .iter()
                    .filter(|n| n.path == path)
                    .cloned()
                    .collect()
            })
            .unwrap_or_default()
    }

    fn start_draft(&mut self, draft: Draft, window: &mut Window, cx: &mut Context<Self>) {
        self.editing = None;
        self.draft = Some(draft);
        self.note_input
            .update(cx, |n, cx| n.set_value("", window, cx));
        window.focus(&self.note_input.focus_handle(cx), cx);
        cx.notify();
    }

    pub(crate) fn cancel_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.draft = None;
        self.editing = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Saves the note being written or edited, when it has text.
    pub(crate) fn save_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.note_input.read(cx).value().trim().to_string();
        if text.is_empty() {
            return;
        }
        let project = self.project_id.clone();
        if let Some(id) = self.editing.take() {
            let review = cx.default_global::<Review>();
            if let Some(note) = review
                .notes
                .get_mut(&project)
                .and_then(|list| list.iter_mut().find(|n| n.id == id))
            {
                note.text = text;
            }
        } else if let (Some(draft), Some(path)) = (self.draft.take(), self.path.clone()) {
            let review = cx.default_global::<Review>();
            review.next += 1;
            let id = review.next;
            review.notes.entry(project).or_default().push(ReviewNote {
                id,
                path,
                place: draft.place,
                anchor: draft.anchor,
                excerpt: draft.excerpt,
                text,
            });
        }
        self.cancel_note(window, cx);
    }

    fn note_editor(
        &self,
        place: &str,
        editing: bool,
        t: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let label = format!("Note on {place}");
        let has_text = !self.note_input.read(cx).value().trim().is_empty();
        let focused = self.note_input.focus_handle(cx).is_focused(window);
        if *self.note_label.borrow() != label {
            self.note_label.replace(label.clone());
            let hint = label.clone();
            self.note_input
                .update(cx, |n, cx| n.set_placeholder(hint, window, cx));
        }
        let save = if editing { "Save" } else { "Add note" };
        div()
            .id("note-editor")
            .role(Role::Group)
            .aria_label(label)
            .flex()
            .flex_col()
            .gap_2()
            .font_family(font_ui())
            .text_size(px(fs_sm()))
            .line_height(relative(1.5))
            .child(
                div()
                    .min_h(px(60.))
                    .rounded(px(radius_sm()))
                    .border_1()
                    .border_color(if focused { border_focus() } else { t.border })
                    .bg(t.bg_input)
                    .px_2()
                    .py_1()
                    .child(Textarea::new(&self.note_input)),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        patchwork_ui::button("note-cancel")
                            .small()
                            .label("Cancel")
                            .on_click(
                                cx.listener(|this, _, window, cx| this.cancel_note(window, cx)),
                            ),
                    )
                    .child(
                        patchwork_ui::button("note-save")
                            .primary()
                            .small()
                            .disabled(!has_text)
                            .label(save)
                            .when(has_text, |b| {
                                b.on_click(
                                    cx.listener(|this, _, window, cx| this.save_note(window, cx)),
                                )
                            }),
                    ),
            )
            .into_any_element()
    }

    fn note_card(
        &self,
        note: &ReviewNote,
        t: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.editing == Some(note.id) {
            return self.note_editor(&note.place, true, t, window, cx);
        }
        let group = SharedString::from(format!("note-{}", note.id));
        let small = |id: String, label: String, name: IconName| {
            patchwork_ui::button(SharedString::from(id))
                .ghost()
                .xsmall()
                .accessibility_label(label)
                .size_5()
                .px_0()
                .flex_none()
                .rounded(px(radius_sm()))
                .text_color(t.text_muted)
                .opacity(0.)
                .group_hover(group.clone(), |s| s.opacity(1.))
                .focus(|s| s.opacity(1.))
                .child(patchwork_ui::icons::icon(name, 13.))
        };
        let (id, text) = (note.id, note.text.clone());
        let place = note.place.clone();
        // The hover buttons' commands, for a pointer that rests elsewhere on the note.
        let menu = {
            let canvas = cx.entity().downgrade();
            let text = text.clone();
            move |m: PopupMenu, _: &mut Window, _: &mut Context<PopupMenu>| {
                let (edit, delete, text) = (canvas.clone(), canvas.clone(), text.clone());
                m.item(
                    PopupMenuItem::new("Edit note")
                        .icon(IconName::PencilSimple)
                        .on_click(move |_, window, cx| {
                            let text = text.clone();
                            let _ =
                                edit.update(cx, |this, cx| this.edit_note(id, text, window, cx));
                        }),
                )
                .separator()
                .item(
                    PopupMenuItem::element(|_, cx| {
                        div()
                            .text_color(patchwork_ui::theme(cx).danger)
                            .child("Delete note")
                    })
                    .icon(IconName::Trash)
                    .on_click(move |_, window, cx| {
                        let _ = delete.update(cx, |this, cx| this.delete_note(id, window, cx));
                    }),
                )
            }
        };
        div()
            .id(SharedString::from(format!("note-card-{}", note.id)))
            .group(group.clone())
            .role(Role::Note)
            .aria_label(format!("Note on {}", note.place))
            .flex()
            .items_start()
            .gap_2()
            .px_3()
            .py_1()
            .font_family(font_ui())
            .text_size(px(fs_sm()))
            .line_height(relative(1.5))
            .child(
                icon(IconName::ChatText, 14.)
                    .mt_0p5()
                    .text_color(t.accent_text),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .font_weight(FontWeight::NORMAL)
                    .child(note.text.clone()),
            )
            .child(
                small(
                    format!("edit-note-{id}"),
                    format!("Edit note on {place}"),
                    IconName::PencilSimple,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.edit_note(id, text.clone(), window, cx);
                })),
            )
            .child(
                small(
                    format!("delete-note-{id}"),
                    format!("Delete note on {place}"),
                    IconName::Trash,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.delete_note(id, window, cx);
                })),
            )
            .context_menu(menu)
            .into_any_element()
    }

    /// Opens note `id`, which says `text`, in the editor in its place.
    fn edit_note(&mut self, id: usize, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.draft = None;
        self.editing = Some(id);
        self.note_input
            .update(cx, |n, cx| n.set_value(text, window, cx));
        window.focus(&self.note_input.focus_handle(cx), cx);
        cx.notify();
    }

    /// Deletes note `id`, with a toast offering to put it back.
    fn delete_note(&mut self, id: usize, window: &mut Window, cx: &mut Context<Self>) {
        if cx.default_global::<Review>().delete(&self.project_id, id) {
            undo_toast(self.project_id.clone(), cx.entity().downgrade(), window, cx);
        }
        cx.notify();
    }
}

/// Marks the toast offering to undo a deleted note, so a newer one replaces it.
struct NoteDeleted;

/// Tells the user the note is gone, with an Undo that puts it back.
fn undo_toast(project: String, canvas: WeakEntity<Canvas>, window: &mut Window, cx: &mut App) {
    let note = patchwork_ui::undo_toast::<NoteDeleted>(
        "Note deleted",
        "undo-note-delete",
        move |_, cx| {
            cx.default_global::<Review>().undo_delete(&project);
            let _ = canvas.update(cx, |_, cx| cx.notify());
        },
    );
    patchwork_ui::push_toast(note, window, cx);
}

/// The button on a change's first line, with a menu to note, discard, stage or unstage it.
fn hunk_menu(
    label: SharedString,
    hunk: usize,
    busy: bool,
    staged: bool,
    parsed: Rc<Parsed>,
    canvas: gpui::WeakEntity<Canvas>,
) -> impl IntoElement {
    let n = hunk + 1;
    patchwork_ui::button(SharedString::from(format!("hunk-menu-{hunk}")))
        .ghost()
        .xsmall()
        .accessibility_label(label)
        .icon(IconName::DotsThree)
        .dropdown_menu(move |menu, _, _| {
            let rows = &parsed.rows;
            let header = rows
                .iter()
                .position(|r| r.hunk == hunk && r.kind == Kind::Hunk);
            let end = rows.iter().rposition(|r| r.hunk == hunk);
            let draft = header.zip(end).and_then(|(h, e)| note_for(rows, h + 1, e));
            let text = parsed.hunks.get(hunk).cloned().unwrap_or_default();
            let act = |action: HunkAction| {
                let canvas = canvas.clone();
                let text = text.clone();
                move |_: &gpui::ClickEvent, window: &mut Window, cx: &mut App| {
                    let _ = canvas.update(cx, |this, cx| {
                        if !this.busy {
                            this.act_on_hunk(text.clone(), action, window, cx);
                        }
                    });
                }
            };
            let (stage, stage_action) = if staged {
                (format!("Unstage change {n}"), HunkAction::Unstage)
            } else {
                (format!("Stage change {n}"), HunkAction::Stage)
            };
            let note_canvas = canvas.clone();
            menu.item(
                PopupMenuItem::new(format!("Note on change {n}…"))
                    .disabled(draft.is_none())
                    .on_click(move |_, window, cx| {
                        if let Some(draft) = draft.clone() {
                            let _ = note_canvas
                                .update(cx, |this, cx| this.start_draft(draft, window, cx));
                        }
                    }),
            )
            .item(
                PopupMenuItem::new(stage)
                    .disabled(busy)
                    .on_click(act(stage_action)),
            )
            // Discarding loses work, so it comes last, under a line.
            .separator()
            .item(
                PopupMenuItem::new(format!("Discard change {n}…"))
                    .disabled(busy)
                    .on_click(act(HunkAction::Discard)),
            )
        })
}
