//! A minimal PNG dimension reader. Replace these callbacks for your format.

// @locus component: photo

use std::ffi::c_char;

use crate::abi::{DecoderV1, MALFORMED, OK, UNSUPPORTED};

pub type Methods = DecoderV1;
pub const METHODS: Methods = Methods {
    format: Some(format),
    decode: Some(decode),
};

extern "C" fn format() -> *const c_char {
    c"png".as_ptr()
}

unsafe extern "C" fn decode(
    input: *const u8,
    len: usize,
    width: *mut u32,
    height: *mut u32,
) -> i32 {
    // SAFETY: The host provides a readable slice for the duration of this call.
    let bytes = unsafe { std::slice::from_raw_parts(input, len) };
    let Some(png) = bytes.strip_prefix(b"\x89PNG\r\n\x1a\n") else {
        return UNSUPPORTED;
    };
    // The first PNG chunk must be a 13-byte IHDR. Read its dimensions only.
    let Some(header) = png.strip_prefix(b"\0\0\0\rIHDR") else {
        return MALFORMED;
    };
    let Some((w, h)) = dimensions(header) else {
        return MALFORMED;
    };
    // SAFETY: The host provides two distinct writable outputs for this call.
    unsafe {
        width.write(w);
        height.write(h);
    }
    OK
}

fn dimensions(header: &[u8]) -> Option<(u32, u32)> {
    let data = header.get(..13)?;
    let width = u32::from_be_bytes(data[..4].try_into().ok()?);
    let height = u32::from_be_bytes(data[4..8].try_into().ok()?);
    let valid = 1..=0x7fff_ffff;
    (valid.contains(&width) && valid.contains(&height)).then_some((width, height))
}
