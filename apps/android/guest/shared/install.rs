use std::rc::Rc;

use gpui::{App, BorrowAppContext as _, Context, Global, Subscription};

pub(crate) trait Installer: 'static {
    fn install(&self, url: &str);
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Progress {
    Downloading(f32),
    Installing,
    Cancelled,
    Failed(String),
}

#[derive(Default)]
struct Installs {
    installer: Option<Rc<dyn Installer>>,
    progress: Option<Progress>,
}

impl Global for Installs {}

pub(crate) fn set_installer(installer: impl Installer, cx: &mut App) {
    cx.default_global::<Installs>().installer = Some(Rc::new(installer));
}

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

pub(crate) fn report(progress: Progress, cx: &mut App) {
    cx.default_global::<Installs>();
    cx.update_global::<Installs, _>(|installs, _| installs.progress = Some(progress));
}

pub(crate) fn state(cx: &App) -> Option<Progress> {
    cx.try_global::<Installs>()
        .and_then(|installs| installs.progress.clone())
}

pub(crate) fn observe<T: 'static>(cx: &mut Context<'_, T>) -> Subscription {
    cx.default_global::<Installs>();
    cx.observe_global::<Installs>(|_, cx| cx.notify())
}

#[must_use]
pub(crate) fn busy(progress: Option<&Progress>) -> bool {
    matches!(
        progress,
        Some(Progress::Downloading(_) | Progress::Installing)
    )
}
