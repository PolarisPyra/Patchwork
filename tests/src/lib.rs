//! Helpers for running the same Loom scenarios on every host and reading back what each shows.

use loom_core::{Element, Snapshot, Tree};
use loom_ios::{IosHost, replay};
use loom_platform::{Host, HostError};
use loom_web::{Dom, WebHost};

/// What an iOS host's frames build when the Swift side replays them.
#[must_use]
pub fn ios_readback(host: &IosHost) -> Option<Snapshot> {
    replay(host.pending_frames()).ok()?.snapshot()
}

/// What a web host's commands build in a page's DOM.
#[must_use]
pub fn web_readback(host: &WebHost) -> Option<Snapshot> {
    let mut dom = Dom::new();
    dom.apply_all(host.pending_commands()).ok()?;
    dom.snapshot()
}

/// Renders each of `steps` in turn on `host`, reading back what it shows after each.
///
/// # Errors
///
/// The first operations the host turns down.
pub fn drive<H: Host>(
    host: &mut H,
    steps: &[Element],
    readback: impl Fn(&H) -> Option<Snapshot>,
) -> Result<Vec<Option<Snapshot>>, HostError> {
    let mut tree = Tree::new();
    steps
        .iter()
        .map(|step| {
            let commit = tree.render(step);
            host.apply(&commit.ops)?;
            Ok(readback(host))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use loom_core::{Element, ElementKind, names};
    use loom_ios::IosHost;
    use loom_web::WebHost;

    use super::{drive, ios_readback, web_readback};

    #[test]
    fn both_readbacks_see_what_was_rendered() {
        let steps = [Element::new(ElementKind::Text).with_prop(names::TEXT, "hi")];
        let ios = drive(&mut IosHost::default(), &steps, ios_readback);
        let web = drive(&mut WebHost::new(), &steps, web_readback);
        assert!(ios.as_ref().is_ok_and(|s| s[0].is_some()));
        assert_eq!(ios, web);
        assert_eq!(ios_readback(&IosHost::default()), None);
    }
}
