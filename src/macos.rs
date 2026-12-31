//! macOS backend: raw `extern "C"` FFI against ApplicationServices /
//! CoreGraphics / ImageIO / Vision. Screenshots via `CGDisplayCreateImage`
//! (display-level) or `CGWindowListCreateImage` (per-window); input via
//! `CGEvent` posting; OCR via Vision's `VNRecognizeTextRequest`.
//!
//! No heavyweight objc crates — the symbols are declared directly so the SDK
//! stays light and links into any Rust host.

#![cfg(target_os = "macos")]
#![allow(non_snake_case, non_camel_case_types, dead_code)]

use std::ffi::c_void;

use crate::action::{KeyAction, MouseButton, Region};
use crate::driver::{Platform, RawFrame};
use crate::error::Error;

/* ── CoreFoundation / CoreGraphics FFI ─────────────────────────────────── */

type CFTypeRef = *const c_void;
type CGImageRef = *mut c_void;
type CGEventRef = *const c_void;
type CGEventSourceRef = *const c_void;

#[repr(C)]
#[derive(Clone, Copy)]
struct CGPoint { x: f64, y: f64 }
#[repr(C)]
#[derive(Clone, Copy)]
struct CGSize { width: f64, height: f64 }
#[repr(C)]
#[derive(Clone, Copy)]
struct CGRect { origin: CGPoint, size: CGSize }

#[repr(u32)]
#[derive(Clone, Copy)]
enum CGEventType {
    LeftMouseDown = 1,
    LeftMouseUp = 2,
    RightMouseDown = 3,
    RightMouseUp = 4,
    MouseMoved = 5,
    LeftMouseDragged = 6,
    RightMouseDragged = 7,
    KeyDown = 10,
    KeyUp = 11,
    ScrollWheel = 22,
    OtherMouseDown = 25,
    OtherMouseUp = 26,
}

const K_CG_HID_EVENT_TAP: u32 = 0;
const K_CG_SESSION_EVENT_TAP: u32 = 1;
const K_CG_EVENT_SOURCE_STATE_HID_SYSTEM_STATE: i32 = 1;
const K_CG_MOUSE_EVENT_CLICK_STATE: u32 = 1;

extern "C" {
    // Displays & capture
    fn CGMainDisplayID() -> u32;
    fn CGDisplayBounds(display_id: u32) -> CGRect;
    fn CGDisplayCreateImage(display_id: u32) -> CGImageRef;
    fn CGWindowListCreateImage(bounds: CGRect, list_option: u32, window_id: u32, image_option: u32) -> CGImageRef;
    fn CGImageGetWidth(image: CGImageRef) -> usize;
    fn CGImageGetHeight(image: CGImageRef) -> usize;
    fn CGImageGetDataProvider(image: CGImageRef) -> *mut c_void;
    fn CGDataProviderCopyData(provider: *mut c_void) -> *mut c_void; // CFDataRef
    fn CFDataGetLength(data: *const c_void) -> isize;
    fn CFDataGetBytePtr(data: *const c_void) -> *const u8;
    fn CFRelease(cf: CFTypeRef);

    // ImageIO (JPEG/PNG encode to memory)
    static kCGImageDestinationLossyCompressionQuality: CFTypeRef;
    static kCFTypeDictionaryKeyCallBacks: c_void;
    static kCFTypeDictionaryValueCallBacks: c_void;
    fn CFNumberCreate(allocator: CFTypeRef, the_type: i32, value_ptr: *const c_void) -> CFTypeRef;
    fn CFDictionaryCreate(
        allocator: CFTypeRef,
        keys: *const CFTypeRef,
        values: *const CFTypeRef,
        num_values: isize,
        key_callbacks: *const c_void,
        value_callbacks: *const c_void,
    ) -> CFTypeRef;
    fn CGImageDestinationCreateWithData(data: *mut c_void, uti: CFTypeRef, count: usize, options: CFTypeRef) -> *mut c_void;
    fn CGImageDestinationAddImage(dest: *mut c_void, image: CGImageRef, props: CFTypeRef);
    fn CGImageDestinationFinalize(dest: *mut c_void) -> bool;
    fn CFDataCreateMutable(allocator: CFTypeRef, capacity: isize) -> *mut c_void;

    // Events
    fn CGEventCreate(source: CGEventSourceRef) -> CGEventRef;
    fn CGEventGetLocation(event: CGEventRef) -> CGPoint;
    fn CGEventCreateMouseEvent(source: CGEventSourceRef, t: CGEventType, at: CGPoint, button: u32) -> CGEventRef;
    fn CGEventCreateKeyboardEvent(source: CGEventSourceRef, key: u16, down: bool) -> CGEventRef;
    fn CGEventCreateScrollWheelEvent(source: CGEventSourceRef, units: u32, wheel_count: u32, w1: i32, ...) -> CGEventRef;
    fn CGEventSetFlags(event: CGEventRef, flags: u64);
    fn CGEventSetIntegerValueField(event: CGEventRef, field: u32, value: i64);
    fn CGEventPost(tap: u32, event: CGEventRef);
    fn CGEventSourceCreate(state_id: i32) -> CGEventSourceRef;
    fn CGEventKeyboardSetUnicodeString(event: CGEventRef, len: usize, s: *const u16);
    fn CGEventSourceSecondsSinceLastEventType(state_id: i32, event_type: u32) -> f64;
    fn CGEventSourceButtonState(state_id: i32, button: u32) -> bool;
    fn CGEventSourceCounterForEventType(state_id: i32, event_type: u32) -> u32;

    // TCC preflight
    fn CGPreflightScreenCaptureAccess() -> bool;

    // Windows list
    fn CGWindowListCopyWindowInfo(option: u32, relative_to: u32) -> *mut c_void; // CFArrayRef
    fn CFArrayGetCount(array: *const c_void) -> isize;
    fn CFArrayGetValueAtIndex(array: *const c_void, index: isize) -> *const c_void;
    fn CFDictionaryGetValue(dict: *const c_void, key: CFTypeRef) -> *const c_void;
    fn CFNumberGetValue(number: *const c_void, ty: i32, out: *mut c_void) -> bool;
    fn CFStringGetLength(s: *const c_void) -> isize;
    fn CFStringGetCString(s: *const c_void, buf: *mut u8, size: isize, enc: u32) -> bool;
}

