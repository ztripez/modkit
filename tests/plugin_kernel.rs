//! Integration tests for the Modkit plugin composition kernel.

// @locus component: kernel_tests
// @locus depends: composition
// @locus depends: registry
// @locus depends: plugin_registry

use std::error::Error;
use std::fmt;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Weak};

use modkit::{App, AppBuilder, BuildError, Plugin, PluginRegistry, PluginResult, Registry};

trait Storage: Send + Sync {
    fn kind(&self) -> &'static str;
}

trait Decoder: Send + Sync {
    fn name(&self) -> &'static str;
}

struct StaticStorage(&'static str);

impl Storage for StaticStorage {
    fn kind(&self) -> &'static str {
        self.0
    }
}

struct StaticDecoder(&'static str);

impl Decoder for StaticDecoder {
    fn name(&self) -> &'static str {
        self.0
    }
}

struct StoragePlugin {
    id: &'static str,
    kind: &'static str,
    deps: &'static [&'static str],
}

impl Plugin for StoragePlugin {
    fn id(&self) -> &'static str {
        self.id
    }

    fn requires(&self) -> &'static [&'static str] {
        self.deps
    }

    fn install(&self, registry: &mut Registry) -> PluginResult {
        registry.provide::<dyn Storage>(Arc::new(StaticStorage(self.kind)))?;
        Ok(())
    }
}

struct DecoderPlugin {
    id: &'static str,
    decoder: &'static str,
    deps: &'static [&'static str],
    seen_storage: Option<Arc<Mutex<Option<&'static str>>>>,
}

impl Plugin for DecoderPlugin {
    fn id(&self) -> &'static str {
        self.id
    }

    fn requires(&self) -> &'static [&'static str] {
        self.deps
    }

    fn install(&self, registry: &mut Registry) -> PluginResult {
        if let Some(slot) = &self.seen_storage {
            let observed = registry.service::<dyn Storage>().map(|svc| svc.kind());
            if let Ok(mut guard) = slot.lock() {
                *guard = observed;
            }
        }
        registry.extend::<dyn Decoder>(Arc::new(StaticDecoder(self.decoder)));
        Ok(())
    }
}

struct NoopPlugin {
    id: &'static str,
    deps: &'static [&'static str],
}

impl Plugin for NoopPlugin {
    fn id(&self) -> &'static str {
        self.id
    }

    fn requires(&self) -> &'static [&'static str] {
        self.deps
    }

    fn install(&self, _registry: &mut Registry) -> PluginResult {
        Ok(())
    }
}

#[test]
fn resolves_dependency_order_and_exposes_prerequisite_services() {
    let seen = Arc::new(Mutex::new(None));
    let app = AppBuilder::new()
        .with(DecoderPlugin {
            id: "decoder-jpeg",
            decoder: "jpeg",
            deps: &["storage"],
            seen_storage: Some(Arc::clone(&seen)),
        })
        .with(StoragePlugin {
            id: "storage",
            kind: "sqlite",
            deps: &[],
        })
        .build();

    let Ok(app) = app else {
        panic!("expected valid build");
    };

    assert_eq!(app.installed(), &["storage", "decoder-jpeg"]);
    assert_eq!(
        app.service::<dyn Storage>().map(|svc| svc.kind()),
        Some("sqlite")
    );
    let observed = seen.lock().ok().and_then(|guard| *guard);
    assert_eq!(observed, Some("sqlite"));
}

#[test]
fn preserves_registration_order_for_independent_plugins_and_extensions() {
    let app = AppBuilder::new()
        .with(DecoderPlugin {
            id: "dec-a",
            decoder: "jpeg",
            deps: &[],
            seen_storage: None,
        })
        .with(DecoderPlugin {
            id: "dec-b",
            decoder: "png",
            deps: &[],
            seen_storage: None,
        })
        .with(DecoderPlugin {
            id: "dec-c",
            decoder: "webp",
            deps: &[],
            seen_storage: None,
        })
        .build();

    let Ok(app) = app else {
        panic!("expected valid build");
    };

    assert_eq!(app.installed(), &["dec-a", "dec-b", "dec-c"]);
    let names: Vec<&'static str> = app
        .extensions::<dyn Decoder>()
        .iter()
        .map(|decoder| decoder.name())
        .collect();
    assert_eq!(names, vec!["jpeg", "png", "webp"]);
}

