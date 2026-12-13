//! Photo's application interface, compiled into both the host and the plugin.

// @locus component: photo

use std::ffi::{CStr, c_char};

pub const INTERFACE: &CStr = c"photo.decoder.v1";

pub const OK: i32 = 0;
pub const UNSUPPORTED: i32 = 1;
pub const MALFORMED: i32 = 2;

/// Borrow the input for this call only. On success write both dimensions to
/// distinct, aligned caller-owned outputs. Never retain or free any pointer.
pub type Decode = unsafe extern "C" fn(*const u8, usize, *mut u32, *mut u32) -> i32;

/// Both callbacks are required, thread-safe and must never unwind. The format
/// name is a UTF-8 C string valid until unload. Nullable slots let the host
/// report a missing method during preparation.
#[derive(Clone, Copy)]
#[repr(C)]
pub struct DecoderV1 {
    pub format: Option<unsafe extern "C" fn() -> *const c_char>,
    pub decode: Option<Decode>,
}
