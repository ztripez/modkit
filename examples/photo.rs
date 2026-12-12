//! Minimal photo-app composition example illustrating Modkit's singleton
//! service and multi-provider extension patterns.

// @locus component: photo
// @locus depends: composition
// @locus depends: registry

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use modkit::{AppBuilder, Plugin, PluginResult, Registry};

// --- Application-owned domain contracts ---

#[derive(Debug, Clone)]
struct PhotoRecord {
    id: String,
    format: &'static str,
    width: u32,
    height: u32,
}

trait MediaStorage: Send + Sync {
    fn save(&self, record: PhotoRecord);
    fn get(&self, id: &str) -> Option<PhotoRecord>;
    fn backend_name(&self) -> &'static str;
}

trait MediaDecoder: Send + Sync {
    fn format(&self) -> &'static str;
    fn can_decode(&self, bytes: &[u8]) -> bool;
    fn decode_dimensions(&self, bytes: &[u8]) -> Option<(u32, u32)>;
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

    fn can_decode(&self, bytes: &[u8]) -> bool {
        bytes.starts_with(&[0xFF, 0xD8])
    }

    fn decode_dimensions(&self, bytes: &[u8]) -> Option<(u32, u32)> {
        self.can_decode(bytes).then_some((1920, 1080))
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

    fn can_decode(&self, bytes: &[u8]) -> bool {
        bytes.starts_with(b"\x89PNG")
    }

    fn decode_dimensions(&self, bytes: &[u8]) -> Option<(u32, u32)> {
        self.can_decode(bytes).then_some((1280, 720))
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

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Host selects implementations explicitly; dependency order puts storage first.
    let app = AppBuilder::new()
        .with(JpegDecoderPlugin)
        .with(PngDecoderPlugin)
        .with(MemoryStoragePlugin {
            namespace: "gallery".to_string(),
        })
        .build()?;

    let storage = app
        .service::<dyn MediaStorage>()
        .ok_or("missing MediaStorage service")?;
    let decoders = app.extensions::<dyn MediaDecoder>();

    let samples: [(&str, &[u8]); 2] = [
        ("IMG_0001.jpg", &[0xFF, 0xD8, 0xFF, 0xE0]),
        ("SCREENSHOT.png", b"\x89PNG\r\n\x1a\n"),
    ];

    for (id, payload) in samples {
        let decoder = decoders
            .iter()
            .find(|decoder| decoder.can_decode(payload))
            .ok_or_else(|| format!("no decoder matched `{id}`"))?;
        let (width, height) = decoder
            .decode_dimensions(payload)
            .ok_or_else(|| format!("failed to decode `{id}`"))?;
        storage.save(PhotoRecord {
            id: id.to_string(),
            format: decoder.format(),
            width,
            height,
        });
    }

    println!("installed plugins: {:?}", app.installed());
    println!("storage backend: {}", storage.backend_name());
    for (id, _) in samples {
        if let Some(record) = storage.get(id) {
            println!(
                "stored {} ({}, {}x{})",
                record.id, record.format, record.width, record.height
            );
        }
    }

    Ok(())
}
