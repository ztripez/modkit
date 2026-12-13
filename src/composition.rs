// @locus component: composition
// @locus depends: registry

use std::collections::{BTreeMap, HashMap, btree_map::Entry};
use std::fmt;
use std::path::PathBuf;

use crate::{App, BoxError, BuildError, DuplicateServiceError, Plugin, PluginResult, Registry};

/// Where an available plugin was registered.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PluginOrigin {
    /// A linked installer, identified for diagnostics by its Rust type.
    BuiltIn(&'static str),
    /// A manifest on the local filesystem.
    Local(PathBuf),
}

impl fmt::Display for PluginOrigin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BuiltIn(name) => write!(f, "built-in {name}"),
            Self::Local(path) => write!(f, "local {}", path.display()),
        }
    }
}

/// Host-owned metadata that can be inspected without preparing a plugin.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PluginDescriptor {
    /// Exact ID, unique within a host's inventory.
    pub id: String,
    /// Prerequisite IDs in traversal order.
    pub requires: Vec<String>,
    /// Informational release version, when known.
    pub version: Option<String>,
    /// Source of this registration.
    pub origin: PluginOrigin,
}

/// A prepared installer called once with the application's capability registry.
pub type Installer = Box<dyn Fn(&mut Registry) -> PluginResult + Send + Sync>;

type Prepare = Box<dyn FnOnce(&PluginDescriptor) -> Result<Installer, BoxError> + Send + Sync>;

pub(crate) struct Registration {
    pub descriptor: PluginDescriptor,
    pub prepare: Prepare,
}

pub(crate) type Entries = BTreeMap<String, Registration>;

impl Registration {
    pub fn builtin<P: Plugin + 'static>(plugin: P) -> Self {
        Self {
            descriptor: PluginDescriptor {
                id: plugin.id().to_owned(),
                requires: plugin.requires().iter().map(|s| (*s).to_owned()).collect(),
                version: None,
                origin: PluginOrigin::BuiltIn(std::any::type_name::<P>()),
            },
            prepare: Box::new(move |_| Ok(Box::new(move |registry| plugin.install(registry)))),
        }
    }

    pub fn insert(self, entries: &mut Entries) -> Result<(), BuildError> {
        match entries.entry(self.descriptor.id.clone()) {
            Entry::Vacant(slot) => {
                slot.insert(self);
                Ok(())
            }
            Entry::Occupied(slot) => Err(BuildError::DuplicatePlugin {
                id: self.descriptor.id,
                existing: slot.get().descriptor.origin.clone(),
                duplicate: self.descriptor.origin,
            }),
        }
    }
}

/// One plugin in installation order, including all reasons for its selection.
#[derive(Debug)]
pub struct PlannedPlugin {
    /// The registered metadata used to resolve this plan.
    pub descriptor: PluginDescriptor,
    /// Whether this ID was explicitly requested by the host.
    pub requested: bool,
    /// Selected plugins that directly require this one, in traversal order.
    pub required_by: Vec<String>,
}

/// A resolved selection. Inspecting it never prepares or installs plugins.
pub struct InstallPlan {
    steps: Vec<(PlannedPlugin, Prepare)>,
}

impl fmt::Debug for InstallPlan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.steps()).finish()
    }
}

impl InstallPlan {
    /// The exact order that [`Self::build`] will use.
    pub fn steps(&self) -> impl ExactSizeIterator<Item = &PlannedPlugin> {
        self.steps.iter().map(|(step, _)| step)
    }

    /// Prepare all selected plugins, then run their installers in plan order.
    ///
    /// # Errors
    ///
    /// The first preparation error stops the build before any installation.
    /// A conflicting singleton or a failing installer drops the partial registry.
    pub fn build(self) -> Result<App, BuildError> {
        let mut prepared = Vec::with_capacity(self.steps.len());
        for (step, prepare) in self.steps {
            let installer =
                prepare(&step.descriptor).map_err(|source| BuildError::PrepareFailed {
                    plugin: step.descriptor.id.clone(),
                    source,
                })?;
            prepared.push((step.descriptor.id, installer));
        }

        let mut registry = Registry::new();
        for (id, install) in &prepared {
            registry.set_current_plugin(id);
            if let Err(error) = install(&mut registry) {
                return Err(match error.downcast::<DuplicateServiceError>() {
                    Ok(dup) => BuildError::DuplicateService {
                        plugin: dup.plugin,
                        existing_plugin: dup.existing_plugin,
                        service: dup.service,
                    },
                    Err(source) => BuildError::InstallFailed {
                        plugin: id.clone(),
                        source,
                    },
                });
            }
        }
        Ok(App {
            registry,
            installed: prepared.into_iter().map(|(id, _)| id).collect(),
        })
    }
}

pub(crate) fn resolve(
    entries: Entries,
    roots: impl IntoIterator<Item = impl AsRef<str>>,
) -> Result<InstallPlan, BuildError> {
    let mut resolver = Resolver {
        pending: entries,
        visiting: Vec::new(),
        positions: HashMap::new(),
        plan: InstallPlan { steps: Vec::new() },
    };
    for root in roots {
        resolver.visit(root.as_ref())?;
    }
    Ok(resolver.plan)
}

// Each entry moves from pending, through the current DFS path, into the plan.
// Only the requested subgraph needs to be complete and acyclic.
struct Resolver {
    pending: Entries,
    visiting: Vec<String>,
    positions: HashMap<String, usize>,
    plan: InstallPlan,
}

impl Resolver {
    fn visit(&mut self, id: &str) -> Result<(), BuildError> {
        let index = if let Some(&index) = self.positions.get(id) {
            index
        } else {
            let Some(entry) = self.pending.remove(id) else {
                return Err(self.unresolved(id));
            };
            self.visiting.push(id.to_owned());
            for dep in &entry.descriptor.requires {
                self.visit(dep)?;
            }
            self.visiting.pop();

            let index = self.plan.steps.len();
            self.positions.insert(id.to_owned(), index);
            self.plan.steps.push((
                PlannedPlugin {
                    descriptor: entry.descriptor,
                    requested: false,
                    required_by: Vec::new(),
                },
                entry.prepare,
            ));
            index
        };

        let step = &mut self.plan.steps[index].0;
        if let Some(parent) = self.visiting.last() {
            if !step.required_by.contains(parent) {
                step.required_by.push(parent.clone());
            }
        } else {
            step.requested = true;
        }
        Ok(())
    }

    fn unresolved(&self, id: &str) -> BuildError {
        if let Some(start) = self.visiting.iter().position(|v| v == id) {
            let mut cycle = self.visiting[start..].to_vec();
            cycle.push(id.to_owned());
            return BuildError::DependencyCycle { cycle };
        }
        if let Some(parent) = self.visiting.last() {
            let mut path = self.visiting.clone();
            path.push(id.to_owned());
            return BuildError::MissingDependency {
                plugin: parent.clone(),
                dependency: id.to_owned(),
                path,
            };
        }
        BuildError::UnknownPlugin { id: id.to_owned() }
    }
}
