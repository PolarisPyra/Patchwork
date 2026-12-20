//! The text field drawn: its lines shaped and wrapped, the selection and the caret. A single-line
//! field never wraps; it scrolls sideways to keep the caret in view.

use std::ops::Range;

use gpui::{
    App, Bounds, CursorStyle, Font, FontStyle, FontWeight, StrikethroughStyle, ElementId,
    DispatchPhase, ElementInputHandler, Entity, GlobalElementId, Hsla, LayoutId, MouseButton,
    MouseMoveEvent, MouseUpEvent, PaintQuad, Pixels, Point, Role, SharedString, Style, TextRun,
    UnderlineStyle, Window, div, fill, point, prelude::*, px, relative, size,
};
use quilt::menu::ContextMenuExt as _;
use super::markdown;
use super::field::{DrawnLine, TextArea};
use crate::icons::IconName;
use crate::{font_mono, theme};

impl Render for TextArea {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.follow_blink(window, cx);
        div()
            .id("text-area")
            .role(if self.single_line {
                Role::TextInput
            } else {
                Role::MultilineTextInput
            })
            .aria_label(if self.label.is_empty() {
                self.placeholder.clone()
            } else {
                self.label.clone()
            })
            .aria_placeholder(self.placeholder.clone())
            .key_context("TextArea")
            .track_focus(&self.focus)
            .tab_index(0)
            .cursor(CursorStyle::IBeam)
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::up))
            .on_action(cx.listener(Self::down))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_up))
            .on_action(cx.listener(Self::select_down))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::paste_plain))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::newline))
            .on_action(cx.listener(Self::submit))
            .on_action(cx.listener(Self::ctrl_submit))
            .on_action(cx.listener(Self::tab))
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::redo))
            .on_action(cx.listener(Self::word_left))
            .on_action(cx.listener(Self::word_right))
            .on_action(cx.listener(Self::select_word_left))
            .on_action(cx.listener(Self::select_word_right))
            .on_action(cx.listener(Self::delete_word_left))
            .on_action(cx.listener(Self::delete_word_right))
            .on_action(cx.listener(Self::select_home))
            .on_action(cx.listener(Self::select_end))
            .on_action(cx.listener(Self::top))
            .on_action(cx.listener(Self::bottom))
            .on_action(cx.listener(Self::select_top))
            .on_action(cx.listener(Self::select_bottom))
            .on_action(cx.listener(Self::page_up))
            .on_action(cx.listener(Self::page_down))
            .on_action(cx.listener(Self::select_page_up))
            .on_action(cx.listener(Self::select_page_down))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_down(MouseButton::Middle, cx.listener(Self::paste_primary))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::place_for_menu))
            .w_full()
            .child(TextElement {
                area: cx.entity(),
                theme: theme_colors(self.form, cx),
                chips: chip_colors(cx),
                place: theme(cx).accent_text,
            })
            .context_menu({
                let field = cx.entity();
                move |menu, _, cx| TextArea::edit_menu(&field, menu, cx)
            })
    }
}

/// Lays the text out at the field's width and draws it with its selection and caret.
struct TextElement {
    area: Entity<TextArea>,
    /// The theme's text, `text_subtle` and selection colors, read as the field is built: a part
    /// of the window drawn in the other scheme builds it in that one's, and a menu's field is laid
    /// out after that part is done.
    theme: [Hsla; 3],
    /// Each kind of chip's text and background, read with `theme`.
    chips: [(Hsla, Hsla); 5],
    /// A file's or folder's name and icon, drawn as a link is, read with `theme`.
    place: Hsla,
}

/// The colors a field takes from the theme when its owner sets none.
fn theme_colors(form: bool, cx: &App) -> [Hsla; 3] {
    let t = theme(cx);
    if form {
        // Form fields keep the look the app's other inputs have: a muted placeholder and the
        // selected-row fill behind selected text.
        [t.text, t.text_muted, t.bg_selected]
    } else {
        [t.text, t.text_subtle, t.text_selection()]
    }
}

/// Each kind of chip's text and background, by its sigil.
fn chip_colors(cx: &App) -> [(Hsla, Hsla); 5] {
    let t = theme(cx);
    markdown::SIGILS.map(|sigil| t.chip(sigil))
}

