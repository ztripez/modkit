//! The local sidecar format shared by discovery and authoring tools.

// @locus component: native_manifest

use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

/// Metadata for one native plugin, independent of how it was distributed.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    /// Exact ID used for registration and selection.
    pub id: String,
    /// Informational version of the plugin itself.
    pub version: String,
    /// Prerequisite IDs in installation traversal order.
    #[serde(default)]
    pub requires: Vec<String>,
    /// Filename relative to the sidecar's directory.
    pub library: String,
    /// Version of the native entry contract.
    pub abi: u32,
    /// Application-defined interface implemented by the plugin.
    pub interface: String,
}

impl Manifest {
    /// Read and validate a sidecar without opening the library.
    ///
    /// # Errors
    ///
    /// Returns an error for malformed TOML, unknown fields or invalid metadata.
    pub fn from_toml(text: &str) -> io::Result<Self> {
        let manifest: Self = toml::from_str(text)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        manifest.validate()?;
        Ok(manifest)
    }

    /// Check the local filename independently of ABI or interface compatibility.
    ///
    /// # Errors
    ///
    /// The library must be a single UTF-8 filename beside the manifest.
    pub fn validate(&self) -> io::Result<()> {
        let path = Path::new(&self.library);
        if path.file_name() != Some(path.as_os_str()) || self.library.contains(['\\', '\0']) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "library must be a filename next to the manifest",
            ));
        }
        Ok(())
    }

    /// Encode a validated sidecar.
    ///
    /// # Errors
    ///
    /// Returns an error if validation or TOML serialization fails.
    pub fn to_toml(&self) -> io::Result<String> {
        self.validate()?;
        toml::to_string(self).map_err(io::Error::other)
    }
}
