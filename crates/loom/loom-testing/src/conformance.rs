use std::fmt;

use loom_core::{Element, ElementKind, Snapshot, Tree};
use loom_platform::{Capability, Haptic, Host, HostError};

/// A named run of roots rendered one after another.
#[derive(Debug, Clone)]
pub struct Scenario {
    pub name: &'static str,
    pub steps: Vec<Element>,
}

/// One thing a host got wrong.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub check: String,
    pub detail: String,
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.check, self.detail)
    }
}

fn row(key: &str) -> Element {
    Element::new(ElementKind::Text)
        .with_key(key)
        .with_prop("text", key)
}

fn rows(keys: &[&str]) -> Element {
    Element::new(ElementKind::List).with_children(keys.iter().map(|key| row(key)))
}

/// The renders every host has to follow exactly.
#[must_use]
pub fn scenarios() -> Vec<Scenario> {
    let screen = |title: &str, body: Element| {
        Element::new(ElementKind::Stack)
            .with_prop("axis", "vertical")
            .with_child(Element::new(ElementKind::Text).with_prop("text", title))
            .with_child(body)
    };
    vec![
        Scenario {
            name: "mount",
            steps: vec![screen("Home", rows(&["a", "b"]))],
        },
        Scenario {
            name: "update props",
            steps: vec![
                screen("Home", rows(&["a"])),
                screen("Settings", rows(&["a"])).with_prop("gap", 8.0_f32),
                screen("Settings", rows(&["a"])),
            ],
        },
        Scenario {
            name: "keyed reorder",
            steps: vec![
                rows(&["a", "b", "c", "d", "e"]),
                rows(&["e", "d", "c", "b", "a"]),
                rows(&["b", "x", "e", "a"]),
                rows(&["a", "e", "x", "b", "y", "z"]),
            ],
        },
        Scenario {
            name: "remove everything",
            steps: vec![rows(&["a", "b"]), rows(&[]), rows(&["c"])],
        },
        Scenario {
            name: "replace kinds",
            steps: vec![
                Element::new(ElementKind::View).with_child(row("a")),
                Element::new(ElementKind::View)
                    .with_child(Element::new(ElementKind::Image).with_prop("src", "a.png")),
                Element::new(ElementKind::Scroll).with_child(row("b")),
            ],
        },
        Scenario {
            name: "nested",
            steps: vec![
                screen("Home", screen("Inner", rows(&["a", "b"]))),
                screen("Home", screen("Inner", rows(&["b", "a", "c"]))),
            ],
        },
    ]
}

/// Runs the conformance suite on hosts made by `make`, read back with `readback`.
///
/// A host's tree must match Loom's own after every render, and its services must work or say
/// they are not supported, as its capabilities claim.
///
/// # Errors
///
/// Every check the host failed.
pub fn conformance<H: Host>(
    make: impl Fn() -> H,
    readback: impl Fn(&H) -> Option<Snapshot>,
) -> Result<(), Vec<Failure>> {
    let mut failures = Vec::new();
    let mut fail = |check: &str, detail: String| {
        failures.push(Failure {
            check: check.to_owned(),
            detail,
        });
    };

    for scenario in scenarios() {
        let mut host = make();
        let mut tree = Tree::new();
        for (step, root) in scenario.steps.iter().enumerate() {
            let commit = tree.render(root);
            if let Err(error) = host.apply(&commit.ops) {
                fail(scenario.name, format!("step {step}: {error}"));
                break;
            }
            let (want, got) = (tree.snapshot(), readback(&host));
            if want != got {
                fail(
                    scenario.name,
                    format!("step {step}: expected {want:?}, the host shows {got:?}"),
                );
                break;
            }
        }
    }

    let mut host = make();
    let clipboard = host.capabilities().contains(Capability::Clipboard);
    match (host.set_clipboard_text("copied"), clipboard) {
        (Ok(()), true) => {
            if host.clipboard_text() != Ok(Some("copied".to_owned())) {
                fail("clipboard", "text put on it did not come back".to_owned());
            }
        }
        (Err(HostError::Unsupported(Capability::Clipboard)), false) => {}
        (result, _) => fail("clipboard", format!("unexpected {result:?}")),
    }

    let open = host.capabilities().contains(Capability::OpenUrl);
    match (host.open_url("https://example.com"), open) {
        (Ok(()), true) | (Err(HostError::Unsupported(Capability::OpenUrl)), false) => {}
        (result, _) => fail("open url", format!("unexpected {result:?}")),
    }
    if !matches!(
        host.open_url("javascript:alert(1)"),
        Err(HostError::InvalidUrl(_))
    ) {
        fail("open url", "a script URL was not turned down".to_owned());
    }

    let haptics = host.capabilities().contains(Capability::Haptics);
    match (host.haptic(Haptic::Selection), haptics) {
        (Ok(()), true) | (Err(HostError::Unsupported(Capability::Haptics)), false) => {}
        (result, _) => fail("haptics", format!("unexpected {result:?}")),
    }

    let short = host.measure_text("hi", 16., None);
    let long = host.measure_text("hello there, world", 16., None);
    let wrapped = host.measure_text("hello there, world", 16., Some(short.width * 3.));
    if !(long.width > short.width && wrapped.height > long.height && short.height > 0.) {
        fail(
            "measure text",
            format!("short {short:?}, long {long:?}, wrapped {wrapped:?}"),
        );
    }

    if !host.safe_area().is_valid() {
        fail("safe area", format!("{:?}", host.safe_area()));
    }

    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures)
    }
}
