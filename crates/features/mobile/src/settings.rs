//! Settings: the paired Patchwork, its devices, this app's version and frame-rate HUD, and
//! unpairing.
//!
//! Each paired device can be unpaired here, and this app's version shows an Update button when
//! a newer one is out.
//!
//! Unpairing asks first, in place: the row opens a line that says what happens, with Cancel and
//! Unpair, so a stray tap does not cut a device off.

// Rust guideline compliant 2026-10-09

use gpui::component::button::{Button, ButtonVariants as _};
use gpui::component::scroll::ScrollableElement as _;
use gpui::component::switch::Switch;
use gpui::component::{h_flex, v_flex};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, Context, Div, EventEmitter, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, Subscription, Styled as _, Window, div, px,
};
use patchwork_client::{AppRelease, Pairing, Session, is_newer, latest_android_release};
use patchwork_design_icons::IconName;
use patchwork_design_theme::{Theme, fs_md, fs_sm, theme};
use patchwork_protocol::devices::Device;

use crate::hud::Hud;
use crate::time::{now_ms, short_ms};
use crate::{MARK, TOUCH, back_button, dot, list_head, mark};

/// The corner radius of a settings group.
const GROUP_RADIUS: f32 = 16.;

/// What the settings screen asks the app for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsEvent {
    /// Go back to the project list.
    Back,
}

/// Which unpairing is waiting for a second tap.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
enum Confirm {
    /// None.
    #[default]
    Nothing,
    /// Unpairing the device with this id.
    Device(String),
    /// Unpairing this phone.
    ThisPhone,
}

/// This app's version.
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Where checking for a newer version of this app stands.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
enum Update {
    /// Not checked yet.
    #[default]
    Unchecked,
    /// Asking GitHub.
    Checking,
    /// This is the latest version.
    Current,
    /// A newer version is out.
    Available(AppRelease),
    /// The check failed, for this reason.
    Failed(String),
}

impl Update {
    /// Where the check stands once the latest release is `latest`.
    fn from_latest(latest: Result<AppRelease, String>) -> Self {
        match latest {
            Ok(release) if is_newer(&release.version, VERSION) => Self::Available(release),
            Ok(_) => Self::Current,
            Err(error) => Self::Failed(error),
        }
    }

    /// The quiet line under this app's version.
    fn detail(&self) -> String {
        match self {
            Self::Unchecked | Self::Checking => "Checking for updates".to_string(),
            Self::Current => "Up to date".to_string(),
            Self::Available(release) => format!("{} is available", release.version),
            Self::Failed(error) => error.clone(),
        }
    }
}

/// The settings, drawn from [`Session`].
pub struct SettingsScreen {
    /// The unpairing waiting for a second tap.
    confirm: Confirm,
    /// Where checking for a newer version of this app stands.
    update: Update,
    /// Redraws the screen whenever the session or the HUD's setting changes.
    _subscriptions: [Subscription; 2],
}

impl std::fmt::Debug for SettingsScreen {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SettingsScreen")
            .field("confirm", &self.confirm)
            .field("update", &self.update)
            .finish_non_exhaustive()
    }
}

impl SettingsScreen {
    /// Makes the screen, which draws again whenever the session changes.
    #[must_use]
    pub fn new(cx: &mut Context<'_, Self>) -> Self {
        Self {
            confirm: Confirm::Nothing,
            update: Update::Unchecked,
            _subscriptions: [
                cx.observe_global::<Session>(|_, cx| cx.notify()),
                cx.observe_global::<Hud>(|_, cx| cx.notify()),
            ],
        }
    }

    /// Readies the screen to be shown: nothing waits for a second tap, the devices and the
    /// Patchwork's version load anew, and GitHub is asked whether a newer app is out.
    pub fn show(&mut self, cx: &mut Context<'_, Self>) {
        self.confirm = Confirm::Nothing;
        Session::load_devices(cx);
        Session::load_server_info(cx);
        self.check_for_update(cx);
        cx.notify();
    }

