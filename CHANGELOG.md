# Changelog

## 0.3.0 — 2026-12-13

- Add `modkit-tools` for Linux hosts. Generate a standalone Rust `cdylib`
  from the host's ABI, callback source, requirements and extra files.
- Pack a sidecar and shared library into a local OCI image layout. Unpack
  a named reference after checking its target, filenames, sizes and digests.
  Use ORAS separately for registry transfers.
- Enable the optional `clap` feature to embed any combination of `new`,
  `pack` and `unpack`. The photo host demonstrates all three with a PNG
  dimension reader.
- Read and write the same sidecar through `modkit-native`'s `manifest`
  feature without enabling the loader. The v1 C ABI, 0.2 sidecar format
  and dependency-free core are unchanged.

## 0.2.0 — 2026-12-13

- List available plugins in a per-host `PluginRegistry`, select roots by ID,
  inspect their prerequisites and build the same plan.
- Discover trusted local plugins with the optional `modkit-native` companion.
  The Linux photo example loads a separately compiled GIF decoder through
  the versioned C interface.
- Plugin IDs in `App::installed()`, provider diagnostics and build errors are
  now owned strings. `DuplicatePlugin` includes both origins and
  `MissingDependency` includes the path. Handle the new `UnknownPlugin` and
  `PrepareFailed` variants in exhaustive matches. Existing built-in `Plugin`
  implementations and `AppBuilder::with` calls keep their syntax.

## 0.1.0 — 2026-12-12

Modkit's first release lets a Rust application choose its plugins at startup
and use the services and extensions they register.

- Build an isolated `App` from explicitly selected plugins. Modkit checks for
  duplicate IDs, missing prerequisites, and dependency cycles before installation.
- Register a single provider per service type or collect multiple extensions
  in installation order. Both support application-defined trait objects.
- Inspect the installation order and identify conflicting providers or the
  plugin that returned an error.

Modkit requires Rust 1.85 or newer and has no dependencies. Plugins are
statically linked. The application owns execution after installation.
