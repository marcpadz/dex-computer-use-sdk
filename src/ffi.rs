//! C-ABI (`cdylib`) bridge for non-Rust hosts (such as OpenSky via `koffi`).
//!
//! Exports two complementary layers:
//! 1. **Stateful SDK handle (`DexCuHandle`)**: `dex_cu_create`, `dex_cu_start`,
//!    `dex_cu_shutdown`, `dex_cu_health_json`, `dex_cu_tool_schema_json`,
//!    `dex_cu_execute_json`, `dex_cu_screenshot_jpeg`, `dex_cu_destroy`.
//! 2. **Direct macOS primitives (`dex_cu_mac_*`)**: zero-overhead CoreGraphics /
//!    AppKit calls matching OpenSky's `native.js`, `headless/capture.js`, and
//!    `controls/front.js` contracts.
//!
//! All returned heap strings must be freed with [`dex_cu_free_string`], and all
//! returned heap byte buffers must be freed with [`dex_cu_free_bytes`].

use std::cell::RefCell;
use std::ffi::{c_char, CStr, CString};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::ptr;

use tokio::runtime::{Builder as RtBuilder, Runtime};

use crate::action::{Action, MouseButton};
use crate::config::ComputerUseConfig;
use crate::driver::ComputerUse;
use crate::error::Error;
use crate::lifecycle::LifecycleState;

/// ABI version returned by [`dex_cu_abi_version`].
pub const DEX_CU_ABI_VERSION: u32 = 1;

/// Status codes returned by integer-returning C-ABI functions.
pub const DEX_CU_OK: i32 = 0;
pub const DEX_CU_ERR_NULL: i32 = -1;
pub const DEX_CU_ERR_INVALID_ARGS: i32 = -2;
pub const DEX_CU_ERR_PERMISSION: i32 = -3;
pub const DEX_CU_ERR_NOT_RUNNING: i32 = -4;
pub const DEX_CU_ERR_UNSUPPORTED: i32 = -5;
pub const DEX_CU_ERR_DRIVER: i32 = -6;
pub const DEX_CU_ERR_PANIC: i32 = -99;

thread_local! {
    static LAST_ERROR: RefCell<CString> = RefCell::new(CString::new("").unwrap());
}

fn set_last_error(msg: impl AsRef<str>) {
    let clean = msg.as_ref().replace('\0', " ");
    let cs = CString::new(clean).unwrap_or_else(|_| CString::new("unknown error").unwrap());
    LAST_ERROR.with(|slot| *slot.borrow_mut() = cs);
}

fn clear_last_error() {
    LAST_ERROR.with(|slot| *slot.borrow_mut() = CString::new("").unwrap());
}

fn error_code(err: &Error) -> i32 {
    match err {
        Error::InvalidArgs(_) => DEX_CU_ERR_INVALID_ARGS,
        Error::Permission { .. } => DEX_CU_ERR_PERMISSION,
        Error::NotRunning => DEX_CU_ERR_NOT_RUNNING,
        Error::UnsupportedPlatform => DEX_CU_ERR_UNSUPPORTED,
        Error::NoCachedFrame | Error::Driver(_) => DEX_CU_ERR_DRIVER,
    }
}

fn error_kind(err: &Error) -> &'static str {
    match err {
        Error::InvalidArgs(_) => "invalid_args",
        Error::Permission { .. } => "permission",
        Error::NotRunning => "not_running",
        Error::UnsupportedPlatform => "unsupported_platform",
        Error::NoCachedFrame => "no_cached_frame",
        Error::Driver(_) => "driver",
    }
}

fn into_c_string(s: String) -> *mut c_char {
    let clean = s.replace('\0', " ");
    match CString::new(clean) {
        Ok(cs) => cs.into_raw(),
        Err(_) => ptr::null_mut(),
    }
}

fn into_raw_bytes(bytes: Vec<u8>, out_len: *mut usize) -> *mut u8 {
    if out_len.is_null() {
        return ptr::null_mut();
    }
    if bytes.is_empty() {
        unsafe { *out_len = 0 };
        return ptr::null_mut();
    }
    let boxed: Box<[u8]> = bytes.into_boxed_slice();
    let len = boxed.len();
    let raw = Box::into_raw(boxed) as *mut u8;
    unsafe { *out_len = len };
    raw
}

