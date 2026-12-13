//! A separately built photo plugin that reads GIF logical screen dimensions.

// @locus component: gif_plugin
// @locus implements: native_abi
// @locus depends: photo

#[path = "../../decoder.rs"]
mod decoder;

use std::ffi::c_char;

use decoder::{DecoderV1, INTERFACE, MALFORMED, OK, UNSUPPORTED};
use modkit_native::abi::{Export, Header};

static PLUGIN: Export<DecoderV1> = Export::new(
    c"decoder-gif",
    INTERFACE,
    DecoderV1 {
        format: Some(format),
        decode: Some(decode),
    },
);

/// Return the library-owned table for Modkit's v1 loader.
// SAFETY: This is the library's only export with the v1 entry name and signature.
#[unsafe(no_mangle)]
pub extern "C" fn modkit_plugin_v1() -> *const Header {
    PLUGIN.header()
}

extern "C" fn format() -> *const c_char {
    c"gif".as_ptr()
}

unsafe extern "C" fn decode(
    input: *const u8,
    len: usize,
    width: *mut u32,
    height: *mut u32,
) -> i32 {
    // SAFETY: The photo contract supplies a readable slice for this call.
    let bytes = unsafe { std::slice::from_raw_parts(input, len) };
    if !bytes.starts_with(b"GIF") {
        return UNSUPPORTED;
    }
    // The logical screen descriptor follows the six-byte signature and
    // version. Its first two little-endian fields describe the whole canvas.
    if bytes.len() < 13 || !(bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a")) {
        return MALFORMED;
    }
    let w = u16::from_le_bytes([bytes[6], bytes[7]]);
    let h = u16::from_le_bytes([bytes[8], bytes[9]]);
    if w == 0 || h == 0 {
        return MALFORMED;
    }
    // SAFETY: The host provides two distinct writable u32s for this call.
    unsafe {
        width.write(u32::from(w));
        height.write(u32::from(h));
    }
    OK
}