/* ── TCC (Accessibility) via AXIsProcessTrusted ────────────────────────── */

extern "C" {
    fn AXIsProcessTrusted() -> bool;
}

/* ── helpers ───────────────────────────────────────────────────────────── */

fn cfstr(s: &str) -> CFTypeRef {
    // Create a CFString from a Rust &str. Small, self-contained.
    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFStringCreateWithCString(alloc: CFTypeRef, cstr: *const i8, enc: u32) -> CFTypeRef;
    }
    let c = std::ffi::CString::new(s).unwrap();
    unsafe { CFStringCreateWithCString(std::ptr::null(), c.as_ptr(), 0x08000100) } // kCFStringEncodingUTF8
}

fn image_to_rgba(image: CGImageRef) -> Result<(Vec<u8>, u32, u32), Error> {
    if image.is_null() {
        return Err(Error::Driver("capture returned null CGImage".into()));
    }
    let (w, h) = unsafe { (CGImageGetWidth(image) as u32, CGImageGetHeight(image) as u32) };
    if w == 0 || h == 0 {
        unsafe { CFRelease(image) };
        return Err(Error::Driver("CGImage has zero dimensions".into()));
    }
    let provider = unsafe { CGImageGetDataProvider(image) };
    if provider.is_null() {
        unsafe { CFRelease(image) };
        return Err(Error::Driver("CGImageGetDataProvider null".into()));
    }
    let data = unsafe { CGDataProviderCopyData(provider) };
    if data.is_null() {
        unsafe { CFRelease(image) };
        return Err(Error::Driver("CGDataProviderCopyData null".into()));
    }
    let len = unsafe { CFDataGetLength(data) } as usize;
    let ptr = unsafe { CFDataGetBytePtr(data) };
    let raw = unsafe { std::slice::from_raw_parts(ptr, len) }.to_vec();
    unsafe {
        CFRelease(data);
        CFRelease(image);
    }
    // CGDisplayCreateImage returns BGRA on macOS; convert to RGBA.
    let mut rgba = raw;
    for px in rgba.chunks_exact_mut(4) {
        px.swap(0, 2); // B <-> R
    }
    Ok((rgba, w, h))
}