#[test]
fn rejects_duplicate_plugin_ids() {
    let err = AppBuilder::new()
        .with(NoopPlugin {
            id: "dup",
            deps: &[],
        })
        .with(NoopPlugin {
            id: "dup",
            deps: &[],
        })
        .build();

    match err {
        Err(BuildError::DuplicatePlugin { id, .. }) => assert_eq!(id, "dup"),
        other => panic!("expected DuplicatePlugin, got {other:?}"),
    }
}

#[test]
fn rejects_missing_dependency() {
    let err = AppBuilder::new()
        .with(NoopPlugin {
            id: "decoder",
            deps: &["storage"],
        })
        .build();

    match err {
        Err(BuildError::MissingDependency {
            plugin, dependency, ..
        }) => {
            assert_eq!(plugin, "decoder");
            assert_eq!(dependency, "storage");
        }
        other => panic!("expected MissingDependency, got {other:?}"),
    }
}

#[test]
fn rejects_dependency_cycles() {
    let err = AppBuilder::new()
        .with(NoopPlugin {
            id: "a",
            deps: &["b"],
        })
        .with(NoopPlugin {
            id: "b",
            deps: &["c"],
        })
        .with(NoopPlugin {
            id: "c",
            deps: &["a"],
        })
        .build();

    match err {
        Err(BuildError::DependencyCycle { cycle }) => {
            assert_eq!(cycle, vec!["a", "b", "c", "a"]);
        }
        other => panic!("expected DependencyCycle, got {other:?}"),
    }

    let self_cycle = AppBuilder::new()
        .with(NoopPlugin {
            id: "self-loop",
            deps: &["self-loop"],
        })
        .build();

    match self_cycle {
        Err(BuildError::DependencyCycle { cycle }) => {
            assert_eq!(cycle, vec!["self-loop", "self-loop"]);
        }
        other => panic!("expected self DependencyCycle, got {other:?}"),
    }
}

#[test]
fn rejects_duplicate_singleton_service() {
    let err = AppBuilder::new()
        .with(StoragePlugin {
            id: "storage-sqlite",
            kind: "sqlite",
            deps: &[],
        })
        .with(StoragePlugin {
            id: "storage-memory",
            kind: "memory",
            deps: &[],
        })
        .build();

    match err {
        Err(BuildError::DuplicateService {
            plugin,
            existing_plugin,
            service,
        }) => {
            assert_eq!(plugin, "storage-memory");
            assert_eq!(existing_plugin, "storage-sqlite");
            assert!(
                service.contains("Storage"),
                "unexpected type name: {service}"
            );
        }
        other => panic!("expected DuplicateService, got {other:?}"),
    }
}

#[test]
fn host_selects_alternative_singleton_provider_explicitly() {
    let app_sqlite = AppBuilder::new()
        .with(StoragePlugin {
            id: "storage",
            kind: "sqlite",
            deps: &[],
        })
        .build();
    let app_memory = AppBuilder::new()
        .with(StoragePlugin {
            id: "storage",
            kind: "memory",
            deps: &[],
        })
        .build();

    let (Ok(app_sqlite), Ok(app_memory)) = (app_sqlite, app_memory) else {
        panic!("expected both builds to succeed");
    };

    assert_eq!(
        app_sqlite.service::<dyn Storage>().map(|svc| svc.kind()),
        Some("sqlite")
    );
    assert_eq!(
        app_memory.service::<dyn Storage>().map(|svc| svc.kind()),
        Some("memory")
    );
}

