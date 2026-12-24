//! The chat's panel: Quilt split panes with the chat in its center, the details in its right
//! dock and the terminals and logs in its bottom dock.

use std::{cell::Cell, rc::Rc};

use gpui::{
    AnyView, App, Div, Entity, EntityId, FocusHandle, Focusable, Pixels, Role, Stateful,
    StyleRefinement, Subscription, WeakEntity, Window, div, prelude::*, px,
};

use crate::chat::layout::{apart_composer, chat_drop_overlay, composer_apart};
use crate::chat::tabs::{STRIP_HEIGHT, separate_strip};
use crate::window::Workspace;

impl Workspace {
    /// The dock area holding the open chat, its details and the dock under it.
    pub(super) fn chat_panel(&self, cx: &Context<Self>) -> Stateful<Div> {
        div()
            .id("panels.chat")
            .flex()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(self.chat_dock.layout(&self.dock, cx))
    }
}

/// The open chat as the center of the dock area. It draws its own header, so the dock area
/// draws no title bar over it, and it neither closes nor zooms.
///
/// The panel draws again on every frame of the window, so each of its layers is its own cached
/// view: the backdrop, the tabs strip, the chat and the composer apart from it each draw again
/// only on their own changes.
pub(crate) struct ChatPanel {
    workspace: WeakEntity<Workspace>,
    backdrop: AnyView,
    strip: AnyView,
    chat: AnyView,
    composer: AnyView,
    /// How tall the composer apart from the chat was when last laid out, which the chat leaves
    /// free at its foot.
    composer_height: Rc<Cell<Pixels>>,
    /// The workspace's own focus, so the dock area handing focus to the chat gives the keys to
    /// the window.
    focus: FocusHandle,
}

/// The views a [`ChatPanel`] layers.
pub(crate) struct ChatLayers {
    pub backdrop: AnyView,
    pub strip: AnyView,
    pub chat: AnyView,
    pub composer: Entity<ComposerLayer>,
}

impl ChatPanel {
    pub(crate) fn new(
        workspace: WeakEntity<Workspace>,
        layers: ChatLayers,
        focus: FocusHandle,
        cx: &App,
    ) -> Self {
        let composer_height = Rc::clone(&layers.composer.read(cx).height);
        Self {
            workspace,
            backdrop: layers.backdrop,
            strip: layers.strip,
            chat: layers.chat,
            composer: layers.composer.into(),
            composer_height,
            focus,
        }
    }
}

impl Focusable for ChatPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for ChatPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let workspace = self.workspace.upgrade();
        let strip = workspace
            .as_ref()
            .filter(|w| separate_strip(w.read(cx)))
            .map(|_| self.strip.clone());
        let apart = workspace.filter(|w| composer_apart(w.read(cx)));
        let foot = if apart.is_some() {
            self.composer_height.get()
        } else {
            px(0.)
        };
        let chat = self.chat.clone().cached(
            StyleRefinement::default()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .bottom(foot),
        );
        let body = div()
            .id("chat-over-composer")
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .child(chat);
        let body = match apart {
            Some(workspace) => {
                let composer = workspace.read(cx).composer.clone();
                let overlay = workspace.update(cx, chat_drop_overlay);
                body.role(Role::Main)
                    .aria_label("Chat")
                    .on_drop(move |files: &gpui::ExternalPaths, window, cx| {
                        composer.update(cx, |c, cx| c.drop_paths(files.paths(), None, window, cx));
                    })
                    .child(
                        self.composer
                            .clone()
                            .cached(StyleRefinement::default().absolute().inset_0()),
                    )
                    .child(overlay)
            }
            None => body,
        };
        div()
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .min_w_0()
            .min_h_0()
            .child(
                self.backdrop
                    .clone()
                    .cached(StyleRefinement::default().absolute().inset_0()),
            )
            .when_some(strip, |d, strip| {
                // The bar and the structural bottom border of the strip.
                d.child(
                    strip.cached(
                        StyleRefinement::default()
                            .flex_none()
                            .w_full()
                            .h(px(STRIP_HEIGHT) + px(1.)),
                    ),
                )
            })
            .child(body)
    }
}

/// The composer drawn apart from the chat, at the foot of the space the chat and it share. It
/// measures itself as it is laid out, and the chat leaves that much free at its foot from the
/// next frame.
pub(crate) struct ComposerLayer {
    workspace: WeakEntity<Workspace>,
    /// The chat view, drawn again when the composer's height changes.
    chat: EntityId,
    height: Rc<Cell<Pixels>>,
    _changes: Subscription,
}

impl ComposerLayer {
    pub(crate) fn new(
        workspace: &Entity<Workspace>,
        chat: EntityId,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            workspace: workspace.downgrade(),
            chat,
            height: Rc::new(Cell::new(px(0.))),
            _changes: cx.observe(workspace, |_, _, cx| cx.notify()),
        }
    }
}

impl Render for ComposerLayer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let block = self
            .workspace
            .upgrade()
            .filter(|w| composer_apart(w.read(cx)))
            .map(|w| w.update(cx, |w, cx| apart_composer(w, window, cx)));
        let height = Rc::clone(&self.height);
        let chat = self.chat;
        div()
            .flex()
            .flex_col()
            .justify_end()
            .size_full()
            .on_children_prepainted(move |bounds, window, _| {
                let Some(block) = bounds.first() else {
                    return;
                };
                if height.replace(block.size.height) != block.size.height {
                    // A view notified while the window draws isn't drawn again, so the chat
                    // takes the new height on the frame after this one.
                    window.on_next_frame(move |_, cx| cx.notify(chat));
                }
            })
            .children(block)
    }
}
