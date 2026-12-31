//! `dex-computer-use` — a standalone, self-contained computer-use SDK for
//! Rust agents and Rust-powered apps.
//!
//! The crate gives an agent a screenshot → act → screenshot loop over the
//! host desktop, with a **vision-aware result contract** that keeps image
//! payloads out of the model's text context: image bytes travel as real
//! [`ImageData`] parts (for multimodal models) alongside a byte-capped text
//! summary — never as base64 inside the JSON tool-result string. That one
//! decision is what keeps a screenshot loop from ballooning token usage.
//!
//! # Lifecycle
//!
//! The SDK owns its own lifecycle, isolated from the host app: build it with
//! [`ComputerUse::builder`], [`ComputerUse::start`] it (probes permissions,
//! warms the screenshot cache), then [`ComputerUse::shutdown`] (or drop) to
//! tear it down. Nothing leaks into global state; two instances never share
//! the frame cache.
//!
//! ```no_run
//! use dex_computer_use::{ComputerUse, ComputerUseConfig};
//!
//! # async fn run() -> Result<(), dex_computer_use::Error> {
//! let cu = ComputerUse::builder()
//!     .config(ComputerUseConfig::default())
//!     .build();
//! cu.start().await?;                       // preflight TCC / permissions
//! let shot = cu.screenshot(None).await?;   // vision-aware result
//! println!("{}", shot.text);               // short text summary for the model
//! if let Some(img) = shot.image {          // image bytes for a vision model
//!     println!("{}×{} jpeg", img.width, img.height);
//! }
//! cu.shutdown().await;
//! # Ok(())
//! # }
//! ```
//!
//! # Platform support
//!
//! macOS is the shipping target (CoreGraphics event posting + display-level
//! capture). Other platforms build and return
//! [`Error::UnsupportedPlatform`] from every action.

pub mod action;
pub mod config;
pub mod driver;
pub mod error;
#[cfg(feature = "ffi")]
pub mod ffi;
pub mod lifecycle;
pub mod result;
mod schema;

#[cfg(target_os = "macos")]
pub mod macos;
#[cfg(target_os = "macos")]
mod macos_apps;
#[cfg(target_os = "macos")]
mod macos_ocr;

pub use action::{Action, Capability, MouseButton};
pub use config::ComputerUseConfig;
pub use driver::{ComputerUse, ComputerUseBuilder};
pub use error::Error;
pub use lifecycle::{Health, LifecycleState};
pub use result::{ActionOutcome, ImageData, ScreenFrame};

/// The tool-name prefix hosts should use when surfacing this SDK's tools to
/// a model (`computer-use_screenshot`, …). Kept as a constant so the host's
/// catalog and this SDK never drift on the prefix.
pub const TOOL_PREFIX: &str = "computer-use";