/// Opaque handle owning a [`ComputerUse`] driver and a lightweight Tokio
/// runtime for blocking C-ABI calls.
pub struct DexCuHandle {
    driver: ComputerUse,
    rt: Runtime,
}

/* ── ABI / memory / error helpers ──────────────────────────────────────── */

#[no_mangle]
pub extern "C" fn dex_cu_abi_version() -> u32 {
    DEX_CU_ABI_VERSION
}

/// Returns a thread-local NUL-terminated error message from the last failed call.
/// Borrowed pointer — do NOT free. Valid until the next FFI call on this thread.
#[no_mangle]
pub extern "C" fn dex_cu_last_error() -> *const c_char {
    LAST_ERROR.with(|slot| slot.borrow().as_ptr())
}

/// Free a string previously returned by any `dex_cu_*_json` function.
#[no_mangle]
pub unsafe extern "C" fn dex_cu_free_string(ptr: *mut c_char) {
    if !ptr.is_null() {
        drop(CString::from_raw(ptr));
    }
}

/// Free a byte buffer previously returned by `dex_cu_*_jpeg` or `dex_cu_*_png`.
#[no_mangle]
pub unsafe extern "C" fn dex_cu_free_bytes(ptr: *mut u8, len: usize) {
    if !ptr.is_null() && len > 0 {
        let slice = ptr::slice_from_raw_parts_mut(ptr, len);
        drop(Box::from_raw(slice));
    }
}

/* ── Stateful SDK handle API ───────────────────────────────────────────── */

/// Create a new SDK handle. Pass `0` for any parameter to keep the SDK default.
#[no_mangle]
pub extern "C" fn dex_cu_create(
    max_width: u32,
    jpeg_quality: f32,
    max_image_bytes: usize,
) -> *mut DexCuHandle {
    let result = catch_unwind(|| {
        clear_last_error();
        let mut cfg = ComputerUseConfig::default();
        if max_width > 0 {
            cfg.screenshot_max_width = max_width;
        }
        if jpeg_quality > 0.0 && jpeg_quality <= 1.0 {
            cfg.screenshot_jpeg_quality = jpeg_quality;
        }
        if max_image_bytes > 0 {
            cfg.max_image_bytes = max_image_bytes;
        }
        let rt = RtBuilder::new_current_thread()
            .enable_time()
            .build()
            .map_err(|e| format!("failed to build tokio runtime: {e}"))?;
        let driver = ComputerUse::builder().config(cfg).build();
        Ok::<DexCuHandle, String>(DexCuHandle { driver, rt })
    });
    match result {
        Ok(Ok(handle)) => Box::into_raw(Box::new(handle)),
        Ok(Err(e)) => {
            set_last_error(e);
            ptr::null_mut()
        }
        Err(_) => {
            set_last_error("panic in dex_cu_create");
            ptr::null_mut()
        }
    }
}

/// Destroy an SDK handle created by [`dex_cu_create`]. Safe to call with null.
#[no_mangle]
pub unsafe extern "C" fn dex_cu_destroy(handle: *mut DexCuHandle) {
    if handle.is_null() {
        return;
    }
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let boxed = Box::from_raw(handle);
        boxed.rt.block_on(boxed.driver.shutdown());
    }));
}

/// Start the driver (preflights Accessibility). Returns `DEX_CU_OK` (0) on success.
#[no_mangle]
pub unsafe extern "C" fn dex_cu_start(handle: *mut DexCuHandle) -> i32 {
    if handle.is_null() {
        set_last_error("null DexCuHandle");
        return DEX_CU_ERR_NULL;
    }
    let res = catch_unwind(AssertUnwindSafe(|| {
        clear_last_error();
        let h = &*handle;
        h.rt.block_on(h.driver.start())
    }));
    match res {
        Ok(Ok(())) => DEX_CU_OK,
        Ok(Err(e)) => {
            let code = error_code(&e);
            set_last_error(e.to_string());
            code
        }
        Err(_) => {
            set_last_error("panic in dex_cu_start");
            DEX_CU_ERR_PANIC
        }
    }
}

