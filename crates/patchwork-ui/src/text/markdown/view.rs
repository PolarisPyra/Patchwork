//! A Markdown text drawn by quilt-base's text view, in Patchwork's look.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use quilt_base::text::{
    CodeBlock, InlineElement, InlineRenderContext, Link, MarkdownExtensions, MarkdownNode,
    MarkdownParseContext, MarkdownPlugin, SelectionFormat, TextView, TextViewStyle, markdown_ast,
};
use quilt::Sizable as _;
use quilt::button::ButtonVariants as _;
use crate::Clipboard;
use gpui::{
    AnyElement, App, ElementId, Global, HighlightStyle, Hsla, Image, ImageFormat, MouseButton,
    Role, SharedString, StyleRefinement, Window, div, img, prelude::*, px, relative, rems,
};
use crate::{Theme, font_mono, fs_lg, fs_md, fs_sm, fs_xs, radius, radius_sm, theme};

use super::file_links;
use super::store::state_for;
use super::tree::{self, TreeBlock};
use crate::icons::{IconName, icon};
use crate::text::links::{
    chat_link, clickable_with_system, open_link, open_link_with_system, system_path,
};
use crate::text::selection::{Owner, claim};

/// Whether copying from Markdown views writes plain text instead of Markdown.
#[derive(Default)]
struct CopyAsPlainText(bool);

impl Global for CopyAsPlainText {}

/// Sets whether copying from Markdown views writes plain text instead of Markdown.
pub fn set_copy_as_plain_text(plain: bool, cx: &mut App) {
    cx.set_global(CopyAsPlainText(plain));
}

/// Whether copying from Markdown views writes plain text instead of Markdown.
#[must_use]
pub fn copy_as_plain_text(cx: &App) -> bool {
    cx.try_global::<CopyAsPlainText>().is_some_and(|g| g.0)
}

/// Markdown drawn by quilt-base's text view: selectable, its code highlighted, its links opening
/// files in the file panel and addresses in the browser.
///
/// The text's state is kept under its key, which find in chat searches and marks. Text takes the
/// size and colour of what it is in.
#[derive(IntoElement)]
pub struct Markdown {
    reply: Option<CodeReply>,
    source: SharedString,
    key: SharedString,
    chips: bool,
    after_cut: bool,
    style: StyleRefinement,
}

/// `source` as Markdown, its state kept under `key`.
#[must_use]
pub fn markdown(source: impl Into<SharedString>, key: impl Into<SharedString>) -> Markdown {
    Markdown {
        reply: None,
        source: source.into(),
        key: key.into(),
        chips: false,
        after_cut: false,
        style: StyleRefinement::default(),
    }
}

/// A user message as Markdown, its source made by
/// [`plain_with_chips`](super::plain_with_chips): its inline code, which is only its chips, is
/// drawn as chips in the text's own font, each colored by its sigil.
#[must_use]
pub fn user_markdown(source: impl Into<SharedString>, key: impl Into<SharedString>) -> Markdown {
    Markdown {
        chips: true,
        ..markdown(source, key)
    }
}

/// One part of a long text cut by [`parts_of`](super::parts_of). A part after a cut keeps the gap
/// the cut block had above it.
#[must_use]
pub fn markdown_part(
    source: impl Into<SharedString>,
    key: impl Into<SharedString>,
    after_cut: bool,
) -> Markdown {
    Markdown {
        after_cut,
        ..markdown(source, key)
    }
}

type CodeReply = Arc<dyn Fn(&str, Option<&str>, &mut Window, &mut App) + Send + Sync>;

impl std::fmt::Debug for Markdown {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Markdown")
            .field("key", &self.key)
            .finish_non_exhaustive()
    }
}

impl Markdown {
    #[must_use]
    pub fn on_code_reply(
        mut self,
        reply: impl Fn(&str, Option<&str>, &mut Window, &mut App) + Send + Sync + 'static,
    ) -> Self {
        self.reply = Some(Arc::new(reply));
        self
    }
}

