#![doc = include_str!("../README.md")]

// @locus component: plugin_oci

use std::io;
use std::path::Path;

use rustix::fs::{CWD, RenameFlags, renameat_with};

mod oci;

pub use oci::{PackOptions, PackedPlugin, UnpackOptions, UnpackedPlugin, pack, unpack};
#[cfg(feature = "clap")]
pub use oci::{PackOptions as PackArgs, UnpackOptions as UnpackArgs};

// @locus component: plugin_scaffold

mod scaffold;

#[cfg(feature = "clap")]
pub use scaffold::ScaffoldOptions as NewArgs;
pub use scaffold::{RustPluginTemplate, ScaffoldOptions, ScaffoldedPlugin, scaffold};

// Build beside the final path. NOREPLACE also protects an empty directory
// that another process might create while the files are being written.
fn publish_directory<T>(out: &Path, write: impl FnOnce(&Path) -> io::Result<T>) -> io::Result<T> {
    let parent = out.parent().ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidInput, "expected a new directory name")
    })?;
    let staging = tempfile::tempdir_in(parent).map_err(|error| at(out, error))?;
    let value = write(staging.path())?;
    renameat_with(CWD, staging.path(), CWD, out, RenameFlags::NOREPLACE)
        .map_err(|error| at(out, error))?;
    let _ = staging.keep();
    Ok(value)
}

fn at(path: &Path, error: impl Into<io::Error>) -> io::Error {
    let error = error.into();
    io::Error::new(error.kind(), format!("{}: {error}", path.display()))
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}
