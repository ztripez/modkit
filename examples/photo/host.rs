// @locus component: photo
// @locus depends: composition
// @locus depends: registry
// @locus depends: plugin_registry

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use modkit::{BoxError, BuildError, Plugin, PluginRegistry, PluginResult, Registry};

// --- Application-owned domain contracts ---

#[derive(Debug, Clone)]
struct PhotoRecord {
    id: String,
    format: String,
    width: u32,
    height: u32,
}

trait MediaStorage: Send + Sync {
    fn save(&self, record: PhotoRecord);
    fn get(&self, id: &str) -> Option<PhotoRecord>;
    fn backend_name(&self) -> &'static str;
}

pub trait MediaDecoder: Send + Sync {
    fn format(&self) -> &str;
    fn decode_dimensions(&self, bytes: &[u8]) -> Result<Option<(u32, u32)>, BoxError>;
}

// --- Storage provider plugin (singleton) ---

struct MemoryStorage {
    namespace: String,
    records: Mutex<BTreeMap<String, PhotoRecord>>,
}

impl MediaStorage for MemoryStorage {
    fn save(&self, record: PhotoRecord) {
        if let Ok(mut guard) = self.records.lock() {
            guard.insert(record.id.clone(), record);
        }
    }

    fn get(&self, id: &str) -> Option<PhotoRecord> {
        self.records
            .lock()
            .ok()
            .and_then(|guard| guard.get(id).cloned())
    }

    fn backend_name(&self) -> &'static str {
        let _ = &self.namespace;
        "memory"
    }
}

struct MemoryStoragePlugin {
    namespace: String,
}

impl Plugin for MemoryStoragePlugin {
    fn id(&self) -> &'static str {
        "storage-memory"
    }

    fn install(&self, registry: &mut Registry) -> PluginResult {
        registry.provide::<dyn MediaStorage>(Arc::new(MemoryStorage {
            namespace: self.namespace.clone(),
            records: Mutex::new(BTreeMap::new()),
        }))?;
        Ok(())
    }
}

// --- Decoder plugins (multi-provider extensions) ---

struct JpegDecoder;

impl MediaDecoder for JpegDecoder {
    fn format(&self) -> &'static str {
        "jpeg"
    }

    fn decode_dimensions(&self, bytes: &[u8]) -> Result<Option<(u32, u32)>, BoxError> {
        Ok(bytes.starts_with(&[0xFF, 0xD8]).then_some((1920, 1080)))
    }
}

struct JpegDecoderPlugin;

impl Plugin for JpegDecoderPlugin {
    fn id(&self) -> &'static str {
        "decoder-jpeg"
    }

    fn requires(&self) -> &'static [&'static str] {
        &["storage-memory"]
    }

    fn install(&self, registry: &mut Registry) -> PluginResult {
        registry.extend::<dyn MediaDecoder>(Arc::new(JpegDecoder));
        Ok(())
    }
}

struct PngDecoder;

impl MediaDecoder for PngDecoder {
    fn format(&self) -> &'static str {
        "png"
    }

    fn decode_dimensions(&self, bytes: &[u8]) -> Result<Option<(u32, u32)>, BoxError> {
        Ok(bytes.starts_with(b"\x89PNG").then_some((1280, 720)))
    }
}

struct PngDecoderPlugin;

impl Plugin for PngDecoderPlugin {
    fn id(&self) -> &'static str {
        "decoder-png"
    }

    fn requires(&self) -> &'static [&'static str] {
        &["storage-memory"]
    }

    fn install(&self, registry: &mut Registry) -> PluginResult {
        registry.extend::<dyn MediaDecoder>(Arc::new(PngDecoder));
        Ok(())
    }
}

pub fn builtins() -> Result<PluginRegistry, BuildError> {
    let mut plugins = PluginRegistry::new();
    plugins.register(JpegDecoderPlugin)?;
    plugins.register(PngDecoderPlugin)?;
    plugins.register(MemoryStoragePlugin {
        namespace: "gallery".to_string(),
    })?;
    Ok(plugins)
}

pub fn run(plugins: PluginRegistry, args: &[String]) -> Result<(), BoxError> {
    let (roots, files) = match args {
        [] => ("decoder-jpeg,decoder-png", &[][..]),
        [flag] if flag == "--list" => {
            for plugin in plugins.list() {
                print!("{}  {}", plugin.id, plugin.origin);
                if let Some(version) = &plugin.version {
                    print!("  v{version}");
                }
                if !plugin.requires.is_empty() {
                    print!("  requires {}", plugin.requires.join(", "));
                }
                println!();
            }
            return Ok(());
        }
        [flag, ids] if flag == "--plan" => {
            let plan = plugins.plan(ids.split(','))?;
            for step in plan.steps() {
                print!("{}", step.descriptor.id);
                if step.requested {
                    print!("  requested");
                }
                if !step.required_by.is_empty() {
                    print!("  required by {}", step.required_by.join(", "));
                }
                println!();
            }
            return Ok(());
        }
        [flag, ids, files @ ..] if flag == "--enable" => (ids.as_str(), files),
        _ => return Err("expected --list, --plan ID[,ID] or --enable ID[,ID] [FILES...]".into()),
    };
    let app = plugins.plan(roots.split(','))?.build()?;
    println!("installed plugins: {}", app.installed().join(", "));
    let storage = app
        .service::<dyn MediaStorage>()
        .ok_or("missing MediaStorage service")?;
    // Keep only the capabilities. Each native decoder must retain its own code.
    let decoders = app.extensions::<dyn MediaDecoder>().to_vec();
    drop(app);
    println!("storage backend: {}", storage.backend_name());

    if files.is_empty() {
        let samples: [(&str, &[u8]); 2] = [
            ("IMG_0001.jpg", &[0xFF, 0xD8, 0xFF, 0xE0]),
            ("SCREENSHOT.png", b"\x89PNG\r\n\x1a\n"),
        ];
        for (id, payload) in samples {
            store_photo(storage.as_ref(), &decoders, id, payload)?;
        }
    } else {
        for id in files {
            let payload = std::fs::read(id).map_err(|error| format!("{id}: {error}"))?;
            if !store_photo(storage.as_ref(), &decoders, id, &payload)? {
                return Err(format!("no decoder matched `{id}`").into());
            }
        }
    }
    Ok(())
}

fn store_photo(
    storage: &dyn MediaStorage,
    decoders: &[Arc<dyn MediaDecoder>],
    id: &str,
    payload: &[u8],
) -> Result<bool, BoxError> {
    for decoder in decoders {
        let Some((width, height)) = decoder
            .decode_dimensions(payload)
            .map_err(|error| format!("{id}: {error}"))?
        else {
            continue;
        };
        storage.save(PhotoRecord {
            id: id.to_string(),
            format: decoder.format().to_owned(),
            width,
            height,
        });
        let record = storage
            .get(id)
            .ok_or_else(|| format!("failed to store `{id}`"))?;
        println!(
            "stored {} ({}, {}x{})",
            record.id, record.format, record.width, record.height
        );
        return Ok(true);
    }
    Ok(false)
}
