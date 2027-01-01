//! A message the person sent and the chips of what was
//! attached to it. A message whose turn can be undone offers Restore, and
//! a very long one, such as a pasted log, shows its first lines until expanded.

use crate::window::Workspace;
use patchwork_client::AppState;
use patchwork_ui::chat::attachment_chip;
use patchwork_ui::logos::platform_logo;
use std::collections::HashSet;
use std::num::NonZeroUsize;
use lru::LruCache;
use patchwork_ui::thumbnails::{Fit, thumbnail};
use std::sync::Arc;

use gpui::{
    AnyElement, App, Div, FontWeight, Hsla, ObjectFit, PromptLevel, SharedString, Window, div, img,
    prelude::*, px, relative,
};
use patchwork_client::local::core::chats::{
    Attachment, AttachmentKind, Chat, Message, without_attached_files,
};
use patchwork_ui::media::{
    MediaKind,
    gif::animated_gif,
    is_svg, media_kind,
    video_view::{VideoPresentation, inline_video},
};

use patchwork_ui::text::display_title;
use patchwork_domain::composer::{attachment_mention, mentions};
use patchwork_ui::text::links::{CHAT_SCHEME, system_link};
use patchwork_ui::text::markdown::{chip_spans, plain_with_chips, user_markdown};
use std::path::{Path, PathBuf};
use crate::chat::composer::sigil_menu::chats::context_name;
use patchwork_ui::icons::IconName;
use patchwork_ui::{font_ui, fs_md, fs_xs, radius, radius_sm, Theme};

use quilt::Sizable as _;
use quilt::button::ButtonVariants as _;
use patchwork_ui::text::format_clock;
use patchwork_ui::icons::icon;
use patchwork_ui::chat::image_markdown::without_image_markdown;
use crate::chat::transcript::sent_brief;

/// User messages longer than this show their first lines until expanded: laying out all of one
/// is slow each time it is drawn.
const LONG_MESSAGE_CHARS: usize = 20_000;
const PREVIEW_LINES: usize = 40;

/// The box a sent image fits in. A smaller image shows at its own size, so it stays sharp.
const TILE_MAX_W: f32 = 260.;
const TILE_MAX_H: f32 = 180.;

/// Most cached sent-image dimensions kept across chats in a session.
const KEPT_IMAGE_SIZES: NonZeroUsize = NonZeroUsize::MIN.saturating_add(255);
/// Most cached sent handoff briefs kept across chats in a session.
const KEPT_BRIEFS: NonZeroUsize = NonZeroUsize::MIN.saturating_add(63);

/// The long messages expanded, the messages of the open chat whose turn can be undone, and the
/// sizes of its sent images.
pub struct UserState {
    pub(crate) expanded: HashSet<String>,
    /// The chat and whether it was working when its checkpoints were asked for.
    checked: Option<(String, bool)>,
    checkpoints: HashSet<String>,
    /// Each sent image's width and height by path, once read: `None` while it is read, or if it
    /// cannot be.
    image_sizes: LruCache<String, Option<(u32, u32)>>,
    /// Each sent handoff brief by path, once read: `None` while it is read, or if it cannot be.
    pub(crate) briefs: LruCache<String, Option<crate::chat::transcript::sent_brief::Loaded>>,
    /// The sent briefs opened in full, by message id and attachment index.
    pub(crate) briefs_open: HashSet<String>,
}

impl Default for UserState {
    fn default() -> Self {
        Self {
            expanded: HashSet::new(),
            checked: None,
            checkpoints: HashSet::new(),
            image_sizes: LruCache::new(KEPT_IMAGE_SIZES),
            briefs: LruCache::new(KEPT_BRIEFS),
            briefs_open: HashSet::new(),
        }
    }
}

/// Fits natural `(width, height)` inside `TILE_MAX_W x TILE_MAX_H` without upscaling.
fn fitted_tile_size(size: Option<(u32, u32)>) -> Option<(f32, f32)> {
    let (width, height) = size.filter(|&(w, h)| w > 0 && h > 0)?;
    let (width, height) = (width as f32, height as f32);
    let scale = (TILE_MAX_W / width).min(TILE_MAX_H / height).min(1.);
    Some((
        (width * scale).round().max(1.),
        (height * scale).round().max(1.),
    ))
}

