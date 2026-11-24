//! Modkit — a small, embeddable, dependency-free plugin composition kernel.
//!
//! Modkit accepts explicitly selected [`Plugin`] installers, resolves their
//! installation dependencies, collects typed singleton services and
//! multi-provider extensions in a [`Registry`], and exposes the assembled
//! capabilities through an immutable [`App`].
//!
//! # Installer lifecycle
//!
//! A [`Plugin`] is a synchronous **installer**, not a long-running actor.
//! During [`AppBuilder::build`], Modkit invokes [`Plugin::install`] for each
//! plugin in dependency order and then drops all plugin installer values when
//! `build` completes.
//!
//! Registered `Arc<T>` values outlive their plugin installers for as long as the
//! resulting [`App`] (or another `Arc` owner) remains alive. Modkit does not
//! own threads, async runtimes, schedulers, or background loops; the host
//! application owns execution of every registered capability.
//!
//! # Dependency and ordering semantics
//!
//! - [`Plugin::requires`] declares **installation dependencies by plugin ID**.
//!   It guarantees that prerequisite plugins complete installation before the
//!   requiring plugin runs. It does **not** guarantee that a particular service
//!   trait was registered or that any runtime readiness condition holds.
//! - Prerequisite plugins always install before plugins that depend on them.
//!   For otherwise independent plugins, traversal follows the host's explicit
//!   registration order. Extension enumeration via [`App::extensions`] follows
//!   the order in which plugins completed installation.
//! - Neither dependency order nor extension order implies runtime scheduling
//!   priority, provider preference, or startup/shutdown order.
//!
//! # Error and failure semantics
//!
//! [`AppBuilder::build`] validates duplicate plugin IDs, missing dependencies,
//! and dependency cycles before installing any plugin. During installation,
//! duplicate singleton service registrations and plugin-returned errors abort
//! the build immediately: remaining plugins do not run, and the partially
//! populated [`Registry`] is dropped (releasing any `Arc` values held solely by
//! the registry).
//!
//! Failed installation is **not** transactional with respect to external side
//! effects. Plugins remain responsible for cleaning up external resources they
//! create during [`Plugin::install`].
//!
//! # Isolation
//!
//! Every [`App`] owns an independent capability registry. Building multiple
//! `App` instances in the same process never shares or cross-contaminates
//! registrations.

use std::any::{Any, TypeId, type_name};
use std::collections::HashMap;
use std::error::Error;
use std::fmt;
use std::sync::Arc;

/// Boxed error type returned by [`Plugin::install`].
pub type BoxError = Box<dyn Error + Send + Sync + 'static>;

/// Result returned by [`Plugin::install`].
pub type PluginResult = Result<(), BoxError>;

/// A statically linked capability installer.
///
/// Plugins are constructed by the host with any required configuration and
/// passed to [`AppBuilder::with`]. Their [`Plugin::install`] method registers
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
    pub plugin: &'static str,
    /// ID of the plugin that originally registered the service.
    pub existing_plugin: &'static str,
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

/// Errors that can occur while validating or installing plugins in
/// [`AppBuilder::build`].
#[derive(Debug)]
pub enum BuildError {
    /// Two plugins were registered with the same ID.
    DuplicatePlugin {
        /// The duplicated plugin ID.
        id: &'static str,
    },
    /// A plugin required a dependency ID that was not registered.
    MissingDependency {
        /// ID of the plugin declaring the missing dependency.
        plugin: &'static str,
        /// ID of the absent prerequisite plugin.
        dependency: &'static str,
    },
    /// A dependency cycle exists among registered plugins.
    DependencyCycle {
        /// Ordered plugin IDs forming the cycle, ending with the repeated ID.
        cycle: Vec<&'static str>,
    },
    /// A plugin attempted to register a singleton service type that was already
    /// provided by an earlier plugin.
    DuplicateService {
        /// ID of the plugin that attempted the duplicate registration.
        plugin: &'static str,
        /// ID of the plugin that originally provided the service.
        existing_plugin: &'static str,
        /// Type name of the duplicated singleton service interface.
        service: &'static str,
    },
    /// A plugin's [`Plugin::install`] method returned an error.
    InstallFailed {
        /// ID of the plugin whose installation failed.
        plugin: &'static str,
        /// Underlying error returned by [`Plugin::install`].
        source: BoxError,
    },
}

impl fmt::Display for BuildError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DuplicatePlugin { id } => write!(f, "duplicate plugin id `{id}`"),
            Self::MissingDependency { plugin, dependency } => {
                write!(
                    f,
                    "plugin `{plugin}` requires missing plugin `{dependency}`"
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
            Self::InstallFailed { plugin, source } => {
                write!(f, "plugin `{plugin}` failed to install: {source}")
            }
        }
    }
}

impl Error for BuildError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::InstallFailed { source, .. } => Some(source.as_ref()),
            Self::DuplicatePlugin { .. }
            | Self::MissingDependency { .. }
            | Self::DependencyCycle { .. }
            | Self::DuplicateService { .. } => None,
        }
    }
}