fn encode_rgba_with_uti(rgba: &[u8], w: u32, h: u32, uti: &str, quality: Option<f32>) -> Result<Vec<u8>, Error> {
    extern "C" {
        fn CGDataProviderCreateWithData(info: *mut c_void, data: *const c_void, size: usize, release: *const c_void) -> *mut c_void;
        fn CGImageCreate(
            width: usize, height: usize, bits_per_component: usize, bits_per_pixel: usize,
            bytes_per_row: usize, space: *const c_void, bitmap_info: u32,
            provider: *const c_void, decode: *const f64, should_interpolate: bool, intent: i32,
        ) -> CGImageRef;
        fn CGColorSpaceCreateWithName(name: CFTypeRef) -> *mut c_void;
    }
    let provider = unsafe {
        CGDataProviderCreateWithData(std::ptr::null_mut(), rgba.as_ptr() as *const c_void, rgba.len(), std::ptr::null())
    };
    if provider.is_null() {
        return Err(Error::Driver("CGDataProviderCreateWithData failed".into()));
    }
    let srgb_name = cfstr("kCGColorSpaceSRGB");
    let srgb = unsafe { CGColorSpaceCreateWithName(srgb_name) };
    let cg = unsafe {
        CGImageCreate(
            w as usize, h as usize, 8, 32, (w * 4) as usize, srgb,
            0x0002, // kCGImageAlphaNoneSkipLast
            provider, std::ptr::null(), false, 0,
        )
    };
    unsafe {
        CFRelease(provider);
        if !srgb.is_null() { CFRelease(srgb); }
        CFRelease(srgb_name);
    }
    if cg.is_null() {
        return Err(Error::Driver("CGImageCreate failed".into()));
    }
    let mutable = unsafe { CFDataCreateMutable(std::ptr::null(), 0) };
    if mutable.is_null() {
        unsafe { CFRelease(cg) };
        return Err(Error::Driver("CFDataCreateMutable failed".into()));
    }
    let cf_uti = cfstr(uti);
    let dest = unsafe { CGImageDestinationCreateWithData(mutable, cf_uti, 1, std::ptr::null()) };
    unsafe { CFRelease(cf_uti) };
    if dest.is_null() {
        unsafe { CFRelease(mutable); CFRelease(cg) };
        return Err(Error::Driver("CGImageDestinationCreateWithData failed".into()));
    }
    let (props, cf_num) = if let Some(q) = quality {
        let q_f64 = (q as f64).clamp(0.05, 1.0);
        // kCFNumberFloat64Type = 6
        let num = unsafe { CFNumberCreate(std::ptr::null(), 6, &q_f64 as *const f64 as *const c_void) };
        let key = unsafe { kCGImageDestinationLossyCompressionQuality };
        if !num.is_null() && !key.is_null() {
            let dict = unsafe {
                CFDictionaryCreate(
                    std::ptr::null(),
                    &key,
                    &num,
                    1,
                    &kCFTypeDictionaryKeyCallBacks,
                    &kCFTypeDictionaryValueCallBacks,
                )
            };
            (dict, num)
        } else {
            (std::ptr::null(), num)
        }
    } else {
        (std::ptr::null(), std::ptr::null())
    };
    unsafe {
        CGImageDestinationAddImage(dest, cg, props);
        CGImageDestinationFinalize(dest);
        if !props.is_null() { CFRelease(props); }
        if !cf_num.is_null() { CFRelease(cf_num); }
        CFRelease(dest);
        CFRelease(cg);
    }
    let len = unsafe { CFDataGetLength(mutable) } as usize;
    let ptr = unsafe { CFDataGetBytePtr(mutable) };
    let out = unsafe { std::slice::from_raw_parts(ptr, len) }.to_vec();
    unsafe { CFRelease(mutable) };
    Ok(out)
}

/// Encode an RGBA buffer to JPEG via ImageIO (rebuild a CGImage, then
/// CGImageDestination → in-memory CFMutableData). Dependency-free — the
/// driver calls this for every model-facing frame.
pub(crate) fn encode_rgba_jpeg(rgba: &[u8], w: u32, h: u32, quality: f32) -> Result<Vec<u8>, Error> {
    encode_rgba_with_uti(rgba, w, h, "public.jpeg", Some(quality))
}

/// Encode an RGBA buffer to PNG via ImageIO.
pub(crate) fn encode_rgba_png(rgba: &[u8], w: u32, h: u32) -> Result<Vec<u8>, Error> {
    encode_rgba_with_uti(rgba, w, h, "public.png", None)
}

/* ── direct macOS primitives (shared by Platform & C-ABI FFI) ──────────── */

pub fn accessibility_trusted() -> bool {
    unsafe { AXIsProcessTrusted() }
}

