use std::rc::Rc;

use gpui::{App, AppContext as _, BorrowAppContext as _, Context, Global, Subscription};
use patchwork_client::{AppRelease, verified_release};

pub(crate) trait Installer: 'static {
    fn install(&self, url: &str, sha256: &str);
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

pub(crate) fn start(release: &AppRelease, cx: &mut App) {
    if busy(state(cx).as_ref()) {
        return;
    }
    let Some(installer) = cx
        .try_global::<Installs>()
        .and_then(|installs| installs.installer.clone())
    else {
        cx.open_url(&release.download_url);
        return;
    };
    cx.update_global::<Installs, _>(|installs, _| {
        installs.progress = Some(Progress::Downloading(0.));
    });
    if let Some(sha256) = release.sha256.as_deref() {
        installer.install(&release.download_url, sha256);
        return;
    }
    let version = release.version.clone();
    let task = cx.background_spawn(async move { verified_release(&version) });
    cx.spawn(async move |cx| {
        let verified = task.await;
        cx.update(|cx| match verified {
            Ok(release) => {
                if let Some(sha256) = release.sha256.as_deref() {
                    installer.install(&release.download_url, sha256);
                } else {
                    report(
                        Progress::Failed(
                            "The update could not be verified. Try again later.".into(),
                        ),
                        cx,
                    );
                }
            }
            Err(why) => report(Progress::Failed(why), cx),
        });
    })
    .detach();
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
