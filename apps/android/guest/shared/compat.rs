use gpui::App;
use patchwork_client::{AppRelease, Capabilities, Compatibility, Features, Session, is_newer};
use patchwork_protocol::app::ServerInfo;

pub(crate) const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Gap {
    pub(crate) title: String,
    pub(crate) note: String,
    pub(crate) update: Option<AppRelease>,
}

#[must_use]
pub(crate) fn check(action: &str, feature: Features, cx: &App) -> Option<Gap> {
    compat_gap(
        VERSION,
        Session::get(cx).server.as_ref(),
        Capabilities::current(),
        super::DEV_BUILD,
        action,
        feature,
    )
}

#[must_use]
fn compat_gap(
    app: &str,
    server: Option<&ServerInfo>,
    local: Capabilities,
    dev: bool,
    action: &str,
    feature: Features,
) -> Option<Gap> {
    if dev {
        return None;
    }
    let Some(server) = server else {
        return Some(Gap {
            title: "Couldn't check Patchwork on your computer".into(),
            note: format!(
                "This app ({app}) couldn't check compatibility with Patchwork on your computer \
                 yet. Check the computer is on and reachable, then try again."
            ),
            update: None,
        });
    };
    let desktop = server.version.as_str();
    match local.check(server.capabilities) {
        Compatibility::LocalTooOld { .. } => {
            let can_install = is_newer(desktop, app);
            Some(Gap {
                title: "Update this app".into(),
                note: format!(
                    "Patchwork on your computer ({desktop}) requires a newer Patchwork for \
                     Android. This app is {app}. Update Patchwork for Android to {desktop} to \
                     {action}."
                ),
                update: can_install.then(|| AppRelease::of(desktop)),
            })
        }
        Compatibility::PeerTooOld { .. } => Some(Gap {
            title: "Update Patchwork on your computer".into(),
            note: format!(
                "Patchwork for Android {app} requires a newer Patchwork on your computer. Your \
                 computer has {desktop}. Update Patchwork on your computer to {action}."
            ),
            update: None,
        }),
        Compatibility::Compatible => {
            (!feature.is_empty() && !server.has_feature(feature)).then(|| {
                let missing = missing_feature_label(server.capabilities, feature);
                Gap {
                    title: "Feature not supported on your computer".into(),
                    note: format!(
                        "Patchwork on your computer ({desktop}) doesn't support {missing} yet. \
                         Update Patchwork on your computer to {action}."
                    ),
                    update: None,
                }
            })
        }
    }
}

fn missing_feature_label(server: Capabilities, required: Features) -> String {
    let missing = Features::from_bits(required.bits() & !server.effective_features().bits());
    let names = missing.names();
    if names.is_empty() {
        "this feature".to_string()
    } else {
        names.join(", ").to_ascii_lowercase()
    }
}