/// Shut down the driver and clear its cached frame.
#[no_mangle]
pub unsafe extern "C" fn dex_cu_shutdown(handle: *mut DexCuHandle) {
    if handle.is_null() {
        return;
    }
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let h = &*handle;
        h.rt.block_on(h.driver.shutdown());
    }));
}

/// Return the driver health snapshot as a JSON string. Free with [`dex_cu_free_string`].
#[no_mangle]
pub unsafe extern "C" fn dex_cu_health_json(handle: *mut DexCuHandle) -> *mut c_char {
    if handle.is_null() {
        set_last_error("null DexCuHandle");
        return ptr::null_mut();
    }
    let res = catch_unwind(AssertUnwindSafe(|| {
        clear_last_error();
        let h = &*handle;
        let health = h.driver.health();
        let state = match health.state {
            LifecycleState::Idle => "idle",
            LifecycleState::Running => "running",
            LifecycleState::Stopped => "stopped",
        };
        serde_json::json!({
            "state": state,
            "accessibility": health.accessibility,
            "screen_recording": health.screen_recording,
            "has_cached_frame": health.has_cached_frame,
            "ready": health.ready(),
        })
        .to_string()
    }));
    match res {
        Ok(json) => into_c_string(json),
        Err(_) => {
            set_last_error("panic in dex_cu_health_json");
            ptr::null_mut()
        }
    }
}

/// Return the 20-tool schema JSON array. Free with [`dex_cu_free_string`].
#[no_mangle]
pub unsafe extern "C" fn dex_cu_tool_schema_json(handle: *mut DexCuHandle) -> *mut c_char {
    if handle.is_null() {
        set_last_error("null DexCuHandle");
        return ptr::null_mut();
    }
    let res = catch_unwind(AssertUnwindSafe(|| {
        clear_last_error();
        let h = &*handle;
        h.driver.tool_schema().to_string()
    }));
    match res {
        Ok(json) => into_c_string(json),
        Err(_) => {
            set_last_error("panic in dex_cu_tool_schema_json");
            ptr::null_mut()
        }
    }
}

/// Execute any SDK action by name (with or without `computer-use_` prefix) and
/// JSON argument string. Returns a JSON envelope string — free with
/// [`dex_cu_free_string`].
#[no_mangle]
pub unsafe extern "C" fn dex_cu_execute_json(
    handle: *mut DexCuHandle,
    action_name: *const c_char,
    args_json: *const c_char,
) -> *mut c_char {
    if handle.is_null() || action_name.is_null() {
        set_last_error("null handle or action_name");
        return into_c_string(
            serde_json::json!({
                "ok": false,
                "kind": "invalid_args",
                "error": "null handle or action_name"
            })
            .to_string(),
        );
    }
    let res = catch_unwind(AssertUnwindSafe(|| {
        clear_last_error();
        let h = &*handle;
        let raw_name = CStr::from_ptr(action_name).to_string_lossy();
        let name = raw_name
            .strip_prefix("computer-use_")
            .unwrap_or(raw_name.as_ref());
        let args_str = if args_json.is_null() {
            "{}".to_string()
        } else {
            CStr::from_ptr(args_json).to_string_lossy().into_owned()
        };
        let args_val: serde_json::Value = match serde_json::from_str(&args_str) {
            Ok(v) => v,
            Err(e) => {
                let msg = format!("invalid JSON args: {e}");
                set_last_error(&msg);
                return serde_json::json!({
                    "ok": false,
                    "kind": "invalid_args",
                    "error": msg,
                })
                .to_string();
            }
        };
        let action = match Action::parse(name, &args_val) {
            Ok(a) => a,
            Err(e) => {
                set_last_error(e.to_string());
                return serde_json::json!({
                    "ok": false,
                    "kind": error_kind(&e),
                    "error": e.to_string(),
                })
                .to_string();
            }
        };
        match h.rt.block_on(h.driver.execute(action)) {
            Ok(outcome) => {
                let image = outcome.image.map(|img| {
                    serde_json::json!({
                        "mime": img.mime,
                        "width": img.width,
                        "height": img.height,
                        "scale": img.scale,
                        "bytes_len": img.bytes.len(),
                        "data_url": img.to_data_url(),
                    })
                });
                serde_json::json!({
                    "ok": true,
                    "text": outcome.text,
                    "data": outcome.data,
                    "image": image,
                })
                .to_string()
            }
            Err(e) => {
                set_last_error(e.to_string());
                serde_json::json!({
                    "ok": false,
                    "kind": error_kind(&e),
                    "error": e.to_string(),
                })
                .to_string()
            }
        }
    }));
    match res {
        Ok(json) => into_c_string(json),
        Err(_) => {
            set_last_error("panic in dex_cu_execute_json");
            into_c_string(
                serde_json::json!({
                    "ok": false,
                    "kind": "panic",
                    "error": "panic in dex_cu_execute_json",
                })
                .to_string(),
            )
        }
    }
}

