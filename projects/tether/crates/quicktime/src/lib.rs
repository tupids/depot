//! An iPhone's screen and sound the way QuickTime on a Mac records them over
//! USB, on any iOS since 8 and without Developer Mode, while the phone's
//! camera keeps working.
//!
//! The phone only answers while it is unlocked (iOS 27.3). The protocol is
//! qvh's (github.com/danielpaulus/quicktime_video_hack, MIT).

mod black;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod capture;
mod frames;
mod session;
mod sps;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod usb;
mod video;
mod wire;

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub use capture::{Capture, Media, STARTING, WARM, cycle, ready, release};
pub use frames::Frames;
pub use session::{Inward, Outward, Sample, Session};
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub use usb::Phone;
