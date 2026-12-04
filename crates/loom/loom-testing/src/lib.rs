//! A host that records what it is asked to do, and the conformance suite every host should pass.

mod conformance;
mod recording;

pub use conformance::{Failure, conformance, scenarios, Scenario};
pub use recording::RecordingHost;