#[test]
fn isolated_apps_do_not_cross_contaminate() {
    let app_one = AppBuilder::new()
        .with(StoragePlugin {
            id: "storage",
            kind: "sqlite",
            deps: &[],
        })
        .with(DecoderPlugin {
            id: "dec-jpeg",
            decoder: "jpeg",
            deps: &[],
            seen_storage: None,
        })
        .build();

    let app_two = AppBuilder::new()
        .with(DecoderPlugin {
            id: "dec-png",
            decoder: "png",
            deps: &[],
            seen_storage: None,
        })
        .build();

    let (Ok(app_one), Ok(app_two)) = (app_one, app_two) else {
        panic!("expected both isolated apps to build");
    };

    assert_eq!(
        app_one.service::<dyn Storage>().map(|svc| svc.kind()),
        Some("sqlite")
    );
    assert!(app_two.service::<dyn Storage>().is_none());

    let one_decoders: Vec<&'static str> = app_one
        .extensions::<dyn Decoder>()
        .iter()
        .map(|decoder| decoder.name())
        .collect();
    let two_decoders: Vec<&'static str> = app_two
        .extensions::<dyn Decoder>()
        .iter()
        .map(|decoder| decoder.name())
        .collect();

    assert_eq!(one_decoders, vec!["jpeg"]);
    assert_eq!(two_decoders, vec!["png"]);
}

struct TrackedService {
    alive: Arc<AtomicUsize>,
}

impl Storage for TrackedService {
    fn kind(&self) -> &'static str {
        "tracked"
    }
}

impl Drop for TrackedService {
    fn drop(&mut self) {
        self.alive.fetch_sub(1, Ordering::SeqCst);
    }
}

struct DropTrackingPlugin {
    installer_dropped: Arc<AtomicBool>,
    service_alive: Arc<AtomicUsize>,
}

impl Drop for DropTrackingPlugin {
    fn drop(&mut self) {
        self.installer_dropped.store(true, Ordering::SeqCst);
    }
}

impl Plugin for DropTrackingPlugin {
    fn id(&self) -> &'static str {
        "drop-tracking"
    }

    fn install(&self, registry: &mut Registry) -> PluginResult {
        self.service_alive.fetch_add(1, Ordering::SeqCst);
        registry.provide::<dyn Storage>(Arc::new(TrackedService {
            alive: Arc::clone(&self.service_alive),
        }))?;
        Ok(())
    }
}

#[test]
fn plugin_installers_drop_on_build_while_registered_arcs_survive() {
    let installer_dropped = Arc::new(AtomicBool::new(false));
    let service_alive = Arc::new(AtomicUsize::new(0));

    let app = AppBuilder::new()
        .with(DropTrackingPlugin {
            installer_dropped: Arc::clone(&installer_dropped),
            service_alive: Arc::clone(&service_alive),
        })
        .build();

    let Ok(app) = app else {
        panic!("expected build to succeed");
    };

    assert!(installer_dropped.load(Ordering::SeqCst));
    assert_eq!(service_alive.load(Ordering::SeqCst), 1);

    let cloned_arc = app.service::<dyn Storage>();
    assert!(cloned_arc.is_some());

    drop(app);
    assert_eq!(
        service_alive.load(Ordering::SeqCst),
        1,
        "Arc owner should keep service alive after App drops"
    );

    drop(cloned_arc);
    assert_eq!(service_alive.load(Ordering::SeqCst), 0);
}

#[derive(Debug)]
struct CustomInstallError(&'static str);

impl fmt::Display for CustomInstallError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

impl Error for CustomInstallError {}

struct SideEffectPlugin {
    external_log: Arc<Mutex<Vec<&'static str>>>,
    registered_weak: Arc<Mutex<Option<Weak<dyn Storage>>>>,
}

impl Plugin for SideEffectPlugin {
    fn id(&self) -> &'static str {
        "side-effect"
    }

    fn install(&self, registry: &mut Registry) -> PluginResult {
        if let Ok(mut log) = self.external_log.lock() {
            log.push("side-effect-installed");
        }
        let svc: Arc<dyn Storage> = Arc::new(StaticStorage("ephemeral"));
        if let Ok(mut weak_slot) = self.registered_weak.lock() {
            *weak_slot = Some(Arc::downgrade(&svc));
        }
        registry.provide::<dyn Storage>(svc)?;
        Ok(())
    }
}

