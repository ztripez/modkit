#![doc = include_str!("../README.md")]

mod composition;
mod plugin_registry;

use std::any::{Any, TypeId, type_name};
use std::collections::HashMap;
use std::error::Error;
use std::fmt;
use std::sync::Arc;

pub use composition::{InstallPlan, Installer, PlannedPlugin, PluginDescriptor, PluginOrigin};
pub use plugin_registry::PluginRegistry;

/// Error returned by a plugin during preparation or installation.
pub type BoxError = Box<dyn Error + Send + Sync + 'static>;

/// Result returned by [`Plugin::install`].
pub type PluginResult = Result<(), BoxError>;

/// A statically linked capability installer.
///
/// Plugins are constructed by the host with any required configuration and
/// passed to [`AppBuilder::with`] or [`PluginRegistry::register`].
/// Their [`Plugin::install`] method registers
/// singleton services and/or multi-provider extensions into [`Registry`].
///
/// Plugin installer values are dropped when [`AppBuilder::build`] returns; any
/// registered `Arc` values survive inside the built [`App`].
pub trait Plugin: Send + Sync {
    /// Unique static identifier for this plugin within an [`AppBuilder`].
    fn id(&self) -> &'static str;

    /// Plugin IDs that must complete installation before this plugin installs.
    ///
    /// This declares installation ordering by plugin ID only; it does not imply
    /// that a prerequisite registered any specific service type or satisfies
    /// runtime execution dependencies.
    fn requires(&self) -> &'static [&'static str] {
        &[]
    }

    /// Registers this plugin's capabilities into `registry`.
    ///
    /// Installation is synchronous and should register capabilities rather than
    /// starting long-running runtime loops. If `install` returns an error,
    /// Modkit aborts the build without rolling back external side effects.
    ///
    /// # Errors
    ///
    /// Returns an error if capability registration fails (for example, a
    /// duplicate singleton service registration or a plugin-specific setup
    /// error).
    fn install(&self, registry: &mut Registry) -> PluginResult;
}

impl<P: Plugin + ?Sized> Plugin for Box<P> {
    fn id(&self) -> &'static str {
        (**self).id()
    }

    fn requires(&self) -> &'static [&'static str] {
        (**self).requires()
    }

    fn install(&self, registry: &mut Registry) -> PluginResult {
        (**self).install(registry)
    }
}

/// Error returned by [`Registry::provide`] when a singleton service interface
/// has already been registered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DuplicateServiceError {
    /// Type name of the duplicated singleton service interface.
    pub service: &'static str,
    /// ID of the plugin that attempted the duplicate registration.
    pub plugin: String,
    /// ID of the plugin that originally registered the service.
    pub existing_plugin: String,
}

impl fmt::Display for DuplicateServiceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "duplicate singleton service `{}`: already provided by plugin `{}`, re-registered by plugin `{}`",
            self.service, self.existing_plugin, self.plugin
        )
    }
}

impl Error for DuplicateServiceError {}

/// Errors during registration, selection, preparation and installation.
#[derive(Debug)]
pub enum BuildError {
    /// Two plugins were registered with the same ID.
    DuplicatePlugin {
        /// The duplicated plugin ID.
        id: String,
        /// Origin of the first registration.
        existing: PluginOrigin,
        /// Origin of the rejected registration.
        duplicate: PluginOrigin,
    },
    /// A selected root ID does not exist in this inventory.
    UnknownPlugin {
        /// Requested ID.
        id: String,
    },
    /// A plugin required a dependency ID that was not registered.
    MissingDependency {
        /// ID of the plugin declaring the missing dependency.
        plugin: String,
        /// ID of the absent prerequisite plugin.
        dependency: String,
        /// IDs from the requested root through the missing dependency.
        path: Vec<String>,
    },
    /// A dependency cycle exists among registered plugins.
    DependencyCycle {
        /// Ordered plugin IDs forming the cycle, ending with the repeated ID.
        cycle: Vec<String>,
    },
    /// A plugin attempted to register a singleton service type that was already
    /// provided by an earlier plugin.
    DuplicateService {
        /// ID of the plugin that attempted the duplicate registration.
        plugin: String,
        /// ID of the plugin that originally provided the service.
        existing_plugin: String,
        /// Type name of the duplicated singleton service interface.
        service: &'static str,
    },
    /// Preparing a selected plugin failed before any installers ran.
    PrepareFailed {
        /// ID of the plugin that failed to prepare.
        plugin: String,
        /// Underlying preparation error.
        source: BoxError,
    },
    /// A plugin's [`Plugin::install`] method returned an error.
    InstallFailed {
        /// ID of the plugin whose installation failed.
        plugin: String,
        /// Underlying error returned by [`Plugin::install`].
        source: BoxError,
    },
}

