//! Configuration for the SDK. All knobs have safe defaults tuned to keep the
//! model's token budget small.

/// Per-action access mode the host surfaces to the user. The SDK itself only
/// *reports* which mode is set — enforcement (Ask vs Auto pauses) is the
/// host's permission lattice; the SDK never auto-allows on its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AccessMode {
    /// Host should confirm each action with the user (default).
    #[default]
    Ask,
    /// Host may skip the per-action confirmation.
    Auto,
}

#[derive(Debug, Clone)]
pub struct ComputerUseConfig {
    /// Longest-edge cap (px) for the screenshot payload returned to the
    /// model. The full-resolution frame is still cached for `zoom`/`ocr` —
    /// only the model-facing image is downscaled. 1280 keeps UI legible for
    /// vision models while cutting the payload ~3× versus a native display.
    pub screenshot_max_width: u32,

    /// JPEG quality (0.0–1.0) for the model-facing screenshot. Lower than a
    /// user-facing image on purpose — the model needs structure, not pixels.
    pub screenshot_jpeg_quality: f32,

    /// Hard byte cap on the model-facing image. If an encoded frame exceeds
    /// it, the frame is re-encoded at a smaller size until it fits — the SDK
    /// never hands the host an unbounded payload. Default 256 KB (≈64k chars
    /// base64, but as an [`crate::ImageData`] part it costs a fixed small
    /// token count, not per-character).
    pub max_image_bytes: usize,

    /// The access mode reported to action calls (the host persists this and
    /// passes it in; the SDK reads it fresh each call so a runtime flip
    /// applies immediately).
    pub access_mode: AccessMode,
}

impl Default for ComputerUseConfig {
    fn default() -> Self {
        Self {
            screenshot_max_width: 1280,
            screenshot_jpeg_quality: 0.65,
            max_image_bytes: 256 * 1024,
            access_mode: AccessMode::Ask,
        }
    }
}