pub fn screen_recording_trusted() -> bool {
    unsafe { CGPreflightScreenCaptureAccess() }
}

/// True if a hardware keyboard event arrived within the last 32 ms.
pub fn typing() -> bool {
    unsafe { CGEventSourceSecondsSinceLastEventType(K_CG_EVENT_SOURCE_STATE_HID_SYSTEM_STATE, 10) < 0.032 }
}

/// True if any mouse button (left, right, middle) is currently held.
pub fn pressing() -> bool {
    unsafe { (0u32..=2).any(|btn| CGEventSourceButtonState(K_CG_EVENT_SOURCE_STATE_HID_SYSTEM_STATE, btn)) }
}

/// Cumulative hardware mouse-down counter (left, right, other).
pub fn clicks() -> u32 {
    unsafe {
        [1u32, 3, 25]
            .into_iter()
            .map(|ty| CGEventSourceCounterForEventType(K_CG_EVENT_SOURCE_STATE_HID_SYSTEM_STATE, ty))
            .fold(0u32, |acc, v| acc.wrapping_add(v))
    }
}

/// Cumulative hardware key-down counter (excludes session-tap synthetic typing).
pub fn strokes() -> u32 {
    unsafe { CGEventSourceCounterForEventType(K_CG_EVENT_SOURCE_STATE_HID_SYSTEM_STATE, 10) }
}

fn emit_event(event: CGEventRef, tap: u32) -> Result<(), Error> {
    if event.is_null() {
        return Err(Error::Driver("CGEvent creation failed".into()));
    }
    unsafe {
        CGEventPost(tap, event);
        CFRelease(event);
    }
    Ok(())
}

pub fn move_cursor(x: f64, y: f64) -> Result<(), Error> {
    let e = unsafe { CGEventCreateMouseEvent(std::ptr::null(), CGEventType::MouseMoved, CGPoint { x, y }, 0) };
    emit_event(e, K_CG_HID_EVENT_TAP)
}

pub fn click_at(x: f64, y: f64, button: MouseButton, count: u32) -> Result<(), Error> {
    let (down, up, btn) = match button {
        MouseButton::Left => (CGEventType::LeftMouseDown, CGEventType::LeftMouseUp, 0u32),
        MouseButton::Right => (CGEventType::RightMouseDown, CGEventType::RightMouseUp, 1u32),
        MouseButton::Middle => (CGEventType::OtherMouseDown, CGEventType::OtherMouseUp, 2u32),
    };
    let at = CGPoint { x, y };
    let n = count.max(1);
    for i in 1..=n {
        for ty in [down, up] {
            let e = unsafe { CGEventCreateMouseEvent(std::ptr::null(), ty, at, btn) };
            if e.is_null() {
                return Err(Error::Driver("CGEventCreateMouseEvent failed".into()));
            }
            unsafe { CGEventSetIntegerValueField(e, K_CG_MOUSE_EVENT_CLICK_STATE, i as i64) };
            emit_event(e, K_CG_HID_EVENT_TAP)?;
        }
    }
    Ok(())
}

/// Pixel-unit vertical scroll matching CoreGraphics & OpenSky (`-dy`).
pub fn scroll_wheel_pixels(dy: i32) -> Result<(), Error> {
    // units = 0 (kCGScrollEventUnitPixel), wheel_count = 1, wheel1 = -dy
    let e = unsafe { CGEventCreateScrollWheelEvent(std::ptr::null(), 0, 1, dy.saturating_neg()) };
    emit_event(e, K_CG_HID_EVENT_TAP)
}

/// Post a raw macOS virtual key event with explicit keycode, down/up, and CGEventFlags.
pub fn key_raw(keycode: u16, down: bool, flags: u64) -> Result<(), Error> {
    let e = unsafe { CGEventCreateKeyboardEvent(std::ptr::null(), keycode, down) };
    if e.is_null() {
        return Err(Error::Driver("CGEventCreateKeyboardEvent failed".into()));
    }
    unsafe { CGEventSetFlags(e, flags) };
    emit_event(e, K_CG_HID_EVENT_TAP)
}

