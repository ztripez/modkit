// @locus component: plugin_registry
// @locus depends: composition

use crate::composition::{Entries, Registration, resolve};
use crate::{BoxError, BuildError, InstallPlan, Installer, Plugin, PluginDescriptor};

/// A host's available plugins, indexed by exact ID before installation.
///
/// Unlike [`crate::Registry`], this inventory contains no installed services.
/// Choose roots with [`Self::plan`] to consume it and select their prerequisites.
#[derive(Default)]
pub struct PluginRegistry {
    entries: Entries,
}

impl PluginRegistry {
    /// Create an empty inventory for one application.
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a linked installer, reading its ID and requirements once.
    ///
    /// # Errors
    ///
    /// Returns [`BuildError::DuplicatePlugin`] if the ID is already registered.
    pub fn register(&mut self, plugin: impl Plugin + 'static) -> Result<(), BuildError> {
        Registration::builtin(plugin).insert(&mut self.entries)
    }

    /// Register runtime metadata and a factory for its installer.
    ///
    /// The factory runs only when building a plan containing this plugin.
    /// All selected factories must succeed before the first installer runs.
    ///
    /// # Errors
    ///
    /// Returns [`BuildError::DuplicatePlugin`] without replacing the original.
    pub fn register_deferred(
        &mut self,
        descriptor: PluginDescriptor,
        prepare: impl FnOnce(&PluginDescriptor) -> Result<Installer, BoxError> + Send + Sync + 'static,
    ) -> Result<(), BuildError> {
        Registration {
            descriptor,
            prepare: Box::new(prepare),
        }
        .insert(&mut self.entries)
    }

    /// Inspect a plugin by exact ID without preparing it.
    pub fn get(&self, id: &str) -> Option<&PluginDescriptor> {
        self.entries.get(id).map(|entry| &entry.descriptor)
    }

    /// List available plugins in ascending ID order without preparing them.
    pub fn list(&self) -> impl ExactSizeIterator<Item = &PluginDescriptor> {
        self.entries.values().map(|entry| &entry.descriptor)
    }

    /// Resolve root IDs in request order, visiting prerequisites first and once.
    ///
    /// # Errors
    ///
    /// Reports an unknown root, missing prerequisite or cycle in the selection.
    pub fn plan(
        self,
        roots: impl IntoIterator<Item = impl AsRef<str>>,
    ) -> Result<InstallPlan, BuildError> {
        resolve(self.entries, roots)
    }
}