impl Styled for Markdown {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Markdown {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let extensions = extensions(self.chips, cx);
        let state = state_for(&self.key, &self.source, self.chips, &extensions, cx);
        let t = *theme(cx);
        let style = cached_style(&t, window.text_style().color, cx);
        let mut root = div().w_full().min_w_0().when(self.after_cut, Styled::pt_2);
        root.style().refine(&self.style);
        root
            // Pressing in the text makes the chat's selection the latest, so the text fields
            // and the terminal let theirs go.
            .capture_any_mouse_down(|e, _, cx| {
                if e.button == MouseButton::Left {
                    claim(Owner::Chat, cx);
                }
            })
            .child(
                TextView::new(&state)
                    .selectable(true)
                    // User messages are pre-escaped for chip rendering and always copy as the
                    // text the user typed; assistant Markdown copies Markdown by default unless
                    // plain-text copy is turned on in Settings.
                    .selection_format(if self.chips || copy_as_plain_text(cx) {
                        SelectionFormat::Plain
                    } else {
                        SelectionFormat::SourceAcrossStyles
                    })
                    .shared_style(style)
                    .code_block_actions({
                        let key = self.key.clone();
                        move |block, _, cx| code_actions(&key, block, self.reply.as_ref(), cx)
                    })
                    .on_link_click({
                        let allow_system = self.chips;
                        move |url, _, window, cx| {
                            open_link_with_system(url, allow_system, window, cx);
                        }
                    })
                    .link({
                        let allow_system = self.chips;
                        move |link, _| kept_link(link, allow_system)
                    })
                    .shared_markdown_extensions(extensions),
            )
    }
}

/// The link drawn for `link`: itself when a click can open it, else none, so its text reads
/// as plain text.
fn kept_link(link: &Link, allow_system: bool) -> Option<Link> {
    clickable_with_system(&link.url, allow_system).then(|| link.clone())
}

/// Bounded cache of Patchwork [`TextViewStyle`] instances keyed by every visual token
/// [`style_of`] reads, so rendering visible Markdown pieces reuses one shared `Arc` per active
/// scheme/foreground combination and layout short-circuits via `Arc::ptr_eq`.
const MAX_CACHED_STYLES: usize = 16;

#[derive(Clone, PartialEq, Eq)]
struct StyleKey {
    foreground: [u32; 4],
    muted_foreground: [u32; 4],
    link: [u32; 4],
    selection: [u32; 4],
    code_background: [u32; 4],
    border: [u32; 4],
    inline_code_bg: [u32; 4],
    is_dark: bool,
    radius: u32,
    fs_sm: u32,
    fs_md: u32,
    fs_lg: u32,
    font_mono: SharedString,
}

#[derive(Default)]
struct CachedStyles {
    entries: Vec<(StyleKey, Arc<TextViewStyle>)>,
}

impl Global for CachedStyles {}

fn hsla_bits(c: Hsla) -> [u32; 4] {
    [c.h.to_bits(), c.s.to_bits(), c.l.to_bits(), c.a.to_bits()]
}

fn cached_style(t: &Theme, color: Hsla, cx: &mut App) -> Arc<TextViewStyle> {
    let radius_px = radius();
    let sm = fs_sm();
    let md = fs_md();
    let lg = fs_lg();
    let mono = font_mono();
    let key = StyleKey {
        foreground: hsla_bits(color),
        muted_foreground: hsla_bits(t.text_muted),
        link: hsla_bits(t.accent_text),
        selection: hsla_bits(t.text_selection()),
        code_background: hsla_bits(t.bg_panel),
        border: hsla_bits(t.border),
        inline_code_bg: hsla_bits(t.bg_selected_muted),
        is_dark: t.is_dark(),
        radius: radius_px.to_bits(),
        fs_sm: sm.to_bits(),
        fs_md: md.to_bits(),
        fs_lg: lg.to_bits(),
        font_mono: mono.clone(),
    };
    let cache = cx.default_global::<CachedStyles>();
    if let Some(pos) = cache.entries.iter().position(|(k, _)| *k == key) {
        if pos != 0 {
            let entry = cache.entries.remove(pos);
            cache.entries.insert(0, entry);
        }
        return Arc::clone(&cache.entries[0].1);
    }
    let built = Arc::new(style_of(t, color, radius_px, sm, md, lg, mono));
    if cache.entries.len() >= MAX_CACHED_STYLES {
        cache.entries.pop();
    }
    cache.entries.insert(0, (key, Arc::clone(&built)));
    built
}