/// Type one UTF-16 slice via `kCGSessionEventTap` (tap 1) with zero modifier flags,
/// so hardware typing monitors (`CGEventSourceSecondsSinceLastEventType`) do not
/// mistake synthetic text for user keyboard input.
pub fn type_utf16_session(units: &[u16]) -> Result<(), Error> {
    if units.is_empty() {
        return Ok(());
    }
    for down in [true, false] {
        let e = unsafe { CGEventCreateKeyboardEvent(std::ptr::null(), 0, down) };
        if e.is_null() {
            return Err(Error::Driver("CGEventCreateKeyboardEvent failed".into()));
        }
        unsafe {
            CGEventSetFlags(e, 0);
            CGEventKeyboardSetUnicodeString(e, units.len(), units.as_ptr());
        }
        emit_event(e, K_CG_SESSION_EVENT_TAP)?;
    }
    Ok(())
}

/// Main display bounds in CoreGraphics points `(x, y, width, height)`.
pub fn main_display_bounds() -> (f64, f64, f64, f64) {
    let r = unsafe { CGDisplayBounds(CGMainDisplayID()) };
    (r.origin.x, r.origin.y, r.size.width, r.size.height)
}

/// Current pointer location in CoreGraphics points `(x, y)`.
pub fn cursor_location() -> Result<(f64, f64), Error> {
    let e = unsafe { CGEventCreate(std::ptr::null()) };
    if e.is_null() {
        return Err(Error::Driver("Cannot read the pointer.".into()));
    }
    let pt = unsafe {
        let p = CGEventGetLocation(e);
        CFRelease(e);
        p
    };
    Ok((pt.x, pt.y))
}

/// Capture the main display, downscale to `max_longest`, and encode as JPEG
/// bounded by `max_bytes`.
pub fn capture_main_display_jpeg(max_longest: u32, quality: f32, max_bytes: usize) -> Result<Vec<u8>, Error> {
    if !screen_recording_trusted() {
        return Err(Error::permission(
            "Screen Recording",
            "System Settings → Privacy & Security → Screen Recording, then QUIT AND REOPEN the app",
        ));
    }
    let image = unsafe { CGDisplayCreateImage(CGMainDisplayID()) };
    if image.is_null() {
        return Err(Error::Driver("screen capture failed (permission or display)".into()));
    }
    let (rgba, width, height) = image_to_rgba(image)?;
    let raw = RawFrame { rgba, width, height, window_id: None };
    let cap = if max_longest == 0 { 1440 } else { max_longest };
    let q = if quality <= 0.0 { 0.78 } else { quality };
    let limit = if max_bytes == 0 { 2 * 1024 * 1024 } else { max_bytes };
    let encoded = crate::driver::encode_model_facing(&raw, cap, q, limit);
    if encoded.bytes.is_empty() {
        return Err(Error::Driver("JPEG encoding produced empty output".into()));
    }
    Ok(encoded.bytes)
}

/// Capture an on-screen rectangle in CoreGraphics global display points and
/// encode it losslessly as PNG in memory (no temporary files or helper processes).
pub fn capture_points_rect_png(x: f64, y: f64, width: f64, height: f64) -> Result<Vec<u8>, Error> {
    if !screen_recording_trusted() {
        return Err(Error::permission(
            "Screen Recording",
            "System Settings → Privacy & Security → Screen Recording, then QUIT AND REOPEN the app",
        ));
    }
    let rect = CGRect {
        origin: CGPoint { x, y },
        size: CGSize { width: width.max(1.0), height: height.max(1.0) },
    };
    // kCGWindowListOptionOnScreenOnly = 1, kCGNullWindowID = 0, kCGWindowImageDefault = 0
    let image = unsafe { CGWindowListCreateImage(rect, 1, 0, 0) };
    if image.is_null() {
        return Err(Error::Driver("region capture failed (permission or display)".into()));
    }
    let (rgba, w, h) = image_to_rgba(image)?;
    encode_rgba_png(&rgba, w, h)
}

/* ── the platform backend ──────────────────────────────────────────────── */

pub struct MacOsPlatform;

impl MacOsPlatform {
    pub fn new() -> Self { Self }

    fn event_source() -> CGEventSourceRef {
        unsafe { CGEventSourceCreate(K_CG_EVENT_SOURCE_STATE_HID_SYSTEM_STATE) }
    }

    fn post(event: CGEventRef) -> Result<(), Error> {
        emit_event(event, K_CG_HID_EVENT_TAP)
    }

