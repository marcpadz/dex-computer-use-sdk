# dex-computer-use-sdk

A standalone, self-contained **computer-use SDK for Rust agents and
Rust-powered apps** — a screenshot → act → screenshot loop over the host
desktop. macOS-first.

## Why this exists

Two design decisions set it apart from an in-app computer-use driver:

1. **Vision-aware results.** Screenshots never leave the SDK as base64 inside
   a JSON tool-result string (which tokenizes as text at ~35k–85k tokens per
   capture). Every visual action returns an [`ActionOutcome`] with a short
   byte-capped `text` summary plus a structured [`ImageData`] part the host
   attaches as a real multimodal content part. On a text-only model the host
   sends just the text. Image payloads are hard-capped
   (`ComputerUseConfig::max_image_bytes`) and re-encoded smaller until they
   fit.

2. **Self-managed lifecycle, isolated from the host.** Build → `start()` →
   actions → `shutdown()`. The driver owns its frame cache and permission
   state, touches no host globals, and a computer-use failure stays contained
   — it can't take the app's other features down.

## Usage

```rust
use dex_computer_use::{ComputerUse, ComputerUseConfig, Action};

#[tokio::main]
async fn main() -> Result<(), dex_computer_use::Error> {
    let cu = ComputerUse::builder()
        .config(ComputerUseConfig::default())
        .build();
    cu.start().await?;                      // preflights macOS TCC permissions

    let shot = cu.screenshot(None).await?;  // vision-aware result
    // shot.text  → short summary for the model
    // shot.image → Some(ImageData) for a vision-capable model

    cu.execute(Action::Click { x: 400, y: 300, ..Default::default() }).await?;
    cu.shutdown().await;
    Ok(())
}
```

## Tool surface

`ComputerUse::tool_schema()` returns the 20-tool schema
(`computer-use_screenshot`, `click`, `double_click`, `mouse_move`, `type`,
`key`, `scroll`, `wait`, `list_windows`, `zoom`, `set_value`, `drag`,
`list_apps`, `activate_app`, `open_app`, `terminate_app`, `get_focused_app`,
`scan_elements`, `ocr_screen`, `wait_until`) with deliberately terse
descriptions — verbose schemas were a measurable per-request token cost.

## Platform support

macOS only today (CoreGraphics event posting, display/window capture via
`CGDisplayCreateImage`/`CGWindowListCreateImage`, OCR via Vision's
`VNRecognizeTextRequest`). Other platforms build and return
`Error::UnsupportedPlatform` from every action.

macOS permissions are preflighted: **Accessibility** (input) and
**Screen Recording** (capture). Failures return typed
[`Error::Permission`] values whose remedy text names the System Settings
pane.

## Integrating into a host app

The host keeps its own permission lattice (Ask/Auto modes, connector
allow/deny); the SDK only *reports* the mode and never auto-allows on its
own. The host maps [`ActionOutcome`] onto its model wire format — text into
the tool message, `ImageData::to_data_url()` into an `image_url` part for
vision models.

License: MIT OR Apache-2.0
