//! Patchwork on iOS: builds the app's Loom tree and drives the iOS host, whose byte frames the
//! Swift shell applies to its views.

mod screens;

use loom_core::Event;
use loom_ios::{IosHost, NativeRequest};
use loom_platform::{Capability, Haptic, Host, HostError, Insets, Renderer};

pub use screens::{Effect, Route, root};

/// The app as it runs on iOS.
#[derive(Debug)]
pub struct IosApp {
    renderer: Renderer,
    host: IosHost,
}

impl IosApp {
    #[must_use]
    pub fn new(insets: Insets) -> Self {
        Self {
            renderer: Renderer::new(),
            host: IosHost::new(insets),
        }
    }

    /// Renders the first screen.
    ///
    /// # Errors
    ///
    /// When the host turns down the operations.
    pub fn start(&mut self) -> Result<(), HostError> {
        self.render()
    }

    fn render(&mut self) -> Result<(), HostError> {
        let top = self.host.safe_area().top;
        self.renderer.render(&mut self.host, |cx| root(cx, top))?;
        Ok(())
    }

    fn after_event(&mut self) -> Result<(), HostError> {
        for effect in screens::take_effects(self.renderer.context_mut()) {
            match effect {
                Effect::Copy(text) => self.host.set_clipboard_text(&text)?,
                Effect::Open(url) => self.host.open_url(&url)?,
            }
        }
        let top = self.host.safe_area().top;
        self.renderer
            .render_if_dirty(&mut self.host, |cx| root(cx, top))?;
        Ok(())
    }

    fn send(&mut self, key: &str, event: &Event) -> Result<bool, HostError> {
        let Some(target) = self.renderer.tree().find_by_key(key) else {
            return Ok(false);
        };
        let handled = self.renderer.dispatch(target, event).handled();
        self.after_event()?;
        Ok(handled)
    }

    /// Taps the element keyed `key`, with a selection tick. Returns whether anything handled it.
    ///
    /// # Errors
    ///
    /// When the host turns down what the tap leads to.
    pub fn tap(&mut self, key: &str) -> Result<bool, HostError> {
        let handled = self.send(key, &Event::Activate)?;
        if handled && self.host.capabilities().contains(Capability::Haptics) {
            self.host.haptic(Haptic::Selection)?;
        }
        Ok(handled)
    }

    /// Types `typed` into the element keyed `key`.
    ///
    /// # Errors
    ///
    /// When the host turns down the render that follows.
    pub fn type_text(&mut self, key: &str, typed: &str) -> Result<bool, HostError> {
        self.send(key, &Event::Text(typed.to_owned()))
    }

    /// The system back gesture: dismisses or pops, returning whether there was anywhere to go.
    ///
    /// # Errors
    ///
    /// When the host turns down the render that follows.
    pub fn back(&mut self) -> Result<bool, HostError> {
        let went = screens::go_back(self.renderer.context_mut());
        self.after_event()?;
        Ok(went)
    }

    /// The window's safe area changed, as on rotation.
    ///
    /// # Errors
    ///
    /// When the host turns down the render that follows.
    pub fn set_safe_area(&mut self, insets: Insets) -> Result<(), HostError> {
        self.host.set_safe_area(insets);
        self.render()
    }

    #[must_use]
    pub fn renderer(&self) -> &Renderer {
        &self.renderer
    }

    #[must_use]
    pub fn host(&self) -> &IosHost {
        &self.host
    }

    /// The frames for the Swift side, oldest first.
    pub fn take_frames(&mut self) -> Vec<Vec<u8>> {
        self.host.take_frames()
    }

    pub fn take_requests(&mut self) -> Vec<NativeRequest> {
        self.host.take_requests()
    }
}

#[cfg(test)]
mod tests {
    use loom_core::names;
    use loom_ios::{NativeRequest, replay};
    use loom_platform::{Haptic, Insets};

    use super::IosApp;

    fn title(app: &IosApp) -> Option<String> {
        let tree = app.renderer().tree();
        let id = tree.find_by_key("title")?;
        tree.node(id)?.props().text(names::TEXT).map(str::to_owned)
    }

    #[test]
    fn tapping_through_the_app_navigates_and_the_frames_replay_to_the_same_tree() {
        let mut app = IosApp::new(Insets {
            top: 47.,
            ..Insets::default()
        });
        assert_eq!(app.start(), Ok(()));
        assert_eq!(title(&app).as_deref(), Some("Chats"));
        assert_eq!(app.tap("open-chat-2"), Ok(true));
        assert_eq!(title(&app).as_deref(), Some("Chat 2"));
        assert_eq!(app.type_text("draft", "hello"), Ok(true));
        assert_eq!(app.tap("send"), Ok(true));
        assert!(app.renderer().tree().find_by_key("message-0").is_some());
        let replayed = replay(app.host().pending_frames());
        assert_eq!(
            replayed.ok().and_then(|s| s.snapshot()),
            app.renderer().tree().snapshot()
        );
        assert_eq!(app.back(), Ok(true));
        assert_eq!(title(&app).as_deref(), Some("Chats"));
        assert_eq!(app.back(), Ok(false));
        assert_eq!(app.tap("nothing-here"), Ok(false));
        assert!(app.take_frames().len() >= 4);
        assert!(
            app.take_requests()
                .contains(&NativeRequest::Haptic(Haptic::Selection))
        );
    }

    #[test]
    fn sharing_copies_a_link_and_closes_the_sheet() {
        let mut app = IosApp::new(Insets::default());
        assert_eq!(app.start(), Ok(()));
        assert_eq!(app.tap("open-chat-1"), Ok(true));
        assert_eq!(app.tap("share"), Ok(true));
        assert_eq!(title(&app).as_deref(), Some("Share"));
        assert_eq!(app.tap("copy-link"), Ok(true));
        assert_eq!(title(&app).as_deref(), Some("Chat 1"));
        let requests = app.take_requests();
        assert!(requests.contains(&NativeRequest::SetClipboard(
            "https://patchwork.dev/chat/1".into()
        )));
        assert_eq!(
            app.set_safe_area(Insets {
                top: 20.,
                ..Insets::default()
            }),
            Ok(())
        );
        let root = app
            .renderer()
            .tree()
            .root()
            .and_then(|id| app.renderer().tree().node(id));
        assert_eq!(root.and_then(|n| n.props().float("safe_top")), Some(20.));
    }
}
