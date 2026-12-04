//! The pages Settings has shown, which the mouse's back and forward buttons go through.
//!
//! Back first leaves a page's inner page, such as an MCP server's, for the page's list, as the
//! inner page's own Back does. Forward opens it again.

// Rust guideline compliant 2026-11-29

use patchwork_client::local::core::gateway::Platform;
use patchwork_client::local::core::provider::AgentKind;

/// How many pages back the history reaches.
const LIMIT: usize = 50;

/// A page inside a Settings page, opened from the page's list.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Sub {
    /// An MCP server's page, by its card's id.
    McpServer(String),
    /// The form adding or changing an MCP server; its draft is set aside while it is closed.
    McpForm,
    /// A CLI's details on Providers.
    Provider(AgentKind),
    /// A chat app's page.
    ChatApp(Platform),
}

/// A place to go forward to: a page, and the inner page open on it.
type Place = (&'static str, Option<Sub>);

/// The pages before the one showing, and the places gone back from, as in a browser.
#[derive(Debug, Default)]
pub(super) struct History {
    back: Vec<&'static str>,
    forward: Vec<Place>,
}

impl History {
    /// Records leaving `from` for `to`, which drops the places gone back from.
    pub(super) fn visit(&mut self, from: &'static str, to: &'static str) {
        if from == to {
            return;
        }
        self.back.push(from);
        if self.back.len() > LIMIT {
            self.back.remove(0);
        }
        self.forward.clear();
    }

    /// Records closing the inner page `sub` of `page`, to open again going forward.
    pub(super) fn leave_sub(&mut self, page: &'static str, sub: Sub) {
        self.forward.push((page, Some(sub)));
    }

    /// The page before `current`, if any, keeping `current` to go forward to.
    pub(super) fn back(&mut self, current: &'static str) -> Option<&'static str> {
        let page = self.back.pop()?;
        self.forward.push((current, None));
        Some(page)
    }

    /// The place gone back from to `current`, if any. A page that is not `current` keeps
    /// `current` to go back to; an inner page of `current` is left by Back as it always is.
    pub(super) fn forward(&mut self, current: &'static str) -> Option<Place> {
        let place = self.forward.pop()?;
        if place.0 != current {
            self.back.push(current);
        }
        Some(place)
    }
}

#[cfg(test)]
mod tests {
    use super::{History, Sub};

    #[test]
    fn back_and_forward_retrace_the_pages() {
        let mut h = History::default();
        h.visit("general", "mcp");
        h.visit("mcp", "themes");
        assert_eq!(h.back("themes"), Some("mcp"));
        assert_eq!(h.back("mcp"), Some("general"));
        assert_eq!(h.back("general"), None);
        assert_eq!(h.forward("general"), Some(("mcp", None)));
        assert_eq!(h.forward("mcp"), Some(("themes", None)));
        assert_eq!(h.forward("themes"), None);
    }

    #[test]
    fn a_new_page_drops_the_way_forward() {
        let mut h = History::default();
        h.visit("general", "mcp");
        assert_eq!(h.back("mcp"), Some("general"));
        h.visit("general", "logs");
        assert_eq!(h.forward("logs"), None);
        assert_eq!(h.back("logs"), Some("general"));
    }

    #[test]
    fn opening_the_page_showing_records_nothing() {
        let mut h = History::default();
        h.visit("mcp", "mcp");
        assert_eq!(h.back("mcp"), None);
    }

    /// From a server's page, Back goes to MCP's list, then to the page before; Forward returns
    /// to the list, then to the server.
    #[test]
    fn an_inner_page_is_left_and_opened_again() {
        let figma = Sub::McpServer("figma".into());
        let mut h = History::default();
        h.visit("general", "mcp");
        h.leave_sub("mcp", figma.clone());
        assert_eq!(h.back("mcp"), Some("general"));
        assert_eq!(h.forward("general"), Some(("mcp", None)));
        assert_eq!(h.forward("mcp"), Some(("mcp", Some(figma))));
        // Back from the server's page leaves it again, with the way to General kept.
        assert_eq!(h.back("mcp"), Some("general"));
    }
}