    /// Asks GitHub for the latest release, unless a check is already under way.
    fn check_for_update(&mut self, cx: &mut Context<'_, Self>) {
        if self.update == Update::Checking {
            return;
        }
        // A version already found stays on screen while the check runs again.
        if !matches!(self.update, Update::Available(_)) {
            self.update = Update::Checking;
        }
        let latest = cx
            .background_executor()
            .spawn(async { latest_android_release() });
        cx.spawn(async move |this, cx| {
            let update = Update::from_latest(latest.await);
            let _ = this.update(cx, |this, cx| {
                this.update = update;
                cx.notify();
            });
        })
        .detach();
    }

    /// The group about this app: its version, and an Update button when a newer one is out,
    /// which downloads it in the browser for Android to install.
    fn this_app(&self, t: &Theme, cx: &App) -> Div {
        let button = match &self.update {
            Update::Available(release) => {
                let url = release.download_url.clone();
                Some(
                    Button::new("settings.update")
                        .primary()
                        .h(px(TOUCH))
                        .px_4()
                        .rounded_full()
                        .label("Update")
                        .debug_selector(|| "settings.update".into())
                        .on_click(move |_, _, cx| cx.open_url(&url)),
                )
            }
            Update::Unchecked | Update::Checking | Update::Current | Update::Failed(_) => None,
        };
        group(
            "This app",
            vec![
                row(
                    mark(IconName::DeviceMobile, MARK, t),
                    format!("Patchwork for Android {VERSION}"),
                    self.update.detail(),
                    div().children(button),
                    t,
                )
                .into_any_element(),
                Self::frame_rate(t, cx).into_any_element(),
            ],
            t,
        )
    }

    /// The row that turns the frame-rate HUD on or off.
    fn frame_rate(t: &Theme, cx: &App) -> Div {
        let hud = Hud::get(cx);
        let switch = Switch::new("settings.frame-rate")
            .checked(hud.shown)
            .accessibility_label("Show framerate")
            .on_change(move |shown, _, cx| {
                Hud::set(
                    Hud {
                        shown: *shown,
                        ..Hud::get(cx)
                    },
                    cx,
                );
            });
        row(
            mark(IconName::Gauge, MARK, t),
            "Framerate",
            "A FPS overlay",
            switch,
            t,
        )
    }

    /// Asks for a second tap before `confirm`.
    fn ask(&mut self, confirm: Confirm, cx: &mut Context<'_, Self>) {
        self.confirm = confirm;
        cx.notify();
    }

    /// Does the unpairing waiting for its second tap.
    fn unpair(&mut self, cx: &mut Context<'_, Self>) {
        match std::mem::take(&mut self.confirm) {
            Confirm::Nothing => {}
            Confirm::Device(id) => Session::unpair_device(id, cx),
            Confirm::ThisPhone => Session::unpair(cx),
        }
        cx.notify();
    }

    /// The group about the Patchwork: its version and address, and whether it is reachable.
    fn computer(t: &Theme, cx: &App) -> Div {
        let session = Session::get(cx);
        let address = match &session.connection.pairing {
            Pairing::Connected(address) => address.clone(),
            Pairing::Unpaired | Pairing::Connecting | Pairing::Failed(_) => String::new(),
        };
        let title = session.server.as_ref().map_or_else(
            || "Patchwork".to_string(),
            |s| format!("Patchwork {}", s.version),
        );
        let reconnecting = session.connection.error.as_deref() == Some("Reconnecting");
        let status =
            h_flex()
                .flex_none()
                .gap_1p5()
                .children((!reconnecting).then(|| dot(t)))
                .child(div().text_size(px(fs_sm())).text_color(t.text_muted).child(
                    if reconnecting {
                        "Reconnecting"
                    } else {
                        "Connected"
                    },
                ));
        group(
            "Computer",
            vec![
                row(mark(IconName::Desktop, MARK, t), title, address, status, t).into_any_element(),
            ],
            t,
        )
    }

