# Changelog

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
