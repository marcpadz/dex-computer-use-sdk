//! The vision-aware result contract. This module is the whole reason the SDK
//! exists: tool results that carry **structured image parts** alongside a
//! short text summary, instead of base64 JPEG inlined into a JSON string.
//!
//! Hosts feed [`ActionOutcome::text`] to the model as the tool message and
//! attach [`ActionOutcome::image`] as a real multimodal content part. On a
//! text-only model the host sends just the text (and the SDK keeps the image
//! small enough that even a degraded fallback stays bounded).

use serde::{Deserialize, Serialize};

/// Raw image bytes for a multimodal model. This is the *only* path image
/// data takes out of the SDK — never as a base64 field inside the text.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImageData {
    /// MIME type (`image/jpeg` for captures/crops).
    pub mime: String,
    /// The encoded image bytes.
    pub bytes: Vec<u8>,
    /// Pixel dimensions of the encoded image (after any downscale).
    pub width: u32,
    pub height: u32,
    /// `encoded / original` — multiply image-space coordinates by `1/scale`
    /// to map back to display pixels before an action.
    pub scale: f32,
}

impl ImageData {
    /// Build a `data:` URL for hosts whose model wire format wants one
    /// (OpenAI `image_url`). The base64 happens HERE, at the last moment,
    /// as a typed image part — not inside the tool-result text.
    pub fn to_data_url(&self) -> String {
        use base64::Engine;
        let enc = base64::engine::general_purpose::STANDARD.encode(&self.bytes);
        format!("data:{};base64,{}", self.mime, enc)
    }
}

/// One captured frame, kept in the SDK's cache for `zoom`/`ocr`.
#[derive(Debug, Clone)]
pub struct ScreenFrame {
    pub image: ImageData,
    /// CGWindowList window id when the capture was per-window.
    pub window_id: Option<u32>,
}

/// The result of any SDK action. `text` is always safe to send to the model
/// as the tool message; `image` is `Some` for visual actions (screenshot,
/// zoom) and `None` for pure actions (click, type, …).
#[derive(Debug, Clone)]
pub struct ActionOutcome {
    /// Short, byte-capped text the model reads (dims, scale, coords, OCR
    /// text, element rows, or a plain action acknowledgement).
    pub text: String,
    /// Structured image part for a vision-capable model.
    pub image: Option<ImageData>,
    /// Free-form structured payload (element lists, window lists) the host
    /// can also surface in its UI.
    pub data: Option<serde_json::Value>,
}

impl ActionOutcome {
    pub fn text_only(text: impl Into<String>) -> Self {
        Self { text: text.into(), image: None, data: None }
    }

    pub fn with_data(text: impl Into<String>, data: serde_json::Value) -> Self {
        Self { text: text.into(), image: None, data: Some(data) }
    }

    pub fn visual(text: impl Into<String>, image: ImageData) -> Self {
        Self { text: text.into(), image: Some(image), data: None }
    }
}