    /// The group of paired devices, each with its unpair button and, once tapped, its
    /// confirmation.
    fn devices(&self, t: &Theme, cx: &mut Context<'_, Self>) -> Div {
        let session = Session::get(cx);
        let store = session.devices.clone();
        let mine: Vec<bool> = store
            .list
            .iter()
            .map(|d| session.connection.is_this_device(d))
            .collect();
        let now = now_ms();
        let mut rows: Vec<AnyElement> = Vec::new();
        for (device, this) in store.list.iter().zip(mine) {
            let trailing: AnyElement = if this {
                note("This phone", t).into_any_element()
            } else {
                let id = device.id.clone();
                let selector = format!("settings.unpair:{}", device.id);
                quiet_button(selector.clone(), "Unpair", t)
                    .debug_selector(move || selector)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.ask(Confirm::Device(id.clone()), cx);
                    }))
                    .into_any_element()
            };
            rows.push(
                row(
                    mark(device_icon(&device.platform), MARK, t),
                    device.name.clone(),
                    seen(device, now),
                    trailing,
                    t,
                )
                .into_any_element(),
            );
            if self.confirm == Confirm::Device(device.id.clone()) {
                rows.push(
                    Self::confirmation(
                        format!(
                            "{} stops reaching this Patchwork at once. To use it again, pair it with a new code",
                            device.name
                        ),
                        t,
                        cx,
                    )
                    .into_any_element(),
                );
            }
        }
        if rows.is_empty() {
            let text = if let Some(error) = &store.error {
                explain(error)
            } else if store.loaded {
                "No devices are paired".to_string()
            } else {
                "Loading devices".to_string()
            };
            rows.push(div().p_4().child(note(text, t)).into_any_element());
        } else if let Some(error) = &store.error {
            rows.push(
                div()
                    .px_4()
                    .pb_3()
                    .child(note(explain(error), t))
                    .into_any_element(),
            );
        }
        group("Paired devices", rows, t)
    }

    /// Unpairing this phone, and its confirmation once tapped.
    fn this_phone(&self, t: &Theme, cx: &mut Context<'_, Self>) -> Div {
        let confirm = (self.confirm == Confirm::ThisPhone).then(|| {
            Self::confirmation(
                "This phone forgets the Patchwork, and the Patchwork stops letting it in. To use it again, pair with a new code".to_string(),
                t,
                cx,
            )
        });
        let button = Button::new("settings.unpair-this-phone")
            .w_full()
            .h(px(TOUCH))
            .rounded_full()
            .label("Unpair this phone")
            .debug_selector(|| "settings.unpair-this-phone".into())
            .text_color(t.danger)
            .on_click(cx.listener(|this, _, _, cx| this.ask(Confirm::ThisPhone, cx)));
        v_flex()
            .gap_3()
            .child(section_label("This phone", t))
            .child(button)
            .children(confirm)
    }

    /// The line under a tapped Unpair: what happens, then Cancel and Unpair.
    fn confirmation(text: String, t: &Theme, cx: &mut Context<'_, Self>) -> Div {
        v_flex().gap_3().px_4().pb_4().child(note(text, t)).child(
            h_flex()
                .gap_3()
                .child(
                    Button::new("settings.confirm.cancel")
                        .flex_1()
                        .h(px(TOUCH))
                        .rounded_full()
                        .label("Cancel")
                        .debug_selector(|| "settings.confirm.cancel".into())
                        .on_click(cx.listener(|this, _, _, cx| this.ask(Confirm::Nothing, cx))),
                )
                .child(
                    Button::new("settings.confirm.unpair")
                        .danger()
                        .flex_1()
                        .h(px(TOUCH))
                        .rounded_full()
                        .label("Unpair")
                        .debug_selector(|| "settings.confirm.unpair".into())
                        .on_click(cx.listener(|this, _, _, cx| this.unpair(cx))),
                ),
        )
    }
}

impl EventEmitter<SettingsEvent> for SettingsScreen {}

