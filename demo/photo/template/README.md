<!-- @locus component: photo -->

# Photo decoder plugin

This starter implements `photo.decoder.v1`. Its example callbacks read the
dimensions in a PNG header. Edit `src/callbacks.rs` to support another format.
Keep the table in `src/abi.rs` compatible with the host.

The host borrows each input for one call. Return `UNSUPPORTED` for other
formats, `MALFORMED` for invalid input in your format, or `OK` after writing
both dimensions. Keep callbacks thread-safe and never unwind into the host.

Build from this directory with `cargo build --release`. The plugin sidecar
is beside `Cargo.toml`. Use `photo plugin pack --help` to package it with the
library in Cargo's release directory. Only load native plugins you trust.
