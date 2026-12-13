# modkit-tools

Embed plugin authoring in a Rust application on Linux. Use `scaffold`, `pack`
and `unpack` directly or enable the optional `clap` feature. The helpers
never run Cargo, load plugins or contact a registry. Rust 1.85 is the minimum.

For the 0.3 development checkout, add the crate from its directory.

```sh
cargo add --path /path/to/modkit/modkit-tools
```

## Generate a Rust plugin

Supply your interface ID, the ABI module and a working callbacks module.
The callbacks module exposes a `Methods` alias for your C-compatible function
table and a `METHODS` constant with its implementation.

```rust,no_run
use modkit_tools::{RustPluginTemplate, ScaffoldOptions, scaffold};

fn main() -> std::io::Result<()> {
    let abi = r#"#[repr(C)]
pub struct CounterV1 {
    pub value: extern "C" fn() -> u32,
}
"#;
    let callbacks = r#"pub type Methods = crate::abi::CounterV1;
pub const METHODS: Methods = Methods { value };

extern "C" fn value() -> u32 { 42 }
"#;
    let template = RustPluginTemplate::new(c"counter.v1", abi, callbacks)
        .requires(["storage"])
        .file("README.md", b"Edit src/callbacks.rs, then run cargo build --release.");
    let project = scaffold(&template, &ScaffoldOptions::new("counter-basic"))?;
    println!("{}", project.manifest.display());
    Ok(())
}
```

For a larger interface, use `include_str!` to embed the same source file
you compile into the host. See the [photo host](https://github.com/ztripez/modkit/blob/main/demo/photo/src/commands.rs).
Extra files can include binary data. Paths must be relative to the project
and unique, including the generated files.

The project contains `Cargo.toml`, `<id>.plugin.toml`, `src/lib.rs`,
`src/abi.rs` and `src/callbacks.rs`. Modkit generates the `modkit_plugin_v1`
entry and the manifest from the same ID and interface. The initial plugin
version defaults to `0.1.0`. Use an ASCII letter followed by letters,
digits, underscores or hyphens for the project ID. The library for
`counter-basic` is `libcounter_basic.so`.

Build the project with `cargo build --release`. Until 0.3 is published,
supply the ABI-only dependency with the external Cargo override shown in the
[photo walkthrough](https://github.com/ztripez/modkit#generate-and-package-a-plugin).
The generated files can then move independently of the original checkout.

## Add commands to an existing CLI

Enable the `clap` feature on this crate and `derive` on your own `clap` 4
dependency. Select the variants your host needs. These names refer to the
same options used by the plain Rust functions.

```rust
# #[cfg(feature = "clap")]
# mod host {
use modkit_tools::{NewArgs, PackArgs, RustPluginTemplate, UnpackArgs};

#[derive(clap::Subcommand)]
enum PluginCommand {
    New(NewArgs),
    Pack(PackArgs),
    Unpack(UnpackArgs),
}

fn run(command: PluginCommand, template: &RustPluginTemplate<'_>) -> std::io::Result<()> {
    match command {
        PluginCommand::New(args) => println!("{}", args.run(template)?.project.display()),
        PluginCommand::Pack(args) => println!("{}", args.run()?.digest),
        PluginCommand::Unpack(args) => println!("{}", args.run()?.library.display()),
    }
    Ok(())
}
# }
```

Your application chooses the command names, parses arguments and reports
errors. For example, exposing only `New(NewArgs)` gives authors a starter
without adding packaging commands. Each operation writes to a new directory
under an existing parent. An error leaves any existing destination intact.

## Exchange local OCI layouts

The photo example exposes all three commands. In this example the current
directory contains the generated sidecar and the release build is in
`target/release`. Set the triple to match the library you actually built.

```sh
target=x86_64-unknown-linux-gnu
photo plugin pack decoder-png-size.plugin.toml --lib-dir target/release \
  --target "$target" --tag demo --out layout
photo plugin unpack layout --tag demo --target "$target" --out plugins
photo --plugins plugins --plan decoder-png-size
```

`pack(&PackOptions)` reads the named sidecar and the library specified in it.
Omit `--lib-dir` to read the library beside the sidecar. The result gives
the layout path, tag and OCI manifest digest. `unpack(&UnpackOptions)`
selects one exact tag and returns the digest and both extracted paths. Use
`modkit_native::discover` on the resulting directory. Several such directories
can feed the same host inventory.

Each [OCI layout](https://github.com/opencontainers/image-spec/blob/v1.1.1/image-layout.md)
uses layout version `1.0.0`, a schema 2 index and a schema 2
[artifact manifest](https://github.com/opencontainers/image-spec/blob/v1.1.1/manifest.md#guidelines-for-artifact-usage).
The tag is the index descriptor's `org.opencontainers.image.ref.name`.

| Component | Media type or artifact type | Content |
| --- | --- | --- |
| Artifact | `application/vnd.modkit.plugin.v1` | One native plugin for one target |
| Config | `application/vnd.modkit.plugin.config.v1+json` | JSON with the declared `target` triple |
| Sidecar | `application/vnd.modkit.plugin.manifest.v1+toml` | Original TOML bytes |
| Library | `application/vnd.modkit.plugin.library.v1` | Raw shared library bytes |

Layer titles use `org.opencontainers.image.title` and must be single filenames.
Unpacking checks the selected descriptors' SHA-256 digests and sizes,
the target, both layer types and the library name in the sidecar. The target
is supplied by the author. A matching digest does not establish who built the
plugin. **Only enable native code you trust.**

### Optional ORAS handoff

Use [ORAS](https://oras.land/docs/commands/oras_cp/) separately for inspection
or transfers. Replace the example registry and repository with your own.

```sh
oras manifest fetch --oci-layout ./layout:demo
oras cp --from-oci-layout ./layout:demo registry.example.org/photos/decoder-png-size:demo
oras cp --to-oci-layout registry.example.org/photos/decoder-png-size:demo ./received:demo
photo plugin unpack ./received --tag demo --target "$target" --out received-plugins
```

Licensed under MIT or Apache-2.0 at your option.