impl Render for SettingsScreen {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let t = *theme(cx);
        let back = back_button("settings.back", &t, cx)
            .on_click(cx.listener(|_, _, _, cx| cx.emit(SettingsEvent::Back)));
        let computer = Self::computer(&t, cx);
        let devices = self.devices(&t, cx);
        let this_app = self.this_app(&t, cx);
        let this_phone = self.this_phone(&t, cx);
        v_flex()
            .size_full()
            .child(list_head(back, None, Vec::new(), "Settings", &t))
            .child(
                div()
                    .id("settings")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .child(
                        v_flex()
                            .gap_6()
                            .px_4()
                            .pt_2()
                            .pb_6()
                            .child(computer)
                            .child(devices)
                            .child(this_app)
                            .child(this_phone),
                    ),
            )
    }
}

/// A group: its label, then its rows on one panel, a hairline between each.
fn group(label: &'static str, rows: Vec<AnyElement>, t: &Theme) -> Div {
    let mut panel = v_flex()
        .rounded(px(GROUP_RADIUS))
        .bg(t.bg_panel)
        .border_1()
        .border_color(t.border)
        .overflow_hidden();
    for (i, row) in rows.into_iter().enumerate() {
        // A hairline above every row after the first.
        panel = panel.child(
            div()
                .when(i > 0, |d| d.border_t_1().border_color(t.border))
                .child(row),
        );
    }
    v_flex().gap_2().child(section_label(label, t)).child(panel)
}

/// A group's label, quiet, above its panel.
fn section_label(text: &'static str, t: &Theme) -> Div {
    div()
        .px_1()
        .text_size(px(fs_sm()))
        .text_color(t.text_muted)
        .child(text)
}

/// One row: the mark, the title with a quiet line under it, and `trailing` at the end.
fn row(
    mark: Div,
    title: impl Into<SharedString>,
    detail: impl Into<SharedString>,
    trailing: impl IntoElement,
    t: &Theme,
) -> Div {
    let detail: SharedString = detail.into();
    h_flex()
        .w_full()
        .min_w_0()
        .gap_3()
        .p_4()
        .child(mark)
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_0p5()
                .child(
                    div()
                        .truncate()
                        .text_size(px(fs_md()))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.text)
                        .child(title.into()),
                )
                .children((!detail.is_empty()).then(|| note(detail, t).truncate())),
        )
        .child(div().flex_none().child(trailing))
}

/// Quiet small text.
fn note(text: impl Into<SharedString>, t: &Theme) -> Div {
    div()
        .text_size(px(fs_sm()))
        .text_color(t.text_muted)
        .child(text.into())
}

/// A row's own button: a quiet pill with `label`, in the danger color because it cuts off.
fn quiet_button(id: String, label: &'static str, t: &Theme) -> Button {
    Button::new(SharedString::from(id))
        .h(px(TOUCH))
        .px_4()
        .rounded_full()
        .label(label)
        .text_color(t.danger)
}

/// The glyph for a device on `platform`: a phone, a browser, or a computer.
fn device_icon(platform: &str) -> IconName {
    match platform {
        "android" | "ios" => IconName::DeviceMobile,
        "web" => IconName::Globe,
        "linux" | "macos" | "darwin" | "windows" | "win32" => IconName::Laptop,
        _ => IconName::Devices,
    }
}

/// When `device` was last seen, or else when it was paired, as of `now`.
fn seen(device: &Device, now: u64) -> String {
    let ms = |at: i64| u64::try_from(at).unwrap_or(0);
    match device.last_seen_at {
        Some(at) => format!("Last seen {}", short_ms(ms(at), now)),
        None => format!("Paired {}", short_ms(ms(device.created_at), now)),
    }
}

/// `error` as the devices group words it. An older Patchwork lets only itself list and unpair
/// devices, so its refusal says where to do it instead.
fn explain(error: &str) -> String {
    if error.contains("may not call") {
        "The Patchwork on your computer is too old to manage devices from the phone. Update it, or unpair devices in its Settings › Devices".to_string()
    } else {
        error.to_string()
    }
}

