use loom_ios::IosHost;
use loom_platform::{Capabilities, Platform};
use loom_testing::{RecordingHost, conformance};
use loom_web::WebHost;
use patchwork_scenarios::{ios_readback, web_readback};

fn report(failures: &[loom_testing::Failure]) -> String {
    failures
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn the_ios_host_conforms() {
    if let Err(failures) = conformance(IosHost::default, ios_readback) {
        panic!("{}", report(&failures));
    }
}

#[test]
fn the_web_host_conforms() {
    if let Err(failures) = conformance(WebHost::new, web_readback) {
        panic!("{}", report(&failures));
    }
}

#[test]
fn a_host_with_nothing_but_rendering_conforms_by_saying_so() {
    let bare = || RecordingHost::new(Platform::Web).with_capabilities(Capabilities::none());
    if let Err(failures) = conformance(bare, RecordingHost::snapshot) {
        panic!("{}", report(&failures));
    }
}
