mod bridge;
mod events;
mod frame;
mod guest;
mod perf;
mod surface;
mod svg;

pub use bridge::{call, frame, image, static_string};
#[cfg(target_os = "android")]
pub use bridge::{Assets, start};
pub use events::{HostEvent, Install, Picture, Speech, is_dark, post, take_events};
pub use frame::{MAGIC, VERSION, encode_frame};
pub use guest::{GuestPlatform, on_wake, wake};
#[cfg(target_os = "android")]
pub use jni;
pub use perf::FrameTimes;
pub use surface::Surface;
pub use svg::rasterize;