/// A sent static image shown large, as a thumbnail; its chip if it cannot be read. Clicking opens
/// the expanded media lightbox.
fn image_tile(id: String, a: &Attachment, size: Option<(u32, u32)>, t: &Theme) -> AnyElement {
    let chip = attachment_chip(id.clone(), a, t);
    let fallback = std::cell::RefCell::new(Some(chip));
    let source_for = |width: f32, height: f32| -> gpui::ImageSource {
        if is_svg(&a.path) {
            PathBuf::from(&a.path).into()
        } else {
            thumbnail(&a.path, Fit::Box { width, height })
        }
    };
    // Both sides and their ratio are set: without `aspect_ratio`, GPUI writes the decoded
    // bitmap's own ratio onto the style and Taffy stretches the height past the row whenever
    // rounding or orientation makes the image taller than its box.
    let image = match fitted_tile_size(size) {
        Some((width, height)) => img(source_for(width, height))
            .w(px(width))
            .h(px(height))
            .aspect_ratio(width / height),
        None => img(source_for(TILE_MAX_W, TILE_MAX_H))
            .h(px(TILE_MAX_H))
            .max_w(px(TILE_MAX_W)),
    };
    div()
        .id(SharedString::from(id))
        .cursor_pointer()
        .overflow_hidden()
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(patchwork_ui::chat::preview_image(a))
        .child(
            image
                .rounded(px(radius()))
                .border_1()
                .border_color(t.border)
                .object_fit(ObjectFit::Cover)
                .with_fallback(move || {
                    fallback
                        .borrow_mut()
                        .take()
                        .map_or_else(|| div().into_any_element(), IntoElement::into_any_element)
                }),
        )
        .into_any_element()
}

/// An animated GIF rendered inline without video controls or a lightbox trigger.
fn gif_tile(id: String, a: &Attachment, size: Option<(u32, u32)>, t: &Theme) -> AnyElement {
    let chip = attachment_chip(id.clone(), a, t);
    let fallback = std::cell::RefCell::new(Some(chip));
    let image_id = SharedString::from(format!("{id}-gif"));
    let image = match fitted_tile_size(size) {
        Some((width, height)) => img(animated_gif(&a.path, width, height))
            .id(image_id)
            .w(px(width))
            .h(px(height))
            .aspect_ratio(width / height),
        None => img(animated_gif(&a.path, TILE_MAX_W, TILE_MAX_H))
            .id(image_id)
            .h(px(TILE_MAX_H))
            .max_w(px(TILE_MAX_W)),
    };
    div()
        .id(SharedString::from(id))
        .overflow_hidden()
        .child(
            image
                .rounded(px(radius()))
                .border_1()
                .border_color(t.border)
                .object_fit(ObjectFit::Cover)
                .with_fallback(move || {
                    fallback
                        .borrow_mut()
                        .take()
                        .map_or_else(|| div().into_any_element(), IntoElement::into_any_element)
                }),
        )
        .into_any_element()
}