struct Prepainted {
    pub(crate) lines: Vec<DrawnLine>,
    /// Where each file's icon is drawn, which one, and its color.
    icons: Vec<(Bounds<Pixels>, IconName, Hsla)>,
    quads: Vec<PaintQuad>,
    caret: Option<PaintQuad>,
    revealed: (usize, usize),
    scroll_x: Pixels,
}

/// How a run of text is drawn: its colours and the Markdown style of each byte, if the field
/// styles Markdown.
#[derive(Clone, Copy)]
struct Look<'a> {
    color: Hsla,
    mark_color: Hsla,
    chips: [(Hsla, Hsla); 5],
    place: Hsla,
    styles: Option<&'a [u8]>,
}

/// The field's font and size, read where the field is laid out. Layout is measured later, outside
/// the field's text style, so the measure takes these rather than the window's style of that time.
fn field_font(window: &Window) -> (Font, Pixels) {
    let style = window.text_style();
    (style.font(), style.font_size.to_pixels(window.rem_size()))
}

/// Shapes `text` one `\n`-line at a time in `font`, wrapped to `width` when there is one.
fn shape(
    text: &str,
    look: Look<'_>,
    font: &(Font, Pixels),
    width: Option<Pixels>,
    line_height: Pixels,
    marked: Option<&Range<usize>>,
    window: &mut Window,
) -> Vec<DrawnLine> {
    let (base, font_size) = (&font.0, font.1);
    let underline = UnderlineStyle {
        color: Some(look.color),
        thickness: px(1.),
        wavy: false,
    };
    // The look of the byte at `i`: its Markdown style, and whether the input method marks it.
    let key = |i: usize| {
        let flags = look.styles.and_then(|s| s.get(i).copied()).unwrap_or(0);
        (flags, marked.is_some_and(|m| m.contains(&i)))
    };
    let run = |len: usize, (flags, composing): (u8, bool)| {
        let chip = (flags & markdown::MENTION != 0)
            .then(|| look.chips.get(usize::from(flags & markdown::KIND)).copied())
            .flatten();
        let mut font = base.clone();
        if flags & markdown::BOLD != 0 {
            font.weight = FontWeight::BOLD;
        }
        if flags & markdown::ITALIC != 0 {
            font.style = FontStyle::Italic;
        }
        if flags & markdown::CODE != 0 {
            font.family = font_mono();
        }
        // A file's or folder's name is drawn as a link is; its `@` keeps its room for the icon
        // drawn over it.
        let place = flags & markdown::MENTION != 0 && flags & markdown::KIND >= markdown::FILE;
        let hidden = place && flags & markdown::MARK != 0;
        TextRun {
            len,
            font,
            color: if hidden {
                gpui::transparent_black()
            } else if place {
                look.place
            } else if let Some((ink, _)) = chip {
                ink
            } else if flags & markdown::MARK != 0 {
                look.mark_color
            } else {
                look.color
            },
            background_color: chip.map(|(_, background)| background),
            underline: composing.then_some(underline),
            strikethrough: (flags & markdown::STRIKE != 0).then_some(StrikethroughStyle {
                color: Some(look.color),
                thickness: px(1.),
            }),
        }
    };
    let mut lines = Vec::new();
    let mut start = 0;
    let mut top = px(0.);
    for line in text.split('\n') {
        let end = start + line.len();
        let mut runs = Vec::new();
        let mut from = start;
        for (i, _) in line.char_indices().map(|(i, c)| (start + i, c)).skip(1) {
            if key(i) != key(from) {
                runs.push(run(i - from, key(from)));
                from = i;
            }
        }
        runs.push(run(end - from, key(from)));
        let shaped = window
            .text_system()
            .shape_text(
                SharedString::from(line.to_string()),
                font_size,
                &runs,
                width,
                None,
            )
            .ok()
            .and_then(|mut v| (!v.is_empty()).then(|| v.remove(0)));
        if let Some(layout) = shaped {
            let height = layout.size(line_height).height.max(line_height);
            lines.push(DrawnLine { start, layout, top });
            top += height;
        }
        start = end + 1;
    }
    lines
}

