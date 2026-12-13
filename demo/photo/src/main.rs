//! Photo host for trusted local plugins on Linux.

// @locus component: photo
// @locus depends: composition
// @locus depends: registry
// @locus depends: plugin_registry
// @locus depends: native_loader

mod commands;
#[path = "../../decoder.rs"]
mod decoder;
#[path = "../../../examples/photo/host.rs"]
mod host;

use std::ffi::CStr;
use std::process::ExitCode;
use std::sync::Arc;

use decoder::{Decode, DecoderV1};
use host::MediaDecoder;
use modkit::{BoxError, Installer};
use modkit_native::{Loaded, discover};

struct NativeDecoder {
    format: String,
    decode: Decode,
    _module: Loaded<DecoderV1>,
}

impl MediaDecoder for NativeDecoder {
    fn format(&self) -> &str {
        &self.format
    }

    fn decode_dimensions(&self, bytes: &[u8]) -> Result<Option<(u32, u32)>, BoxError> {
        let (mut width, mut height) = (0, 0);
        // SAFETY: The adapter owns the module. All three buffers remain valid
        // and disjoint for this synchronous call into a trusted decoder.
        let status = unsafe { (self.decode)(bytes.as_ptr(), bytes.len(), &mut width, &mut height) };
        match status {
            decoder::OK => Ok(Some((width, height))),
            decoder::UNSUPPORTED => Ok(None),
            decoder::MALFORMED => Err(format!("malformed {} data", self.format).into()),
            other => Err(format!("{} decoder returned status {other}", self.format).into()),
        }
    }
}

fn adapt(module: Loaded<DecoderV1>) -> Result<Installer, BoxError> {
    let methods = module.methods();
    let decode = methods.decode.ok_or("missing decode callback")?;
    let format = methods.format.ok_or("missing format callback")?;
    // SAFETY: The loader validated the interface and the module is still live.
    let name = unsafe { format() };
    if name.is_null() {
        return Err("null decoder format".into());
    }
    // SAFETY: photo.decoder.v1 guarantees this C string until unload.
    let format = unsafe { CStr::from_ptr(name) }.to_str()?.to_owned();
    let decoder: Arc<dyn MediaDecoder> = Arc::new(NativeDecoder {
        format,
        decode,
        _module: module,
    });
    Ok(Box::new(move |registry| {
        registry.extend(Arc::clone(&decoder));
        Ok(())
    }))
}

fn run(args: &[String]) -> Result<(), BoxError> {
    if args.first().is_some_and(|arg| arg == "plugin") {
        return Ok(commands::run(args)?);
    }
    if matches!(args, [flag] if flag == "-h" || flag == "--help") {
        println!(
            "Usage: photo [--plugins DIR] [--list | --plan IDS | --enable IDS [FILES...]]\n\
             \u{20}      photo plugin <new|pack|unpack> [OPTIONS]\n\n\
             Use comma-separated plugin IDs. Only load plugins from trusted directories.\n\
             Run 'photo plugin --help' for plugin authoring commands."
        );
        return Ok(());
    }
    let mut plugins = host::builtins()?;
    let args = match args {
        [flag, directory, rest @ ..] if flag == "--plugins" => {
            for plugin in discover(directory)? {
                // SAFETY: This CLI requires an explicitly trusted directory.
                // The shared DecoderV1 layout implements photo.decoder.v1 and
                // adapt keeps its Loaded handle alongside every live callback.
                unsafe { plugin.register(&mut plugins, decoder::INTERFACE, adapt)? };
            }
            rest
        }
        _ => args,
    };
    host::run(plugins, args)
}

fn main() -> ExitCode {
    match run(&std::env::args().skip(1).collect::<Vec<_>>()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
