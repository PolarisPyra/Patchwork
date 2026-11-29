//! The diff drawn with gpui-kit's viewer: its notes as the viewer's annotations, and each
//! change's actions in a menu on the change's first line.

// Rust guideline compliant 2026-11-29

use super::parse::{Kind, Parsed, Row};
use super::review::{Draft, Review, ReviewNote, anchored_at, note_for};
use gpui::component::Disableable as _;
use gpui::component::Sizable as _;
use gpui::component::button::ButtonVariants as _;
use gpui::component::diff::{
    Diff, DiffAnnotation, DiffGutterMarker, DiffHoverHighlight, DiffLinePosition, DiffSide,
    DiffSpanHighlight,
};
use gpui::component::input::Textarea;
use gpui::component::WindowExt as _;
use gpui::component::ActiveTheme as _;
use gpui::component::menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui::component::notification::Notification;
use std::rc::Rc;

use crate::Canvas;
use gpui::{
    AnyElement, App, ElementId, Focusable, FontWeight, Role, SharedString, WeakEntity, Window, div,
    prelude::*, px, relative,
};
use patchwork_client::local::core::source_control::HunkAction;
use patchwork_design_icons::{IconName, icon};
use patchwork_design_theme::{Theme, border_focus, font_ui, fs_sm, radius_sm, theme};

/// What an annotation on the diff holds.
#[derive(Clone)]
enum Shown {
    Note(ReviewNote),
    Draft(String),
}

/// Where `row` is in the viewer: removed lines by their old number, the rest by their new one.
fn position_of(path: &SharedString, row: &Row) -> Option<DiffLinePosition> {
    let (side, line) = match row.kind {
        Kind::Hunk => return None,
        Kind::Del => (DiffSide::Original, row.old_no?),
        Kind::Add | Kind::Ctx => (DiffSide::Modified, row.new_no?),
    };
    Some(DiffLinePosition::new(path.clone(), side, line as usize))
}

