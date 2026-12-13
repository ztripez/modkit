// @locus component: plugin_oci
// @locus depends: native_manifest

mod layout;
#[cfg(test)]
mod tests;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use modkit_native::manifest::Manifest;
use rustix::fs::CWD;

use self::layout::{
    CONFIG, Config, Descriptor, IMAGE, Image, Index, LIBRARY, Layout, PLUGIN, REF, SIDECAR, TITLE,
    VERSION, directory, read_file, read_json,
};
use crate::{at, invalid, publish_directory};

/// Package a local native plugin for one target.
#[derive(Clone, Debug)]
#[cfg_attr(feature = "clap", derive(clap::Args))]
pub struct PackOptions {
    /// Path to the plugin's `*.plugin.toml` sidecar.
    pub manifest: PathBuf,
    /// Directory containing the library. Defaults to the sidecar's directory.
    #[cfg_attr(feature = "clap", arg(long))]
    pub lib_dir: Option<PathBuf>,
    /// Rust target triple declared by the author.
    #[cfg_attr(feature = "clap", arg(long))]
    pub target: String,
    /// Tag to write to the layout index.
    #[cfg_attr(feature = "clap", arg(long))]
    pub tag: String,
    /// New OCI layout directory.
    #[cfg_attr(feature = "clap", arg(long))]
    pub out: PathBuf,
}

#[cfg(feature = "clap")]
impl PackOptions {
    /// Run [`pack`] with the host's parsed arguments.
    ///
    /// # Errors
    ///
    /// Propagates packaging errors from [`pack`].
    pub fn run(&self) -> io::Result<PackedPlugin> {
        pack(self)
    }
}

/// Location of a packaged plugin and its OCI manifest identity.
#[derive(Debug)]
pub struct PackedPlugin {
    /// Published layout directory.
    pub layout: PathBuf,
    /// Local reference name in the layout index.
    pub tag: String,
    /// SHA-256 digest of the OCI manifest.
    pub digest: String,
}

/// Extract one named reference without loading its library.
#[derive(Clone, Debug)]
#[cfg_attr(feature = "clap", derive(clap::Args))]
pub struct UnpackOptions {
    /// Path to a local OCI image layout directory.
    pub layout: PathBuf,
    /// Expected Rust target triple.
    #[cfg_attr(feature = "clap", arg(long))]
    pub target: String,
    /// Exact reference name in the layout index.
    #[cfg_attr(feature = "clap", arg(long))]
    pub tag: String,
    /// New plugin directory for native discovery.
    #[cfg_attr(feature = "clap", arg(long))]
    pub out: PathBuf,
}

#[cfg(feature = "clap")]
impl UnpackOptions {
    /// Run [`unpack`] with the host's parsed arguments.
    ///
    /// # Errors
    ///
    /// Propagates extraction errors from [`unpack`].
    pub fn run(&self) -> io::Result<UnpackedPlugin> {
        unpack(self)
    }
}

/// The native files produced by [`unpack`].
#[derive(Debug)]
pub struct UnpackedPlugin {
    /// Path to the original sidecar.
    pub manifest: PathBuf,
    /// Path to the shared library beside the sidecar.
    pub library: PathBuf,
    /// Verified SHA-256 digest of the OCI manifest.
    pub digest: String,
}

fn check_reference(tag: &str, target: &str) -> io::Result<()> {
    if tag.is_empty()
        || tag.len() > 128
        || tag.starts_with(['.', '-'])
        || !tag
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
    {
        return Err(invalid(format!("invalid OCI tag {tag:?}")));
    }
    if target.trim().is_empty() {
        return Err(invalid("expected a target triple"));
    }
    Ok(())
}

fn sidecar(name: &str, data: &[u8]) -> io::Result<Manifest> {
    if !name.ends_with(".plugin.toml") || name.contains(['/', '\\', '\0']) {
        return Err(invalid(format!("invalid sidecar filename {name:?}")));
    }
    let text = std::str::from_utf8(data).map_err(|error| invalid(format!("{name}: {error}")))?;
    let manifest = Manifest::from_toml(text).map_err(|error| at(Path::new(name), error))?;
    if manifest.library.ends_with(".plugin.toml") {
        return Err(invalid(
            "library filename conflicts with native sidecar discovery",
        ));
    }
    Ok(manifest)
}

