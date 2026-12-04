use loom_core::{Element, ElementKind, Event, names};

#[must_use]
pub fn input(value: &str, placeholder: &str) -> Element {
    Element::new(ElementKind::Input)
        .with_prop(names::VALUE, value)
        .with_prop(names::PLACEHOLDER, placeholder)
}

/// A single-line text field's contents and caret, counted in characters.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InputState {
    text: String,
    cursor: usize,
    anchor: Option<usize>,
}

impl InputState {
    #[must_use]
    pub fn new(text: &str) -> Self {
        Self {
            text: text.to_owned(),
            cursor: text.chars().count(),
            anchor: None,
        }
    }

    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    #[must_use]
    pub fn cursor(&self) -> usize {
        self.cursor
    }

    /// The selected characters' range, if any are selected.
    #[must_use]
    pub fn selection(&self) -> Option<std::ops::Range<usize>> {
        let anchor = self.anchor?;
        (anchor != self.cursor).then(|| anchor.min(self.cursor)..anchor.max(self.cursor))
    }

    fn byte(&self, chars: usize) -> usize {
        self.text
            .char_indices()
            .nth(chars)
            .map_or(self.text.len(), |(i, _)| i)
    }

    fn len(&self) -> usize {
        self.text.chars().count()
    }

    fn delete_selection(&mut self) -> bool {
        let Some(range) = self.selection() else {
            self.anchor = None;
            return false;
        };
        let (start, end) = (self.byte(range.start), self.byte(range.end));
        self.text.replace_range(start..end, "");
        self.cursor = range.start;
        self.anchor = None;
        true
    }

    pub fn insert(&mut self, typed: &str) {
        self.delete_selection();
        let at = self.byte(self.cursor);
        let clean: String = typed.chars().filter(|c| !c.is_control()).collect();
        self.text.insert_str(at, &clean);
        self.cursor += clean.chars().count();
    }

    pub fn backspace(&mut self) {
        if !self.delete_selection() && self.cursor > 0 {
            let (start, end) = (self.byte(self.cursor - 1), self.byte(self.cursor));
            self.text.replace_range(start..end, "");
            self.cursor -= 1;
        }
    }

    pub fn delete(&mut self) {
        if !self.delete_selection() && self.cursor < self.len() {
            let (start, end) = (self.byte(self.cursor), self.byte(self.cursor + 1));
            self.text.replace_range(start..end, "");
        }
    }

    pub fn move_by(&mut self, delta: isize, extend: bool) {
        if extend {
            self.anchor.get_or_insert(self.cursor);
        } else {
            self.anchor = None;
        }
        self.cursor = self.cursor.saturating_add_signed(delta).min(self.len());
    }

    pub fn select_all(&mut self) {
        self.anchor = Some(0);
        self.cursor = self.len();
    }

    /// Applies a text or key event, returning whether the text changed.
    pub fn handle(&mut self, event: &Event) -> bool {
        let before = self.text.clone();
        match event {
            Event::Text(typed) => self.insert(typed),
            Event::Key { key, pressed: true } => match key.as_str() {
                "backspace" => self.backspace(),
                "delete" => self.delete(),
                "left" => self.move_by(-1, false),
                "right" => self.move_by(1, false),
                "home" => self.move_by(isize::MIN, false),
                "end" => self.move_by(isize::MAX, false),
                _ => return false,
            },
            _ => return false,
        }
        before != self.text
    }
}

#[cfg(test)]
mod tests {
    use loom_core::Event;

    use super::InputState;

    #[test]
    fn editing_counts_characters_not_bytes() {
        let mut state = InputState::new("héllo");
        state.move_by(-3, false);
        state.backspace();
        assert_eq!(state.text(), "hllo");
        state.insert("é\u{7}");
        assert_eq!(state.text(), "héllo");
        state.delete();
        assert_eq!((state.text(), state.cursor()), ("hélo", 2));
        state.move_by(2, true);
        assert_eq!(state.selection(), Some(2..4));
        state.insert("!");
        assert_eq!(state.text(), "hé!");
        state.select_all();
        state.backspace();
        assert_eq!(state.text(), "");
    }

    #[test]
    fn events_drive_the_field() {
        let mut state = InputState::default();
        assert!(state.handle(&Event::Text("ab".into())));
        assert!(!state.handle(&Event::Key {
            key: "left".into(),
            pressed: true
        }));
        assert!(state.handle(&Event::Key {
            key: "backspace".into(),
            pressed: true
        }));
        assert_eq!(state.text(), "b");
        assert!(!state.handle(&Event::Key {
            key: "x".into(),
            pressed: true
        }));
        assert!(!state.handle(&Event::Focus));
        state.move_by(isize::MAX, false);
        assert_eq!(state.cursor(), 1);
    }
}
