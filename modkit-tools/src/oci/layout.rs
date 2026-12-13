// @locus component: plugin_oci

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Read};
use std::os::fd::AsFd;
use std::path::Path;

use rustix::fs::{Mode, OFlags, openat};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{at, invalid};

pub const VERSION: &str = "1.0.0";
pub const REF: &str = "org.opencontainers.image.ref.name";
pub const TITLE: &str = "org.opencontainers.image.title";
pub const IMAGE: &str = "application/vnd.oci.image.manifest.v1+json";
pub const PLUGIN: &str = "application/vnd.modkit.plugin.v1";
pub const CONFIG: &str = "application/vnd.modkit.plugin.config.v1+json";
pub const SIDECAR: &str = "application/vnd.modkit.plugin.manifest.v1+toml";
pub const LIBRARY: &str = "application/vnd.modkit.plugin.library.v1";

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Layout {
    pub image_layout_version: String,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Index {
    pub schema_version: u32,
    pub manifests: Vec<Descriptor>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Image {
    pub schema_version: u32,
    pub media_type: String,
    pub artifact_type: String,
    pub config: Descriptor,
    pub layers: Vec<Descriptor>,
}

#[derive(Serialize, Deserialize)]
pub struct Config {
    pub target: String,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Descriptor {
    pub media_type: String,
    pub digest: String,
    size: u64,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    annotations: BTreeMap<String, String>,
}

impl Descriptor {
    pub fn write(dir: &Path, media_type: &str, data: &[u8]) -> io::Result<Self> {
        let hash = format!("{:x}", Sha256::digest(data));
        let path = dir.join(&hash);
        fs::write(&path, data).map_err(|error| at(&path, error))?;
        Ok(Self {
            media_type: media_type.to_owned(),
            digest: format!("sha256:{hash}"),
            size: data.len() as u64,
            annotations: BTreeMap::new(),
        })
    }

    pub fn annotate(mut self, key: &str, value: &str) -> Self {
        self.annotations.insert(key.to_owned(), value.to_owned());
        self
    }

    pub fn annotation(&self, key: &str) -> Option<&str> {
        self.annotations.get(key).map(String::as_str)
    }

    pub fn read(&self, dir: &File) -> io::Result<Vec<u8>> {
        // Only a validated hex filename can be resolved beneath blobs/sha256.
        let hash = self
            .digest
            .strip_prefix("sha256:")
            .filter(|hash| {
                hash.len() == 64 && hash.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
            })
            .ok_or_else(|| invalid(format!("invalid SHA-256 descriptor {:?}", self.digest)))?;
        let data = read_file(dir, Path::new(hash))?;
        if self.size != data.len() as u64 {
            return Err(invalid(format!("size mismatch for {}", self.digest)));
        }
        if hash != format!("{:x}", Sha256::digest(&data)) {
            return Err(invalid(format!("digest mismatch for {}", self.digest)));
        }
        Ok(data)
    }

    pub fn json<T: DeserializeOwned>(&self, dir: &File, expected: &str) -> io::Result<T> {
        if self.media_type != expected {
            return Err(invalid(format!(
                "expected {expected}, found {}",
                self.media_type
            )));
        }
        serde_json::from_slice(&self.read(dir)?)
            .map_err(|error| invalid(format!("{}: {error}", self.digest)))
    }
}

// Open each layout component relative to the already-open parent. Never
// follow a symlink in place of a directory, metadata file or content blob.
pub fn directory(parent: impl AsFd, path: &Path) -> io::Result<File> {
    openat(
        parent,
        path,
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::DIRECTORY | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map(File::from)
    .map_err(|error| at(path, error))
}

pub fn read_file(parent: impl AsFd, path: &Path) -> io::Result<Vec<u8>> {
    let fd = openat(
        parent,
        path,
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(|error| at(path, error))?;
    let mut file = File::from(fd);
    if !file.metadata()?.is_file() {
        return Err(invalid(format!("{} is not a regular file", path.display())));
    }
    let mut data = Vec::new();
    file.read_to_end(&mut data)
        .map_err(|error| at(path, error))?;
    Ok(data)
}

pub fn read_json<T: DeserializeOwned>(dir: &File, name: &str) -> io::Result<T> {
    let path = Path::new(name);
    serde_json::from_slice(&read_file(dir, path)?).map_err(|error| at(path, error))
}
