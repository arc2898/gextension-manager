// SPDX-License-Identifier: GPL-3.0-or-later

//! Integration checks for the developer folder/zip installer using the
//! netmeter extension as a real-world fixture.

use std::path::{Path, PathBuf};

fn fixture() -> PathBuf {
    let home = std::env::var_os("HOME").expect("HOME not set");
    PathBuf::from(home).join("Downloads/netmeter")
}

#[test]
fn netmeter_zip_bundle_is_well_formed() {
    let fixture = fixture();
    assert!(fixture.is_dir(), "missing fixture: {}", fixture.display());

    let metadata: serde_json::Value =
        serde_json::from_slice(&std::fs::read(fixture.join("metadata.json")).unwrap()).unwrap();
    let uuid = metadata["uuid"].as_str().unwrap();
    assert_eq!(uuid, "netmeter@arc2898.github.io");

    let zip_path = fixture.join("dist/netmeter@arc2898.github.io.shell-extension.zip");
    let bytes = std::fs::read(&zip_path).unwrap();
    let bundle = gextension_manager::dev::read_bundle(&bytes).unwrap();
    assert_eq!(bundle.uuid, uuid);
    assert!(
        bundle
            .files
            .iter()
            .any(|(path, _)| path == Path::new("metadata.json"))
    );
    assert!(
        bundle
            .files
            .iter()
            .any(|(path, _)| path == Path::new("extension.js"))
    );
}

#[test]
#[serial_test::serial]
fn netmeter_folder_install_copies_runtime_files_only() {
    static COUNTER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let unique = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let data_home = std::env::temp_dir().join(format!(
        "gextension-manager-dev-install-{}-{}",
        std::process::id(),
        unique
    ));
    let _ = std::fs::remove_dir_all(&data_home);
    std::fs::create_dir_all(&data_home).unwrap();
    unsafe { std::env::set_var("XDG_DATA_HOME", &data_home) };

    let target =
        gextension_manager::dev::install_local(&fixture(), "netmeter@arc2898.github.io").unwrap();

    assert!(target.join("metadata.json").is_file());
    assert!(target.join("extension.js").is_file());
    assert!(target.join("stylesheet.css").is_file());
    assert!(target.join("schemas/gschemas.compiled").is_file());
    assert!(
        !target.join(".git").exists(),
        "git metadata must not be installed"
    );
    assert!(
        !target.join("build").exists(),
        "build output must not be installed"
    );
    assert!(
        !target.join("dist").exists(),
        "zip archives must not be installed"
    );

    unsafe { std::env::remove_var("XDG_DATA_HOME") };
}

#[test]
#[serial_test::serial]
fn netmeter_bundle_install_lands_in_extensions_directory() {
    static COUNTER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let unique = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let data_home = std::env::temp_dir().join(format!(
        "gextension-manager-bundle-install-{}-{}",
        std::process::id(),
        unique
    ));
    let _ = std::fs::remove_dir_all(&data_home);
    std::fs::create_dir_all(&data_home).unwrap();
    unsafe { std::env::set_var("XDG_DATA_HOME", &data_home) };

    let zip = fixture().join("dist/netmeter@arc2898.github.io.shell-extension.zip");
    let bundle = gextension_manager::dev::read_bundle(&std::fs::read(zip).unwrap()).unwrap();
    let target = gextension_manager::dev::install_bundle(&bundle).unwrap();

    assert_eq!(target.file_name().unwrap(), "netmeter@arc2898.github.io");
    assert!(target.join("metadata.json").is_file());
    assert!(target.join("extension.js").is_file());

    unsafe { std::env::remove_var("XDG_DATA_HOME") };
}
