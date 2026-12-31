//! App lifecycle (list / activate / open / terminate / focused) via
//! NSWorkspace over the Objective-C runtime — no objc crate, direct
//! `objc_msgSend`.

#![cfg(target_os = "macos")]
#![allow(non_snake_case, non_camel_case_types, dead_code)]

use std::ffi::c_void;

use crate::error::Error;

type id = *mut c_void;
type SEL = *const c_void;

#[link(name = "objc", kind = "dylib")]
extern "C" {
    fn objc_getClass(name: *const i8) -> id;
    fn sel_registerName(name: *const i8) -> SEL;
    fn objc_msgSend();
}

unsafe fn msg0(obj: id, sel: SEL) -> id {
    let f: unsafe extern "C" fn(id, SEL) -> id = std::mem::transmute(objc_msgSend as *const c_void);
    f(obj, sel)
}
unsafe fn msg1(obj: id, sel: SEL, a: id) -> id {
    let f: unsafe extern "C" fn(id, SEL, id) -> id = std::mem::transmute(objc_msgSend as *const c_void);
    f(obj, sel, a)
}
unsafe fn msg2(obj: id, sel: SEL, a: id, b: u64) -> id {
    let f: unsafe extern "C" fn(id, SEL, id, u64) -> id = std::mem::transmute(objc_msgSend as *const c_void);
    f(obj, sel, a, b)
}

fn sel(name: &str) -> SEL { unsafe { sel_registerName(std::ffi::CString::new(name).unwrap().as_ptr()) } }
fn cls(name: &str) -> id { unsafe { objc_getClass(std::ffi::CString::new(name).unwrap().as_ptr()) } }
fn nsstring(s: &str) -> id {
    let c = std::ffi::CString::new(s).unwrap();
    unsafe { msg1(msg0(cls("NSString"), sel("alloc")), sel("initWithUTF8String:"), c.as_ptr() as id) }
}
fn to_string(ns: id) -> String {
    if ns.is_null() { return String::new(); }
    unsafe {
        let f: unsafe extern "C" fn(id, SEL) -> *const i8 = std::mem::transmute(objc_msgSend as *const c_void);
        let c = f(ns, sel("UTF8String"));
        if c.is_null() { String::new() } else { std::ffi::CStr::from_ptr(c).to_string_lossy().into_owned() }
    }
}
fn workspace() -> id { unsafe { msg0(cls("NSWorkspace"), sel("sharedWorkspace")) } }

fn running_apps() -> Vec<(i64, String, String, id)> {
    // Returns (pid, bundleId, name, NSRunningApplication ref)
    let apps = unsafe { msg0(workspace(), sel("runningApplications")) };
    if apps.is_null() { return Vec::new(); }
    let count: usize = unsafe {
        let f: unsafe extern "C" fn(id, SEL) -> usize = std::mem::transmute(objc_msgSend as *const c_void);
        f(apps, sel("count"))
    };
    let mut out = Vec::new();
    for i in 0..count {
        let app = unsafe { msg1(apps, sel("objectAtIndex:"), i as id) };
        if app.is_null() { continue; }
        let pid: i64 = unsafe {
            let f: unsafe extern "C" fn(id, SEL) -> i32 = std::mem::transmute(objc_msgSend as *const c_void);
            f(app, sel("processIdentifier")) as i64
        };
        let bundle = to_string(unsafe { msg0(app, sel("bundleIdentifier")) });
        let name = to_string(unsafe { msg0(app, sel("localizedName")) });
        out.push((pid, bundle, name, app));
    }
    out
}

/// Resolve a target string (pid digits / bundle id / name substring) to one
/// running app. Errors list candidates when ambiguous.
fn resolve(target: &str) -> Result<id, Error> {
    let apps = running_apps();
    let t = target.trim();
    let by_pid = t.parse::<i64>().ok();
    let matches: Vec<_> = apps
        .iter()
        .filter(|(pid, bundle, name, _)| {
            if let Some(p) = by_pid { return *pid == p; }
            if !bundle.is_empty() && bundle.eq_ignore_ascii_case(t) { return true; }
            !name.is_empty() && name.to_lowercase().contains(&t.to_lowercase())
        })
        .collect();
    match matches.len() {
        1 => Ok(matches[0].3),
        0 => Err(Error::Driver(format!("no running app matches '{target}'"))),
        _ => Err(Error::Driver(format!(
            "'{target}' is ambiguous: {}",
            matches.iter().map(|(p, _, n, _)| format!("{n} (pid {p})")).collect::<Vec<_>>().join(", ")
        ))),
    }
}

