//! `fireup --version` reports the crate version, so a `Cargo.toml` bump during
//! a release cut is the only edit the binary needs. These tests need no
//! database.

use std::process::Command;

#[test]
fn version_flag_prints_the_cargo_package_version() {
    let output = Command::new(env!("CARGO_BIN_EXE_fireup"))
        .arg("--version")
        .output()
        .expect("run fireup --version");

    assert!(
        output.status.success(),
        "--version must exit 0, got {:?}",
        output.status.code()
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(
        stdout.trim(),
        concat!("fireup ", env!("CARGO_PKG_VERSION")),
        "--version must follow the Cargo.toml package version"
    );
}
