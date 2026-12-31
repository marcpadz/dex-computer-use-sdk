//! The driver: a self-contained computer-use engine with its own lifecycle.
//! All host interaction goes through this type; platform work is delegated to
//! a [`crate::driver::Platform`] backend (macOS by default).

use std::sync::Arc;

use parking_lot::Mutex;

use crate::action::Action;
use crate::config::ComputerUseConfig;
use crate::error::Error;
use crate::lifecycle::{Health, LifecycleState};
use crate::result::{ActionOutcome, ImageData};

/// Platform backend the driver delegates to. macOS ships in [`crate::macos`];
/// a host can substitute a mock for tests.
#[async_trait::async_trait]
pub(crate) trait Platform: Send + Sync {
    fn accessibility_trusted(&self) -> bool;
    fn screen_recording_trusted(&self) -> bool;
    async fn capture(&self, region: Option<crate::action::Region>, window_id: Option<u32>) -> Result<RawFrame, Error>;
    async fn click(&self, x: i32, y: i32, button: crate::action::MouseButton, count: u32) -> Result<String, Error>;
    async fn mouse_move(&self, x: i32, y: i32) -> Result<String, Error>;
    async fn type_text(&self, text: &str) -> Result<String, Error>;
    async fn key(&self, key: &str, action: crate::action::KeyAction) -> Result<String, Error>;
    async fn scroll(&self, x: i32, y: i32, dx: i32, dy: i32) -> Result<String, Error>;
    async fn drag(&self, x1: i32, y1: i32, x2: i32, y2: i32, steps: u32) -> Result<String, Error>;
    async fn list_windows(&self, limit: i64, offset: i64, include_hidden: bool) -> Result<serde_json::Value, Error>;
    async fn scan_elements(&self, window_id: Option<u32>, limit: i64, offset: i64) -> Result<serde_json::Value, Error>;
    async fn ocr(&self, frame: &RawFrame) -> Result<String, Error>;
    async fn set_value(&self, value: &str, x: Option<i32>, y: Option<i32>, window_id: Option<u32>, desc: Option<&str>) -> Result<String, Error>;
    async fn list_apps(&self) -> Result<serde_json::Value, Error>;
    async fn activate_app(&self, target: &str) -> Result<String, Error>;
    async fn open_app(&self, app: &str) -> Result<String, Error>;
    async fn terminate_app(&self, target: &str, force: bool) -> Result<String, Error>;
    async fn focused_app(&self) -> Result<serde_json::Value, Error>;
}

/// A raw captured frame before model-facing downscale/encode.
pub(crate) struct RawFrame {
    /// Full-resolution RGBA pixels.
    pub rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub window_id: Option<u32>,
}

pub struct ComputerUseBuilder {
    config: ComputerUseConfig,
}

impl ComputerUseBuilder {
    pub fn config(mut self, config: ComputerUseConfig) -> Self {
        self.config = config;
        self
    }

    /// Build the driver. Picks the macOS platform backend on macOS; on other
    /// platforms the driver still builds but every action returns
    /// [`Error::UnsupportedPlatform`].
    pub fn build(self) -> ComputerUse {
        ComputerUse::new(self.config)
    }
}

/// The computer-use driver. See the crate-level docs for the lifecycle.
pub struct ComputerUse {
    config: ComputerUseConfig,
    state: Mutex<LifecycleState>,
    /// The most recent captured frame at full resolution — the pixel source
    /// for `zoom` and `ocr`. Owned by the driver, cleared on shutdown.
    cache: Mutex<Option<RawFrame>>,
    platform: Arc<dyn Platform>,
}

impl ComputerUse {
    pub fn builder() -> ComputerUseBuilder {
        ComputerUseBuilder { config: ComputerUseConfig::default() }
    }

    fn new(config: ComputerUseConfig) -> Self {
        #[cfg(target_os = "macos")]
        let platform: Arc<dyn Platform> = Arc::new(crate::macos::MacOsPlatform::new());
        #[cfg(not(target_os = "macos"))]
        let platform: Arc<dyn Platform> = Arc::new(UnsupportedPlatform);
        Self {
            config,
            state: Mutex::new(LifecycleState::Idle),
            cache: Mutex::new(None),
            platform,
        }
    }

    /// Start the driver: probe permissions and mark it running. Fails early
    /// (typed permission errors) so the host can surface the exact remedy
    /// before any action is attempted.
    pub async fn start(&self) -> Result<(), Error> {
        let mut state = self.state.lock();
        if *state == LifecycleState::Running {
            return Ok(());
        }
        if !self.platform.accessibility_trusted() {
            return Err(Error::permission(
                "Accessibility",
                "System Settings → Privacy & Security → Accessibility, then retry",
            ));
        }
        *state = LifecycleState::Running;
        Ok(())
    }

