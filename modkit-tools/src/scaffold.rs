// @locus component: plugin_scaffold
// @locus depends: native_manifest
// @locus depends: native_abi

use std::ffi::CStr;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};

use modkit_native::{abi::ABI_VERSION, manifest::Manifest};
use semver::Version;

use crate::{at, invalid, publish_directory};

const INITIAL_VERSION: &str = "0.1.0";

/// Application-owned sources to embed in each new plugin project.
///
/// The callbacks module uses the host's definitions via `crate::abi`. It must
/// export a public type alias `Methods` and a constant `METHODS: Methods`.
/// The generated entry point wraps this table in [`modkit_native::abi::Export`].
pub struct RustPluginTemplate<'a> {
    interface: &'a CStr,
    abi: &'a str,
    callbacks: &'a str,
    requires: Vec<String>,
    files: Vec<(PathBuf, &'a [u8])>,
}

impl<'a> RustPluginTemplate<'a> {
    /// Supply the interface ID and the contents of abi.rs and callbacks.rs.
    pub fn new(interface: &'a CStr, abi: &'a str, callbacks: &'a str) -> Self {
        Self {
            interface,
            abi,
            callbacks,
            requires: Vec::new(),
            files: Vec::new(),
        }
    }

    /// Append required plugin IDs in traversal order.
    #[must_use]
    pub fn requires(mut self, ids: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.requires.extend(ids.into_iter().map(Into::into));
        self
    }

    /// Add a file relative to the project root. Contents are copied verbatim.
    #[must_use]
    pub fn file(mut self, path: impl Into<PathBuf>, bytes: &'a [u8]) -> Self {
        self.files.push((path.into(), bytes));
        self
    }
}

/// Create a standalone Rust plugin from a host template.
#[derive(Clone, Debug)]
#[cfg_attr(feature = "clap", derive(clap::Args))]
pub struct ScaffoldOptions {
    /// Plugin ID and Cargo package name.
    pub id: String,
    /// New project directory. Defaults to the plugin ID.
    #[cfg_attr(feature = "clap", arg(long))]
    pub out: Option<PathBuf>,
    /// Initial semantic version of the plugin.
    #[cfg_attr(feature = "clap", arg(long, default_value = INITIAL_VERSION))]
    pub plugin_version: String,
}

impl ScaffoldOptions {
    /// Run [`scaffold`] with the host's template and parsed arguments.
    ///
    /// # Errors
    ///
    /// Propagates project generation errors from [`scaffold`].
    #[cfg(feature = "clap")]
    pub fn run(&self, template: &RustPluginTemplate<'_>) -> io::Result<ScaffoldedPlugin> {
        scaffold(template, self)
    }

    /// Start a plugin at version 0.1.0 in a directory named after its ID.
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            out: None,
            plugin_version: INITIAL_VERSION.into(),
        }
    }
}

/// Paths ready for the plugin author to build and package.
#[derive(Debug)]
pub struct ScaffoldedPlugin {
    /// Generated Cargo project directory.
    pub project: PathBuf,
    /// Plugin sidecar within that project.
    pub manifest: PathBuf,
}

/// Write a self-contained Rust 2024 cdylib project without running Cargo.
///
/// # Errors
///
/// Rejects invalid project IDs, versions, non-UTF-8 interface names, non-local
/// or conflicting file paths, existing destinations and I/O failures.
pub fn scaffold(
    template: &RustPluginTemplate<'_>,
    options: &ScaffoldOptions,
) -> io::Result<ScaffoldedPlugin> {
    let id = options.id.as_str();
    if !id.starts_with(|c: char| c.is_ascii_alphabetic())
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        return Err(invalid(format!(
            "invalid plugin project name {id:?}: start with an ASCII letter and use only letters, digits, '-' or '_'"
        )));
    }
    let stem = id.replace('-', "_");
    let version = Version::parse(&options.plugin_version).map_err(|error| {
        invalid(format!(
            "invalid plugin version {:?}: {error}",
            options.plugin_version
        ))
    })?;
    let interface = template
        .interface
        .to_str()
        .map_err(|error| invalid(format!("expected a UTF-8 interface ID: {error}")))?;
    let manifest = Manifest {
        id: id.into(),
        version: version.to_string(),
        requires: template.requires.clone(),
        library: format!("lib{stem}.so"),
        abi: ABI_VERSION,
        interface: interface.into(),
    };
    let sidecar = format!("{id}.plugin.toml");
    let project = options.out.as_deref().unwrap_or_else(|| Path::new(id));
    publish_directory(project, |dir| {
        write_file(
            dir,
            Path::new("Cargo.toml"),
            cargo_toml(&manifest, &stem).as_bytes(),
        )?;
        write_file(dir, Path::new(&sidecar), manifest.to_toml()?.as_bytes())?;
        write_file(
            dir,
            Path::new("src/lib.rs"),
            entry_point(&manifest).as_bytes(),
        )?;
        write_file(dir, Path::new("src/abi.rs"), template.abi.as_bytes())?;
        write_file(
            dir,
            Path::new("src/callbacks.rs"),
            template.callbacks.as_bytes(),
        )?;
        for (path, bytes) in &template.files {
            write_file(dir, path, bytes)?;
        }
        Ok(())
    })?;
    Ok(ScaffoldedPlugin {
        project: project.into(),
        manifest: project.join(sidecar),
    })
}