impl Workspace {
    /// Reads the size of each image sent in the open chat off the main thread, from the file's
    /// header, once per path. A message whose image size arrives is measured again.
    pub(crate) fn load_image_sizes(&mut self, cx: &mut Context<Self>) {
        let ui: &mut crate::chat::ChatUi = self;
        let Some(chat) = ui.chat.as_ref() else {
            return;
        };
        let mut paths = Vec::new();
        for m in &chat.messages {
            for a in files(m) {
                if matches!(media_kind(&a), MediaKind::Image | MediaKind::Gif)
                    && !is_svg(&a.path)
                    && !ui.transcript.user.image_sizes.contains(&a.path)
                {
                    ui.transcript.user.image_sizes.put(a.path.clone(), None);
                    paths.push(a.path);
                }
            }
        }
        if paths.is_empty() {
            return;
        }
        patchwork_ui::tasks::off_thread(
            cx,
            move || {
                paths
                    .into_iter()
                    .map(|path| {
                        let size = patchwork_ui::thumbnails::dimensions(Path::new(&path))
                            .inspect_err(|e| {
                                log::warn!(
                                    error:% = e;
                                    "could not read the size of a sent image: {{error}}"
                                );
                            })
                            .ok();
                        (path, size)
                    })
                    .collect::<Vec<_>>()
            },
            move |this, sizes, cx| {
                let Some(chat) = this.chat.as_ref() else {
                    return;
                };
                let changed: HashSet<&str> = chat
                    .messages
                    .iter()
                    .filter(|m| {
                        files(m)
                            .iter()
                            .any(|a| sizes.iter().any(|(path, _)| *path == a.path))
                    })
                    .map(|m| m.id.as_str())
                    .collect();
                for (i, row) in this.transcript.rows.1.iter().enumerate() {
                    if changed.contains(row.id.as_str()) {
                        this.transcript.list.remeasure_items(i..i + 1);
                    }
                }
                for (path, size) in sizes {
                    this.transcript.user.image_sizes.put(path, size);
                }
                cx.notify();
            },
        );
    }

    /// Asks off the main thread which messages of the open chat can be restored, again each
    /// time a reply starts or ends.
    pub(crate) fn load_checkpoints(&mut self, cx: &mut Context<Self>) {
        let Some(chat) = self.chat.as_ref() else {
            return;
        };
        let key = (chat.id.clone(), chat.is_replying());
        if self.transcript.user.checked.as_ref() == Some(&key) {
            return;
        }
        let has_project = chat.project_id.is_some();
        self.transcript.user.checked = Some(key.clone());
        self.transcript.user.checkpoints.clear();
        if !has_project {
            return;
        }
        let core = Arc::clone(&self.core);
        let id = key.0.clone();
        patchwork_ui::tasks::off_thread(
            cx,
            move || core.checkpoints(&id),
            move |this, ids, cx| {
                if this.transcript.user.checked.as_ref() == Some(&key) {
                    this.transcript.user.checkpoints = ids.into_iter().collect();
                    cx.notify();
                }
            },
        );
    }

    /// Restoring rewrites the project's files, so it asks first. The undone message goes back
    /// into an empty composer, to edit or send again.
    pub(crate) fn restore_checkpoint(
        &mut self,
        message_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((chat_id, text, attachments)) = self
            .chat
            .as_ref()
            .filter(|t| !t.is_replying())
            .and_then(|t| {
                let m = t.messages.iter().find(|m| m.id == message_id)?;
                Some((t.id.clone(), attached_for_agent(m).0, files(m)))
            })
        else {
            return;
        };
        let answer = window.prompt(
            PromptLevel::Warning,
            "Restore checkpoint",
            Some(
                "Put the project's files back as they were before this message? Changes made \
                 since, by the agent or by you, are discarded, files created since are deleted, \
                 and this message and the ones after it are removed.",
            ),
            &["Restore", "Cancel"],
            cx,
        );
        let core = Arc::clone(&self.core);
        let message_id = message_id.to_string();
        cx.spawn_in(window, async move |this, cx| {
            if answer.await != Ok(0) {
                return;
            }
            let restored = cx
                .background_spawn(async move { core.restore_checkpoint(&chat_id, &message_id) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                AppState::set_error(cx, None);
                match restored {
                    Ok(_) => {
                        this.transcript.user.checked = None;
                        this.composer
                            .update(cx, |c, cx| c.fill(&text, attachments, window, cx));
                    }
                    Err(e) => AppState::set_error(cx, Some(e.to_string())),
                }
                this.reload(cx);
            });
        })
        .detach();
    }
}