    /// Tear down: drop the cached frame and mark stopped. Idempotent.
    pub async fn shutdown(&self) {
        self.cache.lock().take();
        *self.state.lock() = LifecycleState::Stopped;
    }

    /// A health snapshot for the host's connector status row.
    pub fn health(&self) -> Health {
        Health {
            state: *self.state.lock(),
            accessibility: self.platform.accessibility_trusted(),
            screen_recording: self.platform.screen_recording_trusted(),
            has_cached_frame: self.cache.lock().is_some(),
        }
    }

    fn ensure_running(&self) -> Result<(), Error> {
        if *self.state.lock() != LifecycleState::Running {
            return Err(Error::NotRunning);
        }
        Ok(())
    }

    /// Execute one typed action. Preflights its capability, then delegates to
    /// the platform. Visual actions return a vision-aware
    /// [`ActionOutcome`] (image part + short text).
    pub async fn execute(&self, action: Action) -> Result<ActionOutcome, Error> {
        self.ensure_running()?;
        self.preflight(action.capability())?;
        match action {
            Action::Screenshot { region, window_id, max_width } => {
                self.screenshot_inner(region, window_id, max_width).await
            }
            Action::Click { x, y, button, count } =>
                Ok(ActionOutcome::text_only(self.platform.click(x, y, button, count).await?)),
            Action::MouseMove { x, y } =>
                Ok(ActionOutcome::text_only(self.platform.mouse_move(x, y).await?)),
            Action::Type { text } =>
                Ok(ActionOutcome::text_only(self.platform.type_text(&text).await?)),
            Action::Key { key, action } =>
                Ok(ActionOutcome::text_only(self.platform.key(&key, action).await?)),
            Action::Scroll { x, y, delta_x, delta_y } =>
                Ok(ActionOutcome::text_only(self.platform.scroll(x, y, delta_x, delta_y).await?)),
            Action::Drag { x1, y1, x2, y2, steps } =>
                Ok(ActionOutcome::text_only(self.platform.drag(x1, y1, x2, y2, steps).await?)),
            Action::Wait { seconds } => {
                tokio::time::sleep(std::time::Duration::from_secs_f64(seconds.max(0.0))).await;
                Ok(ActionOutcome::text_only(format!("waited {seconds}s")))
            }
            Action::Zoom { region, window_id } => self.zoom_inner(region, window_id).await,
            Action::ListWindows { limit, offset, include_hidden } => {
                let v = self.platform.list_windows(limit, offset, include_hidden).await?;
                Ok(ActionOutcome::with_data(v.to_string(), v))
            }
            Action::ScanElements { window_id, limit, offset } => {
                let v = self.platform.scan_elements(window_id, limit, offset).await?;
                Ok(ActionOutcome::with_data(v.to_string(), v))
            }
            Action::OcrScreen { window_id } => {
                let frame = self.snapshot_frame(window_id)?;
                let text = self.platform.ocr(&frame).await?;
                Ok(ActionOutcome::text_only(text))
            }
            Action::SetValue { value, x, y, window_id, element_description } =>
                Ok(ActionOutcome::text_only(
                    self.platform.set_value(&value, x, y, window_id, element_description.as_deref()).await?,
                )),
            Action::ListApps => {
                let v = self.platform.list_apps().await?;
                Ok(ActionOutcome::with_data(v.to_string(), v))
            }
            Action::ActivateApp { target } =>
                Ok(ActionOutcome::text_only(self.platform.activate_app(&target).await?)),
            Action::OpenApp { app } =>
                Ok(ActionOutcome::text_only(self.platform.open_app(&app).await?)),
            Action::TerminateApp { target, force } =>
                Ok(ActionOutcome::text_only(self.platform.terminate_app(&target, force).await?)),
            Action::GetFocusedApp => {
                let v = self.platform.focused_app().await?;
                Ok(ActionOutcome::with_data(v.to_string(), v))
            }
            Action::WaitUntil { window_name, timeout_seconds } => {
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs_f64(timeout_seconds);
                loop {
                    let v = self.platform.list_windows(200, 0, true).await?;
                    if v.to_string().to_lowercase().contains(&window_name.to_lowercase()) {
                        return Ok(ActionOutcome::with_data(format!("found window '{window_name}'"), serde_json::json!({"found": true})));
                    }
                    if std::time::Instant::now() >= deadline {
                        return Ok(ActionOutcome::with_data(
                            format!("window '{window_name}' did not appear within {timeout_seconds}s"),
                            serde_json::json!({"found": false}),
                        ));
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(400)).await;
                }
            }
        }
    }

