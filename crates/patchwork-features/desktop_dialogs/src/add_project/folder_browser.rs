//! The Add a project dialog: the folders it browses, on this machine or another, and adding the one picked.

// Rust guideline compliant 2026-10-09

use std::sync::Arc;
use gpui::{Entity, EventEmitter, FocusHandle, ScrollHandle, Subscription, Window, prelude::*};
use patchwork_client::local::core::Core;
use patchwork_client::local::core::projects::Project;
use patchwork_services::platform::files::browse::{self, DirEntry, DirListing, Machine};
use patchwork_services::platform::ssh;
use gpui::component::input::{InputEvent, InputState};

/// The dialog closed: with the project it added, or with none.
#[derive(Debug)]
pub struct Closed(pub Option<Project>);

#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is a separate piece of view state"
)]
pub struct AddProject {
    pub(super) core: Arc<Core>,
    pub(super) machines: Option<Vec<Machine>>,
    pub(super) browsing: bool,
    /// The SSH host whose folders are shown, or none for this computer's.
    pub(super) host: Option<String>,
    pub(super) listing: Option<DirListing>,
    pub(super) field: Entity<InputState>,
    /// Text the field takes on its next draw, set where no window is at hand.
    pub(super) next_text: Option<String>,
    /// The field's text before its last change: deleting the separator after the folder shown
    /// steps up to its parent.
    pub(super) last: String,
    pub(super) index: usize,
    pub(super) loading: bool,
    /// Counts the listings asked for, so one that returns after a later one was asked for is
    /// dropped.
    pub(super) browse_seq: u64,
    pub(super) adding: bool,
    pub(super) error: Option<String>,
    pub(super) focus: FocusHandle,
    /// The view changed, so the next frame moves the focus: to the field, or to the dialog.
    pub(super) refocus: bool,
    pub(super) list_scroll: ScrollHandle,
    /// The keyboard moved the highlight, so the list scrolls to keep it in view.
    pub(super) follow: bool,
    /// What is typed in the path field, and its Enter.
    _typed: Subscription,
}

impl std::fmt::Debug for AddProject {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AddProject")
            .field("host", &self.host)
            .field("adding", &self.adding)
            .finish_non_exhaustive()
    }
}

impl EventEmitter<Closed> for AddProject {}

/// What the path field asks for, read against the folder shown.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Typed<'a> {
    /// Text after the folder shown with no separator in it: filters its folders.
    Filter(&'a str),
    /// Another path: Enter, or a separator typed at its end, goes there.
    Path(&'a str),
}

/// `draft` without the spaces and quotes around it, as Windows' "Copy as path" gives one.
pub(super) fn clean(draft: &str) -> &str {
    let draft = draft.trim();
    draft
        .strip_prefix('"')
        .and_then(|d| d.strip_suffix('"'))
        .unwrap_or(draft)
        .trim()
}

/// Reads `draft` against `base`, the folder shown ending in its separator.
///
/// A Windows path matches its folder in any case, since `c:\users` and `C:\Users` are the same
/// folder there.
pub(super) fn read_typed<'a>(draft: &'a str, base: &str) -> Typed<'a> {
    let draft = clean(draft);
    let windows = base.contains('\\') || base.as_bytes().get(1) == Some(&b':');
    let rest = match draft.get(..base.len()) {
        Some(head) if head == base || (windows && head.eq_ignore_ascii_case(base)) => {
            draft.get(base.len()..)
        }
        _ => None,
    };
    match rest {
        Some(rest) if !rest.contains(['/', '\\']) => Typed::Filter(rest),
        _ => Typed::Path(draft),
    }
}

/// `path` ending in its separator, so typing after it filters the folders inside.
pub(super) fn with_sep(path: &str) -> String {
    let sep = if path.contains('\\') && !path.contains('/') {
        '\\'
    } else {
        '/'
    };
    if path.ends_with(sep) {
        path.to_string()
    } else {
        format!("{path}{sep}")
    }
}

impl AddProject {
    /// The dialog showing the folders of `host`, or of this computer when it is none.
    pub fn new(
        core: Arc<Core>,
        host: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let field = cx.new(|cx| InputState::new(window, cx));
        let typed = cx.subscribe_in(&field, window, |this, field, event: &InputEvent, _, cx| {
            match event {
                InputEvent::Change => this.typed(field.read(cx).value().to_string(), cx),
                // Ctrl or Cmd+Enter adds the folder shown.
                InputEvent::PressEnter {
                    secondary: true, ..
                } => this.add(cx),
                InputEvent::PressEnter { .. } => this.enter(cx),
                _ => {}
            }
        });
        let focus = cx.focus_handle();
        window.focus(&focus, cx);

        // The machine opens at once, alongside the machine list.
        let mut dialog = Self {
            core,
            machines: None,
            browsing: true,
            host,
            listing: None,
            field,
            next_text: None,
            last: String::new(),
            index: 0,
            loading: true,
            browse_seq: 0,
            adding: false,
            error: None,
            focus,
            refocus: true,
            list_scroll: ScrollHandle::new(),
            follow: false,
            _typed: typed,
        };
        dialog.browse(None, cx);
        patchwork_design_theme::tasks::off_thread(
            cx,
            browse::machines,
            move |this, machines, cx| {
                // A picked host the SSH config no longer lists gives way to this computer.
                let listed = this
                    .host
                    .as_ref()
                    .is_none_or(|h| machines.iter().any(|m| !m.local && m.name == *h));
                this.machines = Some(machines);
                if !listed {
                    this.open_machine(None, cx);
                }
                cx.notify();
            },
        );
        dialog
    }

