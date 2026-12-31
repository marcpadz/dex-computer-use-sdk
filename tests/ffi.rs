//! C-ABI integration tests — exercises the exported `extern "C"` surface
//! without synthesizing real mouse/keyboard input on the host desktop.

#![cfg(feature = "ffi")]

use std::ffi::{CStr, CString};

use dex_computer_use::ffi::*;

unsafe fn take_string(ptr: *mut std::ffi::c_char) -> String {
    assert!(!ptr.is_null(), "expected non-null C string");
    let s = CStr::from_ptr(ptr).to_string_lossy().into_owned();
    dex_cu_free_string(ptr);
    s
}

#[test]
fn abi_version_and_lifecycle_roundtrip() {
    assert_eq!(dex_cu_abi_version(), DEX_CU_ABI_VERSION);

    unsafe {
        let handle = dex_cu_create(1440, 0.78, 512 * 1024);
        assert!(!handle.is_null());

        let health: serde_json::Value =
            serde_json::from_str(&take_string(dex_cu_health_json(handle))).unwrap();
        assert_eq!(health["state"], "idle");
        assert_eq!(health["ready"], false);

        let schema: serde_json::Value =
            serde_json::from_str(&take_string(dex_cu_tool_schema_json(handle))).unwrap();
        let arr = schema.as_array().expect("schema array");
        assert_eq!(arr.len(), dex_computer_use::action::ACTION_NAMES.len());

        // Executing before start() must return a structured not_running error.
        let action = CString::new("computer-use_wait").unwrap();
        let args = CString::new(r#"{"seconds":0.0}"#).unwrap();
        let resp: serde_json::Value =
            serde_json::from_str(&take_string(dex_cu_execute_json(handle, action.as_ptr(), args.as_ptr())))
                .unwrap();
        assert_eq!(resp["ok"], false);
        assert_eq!(resp["kind"], "not_running");

        dex_cu_shutdown(handle);
        let after: serde_json::Value =
            serde_json::from_str(&take_string(dex_cu_health_json(handle))).unwrap();
        assert_eq!(after["state"], "stopped");

        dex_cu_destroy(handle);
    }
}

#[test]
fn null_pointer_safety() {
    unsafe {
        assert_eq!(dex_cu_start(std::ptr::null_mut()), DEX_CU_ERR_NULL);
        assert!(dex_cu_health_json(std::ptr::null_mut()).is_null());
        assert!(dex_cu_tool_schema_json(std::ptr::null_mut()).is_null());
        dex_cu_shutdown(std::ptr::null_mut());
        dex_cu_destroy(std::ptr::null_mut());
        dex_cu_free_string(std::ptr::null_mut());
        dex_cu_free_bytes(std::ptr::null_mut(), 0);

        let mut x = 0.0;
        assert_eq!(
            dex_cu_mac_cursor_position(&mut x, std::ptr::null_mut()),
            DEX_CU_ERR_NULL
        );
        assert_eq!(
            dex_cu_mac_type_utf16(std::ptr::null(), 1),
            DEX_CU_ERR_NULL
        );
        assert_eq!(dex_cu_mac_type_utf16(std::ptr::null(), 0), DEX_CU_OK);
    }
}

#[cfg(target_os = "macos")]
#[test]
fn macos_read_only_primitives_succeed() {
    unsafe {
        let (mut x, mut y, mut w, mut h) = (0.0, 0.0, 0.0, 0.0);
        assert_eq!(dex_cu_mac_display_bounds(&mut x, &mut y, &mut w, &mut h), DEX_CU_OK);
        assert!(w > 0.0 && h > 0.0, "expected positive display dimensions, got {w}x{h}");

        let (mut cx, mut cy) = (0.0, 0.0);
        assert_eq!(dex_cu_mac_cursor_position(&mut cx, &mut cy), DEX_CU_OK);
        assert!(cx.is_finite() && cy.is_finite());

        // Event counters & input-guard queries must not crash.
        let _ = dex_cu_mac_typing();
        let _ = dex_cu_mac_pressing();
        let _ = dex_cu_mac_clicks();
        let _ = dex_cu_mac_strokes();

        // Frontmost app JSON (may be null in headless sessions, valid JSON otherwise).
        let ptr = dex_cu_mac_front_app_json();
        if !ptr.is_null() {
            let v: serde_json::Value = serde_json::from_str(&take_string(ptr)).unwrap();
            assert!(v["pid"].is_i64());
            assert!(v["name"].is_string());
            assert!(v["id"].is_string());
            assert!(v["file"].is_string());
        }
    }
}
