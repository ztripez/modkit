//! Photo host with selectable built-in storage and decoder plugins.

// @locus component: photo
// @locus depends: plugin_registry

#[path = "photo/host.rs"]
mod host;

fn main() -> Result<(), modkit::BoxError> {
    host::run(
        host::builtins()?,
        &std::env::args().skip(1).collect::<Vec<_>>(),
    )
}