    pub(super) fn browse(&mut self, path: Option<String>, cx: &mut Context<Self>) {
        self.browse_as(path, None, cx);
    }

    /// Opens `path`, or with `typed` set, tries the path being typed: it opens only while the field
    /// still holds `typed`, and a path that is not a folder (yet) leaves the field as it is.
    fn browse_as(&mut self, path: Option<String>, typed: Option<String>, cx: &mut Context<Self>) {
        self.error = None;
        self.browse_seq += 1;
        let seq = self.browse_seq;
        let host = self.host.clone();
        // A host's folder seen before shows at once, and is read again behind it.
        let seen = host
            .as_deref()
            .and_then(|h| browse::remembered(h, path.as_deref()));
        let shown = seen.is_some();
        if let Some(listing) = seen {
            self.show(listing, cx);
        }
        self.loading = !shown;
        patchwork_design_theme::tasks::off_thread(
            cx,
            move || match host {
                Some(host) => browse::browse_host(&host, path.as_deref()),
                None => browse::browse(path.as_deref()),
            },
            move |this, listing, cx| {
                if this.browse_seq != seq {
                    return;
                }
                if let Some(typed) = &typed {
                    this.loading = false;
                    match listing {
                        Ok(listing) if this.draft(cx) == *typed => this.show(listing, cx),
                        _ => cx.notify(),
                    }
                    return;
                }
                match listing {
                    // What was shown meanwhile keeps the text typed and the row picked.
                    Ok(listing) if shown => this.listing = Some(listing),
                    Ok(listing) => this.show(listing, cx),
                    Err(e) => this.error = Some(e.to_string()),
                }
                this.loading = false;
                cx.notify();
            },
        );
        cx.notify();
    }

    /// What the field holds, or the text it takes on its next draw.
    pub(super) fn draft(&self, cx: &gpui::App) -> String {
        self.next_text
            .clone()
            .unwrap_or_else(|| self.field.read(cx).value().to_string())
    }

    /// The field's text changed to `draft`.
    fn typed(&mut self, draft: String, cx: &mut Context<Self>) {
        let base = self.listing.as_ref().map(|l| with_sep(&l.path));
        let parent = self.listing.as_ref().and_then(|l| l.parent.clone());
        // Backspace on the folder's own path steps up to its parent.
        let stepped_up = base.as_ref().is_some_and(|base| {
            self.last == *base && draft.len() + 1 == base.len() && base.starts_with(&draft)
        });
        // A path pasted, or one typed up to its next separator, opens as it is written.
        let pasted = draft.len() > self.last.len() + 1;
        let to = match base.as_deref().map(|base| read_typed(&draft, base)) {
            Some(Typed::Path(path)) if pasted || path.ends_with(['/', '\\']) => {
                Some(path.to_string())
            }
            _ => None,
        };
        self.last.clone_from(&draft);
        self.index = 0;
        self.follow = true;
        match (parent, to) {
            (Some(parent), _) if stepped_up => self.browse(Some(parent), cx),
            (_, Some(path)) => self.browse_as(Some(path), Some(draft), cx),
            _ => cx.notify(),
        }
    }

    /// Moves the highlight `step` folders along the list.
    pub(super) fn step(&mut self, step: isize, cx: &mut Context<Self>) {
        let count = self.visible(cx).len();
        let next = self.index.min(count.saturating_sub(1)) as isize + step;
        self.index = next.clamp(0, count.saturating_sub(1) as isize) as usize;
        self.follow = true;
        cx.notify();
    }

    /// Enter opens the folder highlighted, or the path typed.
    fn enter(&mut self, cx: &mut Context<Self>) {
        let draft = self.draft(cx);
        let Some(base) = self.listing.as_ref().map(|l| with_sep(&l.path)) else {
            self.browse(Some(clean(&draft).to_string()), cx);
            return;
        };
        let picked = match read_typed(&draft, &base) {
            Typed::Path(path) => Some(path.to_string()),
            // The folder named in full, else the one highlighted.
            Typed::Filter(name) => {
                let visible = self.visible(cx);
                let active = self.index.min(visible.len().saturating_sub(1));
                visible
                    .iter()
                    .find(|e| !name.is_empty() && e.name.eq_ignore_ascii_case(name))
                    .or_else(|| visible.get(active))
                    .map(|e| e.path.clone())
            }
        };
        if let Some(path) = picked {
            self.browse(Some(path), cx);
        }
    }