struct ServiceEntry {
    provider: &'static str,
    value: Box<dyn Any + Send + Sync>,
}

/// Mutable capability registry passed to [`Plugin::install`].
///
/// Plugins use [`Registry::provide`] to publish at most one singleton service
/// per interface type `T`, [`Registry::extend`] to contribute one of zero or
/// more implementations for an extension interface type `T`, and
/// [`Registry::service`] / [`Registry::extensions`] to inspect capabilities
/// registered by previously installed plugins.
pub struct Registry {
    current_plugin: &'static str,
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
            current_plugin: "<unknown>",
            services: HashMap::new(),
            extensions: HashMap::new(),
        }
    }

    pub(crate) fn set_current_plugin(&mut self, plugin: &'static str) {
        self.current_plugin = plugin;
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
                plugin: self.current_plugin,
                existing_plugin: existing.provider,
            });
        }
        self.services.insert(
            type_id,
            ServiceEntry {
                provider: self.current_plugin,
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

/// Builder that collects explicitly selected plugins, validates their
/// dependency graph, and installs them into an immutable [`App`].
#[derive(Default)]
pub struct AppBuilder {
    plugins: Vec<Box<dyn Plugin>>,
}

impl fmt::Debug for AppBuilder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let ids: Vec<&'static str> = self.plugins.iter().map(Plugin::id).collect();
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
        self.plugins.push(Box::new(plugin));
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
        let order = resolve_order(&self.plugins)?;
        let mut registry = Registry::new();
        let mut installed = Vec::with_capacity(order.len());

        for idx in order {
            let plugin = &self.plugins[idx];
            let plugin_id = plugin.id();
            registry.set_current_plugin(plugin_id);
            if let Err(err) = plugin.install(&mut registry) {
                return match err.downcast::<DuplicateServiceError>() {
                    Ok(dup) => Err(BuildError::DuplicateService {
                        plugin: dup.plugin,
                        existing_plugin: dup.existing_plugin,
                        service: dup.service,
                    }),
                    Err(source) => Err(BuildError::InstallFailed {
                        plugin: plugin_id,
                        source,
                    }),
                };
            }
            installed.push(plugin_id);
        }

        Ok(App {
            registry,
            installed,
        })
    }
}

/// Immutable, per-host capability registry produced by [`AppBuilder::build`].
///
/// `App` owns the registered singleton services and extension slices and keeps
/// them alive independently of the plugin installers that created them.
pub struct App {
    registry: Registry,
    installed: Vec<&'static str>,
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
    pub fn installed(&self) -> &[&'static str] {
        &self.installed
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum VisitState {
    Unvisited,
    Visiting,
    Visited,
}

fn resolve_order(plugins: &[Box<dyn Plugin>]) -> Result<Vec<usize>, BuildError> {
    let mut index_by_id = HashMap::with_capacity(plugins.len());
    for (idx, plugin) in plugins.iter().enumerate() {
        let id = plugin.id();
        if index_by_id.insert(id, idx).is_some() {
            return Err(BuildError::DuplicatePlugin { id });
        }
    }

    for plugin in plugins {
        let plugin_id = plugin.id();
        for &dependency in plugin.requires() {
            if !index_by_id.contains_key(dependency) {
                return Err(BuildError::MissingDependency {
                    plugin: plugin_id,
                    dependency,
                });
            }
        }
    }

    let mut state = vec![VisitState::Unvisited; plugins.len()];
    let mut stack = Vec::with_capacity(plugins.len());
    let mut order = Vec::with_capacity(plugins.len());

    for idx in 0..plugins.len() {
        if state[idx] == VisitState::Unvisited {
            visit(
                idx,
                plugins,
                &index_by_id,
                &mut state,
                &mut stack,
                &mut order,
            )?;
        }
    }

    Ok(order)
}

fn visit(
    idx: usize,
    plugins: &[Box<dyn Plugin>],
    index_by_id: &HashMap<&'static str, usize>,
    state: &mut [VisitState],
    stack: &mut Vec<usize>,
    order: &mut Vec<usize>,
) -> Result<(), BuildError> {
    state[idx] = VisitState::Visiting;
    stack.push(idx);

    for &dep_id in plugins[idx].requires() {
        if let Some(&dep_idx) = index_by_id.get(dep_id) {
            match state[dep_idx] {
                VisitState::Visited => {}
                VisitState::Visiting => {
                    let cycle_start = stack.iter().position(|&item| item == dep_idx).unwrap_or(0);
                    let mut cycle: Vec<&'static str> = stack[cycle_start..]
                        .iter()
                        .map(|&item| plugins[item].id())
                        .collect();
                    cycle.push(dep_id);
                    return Err(BuildError::DependencyCycle { cycle });
                }
                VisitState::Unvisited => {
                    visit(dep_idx, plugins, index_by_id, state, stack, order)?;
                }
            }
        }
    }

    stack.pop();
    state[idx] = VisitState::Visited;
    order.push(idx);
    Ok(())
}
