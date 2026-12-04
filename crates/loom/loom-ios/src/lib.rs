//! Loom's iOS host. Each render's operations go into one byte frame the Swift side reads and
//! applies to its `UIKit` views; services the app asks for queue up as native requests.

mod frame;
mod host;

pub use frame::{FrameError, MAGIC, VERSION, decode_frame, encode_frame, replay};
pub use host::{IosHost, NativeRequest};
