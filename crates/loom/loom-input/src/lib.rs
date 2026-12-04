// Rust guideline compliant 2026-10-09

pub mod drawer;
pub mod gesture;
pub mod keyboard;
pub mod pointer;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TouchPhase {
    Started,
    Moved,
    Ended,
    Cancelled,
}
