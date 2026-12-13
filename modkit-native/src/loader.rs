// @locus component: native_loader
// @locus depends: plugin_registry
// @locus depends: native_abi
// @locus depends: composition

use std::ffi::{CStr, c_char};
use std::fs;
use std::path::{Path, PathBuf};

use libloading::Library;
use modkit::{BoxError, BuildError, Installer, PluginDescriptor, PluginOrigin, PluginRegistry};
use serde::Deserialize;

use crate::abi::{ABI_VERSION, Entry, Export, Metadata};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    id: String,
    version: String,
    #[serde(default)]
    requires: Vec<String>,
    library: PathBuf,
    abi: u32,
    interface: String,
}

/// A local registration read from a sidecar, with no open library.
#[derive(Debug)]
pub struct NativePlugin {
    descriptor: PluginDescriptor,
    library: PathBuf,
    abi: u32,
    interface: String,
}

/// Discover `*.plugin.toml` files directly inside the supplied directory.
///
/// Reads sidecars in filename order. No library is opened or required to exist.
///
/// # Errors
///
/// Returns the directory or manifest path with the first I/O or format error.
pub fn discover(directory: impl AsRef<Path>) -> Result<Vec<NativePlugin>, BoxError> {
    // Keep deferred loads relative to the original directory even if the
    // host later changes its working directory.
    let directory = std::path::absolute(directory)?;
    let mut paths = Vec::new();
    let at_directory = |error| format!("{}: {error}", directory.display());
    for entry in fs::read_dir(&directory).map_err(at_directory)? {
        let entry = entry.map_err(at_directory)?;
        if entry
            .file_name()
            .as_encoded_bytes()
            .ends_with(b".plugin.toml")
        {
            paths.push(entry.path());
        }
    }
    paths.sort();
    paths
        .into_iter()
        .map(|path| {
            let manifest =
                read_manifest(&path).map_err(|error| format!("{}: {error}", path.display()))?;
            Ok(NativePlugin {
                library: path.with_file_name(manifest.library),
                abi: manifest.abi,
                interface: manifest.interface,
                descriptor: PluginDescriptor {
                    id: manifest.id,
                    requires: manifest.requires,
                    version: Some(manifest.version),
                    origin: PluginOrigin::Local(path),
                },
            })
        })
        .collect()
}

fn read_manifest(path: &Path) -> Result<Manifest, BoxError> {
    let manifest: Manifest = toml::from_str(&fs::read_to_string(path)?)?;
    if manifest.library.file_name() != Some(manifest.library.as_os_str()) {
        return Err("library must be a filename next to the manifest".into());
    }
    Ok(manifest)
}

impl NativePlugin {
    /// Application interface declared by the manifest, for selecting an adapter.
    pub fn interface(&self) -> &str {
        &self.interface
    }

    /// Register a deferred native installer. Only building a plan containing
    /// this plugin opens its library and calls `adapt` to validate its methods.
    ///
    /// # Safety
    ///
    /// Trust the library at this path, including any initializers and destructors,
    /// when the plan is built and until the last adapter is dropped. Its entry
    /// point must follow the [`crate::abi`] contract. The header must be readable,
    /// the size truthful, and any non-null ID pointers valid C strings. For the
    /// supported interface, `T` must match the C table supplied by the library.
    /// Callbacks must be thread-safe and must not unwind. Keep [`Loaded`] alive
    /// for every call, including calls through copied function pointers.
    ///
    /// # Errors
    ///
    /// Returns a duplicate ID error immediately. Library and interface errors
    /// surface as [`BuildError::PrepareFailed`] during the selected build.
    pub unsafe fn register<T: Copy + Send + Sync + 'static>(
        self,
        plugins: &mut PluginRegistry,
        supported: &'static CStr,
        adapt: impl FnOnce(Loaded<T>) -> Result<Installer, BoxError> + Send + Sync + 'static,
    ) -> Result<(), BuildError> {
        let Self {
            descriptor,
            library,
            abi,
            interface,
        } = self;
        plugins.register_deferred(descriptor, move |plugin| {
            // SAFETY: The registering host guarantees the library and T meet
            // the entry contract when this selected plugin is prepared.
            unsafe { load(&library, &plugin.id, abi, &interface, supported) }
                .and_then(adapt)
                .map_err(|error| {
                    // The system loader can already include the full path.
                    let prefix = format!("{}: ", library.display());
                    if error.to_string().starts_with(&prefix) {
                        error
                    } else {
                        format!("{prefix}{error}").into()
                    }
                })
        })
    }
}

/// A checked application table and its library. Store this in the adapter
/// shared by the host, so the code stays mapped for the adapter's lifetime.
pub struct Loaded<T> {
    methods: T,
    _library: Library,
}

impl<T> Loaded<T> {
    /// Borrow the application methods while the library is loaded.
    pub fn methods(&self) -> &T {
        &self.methods
    }
}

// The safety preconditions are those of NativePlugin::register.
unsafe fn load<T: Copy>(
    path: &Path,
    id: &str,
    abi: u32,
    interface: &str,
    supported: &CStr,
) -> Result<Loaded<T>, BoxError> {
    if abi != ABI_VERSION {
        return Err(format!("manifest ABI {abi}, expected {ABI_VERSION}").into());
    }
    if interface.as_bytes() != supported.to_bytes() {
        return Err(format!("unsupported interface {interface:?}, expected {supported:?}").into());
    }

    // SAFETY: The host trusts initialization and teardown of this library.
    let library = unsafe { Library::new(path)? };
    // SAFETY: The versioned symbol has the Entry signature by contract.
    let entry = unsafe { library.get::<Entry>(b"modkit_plugin_v1\0")? };
    // SAFETY: The library is still loaded and the entry takes no arguments.
    let table = unsafe { entry() };
    // SAFETY: A non-null result points to at least a readable, aligned header.
    let header = unsafe { table.as_ref() }.ok_or("modkit_plugin_v1 returned null")?;
    if header.abi != ABI_VERSION {
        return Err(format!("library ABI {}, expected {ABI_VERSION}", header.abi).into());
    }
    if header.size < size_of::<Export<T>>() {
        return Err(format!(
            "table has {} bytes, expected at least {}",
            header.size,
            size_of::<Export<T>>()
        )
        .into());
    }
    // SAFETY: The v1 table is large enough for its common metadata prefix.
    let metadata = unsafe { &*table.cast::<Metadata>() };
    // SAFETY: The contract requires valid terminated strings until unload.
    unsafe {
        check_name("plugin ID", metadata.id, id)?;
        check_name("interface", metadata.interface, interface)?;
    }
    // SAFETY: Both IDs match and the table is large enough. The host guarantees
    // that T is the C layout of this interface and contains valid values.
    let methods = unsafe { (*table.cast::<Export<T>>()).methods };
    Ok(Loaded {
        methods,
        _library: library,
    })
}

unsafe fn check_name(field: &str, value: *const c_char, expected: &str) -> Result<(), BoxError> {
    if value.is_null() {
        return Err(format!("missing {field}").into());
    }
    // SAFETY: Caller guarantees this non-null pointer references a C string.
    let actual = unsafe { CStr::from_ptr(value) }.to_str()?;
    if actual != expected {
        return Err(format!("library {field} {actual:?}, expected {expected:?}").into());
    }
    Ok(())
}