/// A message's text as the person wrote it: without the `Attached: <path>` lines the app adds for
/// the agent when files go with an answer to an agent's question or a `/goal`, and the files those
/// lines name that are not saved on the message, since an answer carries none of its own.
pub(crate) fn attached_for_agent(m: &Message) -> (String, Vec<Attachment>) {
    let (said, paths) = without_attached_files(&m.text);
    let files: Vec<Attachment> = paths
        .into_iter()
        .filter(|path| !m.attachments.iter().any(|a| a.path == *path))
        .map(|path| {
            let on_disk = Path::new(path);
            Attachment {
                kind: if on_disk.is_dir() {
                    AttachmentKind::Folder
                } else {
                    AttachmentKind::File
                },
                name: on_disk.file_name().map_or_else(
                    || path.to_owned(),
                    |name| name.to_string_lossy().into_owned(),
                ),
                path: path.to_owned(),
            }
        })
        .collect();
    (said.to_owned(), files)
}

/// The message's files, those saved on it and those its text names for the agent.
pub(crate) fn files(m: &Message) -> Vec<Attachment> {
    let (_, named) = attached_for_agent(m);
    m.attachments.iter().cloned().chain(named).collect()
}

/// The text a user message shows, as it was typed: all of it, or the first lines of a long one
/// not expanded, with its chips and the chats it names as links to them. Find in chat searches
/// the same text.
pub(crate) fn shown_text(m: &Message, root: Option<&Path>, expanded: bool, cx: &App) -> String {
    let mut named = named_chats(m, cx);
    let (said, _) = attached_for_agent(m);
    named.extend(
        m.attachments
            .iter()
            .filter_map(|a| written(a, &said).map(|mention| (mention, Some(system_link(&a.path))))),
    );
    if let Some(root) = root {
        project_paths(&said, root, &mut named);
    }
    plain_with_chips(&cut_text(&said, expanded), &named)
}

/// Adds each `@path` in `text` that names a file or folder under `root`, as a link to open it.
fn project_paths(text: &str, root: &Path, named: &mut Vec<(String, Option<String>)>) {
    for line in text.lines() {
        for (range, sigil) in chip_spans(line) {
            let word = &line[range];
            if sigil != '@' || named.iter().any(|(n, _)| n == word) {
                continue;
            }
            let path = root.join(&word[1..]);
            if path.exists() {
                let link = system_link(&path.to_string_lossy());
                named.push((word.to_owned(), Some(link)));
            }
        }
    }
}

/// The folder on this computer the chat's project is in; none for a chat with no project, or
/// one on another machine.
pub(crate) fn project_root(chat: &Chat, cx: &App) -> Option<PathBuf> {
    let id = chat.project_id.as_deref()?;
    let project = AppState::get(cx)
        .settings
        .projects
        .iter()
        .find(|p| p.id == id)?;
    project
        .host()
        .is_none()
        .then(|| PathBuf::from(&project.path))
}

/// The `@name` a file or folder is written as in `text`, if it is.
fn written(a: &Attachment, text: &str) -> Option<String> {
    attachment_mention(a).filter(|m| mentions(text, m))
}

/// The chats a user message brought in, each as its `# Title` and a link to it while it is kept.
fn named_chats(m: &Message, cx: &App) -> Vec<(String, Option<String>)> {
    let attached: Vec<&str> = m
        .attachments
        .iter()
        .map(|a| a.name.as_str())
        .filter(|name| name.ends_with(" chat.md"))
        .collect();
    if attached.is_empty() {
        return Vec::new();
    }
    let chats = &AppState::get(cx).chats;
    attached
        .into_iter()
        .map(
            |name| match chats.iter().find(|c| context_name(c) == name) {
                Some(chat) => (
                    format!("# {}", display_title(chat.title.trim())),
                    chat.id
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || "-_".contains(c))
                        .then(|| format!("{CHAT_SCHEME}{}", chat.id)),
                ),
                None => (format!("# {}", name.trim_end_matches(" chat.md")), None),
            },
        )
        .collect()
}