/// quilt-base's text style in Patchwork's look, its text in `color`.
fn style_of(
    t: &Theme,
    color: Hsla,
    radius_px: f32,
    sm: f32,
    md: f32,
    lg: f32,
    mono: SharedString,
) -> TextViewStyle {
    let h1 = px(lg);
    let h2 = px(md);
    TextViewStyle::default()
        .with_foreground(color)
        .with_muted_foreground(t.text_muted)
        .with_link(t.accent_text)
        .with_selection(t.text_selection())
        .with_code_background(t.bg_panel)
        .with_border(t.border)
        .with_paragraph_gap(rems(0.5))
        .with_heading(move |level| {
            StyleRefinement::default().text_size(if level == 1 { h1 } else { h2 })
        })
        .with_code_block(
            StyleRefinement::default()
                .rounded(px(radius_px))
                // Room above the code for its language and copy button.
                .pt_8()
                .px_3()
                .pb_2p5()
                .text_size(px(sm))
                .line_height(relative(1.5))
                .font_family(mono),
        )
        .with_inline_code(HighlightStyle {
            background_color: Some(t.bg_selected_muted),
            ..HighlightStyle::default()
        })
        .with_dark(t.is_dark())
}

/// What a code block's corner shows: its language and a copy button.
fn code_actions(
    key: &SharedString,
    block: &CodeBlock,
    reply: Option<&CodeReply>,
    cx: &mut App,
) -> gpui::Div {
    let t = theme(cx);
    let code = block.code();
    let id = hash_of(&(
        key.as_ref(),
        block.span.map(|s| (s.start, s.end)),
        code.as_ref(),
    ));
    div()
        .flex()
        .items_center()
        .gap_1()
        .text_size(px(fs_xs()))
        .text_color(t.text_subtle)
        .child(super::inspector::expand(
            code.clone(),
            code_label(block.lang().as_deref()),
            id,
        ))
        .child(code_label(block.lang().as_deref()))
        .when_some(reply, |row, handler| {
            let handler = Arc::clone(handler);
            let source = code.clone();
            let lang = block.lang();
            row.child(
                crate::buttons::button(ElementId::from(("reply-code", id)))
                    .icon(crate::icons::IconName::Quotes)
                    .ghost()
                    .xsmall()
                    .on_click(move |_, window, cx| handler(&source, lang.as_deref(), window, cx)),
            )
        })
        .child(
            Clipboard::new(ElementId::from(("copy-code", id)))
                .value(code)
                .accessibility_label("Copy code"),
        )
}

/// The language a code block is labelled with: its fence's, or "text".
#[must_use]
pub fn code_label(lang: Option<&str>) -> SharedString {
    match lang.map(str::trim) {
        Some(lang) if !lang.is_empty() => SharedString::from(lang.to_owned()),
        _ => SharedString::new_static("text"),
    }
}

/// The blocks Patchwork draws itself: an `svg` block as its drawing, a tree such as a folder
/// layout as quilt-base's tree, a `choices` block as nothing (the choices show above the composer),
/// the marker after a prose link to a file as its download icon, and in a user message each chip as a [`Chip`]. Made once, so a text is not parsed again every
/// frame.
struct Extensions {
    plain: Arc<MarkdownExtensions>,
    chips: Arc<MarkdownExtensions>,
}

impl Global for Extensions {}

