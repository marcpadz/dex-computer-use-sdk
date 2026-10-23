//! The SDK's self-managed lifecycle. The host builds, starts, and stops the
//! driver; the SDK owns its frame cache and permission state and never
//! touches host globals — so a computer-use failure is contained and cannot
//! take the app's other features down with it.

/// Observable lifecycle state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LifecycleState {
    /// Built, not yet started.
    Idle,
    /// `start()` ran: permissions probed, cache allocated.
    Running,
    /// `shutdown()` ran (or the driver was dropped). Terminal — build a new
    /// instance to run again.
    Stopped,
}

/// A health snapshot the host can poll for its connector status row.
#[derive(Debug, Clone)]
pub struct Health {
    pub state: LifecycleState,
    /// Accessibility (AX) granted.
    pub accessibility: bool,
    /// Screen Recording granted.
    pub screen_recording: bool,
    /// Whether a frame is currently cached for `zoom`/`ocr`.
    pub has_cached_frame: bool,
}

impl Health {
    /// True when the driver is up and both macOS permissions are granted.
    pub fn ready(&self) -> bool {
        self.state == LifecycleState::Running && self.accessibility && self.screen_recording
    }
}
