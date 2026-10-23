//! OCR via the Vision framework (`VNRecognizeTextRequest`), bridged over a
//! CGImage. Minimal FFI: Vision is ObjC, so we go through the Objective-C
//! runtime directly (`objc_msgSend`) rather than an objc crate, keeping the
//! SDK dependency-free.

#![cfg(target_os = "macos")]
#![allow(non_snake_case, non_upper_case_globals, non_camel_case_types, dead_code)]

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

// Typed msgSend shims (the variadic `objc_msgSend` can't be called directly
// with a signature; cast to the right fn pointer).
unsafe fn msg0(obj: id, sel: SEL) -> id {
    let f: unsafe extern "C" fn(id, SEL) -> id = std::mem::transmute(objc_msgSend as *const c_void);
    f(obj, sel)
}
unsafe fn msg1(obj: id, sel: SEL, a: id) -> id {
    let f: unsafe extern "C" fn(id, SEL, id) -> id = std::mem::transmute(objc_msgSend as *const c_void);
    f(obj, sel, a)
}

fn sel(name: &str) -> SEL {
    let c = std::ffi::CString::new(name).unwrap();
    unsafe { sel_registerName(c.as_ptr()) }
}
fn cls(name: &str) -> id {
    let c = std::ffi::CString::new(name).unwrap();
    unsafe { objc_getClass(c.as_ptr()) as id }
}
fn nsstring(s: &str) -> id {
    let c = std::ffi::CString::new(s).unwrap();
    unsafe { msg1(msg0(cls("NSString"), sel("alloc")), sel("initWithUTF8String:"), c.as_ptr() as id) }
}

/// Run Vision OCR over a CGImage; returns newline-joined recognized text
/// (empty string when nothing is recognized). Never fails hard — OCR is a
/// grounding aid, not an action, so a miss returns "".
pub fn ocr_cgimage(cgimage: *mut c_void) -> Result<String, Error> {
    unsafe {
        // VNImageRequestHandler alloc initWithCGImage:options:
        let handler_cls = cls("VNImageRequestHandler");
        if handler_cls.is_null() {
            return Ok(String::new());
        }
        let handler = msg1(
            msg1(msg0(handler_cls, sel("alloc")), sel("initWithCGImage:"), cgimage),
            sel("initWithCGImage:options:"),
            std::ptr::null_mut(),
        );
        if handler.is_null() {
            return Ok(String::new());
        }
        // VNRecognizeTextRequest new
        let req = msg0(cls("VNRecognizeTextRequest"), sel("new"));
        if req.is_null() {
            return Ok(String::new());
        }
        // NSArray arrayWithObject:request
        let arr = msg1(cls("NSArray"), sel("arrayWithObject:"), req);
        // [handler performRequests:arr error:nil]
        let mut err: id = std::ptr::null_mut();
        let perform: unsafe extern "C" fn(id, SEL, id, *mut id) -> bool =
            std::mem::transmute(objc_msgSend as *const c_void);
        let ok = perform(handler, sel("performRequests:error:"), arr, &mut err);
        if !ok {
            return Ok(String::new());
        }
        // request.results → NSArray of VNRecognizedTextObservation
        let results = msg0(req, sel("results"));
        if results.is_null() {
            return Ok(String::new());
        }
        let count: usize = {
            let f: unsafe extern "C" fn(id, SEL) -> usize = std::mem::transmute(objc_msgSend as *const c_void);
            f(results, sel("count"))
        };
        let mut lines = Vec::new();
        for i in 0..count {
            let obs = msg1(results, sel("objectAtIndex:"), i as id);
            if obs.is_null() { continue; }
            let candidates = msg1(obs, sel("topCandidates:"), 1 as id);
            if candidates.is_null() { continue; }
            let n: usize = {
                let f: unsafe extern "C" fn(id, SEL) -> usize = std::mem::transmute(objc_msgSend as *const c_void);
                f(candidates, sel("count"))
            };
            if n == 0 { continue; }
            let cand = msg1(candidates, sel("objectAtIndex:"), 0 as id);
            let ns = msg0(cand, sel("string"));
            if ns.is_null() { continue; }
            let cstr: *const i8 = {
                let f: unsafe extern "C" fn(id, SEL) -> *const i8 = std::mem::transmute(objc_msgSend as *const c_void);
                f(ns, sel("UTF8String"))
            };
            if !cstr.is_null() {
                lines.push(std::ffi::CStr::from_ptr(cstr).to_string_lossy().into_owned());
            }
        }
        Ok(lines.join("\n"))
    }
}
