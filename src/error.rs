//! Error type for the SDK. Every failure a host can act on is a typed
//! variant; the permission errors carry a user-actionable `remedy` string so
//! the model (or the host UI) can tell the user exactly what to grant.

use thiserror::Error;

#[derive(Debug, Error)]
pub enum Error {
    /// The current platform has no driver. macOS is the shipping target.
    #[error("computer-use is not supported on this platform yet (macOS only)")]
    UnsupportedPlatform,

    /// A macOS TCC permission is missing. `remedy` names the System Settings
    /// pane and (for Screen Recording) the required relaunch.
    #[error("missing {permission} permission: {remedy}")]
    Permission {
        permission: &'static str,
        remedy: &'static str,
    },

    /// An action was requested before [`crate::ComputerUse::start`].
    #[error("computer-use is not running — call start() first")]
    NotRunning,

    /// A `zoom` / `ocr` call had no cached frame to work from.
    #[error("no cached screenshot — call screenshot first")]
    NoCachedFrame,

    /// The platform driver failed mid-action (event post rejected, capture
    /// failed, AX call errored). The string is the driver's diagnostic.
    #[error("driver error: {0}")]
    Driver(String),

    /// Argument deserialization / validation failed.
    #[error("invalid arguments: {0}")]
    InvalidArgs(String),
}

impl Error {
    pub fn permission(permission: &'static str, remedy: &'static str) -> Self {
        Error::Permission { permission, remedy }
    }
}
