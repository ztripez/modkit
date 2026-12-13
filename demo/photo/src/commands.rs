// @locus component: photo
// @locus depends: plugin_scaffold
// @locus depends: plugin_oci

use std::io;

use clap::Parser;
use modkit_tools::{NewArgs, PackArgs, RustPluginTemplate, UnpackArgs};

use crate::decoder;

/// Create and exchange native photo decoder plugins.
#[derive(Parser)]
#[command(bin_name = "photo plugin")]
enum PluginCommand {
    /// Create a Rust decoder with the photo ABI and working PNG callbacks.
    New(NewArgs),
    /// Package a sidecar and shared library into a local OCI layout.
    Pack(PackArgs),
    /// Extract a tagged local layout into a new plugin directory.
    Unpack(UnpackArgs),
}

pub fn run(args: &[String]) -> io::Result<()> {
    match PluginCommand::parse_from(args) {
        PluginCommand::New(args) => {
            let template = RustPluginTemplate::new(
                decoder::INTERFACE,
                include_str!("../../decoder.rs"),
                include_str!("../template/callbacks.rs"),
            )
            .requires(["storage-memory"])
            .file("README.md", include_bytes!("../template/README.md"));
            let created = args.run(&template)?;
            println!("Created {}", created.project.display());
            println!("Manifest {}", created.manifest.display());
        }
        PluginCommand::Pack(args) => {
            let packed = args.run()?;
            println!(
                "Packed {}:{} ({})",
                packed.layout.display(),
                packed.tag,
                packed.digest
            );
        }
        PluginCommand::Unpack(args) => {
            let unpacked = args.run()?;
            println!(
                "Unpacked {} ({})",
                unpacked.manifest.display(),
                unpacked.digest
            );
            println!("Library {}", unpacked.library.display());
        }
    }
    Ok(())
}