    fn keycode_for(key: &str) -> Result<(u16, u64), Error> {
        // A pragmatic key map: named keys + single chars via the standard
        // macOS virtual keycodes. Chords ("cmd+a") set modifier flags.
        let lower = key.to_lowercase();
        let mut flags: u64 = 0;
        let mut base = lower.as_str();
        if base.contains("cmd+") || base.contains("command+") { flags |= 0x100000; }
        if base.contains("shift+") { flags |= 0x020000; }
        if base.contains("alt+") || base.contains("option+") { flags |= 0x080000; }
        if base.contains("ctrl+") || base.contains("control+") { flags |= 0x040000; }
        if let Some((_, last)) = base.rsplit_once('+') { base = last; }
        let code: u16 = match base {
            "return" | "enter" => 36, "tab" => 48, "escape" | "esc" => 53,
            "backspace" | "delete" => 51, "space" => 49,
            "up" => 126, "down" => 125, "left" => 123, "right" => 124,
            "f1" => 122, "f2" => 120, "f3" => 99, "f4" => 118, "f5" => 96,
            "f6" => 97, "f7" => 98, "f8" => 100, "f9" => 101, "f10" => 109,
            "f11" => 103, "f12" => 111,
            s if s.len() == 1 => {
                let c = s.chars().next().unwrap();
                match c {
                    'a' => 0, 's' => 1, 'd' => 2, 'f' => 3, 'h' => 4, 'g' => 5,
                    'z' => 6, 'x' => 7, 'c' => 8, 'v' => 9, 'b' => 11, 'q' => 12,
                    'w' => 13, 'e' => 14, 'r' => 15, 'y' => 16, 't' => 17,
                    '1' => 18, '2' => 19, '3' => 20, '4' => 21, '6' => 22, '5' => 23,
                    '=' => 24, '9' => 25, '7' => 26, '-' => 27, '8' => 28, '0' => 29,
                    ']' => 30, 'o' => 31, 'u' => 32, '[' => 33, 'i' => 34, 'p' => 35,
                    'l' => 37, 'j' => 38, '\'' => 39, 'k' => 40, ';' => 41, '\\' => 42,
                    ',' => 43, '/' => 44, 'n' => 45, 'm' => 46, '.' => 47, '`' => 50,
                    _ => return Err(Error::InvalidArgs(format!("unmapped key '{key}'"))),
                }
            }
            _ => return Err(Error::InvalidArgs(format!("unmapped key '{key}'"))),
        };
        Ok((code, flags))
    }
}

#[async_trait::async_trait]
impl Platform for MacOsPlatform {
    fn accessibility_trusted(&self) -> bool { unsafe { AXIsProcessTrusted() } }
    fn screen_recording_trusted(&self) -> bool { unsafe { CGPreflightScreenCaptureAccess() } }

    async fn capture(&self, region: Option<Region>, window_id: Option<u32>) -> Result<RawFrame, Error> {
        if !self.screen_recording_trusted() {
            return Err(Error::permission(
                "Screen Recording",
                "System Settings → Privacy & Security → Screen Recording, then QUIT AND REOPEN the app",
            ));
        }
        let image = if let Some(wid) = window_id {
            let null_rect = CGRect { origin: CGPoint { x: 0.0, y: 0.0 }, size: CGSize { width: 0.0, height: 0.0 } };
            unsafe { CGWindowListCreateImage(null_rect, 0, wid, 0) }
        } else {
            unsafe { CGDisplayCreateImage(CGMainDisplayID()) }
        };
        if image.is_null() {
            return Err(Error::Driver("screen capture failed (permission or display)".into()));
        }
        let (rgba, w, h) = image_to_rgba(image)?;
        // Crop in display space if a region was given.
        let frame = if let Some(r) = region {
            let x0 = r.x.clamp(0, w as i32) as u32;
            let y0 = r.y.clamp(0, h as i32) as u32;
            let cw = r.width.clamp(1, w as i32 - x0 as i32) as u32;
            let ch = r.height.clamp(1, h as i32 - y0 as i32) as u32;
            let stride = w as usize * 4;
            let mut out = Vec::with_capacity((cw * ch * 4) as usize);
            for row in y0..(y0 + ch) {
                let start = row as usize * stride + x0 as usize * 4;
                out.extend_from_slice(&rgba[start..start + cw as usize * 4]);
            }
            RawFrame { rgba: out, width: cw, height: ch, window_id }
        } else {
            RawFrame { rgba, width: w, height: h, window_id }
        };
        Ok(frame)
    }

    async fn click(&self, x: i32, y: i32, button: MouseButton, count: u32) -> Result<String, Error> {
        click_at(x as f64, y as f64, button, count)?;
        Ok(format!("clicked ({x},{y}) {button:?}×{count}"))
    }

