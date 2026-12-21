use gpui::{App, AppContext as _, BorrowAppContext as _, Context, Global, Subscription};
use patchwork_client::{AppRelease, ChannelBuild, channel_build};
use patchwork_domain::update_channel::UpdateChannel;

use super::compat::VERSION;
use super::prefs::MobilePrefs;

#[derive(Default)]
struct Feed {
    asked: u64,
    answered: bool,
    build: Option<ChannelBuild>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Offer {
    Asking,
    Nothing,
    Build(AppRelease),
}

impl Offer {
    #[must_use]
    pub(crate) fn build(self) -> Option<AppRelease> {
        match self {
            Self::Build(release) => Some(release),
            Self::Asking | Self::Nothing => None,
        }
    }
}

impl Global for Feed {}

#[must_use]
fn version_code() -> Option<u32> {
    option_env!("PATCHWORK_ANDROID_VERSION_CODE")?.parse().ok()
}

#[must_use]
pub(crate) fn installed() -> UpdateChannel {
    UpdateChannel::of_version_name(VERSION)
}

#[must_use]
pub(crate) fn chosen(cx: &App) -> UpdateChannel {
    MobilePrefs::get(cx)
        .update_channel
        .unwrap_or_else(installed)
}

pub(crate) fn check(cx: &mut App) {
    let channel = chosen(cx);
    cx.default_global::<Feed>();
    let asked = cx.update_global::<Feed, _>(|feed, _| {
        feed.asked += 1;
        feed.answered = false;
        feed.build = None;
        feed.asked
    });
    let task = cx.background_spawn(async move { channel_build(channel) });
    cx.spawn(async move |cx| {
        let build = task.await.ok().flatten();
        cx.update(|cx| {
            cx.update_global::<Feed, _>(|feed, _| {
                if feed.asked == asked {
                    feed.answered = true;
                    feed.build = build;
                }
            });
        });
    })
    .detach();
}

#[must_use]
pub(crate) fn offer(cx: &App) -> Offer {
    let Some(feed) = cx.try_global::<Feed>().filter(|feed| feed.answered) else {
        return Offer::Asking;
    };
    let own = version_code();
    feed.build
        .as_ref()
        .filter(|build| own.is_some_and(|own| build.version_code > own))
        .map_or(Offer::Nothing, |build| Offer::Build(build.release.clone()))
}

pub(crate) fn observe<T: 'static>(cx: &mut Context<'_, T>) -> Subscription {
    cx.default_global::<Feed>();
    cx.observe_global::<Feed>(|_, cx| cx.notify())
}