fn cut_text(text: &str, expanded: bool) -> String {
    let full = without_image_markdown(text);
    if full.len() <= LONG_MESSAGE_CHARS || expanded {
        return full;
    }
    let lines: Vec<&str> = full.split('\n').collect();
    if lines.len() > PREVIEW_LINES {
        lines[..PREVIEW_LINES].join("\n")
    } else {
        let mut end = LONG_MESSAGE_CHARS;
        while !full.is_char_boundary(end) {
            end -= 1;
        }
        full[..end].to_string()
    }
}

/// The bubble around a message's `text`, at the right of the message's column.
///
/// A row lays the bubble out, so its width is the text's width on one line, capped by the
/// column, and the text wraps at the width it is drawn at. In the column itself the bubble would
/// shrink to its wrapped lines, which leaves it a fraction narrower than its widest line: that
/// line then wraps once more, below the bubble's bottom, and is cut off.
fn bubble((bg, fg): (Hsla, Hsla), text: impl IntoElement) -> Div {
    div().w_full().flex().justify_end().child(
        div()
            .max_w_full()
            .rounded(px(16.))
            .bg(bg)
            .text_color(fg)
            .px_4()
            .py_2p5()
            .text_size(px(fs_md()))
            .line_height(relative(1.55))
            .child(text),
    )
}

/// The key of a user message's text, under which find in chat searches and marks it.
pub(crate) fn user_text_key(id: &str) -> SharedString {
    SharedString::from(format!("u-{id}"))
}