#[cfg(test)]
mod tests {
    use gpui::{BorrowAppContext as _, TestAppContext, VisualTestContext};
    use patchwork_client::Session;
    use patchwork_design_icons::IconName;
    use patchwork_design_theme::Theme;
    use patchwork_protocol::devices::Device;

    use super::{Confirm, Update, VERSION, SettingsScreen, device_icon, explain, seen};

    fn device(id: &str, last_seen_at: Option<i64>) -> Device {
        Device {
            id: id.into(),
            name: id.into(),
            platform: "android".into(),
            scopes: Vec::new(),
            created_at: 1_000,
            last_seen_at,
            token_hint: String::new(),
        }
    }

    #[test]
    fn a_device_shows_when_it_was_last_seen_or_else_paired() {
        let now = 1_000;
        assert!(seen(&device("a", Some(1_000)), now).starts_with("Last seen "));
        assert!(seen(&device("a", None), now).starts_with("Paired "));
    }

    #[test]
    fn an_update_is_offered_only_for_a_newer_release() {
        let release = |version: &str| {
            Ok(patchwork_client::AppRelease {
                version: version.to_string(),
                download_url: "https://example.com/app.apk".to_string(),
            })
        };
        assert!(matches!(
            Update::from_latest(release("999.0.0")),
            Update::Available(_)
        ));
        assert_eq!(Update::from_latest(release(VERSION)), Update::Current);
        assert_eq!(Update::from_latest(release("1.0.0")), Update::Current);
        let failed = Update::from_latest(Err("offline".to_string()));
        assert_eq!(failed.detail(), "offline");
        assert_eq!(Update::Checking.detail(), "Checking for updates");
    }

    #[test]
    fn each_platform_has_its_glyph() {
        assert_eq!(device_icon("android"), IconName::DeviceMobile);
        assert_eq!(device_icon("web"), IconName::Globe);
        assert_eq!(device_icon("linux"), IconName::Laptop);
        assert_eq!(device_icon("toaster"), IconName::Devices);
    }

    #[test]
    fn an_older_patchworks_refusal_says_where_to_unpair_instead() {
        assert!(
            explain("This device's token may not call auth.devices").contains("Settings › Devices")
        );
        assert_eq!(explain("Connection refused"), "Connection refused");
    }

    #[gpui::test]
    fn unpair_asks_first_and_cancel_puts_it_away(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui::init(cx);
            cx.set_global(Theme::dark());
            Session::init(cx);
            cx.update_global::<Session, _>(|session, _| {
                session.devices.list = vec![device("laptop", None)];
                session.devices.loaded = true;
            });
        });
        let (screen, cx) = cx.add_window_view(|_, cx| SettingsScreen::new(cx));
        cx.run_until_parked();
        let click = |cx: &mut VisualTestContext, selector: &'static str| {
            let bounds = cx
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("{selector} is drawn"));
            cx.simulate_click(bounds.center(), gpui::Modifiers::none());
            cx.run_until_parked();
        };
        click(cx, "settings.unpair:laptop");
        assert_eq!(
            screen.read_with(cx, |s, _| s.confirm.clone()),
            Confirm::Device("laptop".into())
        );
        click(cx, "settings.confirm.cancel");
        assert_eq!(
            screen.read_with(cx, |s, _| s.confirm.clone()),
            Confirm::Nothing
        );
        click(cx, "settings.unpair-this-phone");
        assert_eq!(
            screen.read_with(cx, |s, _| s.confirm.clone()),
            Confirm::ThisPhone
        );
        // Unpairing this phone forgets the Patchwork and starts the session over.
        click(cx, "settings.confirm.unpair");
        assert_eq!(
            screen.read_with(cx, |s, _| s.confirm.clone()),
            Confirm::Nothing
        );
        cx.read(|cx| assert!(Session::get(cx).devices.list.is_empty()));
    }
}