/// Store the original sidecar and library bytes as two raw layers in a local
/// OCI image layout. The declared target comes from the caller.
///
/// # Errors
///
/// Returns an error for invalid metadata, an unreadable input, an existing
/// destination or a failure to write the layout.
pub fn pack(options: &PackOptions) -> io::Result<PackedPlugin> {
    check_reference(&options.tag, &options.target)?;
    let path = &options.manifest;
    let name = path.file_name().and_then(|n| n.to_str()).ok_or_else(|| {
        invalid(format!(
            "expected a UTF-8 manifest filename: {}",
            path.display()
        ))
    })?;
    let data = read_file(CWD, path)?;
    let plugin = sidecar(name, &data)?;
    let library_path = options.lib_dir.as_ref().map_or_else(
        || path.with_file_name(&plugin.library),
        |dir| dir.join(&plugin.library),
    );
    let library = read_file(CWD, &library_path)?;
    let digest = publish_directory(&options.out, |stage| {
        let blobs = stage.join("blobs/sha256");
        fs::create_dir_all(&blobs)?;
        let config = Config {
            target: options.target.clone(),
        };
        let image = Image {
            schema_version: 2,
            media_type: IMAGE.into(),
            artifact_type: PLUGIN.into(),
            config: Descriptor::write(&blobs, CONFIG, &serde_json::to_vec(&config)?)?,
            layers: vec![
                Descriptor::write(&blobs, SIDECAR, &data)?.annotate(TITLE, name),
                Descriptor::write(&blobs, LIBRARY, &library)?.annotate(TITLE, &plugin.library),
            ],
        };
        let descriptor = Descriptor::write(&blobs, IMAGE, &serde_json::to_vec(&image)?)?
            .annotate(REF, &options.tag);
        let digest = descriptor.digest.clone();
        let index = Index {
            schema_version: 2,
            manifests: vec![descriptor],
        };
        let layout = Layout {
            image_layout_version: VERSION.into(),
        };
        fs::write(stage.join("oci-layout"), serde_json::to_vec(&layout)?)?;
        fs::write(stage.join("index.json"), serde_json::to_vec(&index)?)?;
        Ok(digest)
    })?;
    Ok(PackedPlugin {
        layout: options.out.clone(),
        tag: options.tag.clone(),
        digest,
    })
}

fn select<'a>(index: &'a Index, tag: &str) -> io::Result<&'a Descriptor> {
    if index.schema_version != 2 {
        return Err(invalid("expected OCI index schema version 2"));
    }
    let mut matches = index
        .manifests
        .iter()
        .filter(|item| item.annotation(REF) == Some(tag));
    let selected = matches
        .next()
        .ok_or_else(|| invalid(format!("missing OCI tag {tag:?}")))?;
    if matches.next().is_some() {
        return Err(invalid(format!("ambiguous OCI tag {tag:?}")));
    }
    Ok(selected)
}

fn layers(image: &Image) -> io::Result<(&Descriptor, &Descriptor)> {
    if image.schema_version != 2 || image.media_type != IMAGE || image.artifact_type != PLUGIN {
        return Err(invalid("expected a Modkit v1 native plugin OCI manifest"));
    }
    match image.layers.as_slice() {
        [a, b] if a.media_type == SIDECAR && b.media_type == LIBRARY => Ok((a, b)),
        [a, b] if b.media_type == SIDECAR && a.media_type == LIBRARY => Ok((b, a)),
        _ => Err(invalid(
            "expected exactly one sidecar and one library layer",
        )),
    }
}

/// Materialize a tagged plugin in a fresh directory after verifying the
/// selected descriptors, target and filenames. This verifies content integrity.
/// Callers still decide whether to trust the library before loading it.
///
/// # Errors
///
/// Returns an error for missing or ambiguous tags, incompatible or damaged
/// layouts, mismatched targets, existing destinations and I/O failures.
pub fn unpack(options: &UnpackOptions) -> io::Result<UnpackedPlugin> {
    check_reference(&options.tag, &options.target)?;
    let root = directory(CWD, &options.layout)?;
    let layout: Layout = read_json(&root, "oci-layout")?;
    if layout.image_layout_version != VERSION {
        return Err(invalid(format!(
            "unsupported OCI layout version {}",
            layout.image_layout_version
        )));
    }
    let index: Index = read_json(&root, "index.json")?;
    let selected = select(&index, &options.tag)?;
    let blobs = directory(directory(&root, Path::new("blobs"))?, Path::new("sha256"))?;
    let image: Image = selected.json(&blobs, IMAGE)?;
    let (metadata, binary) = layers(&image)?;
    let config: Config = image.config.json(&blobs, CONFIG)?;
    if config.target != options.target {
        return Err(invalid(format!(
            "plugin target {:?}, expected {:?}",
            config.target, options.target
        )));
    }

    let name = metadata
        .annotation(TITLE)
        .ok_or_else(|| invalid("missing sidecar title"))?;
    let data = metadata.read(&blobs)?;
    let plugin = sidecar(name, &data)?;
    if binary.annotation(TITLE) != Some(plugin.library.as_str()) {
        return Err(invalid(format!(
            "library title must match {:?}",
            plugin.library
        )));
    }
    let library = binary.read(&blobs)?;
    publish_directory(&options.out, |stage| {
        fs::write(stage.join(name), data)?;
        fs::write(stage.join(&plugin.library), library)
    })?;
    Ok(UnpackedPlugin {
        manifest: options.out.join(name),
        library: options.out.join(plugin.library),
        digest: selected.digest.clone(),
    })
}