pub fn user_message(
    w: &Workspace,
    m: &Message,
    t: &Theme,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Div {
    let mut header = match m.via {
        Some(platform) => format!(
            "You on {} · {}",
            platform.label(),
            format_clock(m.created_at)
        ),
        None => format!("You · {}", format_clock(m.created_at)),
    };
    // The words already say where it came from, so the logo is left out of the accessibility tree.
    let via = m.via.map(|platform| platform_logo(platform, 12.));
    if m.steer {
        header.push_str(" · Steer");
    }
    let (said, _) = attached_for_agent(m);
    let full_len = without_image_markdown(&said).len();
    let long = full_len > LONG_MESSAGE_CHARS;
    let expanded = w.transcript.user.expanded.contains(&m.id);
    let root = w.chat.as_ref().and_then(|c| project_root(c, cx));
    let text = shown_text(m, root.as_deref(), expanded, cx);
    let working = w
        .chat
        .as_ref()
        .is_some_and(patchwork_domain::chats::Chat::is_replying);
    let action = |id: String, label: SharedString, glyph: Option<IconName>| {
        patchwork_ui::button(SharedString::from(id))
            .ghost()
            .small()
            .accessibility_label(label.clone())
            .h_6()
            .px_1p5()
            .rounded(px(radius_sm()))
            .text_color(t.text_muted)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .text_size(px(fs_xs()))
                    .children(glyph.map(|g| icon(g, 13.)))
                    .child(label),
            )
    };
    let group = SharedString::from(format!("user-{}", m.id));
    let copy_btn = (full_len > 0).then(|| {
        let copy_id = m.id.clone();
        let window = cx.entity().downgrade();
        div()
            .opacity(0.6)
            .group_hover(group.clone(), |s| s.opacity(1.))
            .child(
                patchwork_ui::Clipboard::new(SharedString::from(format!("copy-user-{}", m.id)))
                    .label("Copy")
                    .value_fn(move |_, cx| {
                        let text = window
                            .upgrade()
                            .and_then(|w| {
                                w.read(cx)
                                    .message(&copy_id)
                                    .map(|m| without_image_markdown(&attached_for_agent(m).0))
                            })
                            .unwrap_or_default();
                        if AppState::get(cx).settings.copy_as_plain_text {
                            patchwork_ui::text::markdown::plain_text(&text)
                        } else {
                            text
                        }
                        .into()
                    }),
            )
    });
    let restore = (!working && w.transcript.user.checkpoints.contains(&m.id)).then(|| {
        let message_id = m.id.clone();
        action(
            format!("restore-{}", m.id),
            "Restore".into(),
            Some(IconName::ArrowUUpLeft),
        )
        .opacity(0.6)
        .group_hover(group.clone(), |s| s.opacity(1.))
        .focus(|s| s.opacity(1.))
        .on_click(
            cx.listener(move |w, _, window, cx| w.restore_checkpoint(&message_id, window, cx)),
        )
    });
    // A chat brought in shows as its `# Title` chip in the text, which opens it, not as a file,
    // and a file or folder written in the text as its `@name` chip.
    // Visual media (images, videos, GIFs) always sits strictly above file and folder attachments,
    // which in turn sit above the speech bubble.
    let chats = &AppState::get(cx).chats;
    let carried = files(m);
    let mut visuals = Vec::new();
    let mut non_visuals = Vec::new();
    for (i, a) in carried.iter().enumerate() {
        let known = a.name.ends_with(" chat.md") && chats.iter().any(|c| context_name(c) == a.name);
        if known || sent_brief::shown_as_panel(w, a, known) || written(a, &said).is_some() {
            continue;
        }
        let kind = media_kind(a);
        if kind.is_visual() {
            visuals.push((i, a, kind));
        } else {
            non_visuals.push((i, a));
        }
    }
    let briefs = sent_brief::brief_panels(w, m, t, cx);
    let media_row = (!visuals.is_empty()).then(|| {
        div()
            .w_full()
            .flex()
            .flex_wrap()
            .justify_end()
            .items_end()
            .gap_2()
            .children(visuals.into_iter().map(|(i, a, kind)| {
                let id = format!("attachment-{}-{i}", m.id);
                let size = w
                    .transcript
                    .user
                    .image_sizes
                    .peek(&a.path)
                    .copied()
                    .flatten();
                match kind {
                    MediaKind::Image => image_tile(id, a, size, t),
                    MediaKind::Gif => gif_tile(id, a, size, t),
                    MediaKind::Video => inline_video(
                        id,
                        &a.path,
                        a.name.clone(),
                        VideoPresentation::Inline,
                        window,
                        cx,
                    ),
                    MediaKind::File | MediaKind::Folder => {
                        attachment_chip(id, a, t).into_any_element()
                    }
                }
            }))
    });
    let file_row = (!non_visuals.is_empty()).then(|| {
        div()
            .w_full()
            .flex()
            .flex_wrap()
            .justify_end()
            .gap_1p5()
            .children(non_visuals.into_iter().map(|(i, a)| {
                let id = format!("attachment-{}-{i}", m.id);
                attachment_chip(id, a, t).into_any_element()
            }))
    });
    let toggle = long.then(|| {
        let id = m.id.clone();
        let label = if expanded {
            "Show less".to_string()
        } else {
            format!(
                "Show full message ({}k characters)",
                (full_len as f32 / 1000.).round()
            )
        };
        action(format!("expand-{}", m.id), label.into(), None)
            .aria_expanded(expanded)
            .on_click(cx.listener(move |w, _, _, cx| {
                if !w.transcript.user.expanded.remove(&id) {
                    w.transcript.user.expanded.insert(id.clone());
                }
                cx.notify();
            }))
    });
    div().flex().flex_col().items_end().child(
        div()
            .group(group)
            // A set width, not a cap: the bubble's row needs it to wrap the text at the width
            // the text is then drawn at. What the column holds sits at its right.
            .w(relative(0.75))
            .min_w_0()
            .flex()
            .flex_col()
            .items_end()
            .gap_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .px_2()
                    // As tall as Restore, so the message keeps its height when it comes or goes.
                    .min_h_6()
                    .text_size(px(fs_xs()))
                    .text_color(t.text_subtle)
                    .children(copy_btn)
                    .children(restore)
                    .children(via)
                    .child(header),
            )
            .children(media_row)
            .children(file_row)
            .children(briefs)
            .when(full_len > 0, |d| {
                d.child(bubble(
                    (t.bubble, t.text),
                    user_markdown(text, user_text_key(&m.id))
                        .font_family(font_ui())
                        .font_weight(FontWeight::NORMAL),
                ))
            })
            .children(toggle),
    )
}