struct FailingPlugin {
    local_resource_cleaned: Arc<AtomicBool>,
}

struct LocalGuard(Arc<AtomicBool>);

impl Drop for LocalGuard {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

impl Plugin for FailingPlugin {
    fn id(&self) -> &'static str {
        "failing"
    }

    fn requires(&self) -> &'static [&'static str] {
        &["side-effect"]
    }

    fn install(&self, _registry: &mut Registry) -> PluginResult {
        let _guard = LocalGuard(Arc::clone(&self.local_resource_cleaned));
        Err(Box::new(CustomInstallError("corrupt configuration")))
    }
}

struct ShouldNotRunPlugin {
    ran: Arc<AtomicBool>,
}

impl Plugin for ShouldNotRunPlugin {
    fn id(&self) -> &'static str {
        "after-failure"
    }

    fn requires(&self) -> &'static [&'static str] {
        &["failing"]
    }

    fn install(&self, _registry: &mut Registry) -> PluginResult {
        self.ran.store(true, Ordering::SeqCst);
        Ok(())
    }
}

#[test]
fn failed_install_attributes_error_aborts_remaining_and_drops_registry_values() {
    let external_log = Arc::new(Mutex::new(Vec::new()));
    let registered_weak = Arc::new(Mutex::new(None));
    let local_resource_cleaned = Arc::new(AtomicBool::new(false));
    let trailing_ran = Arc::new(AtomicBool::new(false));

    let result = AppBuilder::new()
        .with(SideEffectPlugin {
            external_log: Arc::clone(&external_log),
            registered_weak: Arc::clone(&registered_weak),
        })
        .with(FailingPlugin {
            local_resource_cleaned: Arc::clone(&local_resource_cleaned),
        })
        .with(ShouldNotRunPlugin {
            ran: Arc::clone(&trailing_ran),
        })
        .build();

    let Err(err) = result else {
        panic!("expected install failure");
    };

    assert!(err.source().is_some());
    assert!(err.to_string().contains("failing"));
    assert!(err.to_string().contains("corrupt configuration"));

    match err {
        BuildError::InstallFailed { plugin, source } => {
            assert_eq!(plugin, "failing");
            assert_eq!(source.to_string(), "corrupt configuration");
        }
        other => panic!("expected InstallFailed, got {other:?}"),
    }

    assert!(!trailing_ran.load(Ordering::SeqCst));
    assert!(local_resource_cleaned.load(Ordering::SeqCst));

    // Registry-held Arc values are dropped when build aborts.
    let upgraded = registered_weak
        .lock()
        .ok()
        .and_then(|guard| guard.as_ref().and_then(Weak::upgrade));
    assert!(upgraded.is_none());

    // External side effects from already-installed plugins are not rolled back.
    let recorded = external_log
        .lock()
        .map(|guard| guard.clone())
        .unwrap_or_default();
    assert_eq!(recorded, vec!["side-effect-installed"]);
}

#[test]
fn requires_enforces_install_order_only_not_service_presence() {
    let seen = Arc::new(Mutex::new(Some("sentinel")));
    let app = AppBuilder::new()
        .with(NoopPlugin {
            id: "empty-prereq",
            deps: &[],
        })
        .with(DecoderPlugin {
            id: "consumer",
            decoder: "raw",
            deps: &["empty-prereq"],
            seen_storage: Some(Arc::clone(&seen)),
        })
        .build();

    let Ok(app) = app else {
        panic!("expected build to succeed even without a service from prerequisite");
    };

    assert_eq!(app.installed(), &["empty-prereq", "consumer"]);
    let observed = seen.lock().ok().and_then(|guard| *guard);
    assert_eq!(observed, None);
}

