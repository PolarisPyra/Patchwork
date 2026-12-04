//! A Markdown text drawn by gpui-kit's text view, in Patchwork's look.

// Rust guideline compliant 2026-11-28

use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use gpui::base::text::{
    CodeBlock, InlineElement, InlineRenderContext, Link, MarkdownExtensions, MarkdownNode,
    MarkdownParseContext, MarkdownPlugin, SelectionFormat, TextView, TextViewStyle, markdown_ast,
};
use gpui::component::clipboard::Clipboard;
use gpui::{
    AnyElement, App, ElementId, Global, HighlightStyle, Hsla, Image, ImageFormat, MouseButton,
    Role, SharedString, StyleRefinement, Window, div, img, prelude::*, px, relative, rems,
};
use crate::{Theme, font_mono, fs_lg, fs_md, fs_sm, fs_xs, radius, radius_sm, theme};

use super::store::state_for;
use super::tree::{self, TreeBlock};
use crate::text::links::{chat_link, clickable, open_link};
use crate::text::selection::{Owner, claim};

/// Markdown drawn by the kit's text view: selectable, its code highlighted, its links opening
/// files in the file panel and addresses in the browser.
///
/// The text's state is kept under its key, which find in chat searches and marks. Text takes the
/// size and colour of what it is in.
#[derive(Debug, IntoElement)]
pub struct Markdown {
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

impl Styled for Markdown {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Markdown {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = state_for(&self.key, &self.source, self.chips, cx);
        let t = *theme(cx);
        let style = style_of(&t, window.text_style().color);
        let extensions = extensions(self.chips, cx);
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
                    // A copy takes the text as it reads, without the Markdown it is written in.
                    .selection_format(SelectionFormat::Plain)
                    .style(style)
                    .code_block_actions(code_actions)
                    .on_link_click(|url, _, window, cx| open_link(url, window, cx))
                    .link(|link, _| kept_link(link))
                    .markdown_extensions(extensions),
            )
    }
}

/// The link drawn for `link`: itself when a click can open it, else none, so its text reads
/// as plain text.
fn kept_link(link: &Link) -> Option<Link> {
    clickable(&link.url).then(|| link.clone())
}

/// The kit's text style in Patchwork's look, its text in `color`.
fn style_of(t: &Theme, color: Hsla) -> TextViewStyle {
    TextViewStyle::default()
        .with_foreground(color)
        .with_muted_foreground(t.text_muted)
        .with_link(t.accent_text)
        .with_selection(t.text_selection())
        .with_code_background(t.bg_panel)
        .with_border(t.border)
        .with_paragraph_gap(rems(0.5))
        .with_heading(|level| {
            StyleRefinement::default().text_size(px(if level == 1 { fs_lg() } else { fs_md() }))
        })
        .with_code_block(
            StyleRefinement::default()
                .rounded(px(radius()))
                // Room above the code for its language and copy button.
                .pt_8()
                .px_3()
                .pb_2p5()
                .text_size(px(fs_sm()))
                .line_height(relative(1.5))
                .font_family(font_mono()),
        )
        .with_inline_code(HighlightStyle {
            background_color: Some(t.bg_selected_muted),
            ..HighlightStyle::default()
        })
        .with_dark(t.is_dark())
}