impl Canvas {
    /// The diff of the open file in gpui-kit's viewer, which draws only the lines in view and
    /// scrolls itself. Notes whose lines have left the diff show above it.
    pub(crate) fn diff_view(
        &mut self,
        path: &str,
        t: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(parsed) = self.diff_rows.clone().filter(|p| !p.rows.is_empty()) else {
            return crate::body::centered(div())
                .child(crate::body::empty_state("No changes in this file", t))
                .into_any_element();
        };
        let Some(file) = self
            .diff_state
            .read(cx)
            .files()
            .first()
            .map(|f| f.path().clone())
        else {
            return div().into_any_element();
        };
        let rows = &parsed.rows;
        let notes = self.notes_on(path, cx);
        let orphans: Vec<AnyElement> = notes
            .iter()
            .filter(|n| !rows.iter().any(|r| anchored_at(n, r)))
            .map(|n| self.note_card(n, t, window, cx))
            .collect();

        let mut shown: Vec<(ElementId, Shown)> = Vec::new();
        let mut annotations = Vec::new();
        for note in &notes {
            let Some(pos) = rows
                .iter()
                .find(|r| anchored_at(note, r))
                .and_then(|r| position_of(&file, r))
            else {
                continue;
            };
            let id = ElementId::from(SharedString::from(format!("note-{}", note.id)));
            annotations.push(DiffAnnotation::line(id.clone(), pos));
            shown.push((id, Shown::Note(note.clone())));
        }
        if let Some(draft) = &self.draft
            && let Some(pos) = rows.get(draft.row).and_then(|r| position_of(&file, r))
        {
            let id = ElementId::from(SharedString::from("note-draft"));
            annotations.push(DiffAnnotation::line(id.clone(), pos));
            shown.push((id, Shown::Draft(draft.place.clone())));
        }
        let shown = Rc::new(shown);

        // A commit's changes, or a branch's, are read, not staged, discarded or sent back for
        // review.
        let notable = self.revision.is_none() && self.since.is_none();
        let canvas = cx.entity().downgrade();
        // The find field's text, marked wherever it is in the diff's lines.
        let query = self.diff_find.read(cx).value().trim().to_string();
        let found: Vec<DiffSpanHighlight> = rows
            .iter()
            .filter_map(|r| Some((position_of(&file, r)?, r)))
            .flat_map(|(pos, r)| {
                super::toolbar::find_in(&r.text, &query)
                    .into_iter()
                    .map(move |span| DiffSpanHighlight::new(pos.clone(), span))
            })
            .collect();
        let toolbar = self.diff_toolbar(found.len(), t, cx);
        let mut viewer = Diff::new(&self.diff_state)
            .soft_wrap(self.diff_wrap)
            .hover_highlight(if self.diff_hover {
                DiffHoverHighlight::Both
            } else {
                DiffHoverHighlight::None
            })
            .span_highlights(found)
            .annotations(annotations)
            .render_annotation({
                let canvas = canvas.clone();
                move |annotation, window, cx| {
                    let Some((_, what)) = shown.iter().find(|(id, _)| id == annotation.id()) else {
                        return div().into_any_element();
                    };
                    let what = what.clone();
                    canvas
                        .update(cx, |this, cx| {
                            let t = *theme(cx);
                            match &what {
                                Shown::Note(note) => this.note_card(note, &t, window, cx),
                                Shown::Draft(place) => {
                                    this.note_editor(place, false, &t, window, cx)
                                }
                            }
                        })
                        .unwrap_or_else(|_| div().into_any_element())
                }
            });
        if notable {
            let markers: Vec<DiffGutterMarker> = parsed
                .hunks
                .iter()
                .enumerate()
                .filter_map(|(h, _)| {
                    let first = rows.iter().find(|r| r.hunk == h && r.kind != Kind::Hunk)?;
                    let pos = position_of(&file, first)?;
                    Some(
                        DiffGutterMarker::new(SharedString::from(format!("hunk-{h}")), pos)
                            .with_label(format!("Change {}", h + 1)),
                    )
                })
                .collect();
            let marker_parsed = Rc::clone(&parsed);
            viewer = viewer
                .gutter_markers(markers)
                .render_gutter_marker(move |marker, _, cx| {
                    let hunk = marker
                        .id()
                        .to_string()
                        .rsplit('-')
                        .next()
                        .and_then(|n| n.parse::<usize>().ok())
                        .unwrap_or(0);
                    let (busy, staged) = canvas
                        .read_with(cx, |this, _| {
                            (this.busy, this.staged.get(hunk).copied().unwrap_or(false))
                        })
                        .unwrap_or((true, false));
                    hunk_menu(
                        marker.label().clone(),
                        hunk,
                        busy,
                        staged,
                        Rc::clone(&marker_parsed),
                        canvas.clone(),
                    )
                });
        }
        // As gpui-kit's example lays it out: the bar, then the bordered viewer with the file's
        // header, filling the rest.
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
            .child(div().flex_1().min_h_0().child(viewer))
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
                        patchwork_design_theme::button("note-cancel")
                            .small()
                            .label("Cancel")
                            .on_click(
                                cx.listener(|this, _, window, cx| this.cancel_note(window, cx)),
                            ),
                    )
                    .child(
                        patchwork_design_theme::button("note-save")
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
            patchwork_design_theme::button(SharedString::from(id))
                .ghost()
                .xsmall()
                .tooltip(label.clone())
                .accessibility_label(label)
                .size_5()
                .px_0()
                .flex_none()
                .rounded(px(radius_sm()))
                .text_color(t.text_muted)
                .opacity(0.)
                .group_hover(group.clone(), |s| s.opacity(1.))
                .focus(|s| s.opacity(1.))
                .child(patchwork_design_icons::icon(name, 13.))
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
                        div().text_color(cx.theme().danger).child("Delete note")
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
    let note = Notification::new()
        .id::<NoteDeleted>()
        .message("Note deleted")
        .action(move |_, _, _| {
            let (project, canvas) = (project.clone(), canvas.clone());
            patchwork_design_theme::button("undo-note-delete")
                .small()
                .label("Undo")
                .on_click(move |_, window, cx| {
                    cx.default_global::<Review>().undo_delete(&project);
                    let _ = canvas.update(cx, |_, cx| cx.notify());
                    window.remove_notification::<NoteDeleted>(cx);
                })
        })
        // An action keeps a toast up; this one is a passing offer.
        .autohide(true);
    window.push_notification(note, cx);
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
    patchwork_design_theme::button(SharedString::from(format!("hunk-menu-{hunk}")))
        .ghost()
        .xsmall()
        .tooltip(label.clone())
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