    async fn mouse_move(&self, x: i32, y: i32) -> Result<String, Error> {
        move_cursor(x as f64, y as f64)?;
        Ok(format!("moved to ({x},{y})"))
    }

    async fn type_text(&self, text: &str) -> Result<String, Error> {
        for ch in text.chars() {
            let mut buf = [0u16; 2];
            let encoded = ch.encode_utf16(&mut buf);
            type_utf16_session(encoded)?;
        }
        Ok(format!("typed {} chars", text.chars().count()))
    }

    async fn key(&self, key: &str, action: KeyAction) -> Result<String, Error> {
        let (code, flags) = Self::keycode_for(key)?;
        let (down, up) = match action {
            KeyAction::Press => (true, true),
            KeyAction::Down => (true, false),
            KeyAction::Up => (false, true),
        };
        if down { key_raw(code, true, flags)?; }
        if up { key_raw(code, false, flags)?; }
        Ok(format!("key {key} {action:?}"))
    }

    async fn scroll(&self, x: i32, y: i32, dx: i32, dy: i32) -> Result<String, Error> {
        let _ = self.mouse_move(x, y).await;
        let e = unsafe { CGEventCreateScrollWheelEvent(std::ptr::null(), 1, 2, dy, dx as libc::c_int) };
        Self::post(e)?;
        Ok(format!("scrolled ({dx},{dy}) at ({x},{y})"))
    }

    async fn drag(&self, x1: i32, y1: i32, x2: i32, y2: i32, steps: u32) -> Result<String, Error> {
        let start = CGPoint { x: x1 as f64, y: y1 as f64 };
        let d = unsafe { CGEventCreateMouseEvent(std::ptr::null(), CGEventType::LeftMouseDown, start, 0) };
        Self::post(d)?;
        let n = steps.max(2);
        for i in 1..=n {
            let t = i as f64 / n as f64;
            let x = x1 as f64 + (x2 - x1) as f64 * t;
            let y = y1 as f64 + (y2 - y1) as f64 * t;
            let m = unsafe { CGEventCreateMouseEvent(std::ptr::null(), CGEventType::LeftMouseDragged, CGPoint { x, y }, 0) };
            Self::post(m)?;
            std::thread::sleep(std::time::Duration::from_millis(8));
        }
        let u = unsafe { CGEventCreateMouseEvent(std::ptr::null(), CGEventType::LeftMouseUp, CGPoint { x: x2 as f64, y: y2 as f64 }, 0) };
        Self::post(u)?;
        Ok(format!("dragged ({x1},{y1})→({x2},{y2})"))
    }

    async fn list_windows(&self, limit: i64, offset: i64, include_hidden: bool) -> Result<serde_json::Value, Error> {
        if !self.screen_recording_trusted() {
            return Err(Error::permission("Screen Recording", "System Settings → Privacy & Security → Screen Recording"));
        }
        const K_ON_SCREEN: u32 = 1 | 16;
        const K_ALL: u32 = 0;
        let arr = unsafe { CGWindowListCopyWindowInfo(if include_hidden { K_ALL } else { K_ON_SCREEN }, 0) };
        if arr.is_null() {
            return Err(Error::Driver("CGWindowListCopyWindowInfo null".into()));
        }
        let n = unsafe { CFArrayGetCount(arr) };
        let k_id = cfstr("kCGWindowNumber");
        let k_pid = cfstr("kCGWindowOwnerPID");
        let k_name = cfstr("kCGWindowName");
        let k_layer = cfstr("kCGWindowLayer");
        let mut out = Vec::new();
        for i in 0..n {
            let dict = unsafe { CFArrayGetValueAtIndex(arr, i) };
            if dict.is_null() { continue; }
            let mut id: i64 = 0;
            let mut pid: i64 = 0;
            let mut layer: i64 = 0;
            unsafe {
                let v = CFDictionaryGetValue(dict, k_id);
                if !v.is_null() { CFNumberGetValue(v, 13, &mut id as *mut i64 as *mut c_void); }
                let v = CFDictionaryGetValue(dict, k_pid);
                if !v.is_null() { CFNumberGetValue(v, 13, &mut pid as *mut i64 as *mut c_void); }
                let v = CFDictionaryGetValue(dict, k_layer);
                if !v.is_null() { CFNumberGetValue(v, 13, &mut layer as *mut i64 as *mut c_void); }
            }
            let name = unsafe {
                let v = CFDictionaryGetValue(dict, k_name);
                if v.is_null() { String::new() } else {
                    let len = CFStringGetLength(v) as isize;
                    let mut buf = vec![0u8; (len * 4 + 8) as usize];
                    if CFStringGetCString(v, buf.as_mut_ptr(), buf.len() as isize, 0x08000100) {
                        let c = std::ffi::CStr::from_ptr(buf.as_ptr() as *const i8);
                        c.to_string_lossy().into_owned()
                    } else { String::new() }
                }
            };
            out.push(serde_json::json!({ "id": id, "pid": pid, "name": name, "layer": layer }));
        }
        unsafe {
            CFRelease(arr);
            CFRelease(k_id); CFRelease(k_pid); CFRelease(k_name); CFRelease(k_layer);
        }
        let total = out.len() as i64;
        let page: Vec<_> = out.into_iter().skip(offset.max(0) as usize).take(limit.clamp(1, 200) as usize).collect();
        Ok(serde_json::json!({ "windows": page, "total": total, "offset": offset, "limit": limit }))
    }