/// Capture a screenshot through the SDK handle (respecting lifecycle & cache)
/// and return raw JPEG bytes. Free with [`dex_cu_free_bytes`].
#[no_mangle]
pub unsafe extern "C" fn dex_cu_screenshot_jpeg(
    handle: *mut DexCuHandle,
    max_width: u32,
    out_len: *mut usize,
) -> *mut u8 {
    if handle.is_null() || out_len.is_null() {
        set_last_error("null handle or out_len");
        return ptr::null_mut();
    }
    *out_len = 0;
    let res = catch_unwind(AssertUnwindSafe(|| {
        clear_last_error();
        let h = &*handle;
        let cap = if max_width == 0 { None } else { Some(max_width) };
        h.rt.block_on(h.driver.screenshot(cap))
    }));
    match res {
        Ok(Ok(outcome)) => match outcome.image {
            Some(img) => into_raw_bytes(img.bytes, out_len),
            None => {
                set_last_error("screenshot returned no image");
                ptr::null_mut()
            }
        },
        Ok(Err(e)) => {
            set_last_error(e.to_string());
            ptr::null_mut()
        }
        Err(_) => {
            set_last_error("panic in dex_cu_screenshot_jpeg");
            ptr::null_mut()
        }
    }
}

/* ── Direct macOS primitives (OpenSky koffi integration) ───────────────── */

