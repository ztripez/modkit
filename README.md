# Modkit

Modkit assembles a Rust application from plugins you choose at startup.
Each plugin can register a **service** with one provider, such as a storage
backend, or add an **extension** alongside other implementations, such as
image decoders. Your application defines the types and decides when to use them.

Modkit has no dependencies and requires Rust 1.85 or newer.

## Quickstart

```sh
cargo add modkit@0.1.0
```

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

The [photo example](https://github.com/ztripez/modkit/blob/v0.1.0/examples/photo.rs)
combines an in-memory storage service with JPEG and PNG decoder extensions.
Run `cargo run --example photo` from the repository to see the installation order
and the two records it stores. The decoders use sample data and fixed dimensions.

## Installation and lifetime

1. The host passes statically linked plugins to `AppBuilder::with`.
   [`AppBuilder::build`](https://docs.rs/modkit/0.1.0/modkit/struct.AppBuilder.html#method.build)
   checks for duplicate IDs, missing prerequisites, and cycles before any plugin runs.
2. Modkit traverses plugins in registration order, visiting each plugin's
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

The host runs the registered capabilities. Modkit has no dynamic library
loader, background threads, or async runtime. Installation order gives
extensions a predictable order without assigning runtime priority.

## Links

[API documentation](https://docs.rs/modkit/0.1.0/modkit/) ·
[Source](https://github.com/ztripez/modkit) ·
[Changelog](https://github.com/ztripez/modkit/blob/v0.1.0/CHANGELOG.md)

Modkit is available under either the [MIT license](https://github.com/ztripez/modkit/blob/v0.1.0/LICENSE-MIT)
or the [Apache License 2.0](https://github.com/ztripez/modkit/blob/v0.1.0/LICENSE-APACHE),
at your option.
