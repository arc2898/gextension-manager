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
fn ego_zip_without_compiled_schema_is_compiled_on_install() {
    static COUNTER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let unique = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let data_home = std::env::temp_dir().join(format!(
        "gextension-manager-schema-install-{}-{}",
        std::process::id(),
        unique
    ));
    let _ = std::fs::remove_dir_all(&data_home);
    std::fs::create_dir_all(&data_home).unwrap();
    unsafe { std::env::set_var("XDG_DATA_HOME", &data_home) };

    let zip = fixture().join("dist/netmeter@arc2898.github.io.ego.zip");
    let bundle = gextension_manager::dev::read_bundle(&std::fs::read(zip).unwrap()).unwrap();
    assert!(
        !bundle
            .files
            .iter()
            .any(|(path, _)| path == Path::new("schemas/gschemas.compiled"))
    );

    let target = gextension_manager::dev::install_bundle(&bundle).unwrap();
    assert!(
        target.join("schemas/gschemas.compiled").is_file(),
        "GSettings schema was not compiled on install"
    );

    unsafe { std::env::remove_var("XDG_DATA_HOME") };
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
fn flatpak_install_uses_host_data_directory() {
    let base = std::env::temp_dir().join(format!(
        "gextension-manager-flatpak-install-{}",
        std::process::id()
    ));
    let sandbox_data = base.join("sandbox-data");
    let host_data = base.join("host-data");
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&sandbox_data).unwrap();
    std::fs::create_dir_all(&host_data).unwrap();

    unsafe {
        std::env::set_var("FLATPAK_ID", "io.github.arc2898.GextensionManager");
        std::env::set_var("XDG_DATA_HOME", &sandbox_data);
        std::env::set_var("HOST_XDG_DATA_HOME", &host_data);
    }

    let target =
        gextension_manager::dev::install_local(&fixture(), "netmeter@arc2898.github.io").unwrap();

    assert!(
        target.starts_with(&host_data),
        "install went to sandbox: {}",
        target.display()
    );
    assert!(target.join("extension.js").is_file());
    assert!(!sandbox_data.join("gnome-shell").exists());

    unsafe {
        std::env::remove_var("FLATPAK_ID");
        std::env::remove_var("XDG_DATA_HOME");
        std::env::remove_var("HOST_XDG_DATA_HOME");
    }
}

#[test]
#[serial_test::serial]
fn flatpak_install_without_host_data_var_uses_home_dot_local_share() {
    let fixture = fixture();
    let original_home = std::env::var_os("HOME").expect("HOME not set");
    let home = std::env::temp_dir().join(format!(
        "gextension-manager-flatpak-home-{}",
        std::process::id()
    ));
    let sandbox_data = home.join(".var/app/io.github.arc2898.GextensionManager/data");
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&sandbox_data).unwrap();

    unsafe {
        std::env::set_var("FLATPAK_ID", "io.github.arc2898.GextensionManager");
        std::env::set_var("HOME", &home);
        std::env::set_var("XDG_DATA_HOME", &sandbox_data);
        std::env::remove_var("HOST_XDG_DATA_HOME");
    }

    let target =
        gextension_manager::dev::install_local(&fixture, "netmeter@arc2898.github.io").unwrap();

    assert_eq!(
        target,
        home.join(".local/share/gnome-shell/extensions/netmeter@arc2898.github.io")
    );
    assert!(target.join("extension.js").is_file());
    assert!(!sandbox_data.join("gnome-shell").exists());

    unsafe {
        std::env::remove_var("FLATPAK_ID");
        std::env::set_var("HOME", &original_home);
        std::env::remove_var("XDG_DATA_HOME");
    }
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