impl fmt::Display for BuildError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DuplicatePlugin {
                id,
                existing,
                duplicate,
            } => write!(f, "duplicate plugin id `{id}`: {existing} and {duplicate}"),
            Self::UnknownPlugin { id } => write!(f, "unknown plugin `{id}`"),
            Self::MissingDependency {
                plugin,
                dependency,
                path,
            } => {
                write!(
                    f,
                    "plugin `{plugin}` requires missing plugin `{dependency}` ({})",
                    path.join(" -> ")
                )
            }
            Self::DependencyCycle { cycle } => {
                write!(
                    f,
                    "plugin dependency cycle detected: {}",
                    cycle.join(" -> ")
                )
            }
            Self::DuplicateService {
                plugin,
                existing_plugin,
                service,
            } => write!(
                f,
                "duplicate singleton service `{service}`: already provided by plugin `{existing_plugin}`, re-registered by plugin `{plugin}`"
            ),
            Self::PrepareFailed { plugin, source } => {
                write!(f, "plugin `{plugin}` failed to prepare: {source}")
            }
            Self::InstallFailed { plugin, source } => {
                write!(f, "plugin `{plugin}` failed to install: {source}")
            }
        }
    }
}

impl Error for BuildError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::PrepareFailed { source, .. } | Self::InstallFailed { source, .. } => {
                Some(source.as_ref())
            }
            Self::DuplicatePlugin { .. }
            | Self::UnknownPlugin { .. }
            | Self::MissingDependency { .. }
            | Self::DependencyCycle { .. }
            | Self::DuplicateService { .. } => None,
        }
    }
}

struct ServiceEntry {
    provider: String,
    value: Box<dyn Any + Send + Sync>,
}

// @locus component: registry

/// Mutable capability registry passed to [`Plugin::install`].
///
/// Plugins use [`Registry::provide`] to publish at most one singleton service
/// per interface type `T`, [`Registry::extend`] to contribute one of zero or
/// more implementations for an extension interface type `T`, and
/// [`Registry::service`] / [`Registry::extensions`] to inspect capabilities
/// registered by previously installed plugins.
pub struct Registry {
    current_plugin: String,
    services: HashMap<TypeId, ServiceEntry>,
    extensions: HashMap<TypeId, Box<dyn Any + Send + Sync>>,
}

impl fmt::Debug for Registry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Registry")
            .field("service_count", &self.services.len())
            .field("extension_point_count", &self.extensions.len())
            .finish_non_exhaustive()
    }
}

impl Registry {
    pub(crate) fn new() -> Self {
        Self {
            current_plugin: String::new(),
            services: HashMap::new(),
            extensions: HashMap::new(),
        }
    }

    pub(crate) fn set_current_plugin(&mut self, plugin: &str) {
        plugin.clone_into(&mut self.current_plugin);
    }

