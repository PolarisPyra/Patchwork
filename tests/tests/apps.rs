use loom_platform::Insets;
use patchwork_ios::IosApp;
use patchwork_scenarios::{ios_readback, web_readback};
use patchwork_web::WebApp;

#[derive(Debug, Clone, Copy)]
enum Step {
    Tap(&'static str),
    Type(&'static str, &'static str),
    Back,
}

const JOURNEY: &[Step] = &[
    Step::Tap("open-chat-1"),
    Step::Type("draft", "hello"),
    Step::Tap("send"),
    Step::Tap("share"),
    Step::Back,
    Step::Tap("share"),
    Step::Tap("copy-link"),
    Step::Back,
    Step::Tap("open-settings"),
    Step::Back,
];

#[test]
fn the_ios_and_web_apps_walk_the_same_journey_to_the_same_screens() {
    let mut ios = IosApp::new(Insets::default());
    let mut web = WebApp::new();
    assert_eq!(ios.start(), Ok(()));
    assert_eq!(web.start(), Ok(()));
    for (i, step) in JOURNEY.iter().enumerate() {
        let (on_ios, on_web) = match *step {
            Step::Tap(key) => (ios.tap(key), web.click(key)),
            Step::Type(key, typed) => (ios.type_text(key, typed), web.input(key, typed)),
            Step::Back => (ios.back(), web.back()),
        };
        assert_eq!(on_ios, Ok(true), "step {i} {step:?} on iOS");
        assert_eq!(on_web, Ok(true), "step {i} {step:?} on the web");
        let expected = ios.renderer().tree().snapshot();
        assert!(expected.is_some());
        assert_eq!(
            web.renderer().tree().snapshot(),
            expected,
            "step {i} {step:?}"
        );
        assert_eq!(
            ios_readback(ios.host()),
            expected,
            "step {i} {step:?} replayed on iOS"
        );
        assert_eq!(
            web_readback(web.host()),
            expected,
            "step {i} {step:?} in the DOM"
        );
    }
}

#[test]
fn each_platform_carries_out_effects_its_own_way() {
    let mut ios = IosApp::new(Insets::default());
    let mut web = WebApp::new();
    assert_eq!(ios.start(), Ok(()));
    assert_eq!(web.start(), Ok(()));
    for key in ["open-chat-2", "share", "copy-link"] {
        assert_eq!(ios.tap(key), Ok(true));
        assert_eq!(web.click(key), Ok(true));
    }
    let link = "https://patchwork.dev/chat/2".to_owned();
    let ios_requests = ios.take_requests();
    assert!(ios_requests.contains(&loom_ios::NativeRequest::SetClipboard(link.clone())));
    assert!(
        ios_requests
            .iter()
            .any(|r| matches!(r, loom_ios::NativeRequest::Haptic(_)))
    );
    assert_eq!(
        web.take_requests(),
        [loom_web::BrowserRequest::WriteClipboard(link)]
    );
}