    async fn scan_elements(&self, _window_id: Option<u32>, _limit: i64, _offset: i64) -> Result<serde_json::Value, Error> {
        // AX tree walking requires the AXUIElement ObjC bridge; kept minimal
        // in the standalone SDK. Returns an empty set with a note so the
        // host knows grounding is unavailable rather than crashing.
        Ok(serde_json::json!({ "elements": [], "note": "scan_elements is not yet implemented in the standalone SDK" }))
    }

    async fn ocr(&self, frame: &RawFrame) -> Result<String, Error> {
        // Vision VNRecognizeTextRequest over the frame's RGBA pixels.
        // Bridge: build a CGImage and run the request synchronously.
        let rgba = &frame.rgba;
        let (w, h) = (frame.width, frame.height);
        extern "C" {
            fn CGDataProviderCreateWithData(info: *mut c_void, data: *const c_void, size: usize, release: *const c_void) -> *mut c_void;
            fn CGImageCreate(
                width: usize, height: usize, bits_per_component: usize, bits_per_pixel: usize,
                bytes_per_row: usize, space: *const c_void, bitmap_info: u32,
                provider: *const c_void, decode: *const f64, should_interpolate: bool, intent: i32,
            ) -> CGImageRef;
            fn CGColorSpaceCreateWithName(name: CFTypeRef) -> *mut c_void;
        }
        let provider = unsafe { CGDataProviderCreateWithData(std::ptr::null_mut(), rgba.as_ptr() as *const c_void, rgba.len(), std::ptr::null()) };
        if provider.is_null() { return Err(Error::Driver("ocr: provider create failed".into())); }
        let srgb_name = cfstr("kCGColorSpaceSRGB");
        let srgb = unsafe { CGColorSpaceCreateWithName(srgb_name) };
        let cg = unsafe { CGImageCreate(w as usize, h as usize, 8, 32, (w * 4) as usize, srgb, 0x0002, provider, std::ptr::null(), false, 0) };
        unsafe { CFRelease(provider); if !srgb.is_null() { CFRelease(srgb); } CFRelease(srgb_name); };
        if cg.is_null() { return Err(Error::Driver("ocr: CGImageCreate failed".into())); }
        let text = crate::macos_ocr::ocr_cgimage(cg).unwrap_or_default();
        unsafe { CFRelease(cg) };
        Ok(text)
    }

    async fn set_value(&self, _value: &str, _x: Option<i32>, _y: Option<i32>, _window_id: Option<u32>, _desc: Option<&str>) -> Result<String, Error> {
        Err(Error::Driver("set_value is not yet implemented in the standalone SDK".into()))
    }

    async fn list_apps(&self) -> Result<serde_json::Value, Error> {
        crate::macos_apps::list_apps()
    }
    async fn activate_app(&self, target: &str) -> Result<String, Error> {
        crate::macos_apps::activate_app(target)
    }
    async fn open_app(&self, app: &str) -> Result<String, Error> {
        crate::macos_apps::open_app(app)
    }
    async fn terminate_app(&self, target: &str, force: bool) -> Result<String, Error> {
        crate::macos_apps::terminate_app(target, force)
    }
    async fn focused_app(&self) -> Result<serde_json::Value, Error> {
        crate::macos_apps::focused_app()
    }
}
