#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SendIntent {
    Send,
    Queue,
    Steer,
}

impl SendIntent {
    #[must_use]
    pub fn for_draft(text: &str, has_context: bool, running: bool, queue: bool) -> Option<Self> {
        if !has_context && text.trim().is_empty() {
            return None;
        }
        Some(if !running {
            Self::Send
        } else if queue {
            Self::Queue
        } else {
            Self::Steer
        })
    }
}
