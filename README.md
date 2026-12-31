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

## C-ABI shared library (`cdylib`) & OpenSky integration

Building the crate (`cargo build --release`) also produces a C-ABI shared
library (`target/release/libdex_computer_use.dylib` on macOS) declared in
[`include/dex_computer_use.h`](include/dex_computer_use.h) and implemented in
[`src/ffi.rs`](src/ffi.rs).

Non-Rust hosts (such as [OpenSky](https://github.com/saadkamal/opensky) via
`koffi`) can load `libdex_computer_use.dylib` directly with zero extra native
dependencies:

- **Stateful SDK handle API**: `dex_cu_create`, `dex_cu_start`,
  `dex_cu_shutdown`, `dex_cu_health_json`, `dex_cu_tool_schema_json`,
  `dex_cu_execute_json`, `dex_cu_screenshot_jpeg`, `dex_cu_destroy`.
- **Direct macOS primitives**: `dex_cu_mac_typing`, `dex_cu_mac_pressing`,
  `dex_cu_mac_clicks`, `dex_cu_mac_strokes`, `dex_cu_mac_move`,
  `dex_cu_mac_click`, `dex_cu_mac_scroll`, `dex_cu_mac_key_raw`,
  `dex_cu_mac_type_utf16`, `dex_cu_mac_display_bounds`,
  `dex_cu_mac_cursor_position`, `dex_cu_mac_capture_display_jpeg`,
  `dex_cu_mac_capture_region_png`, `dex_cu_mac_front_app_json`.

License: MIT OR Apache-2.0