/// What a code block's corner shows: its language and a copy button.
fn code_actions(block: &CodeBlock, _: &mut Window, cx: &mut App) -> gpui::Div {
    let t = theme(cx);
    let code = block.code();
    div()
        .flex()
        .items_center()
        .gap_1()
        .text_size(px(fs_xs()))
        .text_color(t.text_subtle)
        .child(code_label(block.lang().as_deref()))
        .child(
            Clipboard::new(ElementId::from(("copy-code", hash_of(&code))))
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
/// layout as gpui-kit's tree, a `choices` block as nothing (the choices show above the composer),
/// and in a user message each chip as a [`Chip`]. Made once, so a text is not parsed again every
/// frame.
struct Extensions {
    plain: MarkdownExtensions,
    chips: MarkdownExtensions,
}

impl Global for Extensions {}

fn extensions(chips: bool, cx: &mut App) -> MarkdownExtensions {
    if let Some(extensions) = cx.try_global::<Extensions>() {
        return if chips {
            extensions.chips.clone()
        } else {
            extensions.plain.clone()
        };
    }
    let plain = MarkdownExtensions::default()
        .block_parser(parse_block)
        .block_renderer("svg", draw_svg)
        .block_renderer("tree", |node, window, cx| match node.data::<TreeBlock>() {
            Some(block) => tree::draw(block, hash_of(&block.source), window, cx),
            None => gpui::Empty.into_any_element(),
        })
        .block_renderer("choices", |_, _, _| gpui::Empty);
    let extensions = Extensions {
        chips: plain.clone().plugin(Chips),
        plain,
    };
    let chosen = if chips {
        extensions.chips.clone()
    } else {
        extensions.plain.clone()
    };
    cx.set_global(extensions);
    chosen
}

/// A user message's chip: its text, the sigil it starts with, and the chat link it opens, if any.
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
            markdown_ast::Node::Link(link) if chat_link(&link.url).is_some() => {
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
        window: &mut Window,
        cx: &mut App,
    ) -> Option<InlineElement> {
        let chip = node.data::<Chip>()?;
        let (ink, background) = theme(cx).chip(chip.sigil);
        let font = context.text_style().font();
        let (size, height) = (context.font_size(), context.line_height());
        let text_system = window.text_system();
        let baseline = text_system.baseline_offset(text_system.resolve_font(&font), size, height);
        let id = ElementId::from(("chip", hash_of(node.as_markdown())));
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
                    .on_click(move |_, window, cx| open_link(&url, window, cx))
            });
        Some(InlineElement::new(element).with_baseline(baseline))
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
                    ImageFormat::Svg,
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
        .id(ElementId::from(("drawing", hash_of(&drawing.source))))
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

/// A stable number for `text`, to tell elements apart by what they hold.
fn hash_of(text: &str) -> usize {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish() as usize
}

#[cfg(test)]
mod tests {
    use gpui::base::text::{Link, TextViewState};
    use gpui::{Entity, SharedString, TestAppContext, div, prelude::*};
    use crate::Theme;

    use super::{code_label, kept_link, markdown};
    use crate::text::markdown::store::state_for;

    struct Chat;

    impl Render for Chat {
        fn render(&mut self, _: &mut gpui::Window, _: &mut Context<Self>) -> impl IntoElement {
            div().w_full().child(markdown(SOURCE, KEY))
        }
    }

    const KEY: &str = "copy-test";
    const SOURCE: &str = "A **bold** word and `code`.\n\n- one\n- [a link](https://example.com)";

    #[gpui::test]
    fn a_copy_takes_the_text_as_it_reads_not_its_markdown(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui::init(cx);
            cx.set_global(gpui::component::Theme::default());
            cx.set_global(Theme::dark());
        });
        let (_, cx) = cx.add_window_view(|_, _| Chat);
        cx.run_until_parked();
        let state: Entity<TextViewState> =
            cx.update(|_, cx| state_for(&SharedString::from(KEY), SOURCE, false, cx));
        state.update(cx, TextViewState::select_all);
        let copied = state.read_with(cx, |state, _| state.selected_text());
        for word in ["A bold word and code.", "one", "a link"] {
            assert!(copied.contains(word), "{word:?} missing from {copied:?}");
        }
        for mark in ["**", "`", "](", "- "] {
            assert!(!copied.contains(mark), "{mark:?} copied in {copied:?}");
        }
    }

    #[gpui::test]
    fn a_text_takes_a_new_source_and_keeps_an_unchanged_one(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui::init(cx);
            cx.set_global(gpui::component::Theme::default());
            cx.set_global(Theme::dark());
        });
        let key = SharedString::from("source-test");
        let read = |state: &Entity<TextViewState>, cx: &mut TestAppContext| {
            cx.run_until_parked();
            state.read_with(cx, |s, _| s.rendered_text().as_str().to_owned())
        };
        let first = cx.update(|cx| state_for(&key, "one **two**", false, cx));
        let again = cx.update(|cx| state_for(&key, "one **two**", false, cx));
        assert_eq!(first, again);
        assert!(read(&again, cx).contains("one two"));
        let grown = cx.update(|cx| state_for(&key, "one **two** three", false, cx));
        assert!(read(&grown, cx).contains("one two three"));
        let back = cx.update(|cx| state_for(&key, "one", false, cx));
        assert!(!read(&back, cx).contains("two"));
    }

    #[test]
    fn code_is_labelled_with_its_language_or_text() {
        assert_eq!(code_label(Some("rust")).as_ref(), "rust");
        assert_eq!(code_label(Some("  ")).as_ref(), "text");
        assert_eq!(code_label(None).as_ref(), "text");
    }

    #[test]
    fn only_web_and_file_links_stay_links() {
        let kept = |url: &str| kept_link(&Link::new(url)).map(|l| l.url.to_string());
        assert_eq!(
            kept("https://example.com").as_deref(),
            Some("https://example.com")
        );
        assert_eq!(kept("src/main.rs:12").as_deref(), Some("src/main.rs:12"));
        assert_eq!(kept("javascript:alert(1)"), None);
        assert_eq!(kept("#top"), None);
    }
}