    /// Registers a singleton service for interface type `T`.
    ///
    /// At most one value may be provided for a given `T` within an [`App`].
    ///
    /// # Errors
    ///
    /// Returns [`DuplicateServiceError`] if another plugin (or the same plugin)
    /// already provided a singleton service for `T`.
    pub fn provide<T: ?Sized + Send + Sync + 'static>(
        &mut self,
        service: Arc<T>,
    ) -> Result<(), DuplicateServiceError> {
        let type_id = TypeId::of::<T>();
        if let Some(existing) = self.services.get(&type_id) {
            return Err(DuplicateServiceError {
                service: type_name::<T>(),
                plugin: self.current_plugin.clone(),
                existing_plugin: existing.provider.clone(),
            });
        }
        self.services.insert(
            type_id,
            ServiceEntry {
                provider: self.current_plugin.clone(),
                value: Box::new(service),
            },
        );
        Ok(())
    }

    /// Appends an implementation to the multi-provider extension point `T`.
    ///
    /// Extensions are stored in completed installation order and returned as a
    /// slice by [`Registry::extensions`] and [`App::extensions`].
    pub fn extend<T: ?Sized + Send + Sync + 'static>(&mut self, implementation: Arc<T>) {
        let entry = self
            .extensions
            .entry(TypeId::of::<T>())
            .or_insert_with(|| Box::new(Vec::<Arc<T>>::new()));
        if let Some(list) = entry.downcast_mut::<Vec<Arc<T>>>() {
            list.push(implementation);
        }
    }

    /// Looks up a previously provided singleton service for interface type `T`.
    pub fn service<T: ?Sized + Send + Sync + 'static>(&self) -> Option<Arc<T>> {
        self.services
            .get(&TypeId::of::<T>())
            .and_then(|entry| entry.value.downcast_ref::<Arc<T>>())
            .cloned()
    }

    /// Returns all implementations registered so far for extension point `T`,
    /// in registration order.
    pub fn extensions<T: ?Sized + Send + Sync + 'static>(&self) -> &[Arc<T>] {
        self.extensions
            .get(&TypeId::of::<T>())
            .and_then(|entry| entry.downcast_ref::<Vec<Arc<T>>>())
            .map_or(&[], Vec::as_slice)
    }
}

// @locus component: composition
// @locus depends: registry

/// Builder that collects explicitly selected plugins, validates their
/// dependency graph, and installs them into an immutable [`App`].
#[derive(Default)]
pub struct AppBuilder {
    plugins: Vec<composition::Registration>,
}

impl fmt::Debug for AppBuilder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let ids: Vec<_> = self.plugins.iter().map(|p| &p.descriptor.id).collect();
        f.debug_struct("AppBuilder").field("plugins", &ids).finish()
    }
}

impl AppBuilder {
    /// Creates an empty `AppBuilder`.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a plugin installer to the builder.
    ///
    /// Registration order is preserved when traversing otherwise independent
    /// plugins.
    #[must_use]
    pub fn with<P: Plugin + 'static>(mut self, plugin: P) -> Self {
        self.plugins
            .push(composition::Registration::builtin(plugin));
        self
    }

    /// Resolves plugin dependencies, installs each plugin synchronously in
    /// dependency order, drops all plugin installers, and returns the immutable
    /// [`App`].
    ///
    /// # Errors
    ///
    /// Returns:
    /// - [`BuildError::DuplicatePlugin`] if two plugins share an ID.
    /// - [`BuildError::MissingDependency`] if a plugin requires an unregistered
    ///   ID.
    /// - [`BuildError::DependencyCycle`] if plugin dependencies form a cycle.
    /// - [`BuildError::DuplicateService`] if a plugin re-registers an existing
    ///   singleton service type.
    /// - [`BuildError::InstallFailed`] if a plugin's [`Plugin::install`]
    ///   returns any other error.
    pub fn build(self) -> Result<App, BuildError> {
        let mut entries = composition::Entries::new();
        let mut roots = Vec::with_capacity(self.plugins.len());
        for entry in self.plugins {
            roots.push(entry.descriptor.id.clone());
            entry.insert(&mut entries)?;
        }
        composition::resolve(entries, roots)?.build()
    }
}

/// Immutable, per-host capability registry produced by [`AppBuilder::build`].
///
/// `App` owns the registered singleton services and extension slices and keeps
/// them alive independently of the plugin installers that created them.
pub struct App {
    registry: Registry,
    installed: Vec<String>,
}

impl fmt::Debug for App {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("App")
            .field("installed", &self.installed)
            .field("registry", &self.registry)
            .finish()
    }
}

impl App {
    /// Returns the registered singleton service for interface type `T`, if any.
    pub fn service<T: ?Sized + Send + Sync + 'static>(&self) -> Option<Arc<T>> {
        self.registry.service::<T>()
    }

    /// Returns all registered extensions for interface type `T` in completed
    /// installation order.
    pub fn extensions<T: ?Sized + Send + Sync + 'static>(&self) -> &[Arc<T>] {
        self.registry.extensions::<T>()
    }

    /// Returns the IDs of all installed plugins in the exact order they
    /// completed installation.
    pub fn installed(&self) -> &[String] {
        &self.installed
    }
}