fn write_file(dir: &Path, path: &Path, bytes: &[u8]) -> io::Result<()> {
    if path.as_os_str().is_empty()
        || path
            .components()
            .any(|c| !matches!(c, Component::Normal(_)))
    {
        return Err(invalid(format!(
            "expected a project-relative filename: {}",
            path.display()
        )));
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(dir.join(parent)).map_err(|error| at(path, error))?;
    }
    File::create_new(dir.join(path))
        .and_then(|mut file| file.write_all(bytes))
        .map_err(|error| at(path, error))
}

fn cargo_toml(manifest: &Manifest, stem: &str) -> String {
    format!(
        r#"[package]
name = "{id}"
version = "{version}"
edition = "2024"
rust-version = "1.85"
publish = false

[lib]
name = "{stem}"
crate-type = ["cdylib"]

[dependencies]
modkit-native = {{ version = "0.3", default-features = false }}

[workspace]
"#,
        id = manifest.id,
        version = manifest.version
    )
}

fn entry_point(manifest: &Manifest) -> String {
    format!(
        r#"pub mod abi;
mod callbacks;

use modkit_native::abi::{{Export, Header}};

static PLUGIN: Export<callbacks::Methods> = Export::new(
    c{id:?},
    c{interface:?},
    callbacks::METHODS,
);

/// Return the library-owned table for Modkit's v1 loader.
// SAFETY: This library exports one entry with the required v1 signature.
#[unsafe(no_mangle)]
pub extern "C" fn modkit_plugin_v1() -> *const Header {{
    PLUGIN.header()
}}
"#,
        id = manifest.id,
        interface = manifest.interface
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_identity_for_sidecar_export_and_library() -> io::Result<()> {
        let work = tempfile::tempdir()?;
        let template = RustPluginTemplate::new(c"audio.v2", "// ABI", "// callbacks")
            .requires(["audio"])
            .file("samples/input", &[0, 255]);
        let options = ScaffoldOptions {
            id: "filter-delay".into(),
            plugin_version: "1.2.3".into(),
            out: Some(work.path().join("project")),
        };
        let project = scaffold(&template, &options)?;
        let metadata = Manifest::from_toml(&fs::read_to_string(project.manifest)?)?;
        assert_eq!(metadata.library, "libfilter_delay.so");
        assert_eq!(metadata.version, options.plugin_version);
        assert_eq!(metadata.requires, ["audio"]);
        let entry = fs::read_to_string(project.project.join("src/lib.rs"))?;
        assert!(entry.contains(&format!("c{:?}", metadata.id)));
        assert!(entry.contains(&format!("c{:?}", metadata.interface)));
        assert_eq!(fs::read(project.project.join("samples/input"))?, [0, 255]);

        let callbacks = project.project.join("src/callbacks.rs");
        fs::write(&callbacks, "edited")?;
        assert!(
            matches!(scaffold(&template, &options), Err(e) if e.kind() == io::ErrorKind::AlreadyExists)
        );
        assert_eq!(fs::read_to_string(callbacks)?, "edited");
        Ok(())
    }

    #[test]
    fn rejects_invalid_names_and_template_collisions_before_publication() -> io::Result<()> {
        let work = tempfile::tempdir()?;
        let root = work.path().join("project");
        let mut options = ScaffoldOptions::new("one");
        options.out = Some(root.clone());
        let template = || RustPluginTemplate::new(c"test.v1", "", "").file("extra", b"a");
        for bad in ["../escape", "Cargo.toml", "src/abi.rs", "extra"] {
            assert!(scaffold(&template().file(bad, b"b"), &options).is_err());
        }
        let absolute = work.path().join("escape");
        assert!(scaffold(&template().file(absolute, b"b"), &options).is_err());
        options.id = "../bad-name".into();
        assert!(scaffold(&template(), &options).is_err());
        assert_eq!(fs::read_dir(work.path())?.count(), 0);
        Ok(())
    }
}
