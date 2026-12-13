// @locus component: plugin_oci

use std::os::unix::fs::symlink;

use super::*;

const TOML: &str = r#"# Preserve comments and formatting.
id = "test"
version = "1.0.0"
library = "libtest.so"
abi = 1
interface = "test.v1"
"#;

fn package(root: &Path) -> io::Result<UnpackOptions> {
    let manifest = root.join("test.plugin.toml");
    fs::write(&manifest, TOML)?;
    // Deliberately not executable. Packaging must never load these bytes.
    fs::write(root.join("libtest.so"), b"abcd")?;
    let target = "x86_64-unknown-linux-gnu";
    let packed = pack(&PackOptions {
        manifest,
        lib_dir: None,
        out: root.join("layout"),
        target: target.into(),
        tag: "v1".into(),
    })?;
    Ok(UnpackOptions {
        layout: packed.layout,
        tag: packed.tag,
        target: target.into(),
        out: root.join("plugins"),
    })
}

#[test]
fn round_trip_preserves_bytes_and_never_replaces_files() -> io::Result<()> {
    let work = tempfile::tempdir()?;
    let options = package(work.path())?;
    let plugin = unpack(&options)?;
    assert_eq!(fs::read_to_string(&plugin.manifest)?, TOML);
    assert_eq!(fs::read(&plugin.library)?, b"abcd");
    fs::write(&plugin.manifest, "user edits")?;
    assert!(matches!(unpack(&options), Err(e) if e.kind() == io::ErrorKind::AlreadyExists));
    assert_eq!(fs::read_to_string(&plugin.manifest)?, "user edits");
    Ok(())
}

#[test]
fn wrong_target_changed_blob_and_symlink_leave_no_output() -> io::Result<()> {
    use sha2::{Digest, Sha256};
    let work = tempfile::tempdir()?;
    let mut options = package(work.path())?;
    let original = std::mem::replace(&mut options.target, "aarch64-unknown-linux-gnu".into());
    assert!(matches!(unpack(&options), Err(e) if e.to_string().contains("plugin target")));
    options.target = original;
    let blob = options
        .layout
        .join("blobs/sha256")
        .join(format!("{:x}", Sha256::digest(b"abcd")));
    fs::write(&blob, b"abce")?;
    assert!(matches!(unpack(&options), Err(e) if e.to_string().contains("digest mismatch")));
    fs::write(&blob, b"abc")?;
    assert!(matches!(unpack(&options), Err(e) if e.to_string().contains("size mismatch")));
    fs::remove_file(&blob)?;
    symlink(work.path().join("libtest.so"), &blob)?;
    assert!(unpack(&options).is_err());
    assert!(!options.out.exists());
    Ok(())
}

#[test]
fn selection_ignores_other_tags_and_rejects_duplicate_matches() -> io::Result<()> {
    let work = tempfile::tempdir()?;
    let options = package(work.path())?;
    let path = options.layout.join("index.json");
    let mut index: serde_json::Value = serde_json::from_slice(&fs::read(&path)?)?;
    let selected = index["manifests"][0].clone();
    let mut other = selected.clone();
    other["annotations"][REF] = "other".into();
    other["digest"] = "unrelated".into();
    index["manifests"] = serde_json::json!([other, selected, selected]);
    fs::write(&path, serde_json::to_vec(&index)?)?;
    assert!(matches!(unpack(&options), Err(e) if e.to_string().contains("ambiguous")));
    assert!(!options.out.exists());
    index["manifests"] = serde_json::json!([other, selected]);
    fs::write(path, serde_json::to_vec(&index)?)?;
    unpack(&options)?;
    Ok(())
}
