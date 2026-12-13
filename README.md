# Modkit

Modkit assembles a Rust application from plugins you choose at startup.
Each plugin can register a **service** with one provider, such as a storage
backend, or add an **extension** alongside other implementations, such as
image decoders. Your application defines the types and decides when to use them.

The `modkit` core has no dependencies and requires Rust 1.85 or newer.
The optional `modkit-native` companion loads trusted local plugins.
In the 0.3 development checkout, [`modkit-tools`](https://github.com/ztripez/modkit/tree/main/modkit-tools)
lets a Linux host [generate and package plugins](#generate-and-package-a-plugin)
from its own CLI.

## Quickstart

For the published core, use `cargo add modkit@0.2`. For the development
version, use `cargo add --path /path/to/modkit`. If you're upgrading from
0.1, see the [migration notes](#migrating-from-01).

In this example, two endpoint plugins use a shared URL prefix. The host adds
the prefix provider last. Each endpoint declares that it needs the provider,
so Modkit installs it first.

```rust
use modkit::{AppBuilder, BuildError, Plugin, PluginResult, Registry};
use std::sync::Arc;

struct Prefix(&'static str);
struct Route(String);

struct Api;

impl Plugin for Api {
    fn id(&self) -> &'static str {
        "api"
    }

    fn install(&self, registry: &mut Registry) -> PluginResult {
        registry.provide(Arc::new(Prefix("/v1")))?;
        Ok(())
    }
}

struct Endpoint(&'static str);

impl Plugin for Endpoint {
    fn id(&self) -> &'static str {
        self.0
    }

    fn requires(&self) -> &'static [&'static str] {
        &["api"]
    }

    fn install(&self, registry: &mut Registry) -> PluginResult {
        let prefix = registry.service::<Prefix>().ok_or("missing URL prefix")?;
        registry.extend(Arc::new(Route(format!("{}/{}", prefix.0, self.0))));
        Ok(())
    }
}

fn main() -> Result<(), BuildError> {
    let app = AppBuilder::new()
        .with(Endpoint("users"))
        .with(Endpoint("teams"))
        .with(Api)
        .build()?;

    assert_eq!(app.installed(), ["api", "users", "teams"]);
    let paths: Vec<_> = app.extensions::<Route>().iter().map(|r| r.0.as_str()).collect();
    assert_eq!(paths, ["/v1/users", "/v1/teams"]);
    Ok(())
}
```

## Choose plugins by ID

`PluginRegistry` holds the available plugins for one host. Use `list()` for
an inventory sorted by ID and `get(id)` for a single descriptor. Planning
consumes the inventory, visits the requested roots in order and includes
their prerequisites once. Only the reachable graph must be complete.

With the plugins above, `plugins.register(Api)?` and
`plugins.register(Endpoint("users"))?` make both available. Calling
`plugins.plan(["users"])?` selects `api` first. Inspect `plan.steps()` for
the requested IDs and the plugins that require each step. `plan.build()?`
prepares all selected installers before running any of them in that order.

Try the built-in [photo host](https://github.com/ztripez/modkit/tree/v0.2.0/examples/photo)
from the [0.2.0 source checkout](https://github.com/ztripez/modkit/tree/v0.2.0).

```sh
cargo run --example photo -- --list
cargo run --example photo -- --plan decoder-png,decoder-jpeg
cargo run --example photo -- --enable decoder-png
```

The last command installs only `storage-memory` and `decoder-png`. The two
built-in decoders use sample data and fixed dimensions.

## Add GIF support without rebuilding the host

Pair the published core with `cargo add modkit-native@0.2`. For 0.3, use
`cargo add --path /path/to/modkit/modkit-native`. Both versions use the
same v1 entry point and local manifest format.

The Linux example adds GIF support to an already compiled host. **Use only
trusted libraries and directories.** Selecting a native plugin can run code
with the host's privileges as soon as the library opens, even before Modkit
can inspect its interface. The compatibility checks provide no sandbox.

From the repository root, build the host and copy just the manifest.

```sh
demo=$(mktemp -d)
export CARGO_TARGET_DIR="$demo/target"
plugins="$demo/plugins"
mkdir "$plugins"
cargo build -p modkit-photo
photo="$CARGO_TARGET_DIR/debug/photo"
cp demo/decoder-gif/decoder-gif.plugin.toml "$plugins/"
"$photo" --plugins "$plugins" --list
"$photo" --plugins "$plugins" --plan decoder-gif
"$photo" --plugins "$plugins" --enable decoder-png
```

The list includes `decoder-gif`. Its plan shows `storage-memory` first.
PNG works without a GIF library. Enabling GIF now would report the missing
library with its ID and path.

Build the plugin separately and run the same host again. These commands use
`ImageMagick` to create two inputs. You can also supply your own GIF paths.

```sh
cargo build -p decoder-gif
cp "$CARGO_TARGET_DIR/debug/libdecoder_gif.so" "$plugins/"
magick -size 16x16 xc:tomato "$demo/small.gif"
magick -size 320x80 xc:SteelBlue "$demo/wide.gif"
"$photo" --plugins "$plugins" --enable decoder-gif "$demo/small.gif" "$demo/wide.gif"
```

The host installs `storage-memory, decoder-gif`, clones the decoder handles
and drops the app before reading both files. The plugin reads the GIF logical
screen dimensions (`16x16` and `320x80`). It does not decode pixels. Each
adapter retains its library until the last handle drops. Remove the manifest
and library to return to the three built-ins on the next launch.

### Manifest and interface

`modkit_native::discover` reads `*.plugin.toml` directly in the directory
you supply. The library must be a filename beside the manifest. The registry
rejects duplicate IDs and reports both origins.

```toml
id = "decoder-gif"
version = "0.1.0"
requires = ["storage-memory"]
library = "libdecoder_gif.so"
abi = 1
interface = "photo.decoder.v1"
```

Selection uses exact IDs. `version` is informational. `abi` identifies the
loader contract and `interface` identifies the application's function table.
The host registers each manifest with an adapter using the unsafe
`NativePlugin::register` API. Building a plan checks the selected libraries'
`modkit_plugin_v1` exports, ABI versions, table sizes, IDs and interfaces
before the first installer runs.

The host and plugin share the
[decoder contract](https://github.com/ztripez/modkit/blob/v0.2.0/demo/decoder.rs).
Use `modkit-native` with `default-features = false` on the plugin side for
the C layout alone. The stateless callbacks borrow input bytes, write into
caller-owned outputs and return status codes. They must be thread-safe and
must never unwind across the boundary. All Rust trait objects, allocations
and registry operations stay on their own side.

## Generate and package a plugin

The 0.3 photo host embeds its decoder ABI, a PNG header reader and a guide.
It exposes three optional commands from
[`modkit-tools`](https://github.com/ztripez/modkit/tree/main/modkit-tools).
The following example uses a Linux x86-64 GNU target and `ImageMagick`.
Start at the repository root.

```sh
work=$(mktemp -d)
export CARGO_TARGET_DIR="$work/build"
target=x86_64-unknown-linux-gnu
cargo build -p modkit-photo
photo="$CARGO_TARGET_DIR/debug/photo"

"$photo" plugin new decoder-png-size --out "$work/project"
cargo build --release --target "$target" --manifest-path "$work/project/Cargo.toml" \
  --config "patch.crates-io.modkit-native.path=\"$PWD/modkit-native\""

"$photo" plugin pack "$work/project/decoder-png-size.plugin.toml" \
  --lib-dir "$CARGO_TARGET_DIR/$target/release" --target "$target" \
  --tag demo --out "$work/layout"
"$photo" plugin unpack "$work/layout" --tag demo --target "$target" --out "$work/plugins"

magick -size 37x19 xc:tomato "$work/sample.png"
"$photo" --plugins "$work/plugins" --list
"$photo" --plugins "$work/plugins" --plan decoder-png-size
"$photo" --plugins "$work/plugins" --enable decoder-png-size "$work/sample.png"
```

The generated project uses only the native ABI dependency. The Cargo
override supplies the unpublished 0.3 crate from this checkout. The project
itself contains no paths back to the host. Edit `src/callbacks.rs` there
to implement another format.

The same executable installs `storage-memory, decoder-png-size` and reports
`37x19` from the PNG header. The fixed-size built-in PNG decoder stays
unselected. The commands work locally without a registry or ORAS.
Each writes to a new directory and preserves existing destinations.
Unpacking checks the selected content and declared target. Only enable
native code you trust.

See the [host integration and OCI format](https://github.com/ztripez/modkit/blob/main/modkit-tools/README.md)
for the Rust API, optional `clap` argument types and ORAS transfer commands.

## Services and extensions

| What the application needs | During installation | On the built application |
| --- | --- | --- |
| At most one provider of `T` | `registry.provide(Arc::new(value))?` | `app.service::<T>()` returns `Option<Arc<T>>` |
| Any number of providers of `T` | `registry.extend(Arc::new(value))` | `app.extensions::<T>()` returns `&[Arc<T>]` in registration order |

Both lookups are available during installation for capabilities registered so
far. The interface type is the key. To swap implementations behind a trait,
register and look up the same trait object type, for example
`registry.provide::<dyn Storage>(Arc::new(MemoryStorage))?` and
`app.service::<dyn Storage>()`. Each interface must be `Send + Sync + 'static`.

## Installation and lifetime

1. The builder treats every registered plugin as a root. The registry lets
   the host select roots. Both paths reject duplicate IDs, missing prerequisites
   and cycles before any installer runs.
2. Modkit traverses plugins in root order, visiting each plugin's
   prerequisites first. `Plugin::requires` guarantees installation order by
   ID. A prerequisite can finish without providing a particular service, so
   installers should check the services they need.
3. Each `Plugin::install` runs synchronously. An error stops the build and
   drops the partial registry. Propagating a duplicate service error with
   `?` reports both providers. Other installation failures retain the plugin
   ID and the underlying error. Plugins must clean up their own external side effects.
4. The builder drops the installers when it returns. Each `App` owns its own
   immutable registry. Registered values live as long as the application or
   another `Arc` owner holds them.

The host runs the registered capabilities. The core has no background
threads or async runtime. Installation order gives
extensions a predictable order without assigning runtime priority.

## Migrating from 0.1

Built-in `impl Plugin` and `AppBuilder::with` syntax is unchanged. IDs and
requirements are read once at registration. `App::installed()` now returns
`&[String]`. Provider IDs and IDs in build errors are owned strings.
Use `id.as_str()` when matching a string literal, and `..` to ignore the
new origins on `DuplicatePlugin` and path on `MissingDependency`. Exhaustive
matches must handle `UnknownPlugin` and `PrepareFailed` too.

## Links

[Core API](https://docs.rs/modkit/0.2.0/modkit/) ·
[Native API](https://docs.rs/modkit-native/0.2.0/modkit_native/) ·
[Source](https://github.com/ztripez/modkit) ·
[Changelog](https://github.com/ztripez/modkit/blob/v0.2.0/CHANGELOG.md)

Modkit is available under either the [MIT license](https://github.com/ztripez/modkit/blob/v0.2.0/LICENSE-MIT)
or the [Apache License 2.0](https://github.com/ztripez/modkit/blob/v0.2.0/LICENSE-APACHE),
at your option.