impl Element for TextElement {
    type RequestLayoutState = ();
    type PrepaintState = Prepainted;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let area = self.area.read(cx);
        let text = if area.content.is_empty() {
            area.placeholder.to_string()
        } else {
            area.shown()
        };
        let line_height = window.line_height();
        let font = field_font(window);
        let styles = area.shown_styles();
        let wraps = !area.single_line;
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        let layout = window.request_measured_layout(style, move |known, available, window, _| {
            let width = known.width.unwrap_or(match available.width {
                gpui::AvailableSpace::Definite(w) => w,
                _ => px(10_000.),
            });
            let look = Look {
                color: gpui::white(),
                mark_color: gpui::white(),
                chips: [(gpui::white(), gpui::white()); 5],
                place: gpui::white(),
                styles: styles.as_deref(),
            };
            let lines = shape(
                &text,
                look,
                &font,
                wraps.then_some(width),
                line_height,
                None,
                window,
            );
            let height = lines.last().map_or(line_height, |l| {
                l.top + l.layout.size(line_height).height.max(line_height)
            });
            size(width, height)
        });
        (layout, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let [text, subtle, selection] = self.theme;
        let area = self.area.read(cx);
        let text_color = area.text_color.unwrap_or(text);
        let placeholder_color = area.placeholder_color.unwrap_or(subtle);
        // A selection the field keeps while another part has the keys is drawn fainter.
        let selection_color = area.selection_color.unwrap_or(selection);
        let selection_color = if area.focus.is_focused(window) {
            selection_color
        } else {
            selection_color.opacity(0.5)
        };
        let line_height = window.line_height();
        let empty = area.content.is_empty();
        let (text, color) = if empty {
            (area.placeholder.to_string(), placeholder_color)
        } else {
            (area.shown(), text_color)
        };
        let marked = area
            .marked
            .clone()
            .map(|m| area.shown_offset(m.start)..area.shown_offset(m.end));
        let lines = shape(
            &text,
            Look {
                color,
                mark_color: placeholder_color,
                chips: self.chips,
                place: self.place,
                styles: area.shown_styles().as_deref(),
            },
            &field_font(window),
            (!area.single_line).then_some(bounds.size.width),
            line_height,
            marked.as_ref(),
            window,
        );
        let caret_color = text_color;
        let selected = if empty {
            0..0
        } else {
            area.shown_offset(area.selected.start)..area.shown_offset(area.selected.end)
        };
        let cursor = if empty {
            0
        } else {
            area.shown_offset(area.cursor())
        };
        // Positions are found against these lines, not the ones from the last frame.
        let at = |offset: usize| -> Option<Point<Pixels>> {
            let line = lines.iter().rev().find(|l| l.start <= offset)?;
            let p = line
                .layout
                .position_for_index(offset - line.start, line_height)?;
            Some(point(p.x, p.y + line.top))
        };
        // A single line wider than the field scrolls just far enough to show the caret.
        let scroll_x = if area.single_line {
            let end = lines
                .first()
                .and_then(|l| l.layout.position_for_index(text.len(), line_height))
                .map_or(px(0.), |p| p.x);
            let room = (bounds.size.width - px(2.)).max(px(0.));
            let caret = at(cursor).map_or(px(0.), |p| p.x);
            let mut x = area.scroll_x;
            if caret - x > room {
                x = caret - room;
            }
            if caret < x {
                x = caret;
            }
            x.min((end - room).max(px(0.))).max(px(0.))
        } else {
            px(0.)
        };
        let origin = bounds.origin - point(scroll_x, px(0.));
        // Each file's or folder's icon, in the room its hidden `@` is drawn as, a space after it.
        let font_size = field_font(window).1;
        let styles = area.styles();
        let icons = area
            .places()
            .iter()
            .filter(|(_, len)| *len > 0 && !empty)
            .filter_map(|&(pos, len)| {
                let start = area.shown_offset(pos);
                let a = at(start)?;
                let room = at(start + len)
                    .filter(|b| b.y == a.y)
                    .map_or(font_size, |b| b.x - a.x);
                let side = (font_size * 1.15).min(room * 0.8).min(line_height);
                let corner = point(a.x, a.y + (line_height - side) / 2.);
                let kind = styles
                    .as_ref()
                    .and_then(|s| s.get(pos))
                    .map(|f| f & markdown::KIND);
                let name = if kind == Some(markdown::FOLDER) {
                    IconName::FolderSimple
                } else {
                    IconName::File
                };
                Some((
                    Bounds::new(origin + corner, size(side, side)),
                    name,
                    self.place,
                ))
            })
            .collect();
        let mut quads = Vec::new();
        if !selected.is_empty()
            && let (Some(a), Some(b)) = (at(selected.start), at(selected.end))
        {
            let right = bounds.size.width;
            let mut row = |x0: Pixels, x1: Pixels, y: Pixels| {
                quads.push(fill(
                    Bounds::from_corners(
                        origin + point(x0, y),
                        origin + point(x1.max(x0 + px(4.)), y + line_height),
                    ),
                    selection_color,
                ));
            };
            if a.y == b.y {
                row(a.x, b.x, a.y);
            } else {
                row(a.x, right, a.y);
                let mut y = a.y + line_height;
                while y < b.y {
                    row(px(0.), right, y);
                    y += line_height;
                }
                row(px(0.), b.x, b.y);
            }
        }
        // When the caret or the text changed, the box the field scrolls in brings the caret's line
        // into view, as a new line from Shift+Enter at the bottom would otherwise be hidden.
        let revealed = (area.cursor(), area.content.len());
        let view = area.scroll.bounds();
        if revealed != area.revealed
            && view.size.height > px(0.)
            && let Some(p) = at(area.shown_offset(area.cursor()))
        {
            let (top, bottom) = (bounds.top() + p.y, bounds.top() + p.y + line_height);
            let mut offset = area.scroll.offset();
            if top < view.top() {
                offset.y += view.top() - top;
            } else if bottom > view.bottom() {
                offset.y -= bottom - view.bottom();
            }
            if offset != area.scroll.offset() {
                area.scroll.set_offset(offset);
                window.request_animation_frame();
            }
        }
        // While selected text is dragged, the caret shows where it would go.
        let caret = match area.drop_at {
            Some(to) => at(area.shown_offset(to)),
            None => (selected.is_empty() && area.blink.visible())
                .then(|| at(cursor))
                .flatten(),
        };
        let caret = caret.map(|p| {
            fill(
                Bounds::new(origin + p, size(px(1.), line_height)),
                caret_color,
            )
        });
        Prepainted {
            lines,
            icons,
            quads,
            caret,
            revealed,
            scroll_x,
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let area = self.area.read(cx);
        let focus = area.focus.clone();
        // A press on the field follows the pointer over the whole window until it is let go.
        if area.selecting || area.moving.is_some() {
            let field = self.area.clone();
            window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble {
                    field.update(cx, |field, cx| field.drag(e.position, window, cx));
                }
            });
            let field = self.area.clone();
            window.on_mouse_event(move |e: &MouseUpEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble && e.button == MouseButton::Left {
                    field.update(cx, |field, cx| field.end_drag(e, window, cx));
                }
            });
        }
        // Where the text starts, left of the field by however far it is scrolled. Positions from
        // the mouse and the input method are measured from here.
        let scroll_x = prepaint.scroll_x;
        let text_bounds = Bounds::new(bounds.origin - point(scroll_x, px(0.)), bounds.size);
        window.handle_input(
            &focus,
            ElementInputHandler::new(text_bounds, self.area.clone()),
            cx,
        );
        let line_height = window.line_height();
        let mask = gpui::ContentMask { bounds };
        window.with_content_mask(Some(mask), |window| {
            for quad in prepaint.quads.drain(..) {
                window.paint_quad(quad);
            }
            for line in &prepaint.lines {
                if let Err(e) = line.layout.paint(
                    text_bounds.origin + point(px(0.), line.top),
                    line_height,
                    gpui::TextAlign::Left,
                    None,
                    window,
                    cx,
                ) {
                    log::warn!(error:% = e; "could not draw the composer's text: {{error}}");
                }
            }
            for (at, name, color) in prepaint.icons.drain(..) {
                if let Err(e) = window.paint_svg(
                    at,
                    SharedString::new_static(name.asset_path()),
                    None,
                    gpui::TransformationMatrix::default(),
                    color,
                    cx,
                ) {
                    log::warn!(error:% = e; "could not draw a file's icon: {{error}}");
                }
            }
            if focus.is_focused(window)
                && let Some(caret) = prepaint.caret.take()
            {
                window.paint_quad(caret);
            }
        });
        let lines = std::mem::take(&mut prepaint.lines);
        let revealed = prepaint.revealed;
        self.area.update(cx, |area, _| {
            area.revealed = revealed;
            area.lines = lines;
            area.bounds = Some(text_bounds);
            area.scroll_x = scroll_x;
            area.line_height = line_height;
        });
    }
}
