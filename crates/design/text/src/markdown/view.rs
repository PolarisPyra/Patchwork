//! A Markdown text drawn by gpui-kit's text view, in Patchwork's look.

// Rust guideline compliant 2026-10-09

use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::sync::Arc;

use gpui::base::text::{
    CodeBlock, Link, MarkdownExtensions, MarkdownNode, MarkdownParseContext, SelectionFormat,
    TextView, TextViewStyle, markdown_ast,
};
use gpui::component::clipboard::Clipboard;
use gpui::{
    AnyElement, App, ElementId, Global, HighlightStyle, Hsla, Image, ImageFormat, MouseButton,
    Role, SharedString, StyleRefinement, Window, div, img, prelude::*, px, relative, rems,
};
use patchwork_design_theme::{Theme, font_mono, fs_lg, fs_md, fs_sm, fs_xs, radius, radius_sm, theme};

use super::store::state_for;
use super::tree::{self, TreeBlock};
use crate::highlight::{Token, highlight_code};
use crate::links::{clickable, open_link};
use crate::selection::{Owner, claim};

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

/// A user message as Markdown: its `/goal`, `$skill`, `&agent` and `@path` chips are drawn in
/// the inline-code style.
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
        let highlighter = highlighter(&t, cx);
        let extensions = extensions(cx);
        let mut root = div().w_full().min_w_0().when(self.after_cut, Styled::pt_2);
        root.style().refine(&self.style);
        root
            // Pressing in the text makes the chat's selection the latest, so the text fields
            // and the terminal let theirs go.
            .capture_any_mouse_down(|e, _, cx| {
                if e.button == MouseButton::Left {
                    crate::selection::forget_all_text(cx);
                    claim(Owner::Chat, cx);
                }
            })
            .child(
                TextView::new(&state)
                    .selectable(true)
                    .selection_format(SelectionFormat::Source)
                    .style(style)
                    .shared_code_block_highlighter(highlighter)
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
                .pt(px(30.))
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

/// A code block's colours in `t`, by byte range of its code, from Patchwork's grammars.
#[must_use]
pub fn code_highlights(block: &CodeBlock, t: &Theme) -> Vec<(Range<usize>, HighlightStyle)> {
    let Some(lang) = block.lang() else {
        return Vec::new();
    };
    highlight_code(&block.code(), &lang)
        .iter()
        .map(|(range, token)| (range.clone(), token.style(t)))
        .collect()
}

type Highlighter = Arc<dyn Fn(&CodeBlock) -> Vec<(Range<usize>, HighlightStyle)> + Send + Sync>;

/// Every token, to tell when the theme's code colours change.
const TOKENS: [Token; 10] = [
    Token::Keyword,
    Token::String,
    Token::Property,
    Token::Type,
    Token::Number,
    Token::Comment,
    Token::Function,
    Token::Tag,
    Token::Inserted,
    Token::Deleted,
];

/// The one highlighter every text view is handed while the code colours stay the same, so the
/// views keep their code blocks' colours from frame to frame.
struct CodeColors {
    styles: Vec<HighlightStyle>,
    highlighter: Highlighter,
}

impl Global for CodeColors {}

fn highlighter(t: &Theme, cx: &mut App) -> Highlighter {
    let styles: Vec<HighlightStyle> = TOKENS.iter().map(|token| token.style(t)).collect();
    if let Some(colors) = cx.try_global::<CodeColors>()
        && colors.styles == styles
    {
        return Arc::clone(&colors.highlighter);
    }
    let t = *t;
    let highlighter: Highlighter = Arc::new(move |block| code_highlights(block, &t));
    cx.set_global(CodeColors {
        styles,
        highlighter: Arc::clone(&highlighter),
    });
    highlighter
}

/// The blocks Patchwork draws itself: an `svg` block as its drawing, a tree such as a folder
/// layout as gpui-kit's tree, a `choices` block as nothing (the choices show above the composer). Made once, so a text is not parsed again every frame.
struct Extensions(MarkdownExtensions);

impl Global for Extensions {}

fn extensions(cx: &mut App) -> MarkdownExtensions {
    if let Some(extensions) = cx.try_global::<Extensions>() {
        return extensions.0.clone();
    }
    let extensions = MarkdownExtensions::default()
        .block_parser(parse_block)
        .block_renderer("svg", draw_svg)
        .block_renderer("tree", |node, window, cx| match node.data::<TreeBlock>() {
            Some(block) => tree::draw(block, hash_of(&block.source), window, cx),
            None => gpui::Empty.into_any_element(),
        })
        .block_renderer("choices", |_, _, _| gpui::Empty);
    cx.set_global(Extensions(extensions.clone()));
    extensions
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
    use gpui::base::text::{CodeBlock, Link};
    use patchwork_design_theme::Theme;

    use super::{code_highlights, code_label, kept_link};

    #[test]
    fn code_is_labelled_with_its_language_or_text() {
        assert_eq!(code_label(Some("rust")).as_ref(), "rust");
        assert_eq!(code_label(Some("  ")).as_ref(), "text");
        assert_eq!(code_label(None).as_ref(), "text");
    }

    #[test]
    fn code_is_coloured_by_patchwork_grammars() {
        let t = Theme::dark();
        let block = CodeBlock::from_code("fn main() {}", Some("rust"));
        let runs = code_highlights(&block, &t);
        let (range, style) = runs.first().expect("rust code has highlighted runs");
        assert_eq!(*range, 0..2);
        assert_eq!(style.color, Some(t.syn_keyword));
        assert!(
            code_highlights(&CodeBlock::from_code("fn main() {}", None::<&str>), &t).is_empty()
        );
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