fn extensions(chips: bool, cx: &mut App) -> Arc<MarkdownExtensions> {
    if let Some(extensions) = cx.try_global::<Extensions>() {
        return Arc::clone(if chips {
            &extensions.chips
        } else {
            &extensions.plain
        });
    }
    let plain = MarkdownExtensions::default()
        .block_parser(parse_block)
        .block_renderer("svg", draw_svg)
        .block_renderer("tree", |node, window, cx| match node.data::<TreeBlock>() {
            Some(block) => tree::draw(block, hash_of(&block.source), window, cx),
            None => gpui::Empty.into_any_element(),
        })
        .block_renderer("choices", |_, _, _| gpui::Empty)
        .plugin(FileLinks);
    let chips_ext = Arc::new(plain.clone().plugin(Chips));
    let plain_ext = Arc::new(plain);
    let chosen = Arc::clone(if chips { &chips_ext } else { &plain_ext });
    cx.set_global(Extensions {
        plain: plain_ext,
        chips: chips_ext,
    });
    chosen
}

/// A user message's chip: its text, the sigil it starts with, and the link it opens, if any.
struct Chip {
    text: SharedString,
    sigil: char,
    link: Option<SharedString>,
}

/// Draws a user message's inline code, which is only its chips, as chips colored by their sigil.
struct Chips;

impl MarkdownPlugin for Chips {
    fn name(&self) -> &'static str {
        "chip"
    }

    fn parse(
        &self,
        node: &markdown_ast::Node,
        cx: &MarkdownParseContext<'_>,
    ) -> Option<MarkdownNode> {
        let (text, link) = match node {
            markdown_ast::Node::InlineCode(code) => (code.value.clone(), None),
            markdown_ast::Node::Link(link)
                if chat_link(&link.url).is_some() || system_path(&link.url).is_some() =>
            {
                let [markdown_ast::Node::InlineCode(code)] = link.children.as_slice() else {
                    return None;
                };
                (
                    code.value.clone(),
                    Some(SharedString::from(link.url.clone())),
                )
            }
            _ => return None,
        };
        let sigil = text.chars().next()?;
        let source = cx.node_source(node).unwrap_or_default().to_owned();
        let chip = Chip {
            text: SharedString::from(text.clone()),
            sigil,
            link,
        };
        Some(MarkdownNode::new("chip", chip).text(text).markdown(source))
    }

    fn render_inline(
        &self,
        node: &MarkdownNode,
        context: &InlineRenderContext,
        _window: &mut Window,
        cx: &mut App,
    ) -> Option<InlineElement> {
        let chip = node.data::<Chip>()?;
        let font = context.text_style().font();
        let (size, height) = (context.font_size(), context.line_height());
        let id = ElementId::from(("chip", hash_of(node.as_markdown())));
        // A file or folder reads as a link to it: its icon and name, with no background.
        if let Some(url) = chip.link.clone().filter(|url| system_path(url).is_some()) {
            let ink = theme(cx).accent_text;
            let folder = chip.text.ends_with('/');
            let name = chip.text.strip_prefix('@').unwrap_or(&chip.text);
            let name = name.strip_suffix('/').unwrap_or(name).to_owned();
            let element = div()
                .id(id)
                .flex()
                .items_center()
                .gap_1()
                .h(height)
                .text_color(ink)
                .font(font)
                .text_size(size)
                .line_height(height)
                .cursor_pointer()
                .hover(gpui::Styled::underline)
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(move |_, window, cx| open_link_with_system(&url, true, window, cx))
                .child(
                    icon(
                        if folder {
                            IconName::FolderSimple
                        } else {
                            IconName::File
                        },
                        f32::from(size) * 1.15,
                    )
                    .text_color(ink),
                )
                .child(name);
            return Some(InlineElement::new(element));
        }
        let (ink, background) = theme(cx).chip(chip.sigil);
        let element = div()
            .id(id)
            .h(height)
            .px_0p5()
            .rounded(px(radius_sm()))
            .bg(background)
            .text_color(ink)
            .font(font)
            .text_size(size)
            .line_height(height)
            .child(chip.text.clone())
            .when_some(chip.link.clone(), |el, url| {
                el.cursor_pointer()
                    .on_click(move |_, window, cx| open_link_with_system(&url, true, window, cx))
            });
        Some(InlineElement::new(element))
    }
}

