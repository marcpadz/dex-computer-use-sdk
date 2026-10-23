//! Link the macOS frameworks the FFI backend uses. No-op off macOS.

fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    for fw in [
        "CoreFoundation",
        "CoreGraphics",
        "ApplicationServices", // AXIsProcessTrusted, CGEvent*
        "ImageIO",             // CGImageDestination*
        "Vision",              // VNRecognizeTextRequest (linked for OCR)
        "AppKit",              // NSWorkspace (app lifecycle)
    ] {
        println!("cargo:rustc-link-lib=framework={fw}");
    }
    println!("cargo:rustc-link-lib=dylib=objc");
}