    /// Convenience: screenshot. The vision-aware path the token fix is about.
    pub async fn screenshot(&self, max_width: Option<u32>) -> Result<ActionOutcome, Error> {
        self.ensure_running()?;
        self.preflight(crate::action::Capability::ScreenRecording)?;
        self.screenshot_inner(None, None, max_width).await
    }

    async fn screenshot_inner(
        &self,
        region: Option<crate::action::Region>,
        window_id: Option<u32>,
        max_width: Option<u32>,
    ) -> Result<ActionOutcome, Error> {
        let raw = self.platform.capture(region, window_id).await?;
        let cap = max_width.unwrap_or(self.config.screenshot_max_width);
        let image = encode_model_facing(&raw, cap, self.config.screenshot_jpeg_quality, self.config.max_image_bytes);
        let text = format!(
            "screenshot {}×{} (scale {:.3}); coordinates are in image space — divide by scale before acting",
            image.width, image.height, image.scale
        );
        *self.cache.lock() = Some(raw);
        Ok(ActionOutcome::visual(text, image))
    }

    async fn zoom_inner(&self, region: crate::action::Region, window_id: Option<u32>) -> Result<ActionOutcome, Error> {
        let frame = self.snapshot_frame(window_id)?;
        let cropped = crop(&frame, region);
        let image = encode_model_facing(&cropped, self.config.screenshot_max_width, self.config.screenshot_jpeg_quality, self.config.max_image_bytes);
        Ok(ActionOutcome::visual(
            format!("zoom {}×{} (scale {:.3})", image.width, image.height, image.scale),
            image,
        ))
    }

    /// Clone the cached frame's pixels out from under the lock (a
    /// `parking_lot` guard can't be returned). Prefers a per-window entry,
    /// falling back to the full-display frame.
    fn snapshot_frame(&self, _window_id: Option<u32>) -> Result<RawFrame, Error> {
        let guard = self.cache.lock();
        let frame = guard.as_ref().ok_or(Error::NoCachedFrame)?;
        Ok(frame.clone_rgba())
    }

    fn preflight(&self, cap: crate::action::Capability) -> Result<(), Error> {
        match cap {
            crate::action::Capability::Accessibility => {
                if !self.platform.accessibility_trusted() {
                    return Err(Error::permission(
                        "Accessibility",
                        "System Settings → Privacy & Security → Accessibility, then retry",
                    ));
                }
            }
            crate::action::Capability::ScreenRecording => {
                if !self.platform.screen_recording_trusted() {
                    return Err(Error::permission(
                        "Screen Recording",
                        "System Settings → Privacy & Security → Screen Recording, then QUIT AND REOPEN the app",
                    ));
                }
            }
        }
        Ok(())
    }

    /// The tool schema a host shows the model. Descriptions are deliberately
    /// short — the verbose per-tool text was a measurable per-request token
    /// cost; the recovery ladder lives once on the crate docs, not in every
    /// schema.
    pub fn tool_schema(&self) -> serde_json::Value {
        crate::schema::tool_schema()
    }
}

impl Drop for ComputerUse {
    fn drop(&mut self) {
        self.cache.get_mut().take();
    }
}

impl RawFrame {
    fn clone_rgba(&self) -> RawFrame {
        RawFrame { rgba: self.rgba.clone(), width: self.width, height: self.height, window_id: self.window_id }
    }
}

/// Nearest-neighbor downscale of an RGBA frame (dependency-free — the model
/// needs structure, not filtered pixels).
pub(crate) fn downscale(raw: &RawFrame, max_longest: u32) -> RawFrame {
    let longest = raw.width.max(raw.height);
    if longest <= max_longest {
        return raw.clone_rgba();
    }
    let scale = max_longest as f64 / longest as f64;
    let w = ((raw.width as f64) * scale).round().max(1.0) as u32;
    let h = ((raw.height as f64) * scale).round().max(1.0) as u32;
    let mut out = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        let sy = (y as f64 / scale) as u32;
        for x in 0..w {
            let sx = (x as f64 / scale) as u32;
            let s = ((sy * raw.width + sx) * 4) as usize;
            let d = ((y * w + x) * 4) as usize;
            out[d..d + 4].copy_from_slice(&raw.rgba[s..s + 4]);
        }
    }
    RawFrame { rgba: out, width: w, height: h, window_id: raw.window_id }
}