    /// Shows `listing` from its first folder, with its path in the field.
    fn show(&mut self, listing: DirListing, cx: &mut Context<Self>) {
        let draft = with_sep(&listing.path);
        self.next_text = Some(draft.clone());
        self.last = draft;
        cx.notify();
        self.listing = Some(listing);
        self.index = 0;
        self.follow = true;
    }

    pub(super) fn add(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.listing.as_ref().map(|l| match &self.host {
            Some(host) => ssh::root(host, &l.path),
            None => l.path.clone(),
        }) else {
            return;
        };
        if self.loading || self.adding {
            return;
        }
        self.adding = true;
        self.error = None;
        let core = Arc::clone(&self.core);
        patchwork_design_theme::tasks::off_thread(
            cx,
            move || core.add_project(&path),
            move |this, added, cx| match added {
                Ok(project) => cx.emit(Closed(Some(project))),
                Err(e) => {
                    this.error = Some(e.to_string());
                    this.adding = false;
                    cx.notify();
                }
            },
        );
        cx.notify();
    }

    /// Text typed after the folder shown, with no separator in it, which filters its folders.
    pub(super) fn query(&self, cx: &gpui::App) -> Option<String> {
        let base = with_sep(&self.listing.as_ref()?.path);
        match read_typed(&self.draft(cx), &base) {
            Typed::Filter(typed) => Some(typed.to_lowercase()),
            Typed::Path(_) => None,
        }
    }

    pub(super) fn visible(&self, cx: &gpui::App) -> Vec<&DirEntry> {
        let query = self.query(cx);
        self.listing
            .iter()
            .flat_map(|l| &l.entries)
            .filter(|e| {
                let name = e.name.to_lowercase();
                // Hidden folders show only once the filter asks for them.
                if name.starts_with('.') && !query.as_ref().is_some_and(|q| q.starts_with('.')) {
                    return false;
                }
                query.as_ref().is_none_or(|q| name.contains(q.as_str()))
            })
            .collect()
    }

    pub(super) fn show_machines(&mut self, browsing: bool, cx: &mut Context<Self>) {
        self.browsing = browsing;
        self.refocus = true;
        cx.notify();
    }

    /// Shows the folders of `host`, or of this computer when it is none, from its home folder.
    pub fn open_machine(&mut self, host: Option<String>, cx: &mut Context<Self>) {
        if self.host != host {
            self.host = host;
            self.listing = None;
            self.last.clear();
            self.next_text = Some(String::new());
            self.browse(None, cx);
        }
        self.show_machines(true, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::{Typed, clean, read_typed, with_sep};

    #[test]
    fn a_name_after_the_folder_filters_it() {
        assert_eq!(
            read_typed(r"C:\Users\me\Doc", r"C:\Users\me\"),
            Typed::Filter("Doc")
        );
        assert_eq!(
            read_typed("/home/me/src", "/home/me/"),
            Typed::Filter("src")
        );
    }

    #[test]
    fn a_full_path_is_a_path() {
        assert_eq!(
            read_typed(r"C:\Users\me\Documents\app", r"C:\"),
            Typed::Path(r"C:\Users\me\Documents\app")
        );
        assert_eq!(read_typed("D:/work", r"C:\Users\"), Typed::Path("D:/work"));
        assert_eq!(read_typed("/srv/app", "/home/me/"), Typed::Path("/srv/app"));
    }

    #[test]
    fn a_windows_path_matches_its_folder_in_any_case() {
        assert_eq!(
            read_typed(r"c:\users\me\doc", r"C:\Users\me\"),
            Typed::Filter("doc")
        );
        // Other systems keep case.
        assert_eq!(
            read_typed("/Home/me/src", "/home/me/"),
            Typed::Path("/Home/me/src")
        );
    }

    #[test]
    fn a_copied_path_loses_its_quotes_and_spaces() {
        assert_eq!(clean(r#" "C:\Users\me\app" "#), r"C:\Users\me\app");
        assert_eq!(
            read_typed(r#""C:\Users\me\app""#, r"C:\"),
            Typed::Path(r"C:\Users\me\app")
        );
    }

    #[test]
    fn with_sep_keeps_the_path_style() {
        assert_eq!(with_sep(r"C:\Users"), r"C:\Users\");
        assert_eq!(with_sep(r"C:\"), r"C:\");
        assert_eq!(with_sep("/home/me"), "/home/me/");
    }
}
