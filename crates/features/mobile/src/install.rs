//! Installing a newer version of this app from inside it.
//!
//! The app hands its phone's installer to [`set_installer`] and passes on what the installer
//! reports with [`report`]. Settings starts an install with [`start`] and draws [`state`].
//! Without an installer, as on a desktop or in tests, the update opens in the browser instead.

// Rust guideline compliant 2026-10-09

use std::rc::Rc;

use gpui::{App, BorrowAppContext as _, Context, Global, Subscription};

/// What can download a release's APK and hand it to the phone to install.
pub trait Installer: 'static {
    /// Downloads the APK at `url` and asks the phone to install it. How it goes comes back
    /// through [`report`].
    fn install(&self, url: &str);
}

/// How an install is going, as the installer reports it.
#[derive(Debug, Clone, PartialEq)]
pub enum Progress {
    /// Downloading, this share of the APK done, from 0 to 1. Below 0 when the size is unknown.
    Downloading(f32),
    /// Downloaded: the phone is installing it, or asking the person to allow it.
    Installing,
    /// The person turned the install down.
    Cancelled,
    /// It failed, for this reason, in words for the screen.
    Failed(String),
}

/// The phone's installer, and how the install it started is going.
#[derive(Default)]
struct Installs {
    installer: Option<Rc<dyn Installer>>,
    progress: Option<Progress>,
}

impl Global for Installs {}

/// Gives Settings the phone's installer, so Update installs in the app.
pub fn set_installer(installer: impl Installer, cx: &mut App) {
    cx.default_global::<Installs>().installer = Some(Rc::new(installer));
}

/// Downloads and installs the APK at `url`, or opens it in the browser when this app can't
/// install it itself.
pub(crate) fn start(url: &str, cx: &mut App) {
    let Some(installer) = cx
        .try_global::<Installs>()
        .and_then(|installs| installs.installer.clone())
    else {
        cx.open_url(url);
        return;
    };
    cx.update_global::<Installs, _>(|installs, _| {
        installs.progress = Some(Progress::Downloading(0.));
    });
    installer.install(url);
}

/// Passes on how the install is going; Settings, which observes it, draws it.
pub fn report(progress: Progress, cx: &mut App) {
    cx.default_global::<Installs>();
    cx.update_global::<Installs, _>(|installs, _| installs.progress = Some(progress));
}

/// How the install started from Settings is going, when one was started.
pub(crate) fn state(cx: &App) -> Option<Progress> {
    cx.try_global::<Installs>()
        .and_then(|installs| installs.progress.clone())
}

/// Redraws the entity `cx` builds whenever the install moves on.
pub(crate) fn observe<T: 'static>(cx: &mut Context<'_, T>) -> Subscription {
    cx.default_global::<Installs>();
    cx.observe_global::<Installs>(|_, cx| cx.notify())
}

/// Whether an install is under way, so Update can't start another.
pub(crate) fn busy(progress: Option<&Progress>) -> bool {
    matches!(
        progress,
        Some(Progress::Downloading(_) | Progress::Installing)
    )
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gpui::TestAppContext;

    use super::{Installer, Progress, busy, report, set_installer, start, state};

    /// An installer that keeps the URLs it was asked for.
    struct Kept(Rc<RefCell<Vec<String>>>);

    impl Installer for Kept {
        fn install(&self, url: &str) {
            self.0.borrow_mut().push(url.to_string());
        }
    }

    #[gpui::test]
    fn update_installs_through_the_phone_and_shows_how_it_goes(cx: &mut TestAppContext) {
        let asked = Rc::new(RefCell::new(Vec::new()));
        cx.update(|cx| {
            set_installer(Kept(Rc::clone(&asked)), cx);
            start("https://x/app.apk", cx);
            assert_eq!(state(cx), Some(Progress::Downloading(0.)));
            assert!(busy(state(cx).as_ref()));
            report(Progress::Downloading(0.5), cx);
            assert_eq!(state(cx), Some(Progress::Downloading(0.5)));
            report(Progress::Failed("No space".into()), cx);
            assert!(!busy(state(cx).as_ref()));
        });
        assert_eq!(*asked.borrow(), ["https://x/app.apk"]);
    }
}