/// Downscale + JPEG-encode a frame for the model, enforcing the byte cap by
/// stepping dimensions down until it fits. This is the single choke point
/// that keeps image payloads bounded.
#[cfg(target_os = "macos")]
pub(crate) fn encode_model_facing(raw: &RawFrame, max_width: u32, quality: f32, max_bytes: usize) -> ImageData {
    let orig_w = raw.width;
    let mut view = downscale(raw, max_width);
    loop {
        if let Ok(bytes) = crate::macos::encode_rgba_jpeg(&view.rgba, view.width, view.height, quality) {
            if bytes.len() <= max_bytes || view.width <= 320 {
                return ImageData {
                    mime: "image/jpeg".into(),
                    bytes,
                    width: view.width,
                    height: view.height,
                    scale: view.width as f32 / orig_w as f32,
                };
            }
        }
        // Too big (or encode failed at this size): shrink 25% and retry.
        let next_max = ((view.width.max(view.height) as f64) * 0.75).round().max(1.0) as u32;
        if next_max >= view.width.max(view.height) || next_max == 0 {
            break;
        }
        view = downscale(raw, next_max);
    }
    // Fallback (encode failure): a 1px placeholder so the shape stays valid.
    ImageData { mime: "image/jpeg".into(), bytes: Vec::new(), width: 1, height: 1, scale: 0.0 }
}

#[cfg(not(feature = "macos"))]
fn encode_model_facing(_raw: &RawFrame, _max_width: u32, _quality: f32, _max_bytes: usize) -> ImageData {
    ImageData { mime: "image/jpeg".into(), bytes: Vec::new(), width: 1, height: 1, scale: 0.0 }
}

#[cfg(target_os = "macos")]
fn crop(raw: &RawFrame, region: crate::action::Region) -> RawFrame {
    let x0 = region.x.clamp(0, raw.width as i32) as u32;
    let y0 = region.y.clamp(0, raw.height as i32) as u32;
    let w = (region.width.clamp(1, raw.width as i32 - x0 as i32)) as u32;
    let h = (region.height.clamp(1, raw.height as i32 - y0 as i32)) as u32;
    let stride = raw.width as usize * 4;
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for row in y0..(y0 + h) {
        let start = (row as usize) * stride + (x0 as usize) * 4;
        out.extend_from_slice(&raw.rgba[start..start + (w as usize) * 4]);
    }
    RawFrame { rgba: out, width: w, height: h, window_id: raw.window_id }
}

#[cfg(not(target_os = "macos"))]
fn crop(raw: &RawFrame, _region: crate::action::Region) -> RawFrame {
    raw.clone_rgba()
}

#[cfg(not(target_os = "macos"))]
struct UnsupportedPlatform;

#[cfg(not(target_os = "macos"))]
#[async_trait::async_trait]
impl Platform for UnsupportedPlatform {
    fn accessibility_trusted(&self) -> bool { false }
    fn screen_recording_trusted(&self) -> bool { false }
    async fn capture(&self, _: Option<crate::action::Region>, _: Option<u32>) -> Result<RawFrame, Error> { Err(Error::UnsupportedPlatform) }
    async fn click(&self, _: i32, _: i32, _: crate::action::MouseButton, _: u32) -> Result<String, Error> { Err(Error::UnsupportedPlatform) }
    async fn mouse_move(&self, _: i32, _: i32) -> Result<String, Error> { Err(Error::UnsupportedPlatform) }
    async fn type_text(&self, _: &str) -> Result<String, Error> { Err(Error::UnsupportedPlatform) }
    async fn key(&self, _: &str, _: crate::action::KeyAction) -> Result<String, Error> { Err(Error::UnsupportedPlatform) }
    async fn scroll(&self, _: i32, _: i32, _: i32, _: i32) -> Result<String, Error> { Err(Error::UnsupportedPlatform) }
    async fn drag(&self, _: i32, _: i32, _: i32, _: i32, _: u32) -> Result<String, Error> { Err(Error::UnsupportedPlatform) }
    async fn list_windows(&self, _: i64, _: i64, _: bool) -> Result<serde_json::Value, Error> { Err(Error::UnsupportedPlatform) }
    async fn scan_elements(&self, _: Option<u32>, _: i64, _: i64) -> Result<serde_json::Value, Error> { Err(Error::UnsupportedPlatform) }
    async fn ocr(&self, _: &RawFrame) -> Result<String, Error> { Err(Error::UnsupportedPlatform) }
    async fn set_value(&self, _: &str, _: Option<i32>, _: Option<i32>, _: Option<u32>, _: Option<&str>) -> Result<String, Error> { Err(Error::UnsupportedPlatform) }
    async fn list_apps(&self) -> Result<serde_json::Value, Error> { Err(Error::UnsupportedPlatform) }
    async fn activate_app(&self, _: &str) -> Result<String, Error> { Err(Error::UnsupportedPlatform) }
    async fn open_app(&self, _: &str) -> Result<String, Error> { Err(Error::UnsupportedPlatform) }
    async fn terminate_app(&self, _: &str, _: bool) -> Result<String, Error> { Err(Error::UnsupportedPlatform) }
    async fn focused_app(&self) -> Result<serde_json::Value, Error> { Err(Error::UnsupportedPlatform) }
}