pub fn list_apps() -> Result<serde_json::Value, Error> {
    let apps = running_apps()
        .into_iter()
        .map(|(pid, bundle, name, _)| serde_json::json!({ "pid": pid, "bundle_id": bundle, "name": name }))
        .collect::<Vec<_>>();
    Ok(serde_json::json!({ "apps": apps, "count": apps.len() }))
}

pub fn activate_app(target: &str) -> Result<String, Error> {
    let app = resolve(target)?;
    let ok: bool = unsafe {
        let f: unsafe extern "C" fn(id, SEL, u64) -> bool = std::mem::transmute(objc_msgSend as *const c_void);
        f(app, sel("activateWithOptions:"), 1 << 1) // NSApplicationActivateIgnoringOtherApps
    };
    if ok { Ok(format!("activated '{target}'")) } else { Err(Error::Driver(format!("failed to activate '{target}'"))) }
}

pub fn open_app(app: &str) -> Result<String, Error> {
    // openApplicationAtURL:configuration:completionHandler: needs a URL;
    // resolve name/path/bundle-id to a file URL via URLForApplication... or
    // absolute path.
    let url = if app.ends_with(".app") || app.starts_with('/') {
        unsafe { msg1(cls("NSURL"), sel("fileURLWithPath:"), nsstring(app)) }
    } else {
        let bundle_url = unsafe { msg1(workspace(), sel("URLForApplicationWithBundleIdentifier:"), nsstring(app)) };
        if !bundle_url.is_null() {
            bundle_url
        } else {
            // Try as an app name under /Applications.
            let path = format!("/Applications/{app}.app");
            unsafe { msg1(cls("NSURL"), sel("fileURLWithPath:"), nsstring(&path)) }
        }
    };
    if url.is_null() {
        return Err(Error::Driver(format!("could not resolve app '{app}'")));
    }
    let config_cls = cls("NSWorkspaceOpenConfiguration");
    let config = unsafe { msg0(config_cls, sel("configuration")) };
    unsafe {
        msg2(workspace(), sel("openApplicationAtURL:configuration:completionHandler:"), url, config as u64);
    }
    Ok(format!("opened '{app}'"))
}

pub fn terminate_app(target: &str, force: bool) -> Result<String, Error> {
    let app = resolve(target)?;
    let ok: bool = unsafe {
        let f: unsafe extern "C" fn(id, SEL) -> bool = std::mem::transmute(objc_msgSend as *const c_void);
        f(app, sel(if force { "forceTerminate" } else { "terminate" }))
    };
    if ok { Ok(format!("terminated '{target}'")) } else { Err(Error::Driver(format!("failed to terminate '{target}'"))) }
}

pub fn focused_app() -> Result<serde_json::Value, Error> {
    let app = unsafe { msg0(workspace(), sel("frontmostApplication")) };
    if app.is_null() {
        return Err(Error::Driver("no frontmost application".into()));
    }
    let pid: i64 = unsafe {
        let f: unsafe extern "C" fn(id, SEL) -> i32 = std::mem::transmute(objc_msgSend as *const c_void);
        f(app, sel("processIdentifier")) as i64
    };
    Ok(serde_json::json!({
        "pid": pid,
        "bundle_id": to_string(unsafe { msg0(app, sel("bundleIdentifier")) }),
        "name": to_string(unsafe { msg0(app, sel("localizedName")) }),
    }))
}

/// Frontmost application details in the shape OpenSky's `frontApp()` expects:
/// `{ id, name, file, pid }`, or `None` if no frontmost app is reported.
pub fn focused_app_detail() -> Option<serde_json::Value> {
    let app = unsafe { msg0(workspace(), sel("frontmostApplication")) };
    if app.is_null() {
        return None;
    }
    let pid: i32 = unsafe {
        let f: unsafe extern "C" fn(id, SEL) -> i32 = std::mem::transmute(objc_msgSend as *const c_void);
        f(app, sel("processIdentifier"))
    };
    let bundle_url = unsafe { msg0(app, sel("bundleURL")) };
    let file = if bundle_url.is_null() {
        String::new()
    } else {
        to_string(unsafe { msg0(bundle_url, sel("lastPathComponent")) })
    };
    Some(serde_json::json!({
        "id": to_string(unsafe { msg0(app, sel("bundleIdentifier")) }),
        "name": to_string(unsafe { msg0(app, sel("localizedName")) }),
        "file": file,
        "pid": pid,
    }))
}
