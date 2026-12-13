//! Discover local plugin manifests and load selected, trusted shared libraries.
//!
//! The default `host` feature provides discovery and registration. Plugin authors
//! can disable default features to use just the C interface in [`abi`].
//! Tools can enable `manifest` alone to exchange sidecars without loading code.
//! Loading a library executes code with the host's privileges, potentially
//! before the loader can inspect the plugin's entry point.

// @locus component: native_loader
// @locus depends: native_abi

pub mod abi;
#[cfg(feature = "manifest")]
pub mod manifest;

#[cfg(feature = "host")]
mod loader;
#[cfg(feature = "host")]
pub use loader::{Loaded, NativePlugin, discover};
