//! Patchwork in the browser: builds the app's Loom tree and drives the web host, whose DOM
//! commands a small script on the page carries out.

mod screens;

use loom_core::Event;
use loom_platform::{Host, HostError, Insets, Renderer};
use loom_web::{BrowserRequest, DomCommand, WebHost, commands_to_json};

pub use screens::{Effect, Route, root};

/// The app as it runs in a browser tab.
#[derive(Debug, Default)]
pub struct WebApp {
    renderer: Renderer,
    host: WebHost,
}

impl WebApp {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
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

    /// Clicks the element keyed `key`, returning whether anything handled it.
    ///
    /// # Errors
    ///
    /// When the host turns down what the click leads to.
    pub fn click(&mut self, key: &str) -> Result<bool, HostError> {
        self.send(key, &Event::Activate)
    }

    /// An `input` event on the element keyed `key`.
    ///
    /// # Errors
    ///
    /// When the host turns down the render that follows.
    pub fn input(&mut self, key: &str, typed: &str) -> Result<bool, HostError> {
        self.send(key, &Event::Text(typed.to_owned()))
    }

    /// The browser's back button, or Escape: dismisses or pops, returning whether there was
    /// anywhere to go.
    ///
    /// # Errors
    ///
    /// When the host turns down the render that follows.
    pub fn back(&mut self) -> Result<bool, HostError> {
        let went = screens::go_back(self.renderer.context_mut());
        self.after_event()?;
        Ok(went)
    }

    /// The page's safe-area insets changed.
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
    pub fn host(&self) -> &WebHost {
        &self.host
    }

    pub fn take_commands(&mut self) -> Vec<DomCommand> {
        self.host.take_commands()
    }

    /// The queued DOM commands as the JSON array the page script reads.
    pub fn take_commands_json(&mut self) -> String {
        commands_to_json(&self.host.take_commands())
    }

    pub fn take_requests(&mut self) -> Vec<BrowserRequest> {
        self.host.take_requests()
    }
}

#[cfg(test)]
mod tests {
    use loom_core::names;
    use loom_web::{BrowserRequest, Dom};

    use super::WebApp;

    fn title(app: &WebApp) -> Option<String> {
        let tree = app.renderer().tree();
        let id = tree.find_by_key("title")?;
        tree.node(id)?.props().text(names::TEXT).map(str::to_owned)
    }

    #[test]
    fn clicking_through_the_app_keeps_the_dom_in_step() {
        let mut app = WebApp::new();
        assert_eq!(app.start(), Ok(()));
        assert_eq!(app.click("open-settings"), Ok(true));
        assert_eq!(title(&app).as_deref(), Some("Settings"));
        assert_eq!(app.click("help"), Ok(true));
        assert_eq!(
            app.take_requests(),
            [BrowserRequest::OpenUrl("https://patchwork.dev/help".into())]
        );
        let mut dom = Dom::new();
        assert_eq!(dom.apply_all(app.host().pending_commands()), Ok(()));
        assert_eq!(dom.snapshot(), app.renderer().tree().snapshot());
        assert_eq!(app.back(), Ok(true));
        assert_eq!(app.back(), Ok(false));
        assert!(app.take_commands_json().starts_with("[{"));
        assert_eq!(app.take_commands_json(), "[]");
    }

    #[test]
    fn typing_and_sending_adds_a_message() {
        let mut app = WebApp::new();
        assert_eq!(app.start(), Ok(()));
        assert_eq!(app.click("open-chat-3"), Ok(true));
        assert_eq!(app.input("draft", "  "), Ok(true));
        assert_eq!(app.click("send"), Ok(true));
        assert!(app.renderer().tree().find_by_key("message-0").is_none());
        assert_eq!(app.input("draft", "hi"), Ok(true));
        assert_eq!(app.click("send"), Ok(true));
        assert!(app.renderer().tree().find_by_key("message-0").is_some());
        assert!(!app.take_commands().is_empty());
        assert_eq!(app.click("missing"), Ok(false));
    }
}