/// Draws the marker [`file_links::marked`] writes after a prose link to a file as an open icon,
/// to show the link opens the file in the file panel.
struct FileLinks;

impl MarkdownPlugin for FileLinks {
    fn name(&self) -> &'static str {
        "file-link"
    }

    fn parse(
        &self,
        node: &markdown_ast::Node,
        _cx: &MarkdownParseContext<'_>,
    ) -> Option<MarkdownNode> {
        let markdown_ast::Node::InlineCode(code) = node else {
            return None;
        };
        let url = code.value.strip_prefix(file_links::MARK)?;
        Some(
            MarkdownNode::new("file-link", SharedString::from(url.to_owned()))
                .text("")
                .markdown(""),
        )
    }

    fn render_inline(
        &self,
        node: &MarkdownNode,
        context: &InlineRenderContext,
        _window: &mut Window,
        cx: &mut App,
    ) -> Option<InlineElement> {
        let url = node.data::<SharedString>()?.clone();
        let side = (f32::from(context.font_size()) + 3.).round();
        let element = div()
            .id(ElementId::from((
                "file-link",
                hash_of(&(&url, node.source_range())),
            )))
            .flex()
            .items_center()
            .h(context.line_height())
            .pl_1()
            .text_color(theme(cx).accent_text)
            .cursor_pointer()
            .child(icon(IconName::ArrowSquareOut, side))
            .on_click(move |_, window, cx| open_link(&url, window, cx));
        Some(InlineElement::new(element))
    }
}

/// An `svg` block's drawing, and its source to show if it cannot be drawn.
struct Drawing {
    image: Arc<Image>,
    source: SharedString,
}

fn parse_block(node: &markdown_ast::Node, cx: &MarkdownParseContext<'_>) -> Option<MarkdownNode> {
    let markdown_ast::Node::Code(code) = node else {
        return None;
    };
    let source = cx.node_source(node).unwrap_or_default().to_owned();
    match code.lang.as_deref() {
        Some("svg") => {
            let drawing = Drawing {
                image: Arc::new(Image::from_bytes(
                    ImageFormat::SVG,
                    code.value.as_bytes().to_vec(),
                )),
                source: code.value.clone().into(),
            };
            Some(
                MarkdownNode::new("svg", drawing)
                    .text(code.value.clone())
                    .markdown(source),
            )
        }
        Some("choices") => Some(MarkdownNode::new("choices", ()).markdown(source)),
        lang if tree::may_be_tree(lang) => tree::parse(&code.value).map(|roots| {
            MarkdownNode::new(
                "tree",
                TreeBlock {
                    roots,
                    source: code.value.clone().into(),
                },
            )
            .text(code.value.clone())
            .markdown(source)
        }),
        _ => None,
    }
}

fn draw_svg(node: &MarkdownNode, _: &mut Window, cx: &mut App) -> AnyElement {
    let Some(drawing) = node.data::<Drawing>() else {
        return gpui::Empty.into_any_element();
    };
    let t = theme(cx);
    let source = drawing.source.clone();
    div()
        .id(ElementId::from((
            "drawing",
            hash_of(&(&drawing.source, node.source_range())),
        )))
        .role(Role::Image)
        .aria_label("Drawing")
        .flex()
        .justify_center()
        .bg(t.paper())
        .rounded(px(radius_sm()))
        .p_2()
        .child(
            img(Arc::clone(&drawing.image))
                .max_w_full()
                // The app decodes it off the UI thread; the source shows if it can't be drawn.
                .with_fallback(move || source.clone().into_any_element()),
        )
        .into_any_element()
}

/// A stable number for `value`, to tell elements apart by what they hold.
fn hash_of<T: Hash + ?Sized>(value: &T) -> usize {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish() as usize
}
