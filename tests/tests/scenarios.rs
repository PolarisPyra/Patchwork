use loom_ios::IosHost;
use loom_platform::Platform;
use loom_testing::{RecordingHost, scenarios};
use loom_web::WebHost;
use patchwork_scenarios::{drive, ios_readback, web_readback};

#[test]
fn every_host_shows_the_same_tree_after_every_step() {
    for scenario in scenarios() {
        let recorded = drive(
            &mut RecordingHost::new(Platform::Desktop),
            &scenario.steps,
            RecordingHost::snapshot,
        );
        let ios = drive(&mut IosHost::default(), &scenario.steps, ios_readback);
        let web = drive(&mut WebHost::new(), &scenario.steps, web_readback);
        let Ok(recorded) = recorded else {
            panic!("{}: the recording host turned it down", scenario.name);
        };
        assert_eq!(
            ios.as_ref().ok(),
            Some(&recorded),
            "{} on iOS",
            scenario.name
        );
        assert_eq!(
            web.as_ref().ok(),
            Some(&recorded),
            "{} on the web",
            scenario.name
        );
    }
}

#[test]
fn ios_frames_and_web_commands_only_grow_with_the_change() {
    let steps: Vec<_> = scenarios().into_iter().flat_map(|s| s.steps).collect();
    let mut ios = IosHost::default();
    let mut web = WebHost::new();
    let mut tree = loom_core::Tree::new();
    for step in &steps {
        let commit = tree.render(step);
        assert_eq!(loom_platform::Host::apply(&mut ios, &commit.ops), Ok(()));
        assert_eq!(loom_platform::Host::apply(&mut web, &commit.ops), Ok(()));
        let again = tree.render(step);
        assert!(again.ops.is_empty());
    }
    assert_eq!(ios.take_frames().len(), steps.len());
    assert!(web.take_commands().len() >= steps.len());
}
