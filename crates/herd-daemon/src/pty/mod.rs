//! PTY management: scrollback buffer, sessions, registry, and platform abstraction.

mod buffer;
mod platform;
mod registry;
mod session;

pub use buffer::ScrollbackBuffer;
pub use platform::PtyMaster;
pub use registry::{AttachHandle, PtyRegistry};
pub use session::PtySession;