#[test]
fn empty_app_and_boxed_plugins_work_and_app_is_send_sync() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<App>();

    let empty = AppBuilder::new().build();
    let Ok(empty) = empty else {
        panic!("expected empty build to succeed");
    };
    let no_plugins: &[&str] = &[];
    assert_eq!(empty.installed(), no_plugins);
    assert!(empty.service::<dyn Storage>().is_none());
    assert!(empty.extensions::<dyn Decoder>().is_empty());

    let boxed: Box<dyn Plugin> = Box::new(StoragePlugin {
        id: "boxed-storage",
        kind: "boxed",
        deps: &[],
    });
    let app = AppBuilder::new().with(boxed).build();
    let Ok(app) = app else {
        panic!("expected boxed plugin build to succeed");
    };
    assert_eq!(
        app.service::<dyn Storage>().map(|svc| svc.kind()),
        Some("boxed")
    );
}

#[test]
fn plans_only_reachable_plugins_in_root_order() -> Result<(), BuildError> {
    let mut plugins = PluginRegistry::new();
    for (id, deps) in [
        ("other", &["absent"][..]),
        ("storage", &[]),
        ("jpeg", &["storage"]),
        ("png", &["storage"]),
    ] {
        plugins.register(NoopPlugin { id, deps })?;
    }
    assert_eq!(
        plugins.list().map(|p| p.id.as_str()).collect::<Vec<_>>(),
        ["jpeg", "other", "png", "storage"]
    );
    let plan = plugins.plan(["png", "jpeg", "png"])?;
    let steps: Vec<_> = plan.steps().collect();
    assert_eq!(steps[0].required_by, ["png", "jpeg"]);
    assert!(!steps[0].requested);
    assert!(steps[1].requested);
    let order: Vec<_> = steps
        .iter()
        .map(|step| step.descriptor.id.clone())
        .collect();
    assert_eq!(order, ["storage", "png", "jpeg"]);
    assert_eq!(plan.build()?.installed(), order);
    Ok(())
}

#[test]
fn selection_reports_unknown_roots_and_missing_dependency_paths() -> Result<(), BuildError> {
    assert!(matches!(PluginRegistry::new().plan(["unknown"]),
        Err(BuildError::UnknownPlugin { id }) if id == "unknown"));
    let mut plugins = PluginRegistry::new();
    plugins.register(NoopPlugin {
        id: "host",
        deps: &["decoder"],
    })?;
    plugins.register(NoopPlugin {
        id: "decoder",
        deps: &["storage"],
    })?;
    assert!(matches!(plugins.plan(["host"]),
        Err(BuildError::MissingDependency { path, .. }) if path == ["host", "decoder", "storage"]));
    Ok(())
}

#[test]
fn preparation_failure_precedes_even_the_prerequisite_installer() -> Result<(), BuildError> {
    let log = Arc::new(Mutex::new(Vec::new()));
    let mut plugins = PluginRegistry::new();
    plugins.register(SideEffectPlugin {
        external_log: Arc::clone(&log),
        registered_weak: Arc::new(Mutex::new(None)),
    })?;
    let prepared = Arc::new(AtomicBool::new(false));
    let observed = Arc::clone(&prepared);
    plugins.register_deferred(
        modkit::PluginDescriptor {
            id: "local".into(),
            requires: vec!["side-effect".into()],
            version: None,
            origin: modkit::PluginOrigin::Local("local.toml".into()),
        },
        move |_| {
            observed.store(true, Ordering::SeqCst);
            Err("incompatible interface".into())
        },
    )?;
    let plan = plugins.plan(["local"])?;
    assert!(!prepared.load(Ordering::SeqCst));
    assert!(
        matches!(plan.build(), Err(BuildError::PrepareFailed { plugin, .. }) if plugin == "local")
    );
    assert!(prepared.load(Ordering::SeqCst));
    assert!(log.lock().is_ok_and(|events| events.is_empty()));
    Ok(())
}
