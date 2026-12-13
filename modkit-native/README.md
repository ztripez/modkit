# modkit-native

Load trusted local plugins into a [Modkit](https://crates.io/crates/modkit/0.2.0)
host. This optional companion requires Rust 1.85 or newer. The published 0.2
examples below also work with the 0.3 development crates from the checkout.

**Only load code you trust.** Library initializers can run with the host's
privileges before the loader checks the interface. ABI checks provide no sandbox.

## Host

```sh
cargo add modkit@0.2 modkit-native@0.2
```

The default `host` feature includes the loader. Call `discover` on a directory
of `*.plugin.toml` manifests, then register each entry with a `PluginRegistry`
and an adapter for your application's C interface. Review the
[safety requirements for registration](https://docs.rs/modkit-native/0.2.0/modkit_native/struct.NativePlugin.html#method.register).

Listing and planning only use metadata. Building the plan opens the selected
libraries, validates their tables and prepares the adapters before installation.
Each adapter must retain its `Loaded` handle for as long as it can call the
library, including after the application is dropped.

## Manifest-only tools

In the 0.3 checkout use `default-features = false, features = ["manifest"]`
to read and write sidecars without linking the loader. Use
`modkit_native::manifest::Manifest::from_toml` to parse a sidecar and
`to_toml` to encode one. Both validate the library filename. The
[authoring tools](https://github.com/ztripez/modkit/tree/main/modkit-tools)
use the same manifest type as discovery. OCI tags and target information
stay in the layout so the 0.2 loader can use the unpacked files.

## Plugin

```sh
cargo add modkit-native@0.2 --no-default-features
```

This gives a plugin just the [ABI definitions](https://docs.rs/modkit-native/0.2.0/modkit_native/abi/).
Export `modkit_plugin_v1` from a `cdylib` and return the header of a static
`Export` table. Use the same plugin and interface IDs in the manifest and
the table. Callbacks must be thread-safe and must never unwind across the
C boundary.

The [Linux photo example](https://github.com/ztripez/modkit/tree/v0.2.0#add-gif-support-without-rebuilding-the-host)
builds the host first, then adds a GIF decoder through a shared library and manifest.

Licensed under MIT or Apache-2.0 at your option.