#[no_mangle]
pub extern "C" fn dex_cu_mac_accessibility_trusted() -> bool {
    #[cfg(target_os = "macos")]
    {
        crate::macos::accessibility_trusted()
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

#[no_mangle]
pub extern "C" fn dex_cu_mac_screen_recording_trusted() -> bool {
    #[cfg(target_os = "macos")]
    {
        crate::macos::screen_recording_trusted()
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

#[no_mangle]
pub extern "C" fn dex_cu_mac_typing() -> bool {
    #[cfg(target_os = "macos")]
    {
        crate::macos::typing()
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

#[no_mangle]
pub extern "C" fn dex_cu_mac_pressing() -> bool {
    #[cfg(target_os = "macos")]
    {
        crate::macos::pressing()
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

#[no_mangle]
pub extern "C" fn dex_cu_mac_clicks() -> u32 {
    #[cfg(target_os = "macos")]
    {
        crate::macos::clicks()
    }
    #[cfg(not(target_os = "macos"))]
    {
        0
    }
}

#[no_mangle]
pub extern "C" fn dex_cu_mac_strokes() -> u32 {
    #[cfg(target_os = "macos")]
    {
        crate::macos::strokes()
    }
    #[cfg(not(target_os = "macos"))]
    {
        0
    }
}

#[no_mangle]
pub extern "C" fn dex_cu_mac_move(x: f64, y: f64) -> i32 {
    #[cfg(target_os = "macos")]
    {
        match catch_unwind(|| {
            clear_last_error();
            crate::macos::move_cursor(x, y)
        }) {
            Ok(Ok(())) => DEX_CU_OK,
            Ok(Err(e)) => {
                let code = error_code(&e);
                set_last_error(e.to_string());
                code
            }
            Err(_) => {
                set_last_error("panic in dex_cu_mac_move");
                DEX_CU_ERR_PANIC
            }
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (x, y);
        DEX_CU_ERR_UNSUPPORTED
    }
}

/// Click at `(x, y)` in CoreGraphics points.
/// `button`: 0 = left, 1 = right, 2 = middle.
#[no_mangle]
pub extern "C" fn dex_cu_mac_click(x: f64, y: f64, button: u32, count: u32) -> i32 {
    #[cfg(target_os = "macos")]
    {
        let btn = match button {
            0 => MouseButton::Left,
            1 => MouseButton::Right,
            2 => MouseButton::Middle,
            _ => {
                set_last_error(format!("invalid mouse button: {button}"));
                return DEX_CU_ERR_INVALID_ARGS;
            }
        };
        match catch_unwind(|| {
            clear_last_error();
            crate::macos::click_at(x, y, btn, count)
        }) {
            Ok(Ok(())) => DEX_CU_OK,
            Ok(Err(e)) => {
                let code = error_code(&e);
                set_last_error(e.to_string());
                code
            }
            Err(_) => {
                set_last_error("panic in dex_cu_mac_click");
                DEX_CU_ERR_PANIC
            }
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (x, y, button, count);
        DEX_CU_ERR_UNSUPPORTED
    }
}

#[no_mangle]
pub extern "C" fn dex_cu_mac_scroll(dy: i32) -> i32 {
    #[cfg(target_os = "macos")]
    {
        match catch_unwind(|| {
            clear_last_error();
            crate::macos::scroll_wheel_pixels(dy)
        }) {
            Ok(Ok(())) => DEX_CU_OK,
            Ok(Err(e)) => {
                let code = error_code(&e);
                set_last_error(e.to_string());
                code
            }
            Err(_) => {
                set_last_error("panic in dex_cu_mac_scroll");
                DEX_CU_ERR_PANIC
            }
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = dy;
        DEX_CU_ERR_UNSUPPORTED
    }
}

#[no_mangle]
pub extern "C" fn dex_cu_mac_key_raw(keycode: u16, down: bool, flags: u64) -> i32 {
    #[cfg(target_os = "macos")]
    {
        match catch_unwind(|| {
            clear_last_error();
            crate::macos::key_raw(keycode, down, flags)
        }) {
            Ok(Ok(())) => DEX_CU_OK,
            Ok(Err(e)) => {
                let code = error_code(&e);
                set_last_error(e.to_string());
                code
            }
            Err(_) => {
                set_last_error("panic in dex_cu_mac_key_raw");
                DEX_CU_ERR_PANIC
            }
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (keycode, down, flags);
        DEX_CU_ERR_UNSUPPORTED
    }
}

/// Type one UTF-16 code-unit sequence on macOS session tap (tap 1).
#[no_mangle]
pub unsafe extern "C" fn dex_cu_mac_type_utf16(units: *const u16, len: usize) -> i32 {
    if len == 0 {
        return DEX_CU_OK;
    }
    if units.is_null() {
        set_last_error("null UTF-16 pointer");
        return DEX_CU_ERR_NULL;
    }
    #[cfg(target_os = "macos")]
    {
        let slice = std::slice::from_raw_parts(units, len);
        match catch_unwind(|| {
            clear_last_error();
            crate::macos::type_utf16_session(slice)
        }) {
            Ok(Ok(())) => DEX_CU_OK,
            Ok(Err(e)) => {
                let code = error_code(&e);
                set_last_error(e.to_string());
                code
            }
            Err(_) => {
                set_last_error("panic in dex_cu_mac_type_utf16");
                DEX_CU_ERR_PANIC
            }
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        DEX_CU_ERR_UNSUPPORTED
    }
}

#[no_mangle]
pub unsafe extern "C" fn dex_cu_mac_display_bounds(
    out_x: *mut f64,
    out_y: *mut f64,
    out_w: *mut f64,
    out_h: *mut f64,
) -> i32 {
    if out_x.is_null() || out_y.is_null() || out_w.is_null() || out_h.is_null() {
        set_last_error("null output pointer in dex_cu_mac_display_bounds");
        return DEX_CU_ERR_NULL;
    }
    #[cfg(target_os = "macos")]
    {
        match catch_unwind(|| {
            clear_last_error();
            crate::macos::main_display_bounds()
        }) {
            Ok((x, y, w, h)) => {
                *out_x = x;
                *out_y = y;
                *out_w = w;
                *out_h = h;
                DEX_CU_OK
            }
            Err(_) => {
                set_last_error("panic in dex_cu_mac_display_bounds");
                DEX_CU_ERR_PANIC
            }
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        DEX_CU_ERR_UNSUPPORTED
    }
}

#[no_mangle]
pub unsafe extern "C" fn dex_cu_mac_cursor_position(out_x: *mut f64, out_y: *mut f64) -> i32 {
    if out_x.is_null() || out_y.is_null() {
        set_last_error("null output pointer in dex_cu_mac_cursor_position");
        return DEX_CU_ERR_NULL;
    }
    #[cfg(target_os = "macos")]
    {
        match catch_unwind(|| {
            clear_last_error();
            crate::macos::cursor_location()
        }) {
            Ok(Ok((x, y))) => {
                *out_x = x;
                *out_y = y;
                DEX_CU_OK
            }
            Ok(Err(e)) => {
                let code = error_code(&e);
                set_last_error(e.to_string());
                code
            }
            Err(_) => {
                set_last_error("panic in dex_cu_mac_cursor_position");
                DEX_CU_ERR_PANIC
            }
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        DEX_CU_ERR_UNSUPPORTED
    }
}

/// Capture the main display, downscale to `max_longest`, and encode as JPEG.
/// Free returned buffer with [`dex_cu_free_bytes`].
#[no_mangle]
pub unsafe extern "C" fn dex_cu_mac_capture_display_jpeg(
    max_longest: u32,
    quality: f32,
    max_bytes: usize,
    out_len: *mut usize,
) -> *mut u8 {
    if out_len.is_null() {
        set_last_error("null out_len");
        return ptr::null_mut();
    }
    *out_len = 0;
    #[cfg(target_os = "macos")]
    {
        match catch_unwind(|| {
            clear_last_error();
            crate::macos::capture_main_display_jpeg(max_longest, quality, max_bytes)
        }) {
            Ok(Ok(bytes)) => into_raw_bytes(bytes, out_len),
            Ok(Err(e)) => {
                set_last_error(e.to_string());
                ptr::null_mut()
            }
            Err(_) => {
                set_last_error("panic in dex_cu_mac_capture_display_jpeg");
                ptr::null_mut()
            }
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (max_longest, quality, max_bytes);
        set_last_error("unsupported platform");
        ptr::null_mut()
    }
}

/// Capture an on-screen rectangle in CoreGraphics global points as lossless PNG.
/// Free returned buffer with [`dex_cu_free_bytes`].
#[no_mangle]
pub unsafe extern "C" fn dex_cu_mac_capture_region_png(
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    out_len: *mut usize,
) -> *mut u8 {
    if out_len.is_null() {
        set_last_error("null out_len");
        return ptr::null_mut();
    }
    *out_len = 0;
    #[cfg(target_os = "macos")]
    {
        match catch_unwind(|| {
            clear_last_error();
            crate::macos::capture_points_rect_png(x, y, width, height)
        }) {
            Ok(Ok(bytes)) => into_raw_bytes(bytes, out_len),
            Ok(Err(e)) => {
                set_last_error(e.to_string());
                ptr::null_mut()
            }
            Err(_) => {
                set_last_error("panic in dex_cu_mac_capture_region_png");
                ptr::null_mut()
            }
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (x, y, width, height);
        set_last_error("unsupported platform");
        ptr::null_mut()
    }
}

/// Return the frontmost macOS app as JSON (`{ id, name, file, pid }`) or null if
/// unavailable. Free non-null results with [`dex_cu_free_string`].
#[no_mangle]
pub extern "C" fn dex_cu_mac_front_app_json() -> *mut c_char {
    #[cfg(target_os = "macos")]
    {
        match catch_unwind(|| {
            clear_last_error();
            crate::macos_apps::focused_app_detail()
        }) {
            Ok(Some(v)) => into_c_string(v.to_string()),
            Ok(None) => ptr::null_mut(),
            Err(_) => {
                set_last_error("panic in dex_cu_mac_front_app_json");
                ptr::null_mut()
            }
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        ptr::null_mut()
    }
}
