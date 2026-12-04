use loom_core::{Op, Snapshot};
use loom_platform::{
    Capabilities, Capability, Haptic, Host, HostError, Insets, Platform, Scene, TextSize,
    check_url, estimate_text,
};

/// A host that keeps a [`Scene`] and records every operation and service request.
#[derive(Debug, Clone)]
pub struct RecordingHost {
    platform: Platform,
    capabilities: Capabilities,
    insets: Insets,
    scene: Scene,
    batches: Vec<Vec<Op>>,
    clipboard: Option<String>,
    opened: Vec<String>,
    haptics: Vec<Haptic>,
}

impl RecordingHost {
    #[must_use]
    pub fn new(platform: Platform) -> Self {
        Self {
            platform,
            capabilities: platform.default_capabilities(),
            insets: Insets::default(),
            scene: Scene::new(),
            batches: Vec::new(),
            clipboard: None,
            opened: Vec::new(),
            haptics: Vec::new(),
        }
    }

    #[must_use]
    pub fn with_capabilities(mut self, capabilities: Capabilities) -> Self {
        self.capabilities = capabilities;
        self
    }

    #[must_use]
    pub fn scene(&self) -> &Scene {
        &self.scene
    }

    #[must_use]
    pub fn snapshot(&self) -> Option<Snapshot> {
        self.scene.snapshot()
    }

    /// Every batch of operations applied, oldest first.
    #[must_use]
    pub fn batches(&self) -> &[Vec<Op>] {
        &self.batches
    }

    #[must_use]
    pub fn opened(&self) -> &[String] {
        &self.opened
    }

    #[must_use]
    pub fn haptics(&self) -> &[Haptic] {
        &self.haptics
    }
}

impl Host for RecordingHost {
    fn platform(&self) -> Platform {
        self.platform
    }

    fn capabilities(&self) -> Capabilities {
        self.capabilities
    }

    fn apply(&mut self, ops: &[Op]) -> Result<(), HostError> {
        self.scene.apply_all(ops)?;
        self.batches.push(ops.to_vec());
        Ok(())
    }

    fn measure_text(&self, text: &str, font_size: f32, max_width: Option<f32>) -> TextSize {
        estimate_text(text, font_size, max_width)
    }

    fn clipboard_text(&self) -> Result<Option<String>, HostError> {
        self.require(Capability::Clipboard)?;
        Ok(self.clipboard.clone())
    }

    fn set_clipboard_text(&mut self, text: &str) -> Result<(), HostError> {
        self.require(Capability::Clipboard)?;
        self.clipboard = Some(text.to_owned());
        Ok(())
    }

    fn open_url(&mut self, url: &str) -> Result<(), HostError> {
        check_url(url)?;
        self.require(Capability::OpenUrl)?;
        self.opened.push(url.to_owned());
        Ok(())
    }

    fn haptic(&mut self, haptic: Haptic) -> Result<(), HostError> {
        self.require(Capability::Haptics)?;
        self.haptics.push(haptic);
        Ok(())
    }

    fn safe_area(&self) -> Insets {
        self.insets
    }
}

#[cfg(test)]
mod tests {
    use loom_core::{Element, ElementKind, EventKind, Propagation};
    use loom_platform::{Capabilities, Capability, Haptic, Host, HostError, Platform, Renderer};

    use super::RecordingHost;
    use crate::conformance;

    #[test]
    fn the_recording_host_passes_conformance_everywhere() {
        for platform in [
            Platform::Desktop,
            Platform::Android,
            Platform::Ios,
            Platform::Web,
        ] {
            let result = conformance(|| RecordingHost::new(platform), RecordingHost::snapshot);
            assert_eq!(result, Ok(()), "{platform}");
        }
        let bare = conformance(
            || RecordingHost::new(Platform::Web).with_capabilities(Capabilities::none()),
            RecordingHost::snapshot,
        );
        assert_eq!(bare, Ok(()));
    }

    #[test]
    fn a_host_without_haptics_says_so() {
        let mut host = RecordingHost::new(Platform::Desktop);
        assert_eq!(
            host.haptic(Haptic::Light),
            Err(HostError::Unsupported(Capability::Haptics))
        );
        assert!(host.haptics().is_empty());
    }

    #[test]
    fn the_renderer_rerenders_only_after_a_handler_changes_state() {
        let mut host = RecordingHost::new(Platform::Ios);
        let mut renderer = Renderer::new();
        let build = |cx: &mut loom_core::Context| {
            let taps = cx.get_or("taps", 0_i64);
            Element::new(ElementKind::View)
                .with_key("button")
                .with_prop("taps", taps)
                .on(EventKind::Activate, |_, cx| {
                    cx.update("taps", || 0_i64, |taps| *taps += 1);
                    Propagation::Stop
                })
        };
        assert_eq!(renderer.render(&mut host, build), Ok(1));
        assert_eq!(renderer.render_if_dirty(&mut host, build), Ok(false));
        let Some(button) = renderer.tree().find_by_key("button") else {
            panic!("button not mounted");
        };
        assert!(
            renderer
                .dispatch(button, &loom_core::Event::Activate)
                .stopped
        );
        assert_eq!(renderer.render_if_dirty(&mut host, build), Ok(true));
        assert_eq!(host.batches().len(), 2);
        let taps = host.snapshot().and_then(|s| s.props.get("taps").cloned());
        assert_eq!(taps.as_deref(), Some("1"));
    }
}
