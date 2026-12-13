//! The common prefix of each application's C-compatible plugin table.
//!
//! Export `modkit_plugin_v1` with the signature [`Entry`]. The complete table,
//! its strings and its callbacks must remain valid until the library unloads.
//! Each side owns its allocations. Callbacks must be safe to run concurrently
//! and must never unwind across the interface.

// @locus component: native_abi

use std::ffi::{CStr, c_char};

/// Version of the loader contract, independent of the application interface.
pub const ABI_VERSION: u32 = 1;

/// Entry point returning the beginning of a static [`Export`] table.
pub type Entry = unsafe extern "C" fn() -> *const Header;

/// Fixed prefix readable before the loader knows the rest of the table.
#[repr(C)]
pub struct Header {
    /// Loader contract implemented by this library.
    pub abi: u32,
    /// Total table size in bytes, including this header.
    pub size: usize,
}

#[repr(C)]
pub(crate) struct Metadata {
    header: Header,
    pub(crate) id: *const c_char,
    pub(crate) interface: *const c_char,
}

/// Library-owned export. Use a `#[repr(C)]` function table for `T`.
///
/// The layout is [`Header`], two pointers to NUL-terminated UTF-8 strings
/// (plugin ID and interface ID), then the application table with C alignment.
#[repr(C)]
pub struct Export<T> {
    metadata: Metadata,
    pub(crate) methods: T,
}

// SAFETY: The private string pointers always refer to immutable static C
// strings supplied to new. Sharing the remaining fields only requires T: Sync.
unsafe impl<T: Sync> Sync for Export<T> {}

impl<T> Export<T> {
    /// Describe this plugin using strings and functions owned by the library.
    pub const fn new(id: &'static CStr, interface: &'static CStr, methods: T) -> Self {
        Self {
            metadata: Metadata {
                header: Header {
                    abi: ABI_VERSION,
                    size: size_of::<Self>(),
                },
                id: id.as_ptr(),
                interface: interface.as_ptr(),
            },
            methods,
        }
    }

    /// Return the table's address for the exported entry point.
    pub const fn header(&'static self) -> *const Header {
        std::ptr::from_ref(self).cast()
    }
}
