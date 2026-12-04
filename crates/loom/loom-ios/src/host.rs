use std::collections::VecDeque;

use loom_core::Op;
use loom_platform::{
    Capabilities, Capability, Haptic, Host, HostError, Insets, Platform, Scene, TextSize,
    check_url, estimate_text,
};

use crate::frame::encode_frame;

/// Something the app asks iOS to do, for the Swift side to carry out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NativeRequest {
    OpenUrl(String),
    Haptic(Haptic),
    SetClipboard(String),
}

impl NativeRequest {
    /// The `UIKit` feedback generator and style a haptic request maps to.
    #[must_use]
    pub fn feedback(haptic: Haptic) -> (&'static str, &'static str) {
        match haptic {
            Haptic::Selection => ("UISelectionFeedbackGenerator", "selectionChanged"),
            Haptic::Light => ("UIImpactFeedbackGenerator", "light"),
            Haptic::Medium => ("UIImpactFeedbackGenerator", "medium"),
            Haptic::Heavy => ("UIImpactFeedbackGenerator", "heavy"),
            Haptic::Success => ("UINotificationFeedbackGenerator", "success"),
            Haptic::Warning => ("UINotificationFeedbackGenerator", "warning"),
            Haptic::Error => ("UINotificationFeedbackGenerator", "error"),
        }
    }
}

/// The iOS host: checks each render against its own scene, then queues it as a frame.
#[derive(Debug, Clone)]
pub struct IosHost {
    scene: Scene,
    frames: VecDeque<Vec<u8>>,
    requests: VecDeque<NativeRequest>,
    clipboard: Option<String>,
    insets: Insets,
}

impl Default for IosHost {
    fn default() -> Self {
        Self::new(Insets::default())
    }
}

impl IosHost {
    #[must_use]
    pub fn new(insets: Insets) -> Self {
        Self {
            scene: Scene::new(),
            frames: VecDeque::new(),
            requests: VecDeque::new(),
            clipboard: None,
            insets,
        }
    }

    /// Frames not yet taken by the Swift side, oldest first.
    pub fn pending_frames(&self) -> impl Iterator<Item = &[u8]> {
        self.frames.iter().map(Vec::as_slice)
    }

    pub fn take_frames(&mut self) -> Vec<Vec<u8>> {
        self.frames.drain(..).collect()
    }

    pub fn take_requests(&mut self) -> Vec<NativeRequest> {
        self.requests.drain(..).collect()
    }

    #[must_use]
    pub fn scene(&self) -> &Scene {
        &self.scene
    }

    /// Called when the window's safe area changes, as on rotation.
    pub fn set_safe_area(&mut self, insets: Insets) {
        self.insets = insets;
    }

    /// Called when the system pasteboard changes.
    pub fn pasteboard_changed(&mut self, text: Option<String>) {
        self.clipboard = text;
    }
}

impl Host for IosHost {
    fn platform(&self) -> Platform {
        Platform::Ios
    }

    fn capabilities(&self) -> Capabilities {
        Platform::Ios.default_capabilities()
    }

    fn apply(&mut self, ops: &[Op]) -> Result<(), HostError> {
        let mut scene = self.scene.clone();
        scene.apply_all(ops)?;
        self.scene = scene;
        if !ops.is_empty() {
            self.frames.push_back(encode_frame(ops));
        }
        Ok(())
    }

    fn measure_text(&self, text: &str, font_size: f32, max_width: Option<f32>) -> TextSize {
        estimate_text(text, font_size, max_width)
    }

    fn clipboard_text(&self) -> Result<Option<String>, HostError> {
        Ok(self.clipboard.clone())
    }

    fn set_clipboard_text(&mut self, text: &str) -> Result<(), HostError> {
        self.clipboard = Some(text.to_owned());
        self.requests
            .push_back(NativeRequest::SetClipboard(text.to_owned()));
        Ok(())
    }

    fn open_url(&mut self, url: &str) -> Result<(), HostError> {
        check_url(url)?;
        self.requests
            .push_back(NativeRequest::OpenUrl(url.to_owned()));
        Ok(())
    }

    fn haptic(&mut self, haptic: Haptic) -> Result<(), HostError> {
        self.require(Capability::Haptics)?;
        self.requests.push_back(NativeRequest::Haptic(haptic));
        Ok(())
    }

    fn safe_area(&self) -> Insets {
        self.insets
    }
}

#[cfg(test)]
mod tests {
    use loom_core::{Element, ElementKind, Tree};
    use loom_platform::{Haptic, Host, Insets};
    use loom_testing::conformance;

    use super::{IosHost, NativeRequest};
    use crate::frame::replay;

    #[test]
    fn the_ios_host_passes_conformance_through_its_frames() {
        let result = conformance(IosHost::default, |host| {
            replay(host.pending_frames())
                .ok()
                .and_then(|scene| scene.snapshot())
        });
        assert_eq!(result, Ok(()));
    }

    #[test]
    fn a_rejected_render_queues_no_frame_and_keeps_the_scene() {
        let mut host = IosHost::default();
        let mut tree = Tree::new();
        let ops = tree.render(&Element::new(ElementKind::View)).ops;
        assert_eq!(host.apply(&ops), Ok(()));
        assert!(host.apply(&ops).is_err());
        assert_eq!(host.take_frames().len(), 1);
        assert_eq!(host.scene().len(), 1);
        assert_eq!(host.apply(&[]), Ok(()));
        assert!(host.take_frames().is_empty());
    }

    #[test]
    fn services_queue_requests_for_swift() {
        let mut host = IosHost::new(Insets {
            top: 47.,
            bottom: 34.,
            ..Insets::default()
        });
        assert_eq!(host.haptic(Haptic::Success), Ok(()));
        assert_eq!(host.open_url("https://example.com"), Ok(()));
        assert_eq!(host.set_clipboard_text("hi"), Ok(()));
        assert_eq!(
            host.take_requests(),
            vec![
                NativeRequest::Haptic(Haptic::Success),
                NativeRequest::OpenUrl("https://example.com".to_owned()),
                NativeRequest::SetClipboard("hi".to_owned()),
            ]
        );
        host.pasteboard_changed(Some("from elsewhere".to_owned()));
        assert_eq!(host.clipboard_text(), Ok(Some("from elsewhere".to_owned())));
        assert!((host.safe_area().bottom - 34.).abs() < f32::EPSILON);
        assert_eq!(
            NativeRequest::feedback(Haptic::Light),
            ("UIImpactFeedbackGenerator", "light")
        );
    }
}
