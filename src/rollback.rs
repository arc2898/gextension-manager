// SPDX-License-Identifier: GPL-3.0-or-later

//! Filesystem snapshot/restore helpers used by the failure watchdog.
//!
//! Only the extensions directory is ever touched, and only with the narrow
//! `--filesystem=~/.local/share/gnome-shell/extensions` Flatpak permission.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use anyhow::{Context, Result};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn state_dir() -> PathBuf {
    std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/state")))
        .unwrap_or_else(|| PathBuf::from("state"))
        .join("gextension-manager/snapshots")
}

fn safe_name(uuid: &str) -> String {
    uuid.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '@' || c == '.' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// Copy an installed extension directory into application state.
/// Returns None when there is no local directory to snapshot (for example a
/// system extension, or a fresh install).
pub fn snapshot(path: &str, uuid: &str) -> Result<Option<String>> {
    let source = Path::new(path);
    if path.is_empty() || !source.is_dir() {
        return Ok(None);
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
    let destination = state_dir().join(format!("{}-{stamp}-{unique}", safe_name(uuid)));
    copy_tree(source, &destination)?;
    Ok(Some(destination.to_string_lossy().into_owned()))
}

/// Replace the current extension directory with a previously saved copy.
pub fn restore(snapshot_path: &str, target: &str) -> Result<()> {
    let source = Path::new(snapshot_path);
    let destination = Path::new(target);
    if !source.is_dir() {
        anyhow::bail!("snapshot directory is missing: {snapshot_path}");
    }
    if destination.exists() {
        std::fs::remove_dir_all(destination)
            .with_context(|| format!("cannot remove broken extension at {target}"))?;
    }
    if let Some(parent) = destination.parent() {
        std::fs::create_dir_all(parent).context("cannot create extension parent directory")?;
    }
    copy_tree(source, destination)
}

fn copy_tree(from: &Path, to: &Path) -> Result<()> {
    std::fs::create_dir_all(to).with_context(|| format!("cannot create {}", to.display()))?;
    for entry in
        std::fs::read_dir(from).with_context(|| format!("cannot read {}", from.display()))?
    {
        let entry = entry?;
        let file_type = entry.file_type()?;
        let destination = to.join(entry.file_name());
        if file_type.is_dir() {
            copy_tree(&entry.path(), &destination)?;
        } else if file_type.is_file() {
            std::fs::copy(entry.path(), &destination)
                .with_context(|| format!("cannot copy {}", entry.path().display()))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "gextension-manager-rollback-{name}-{}-{}",
            std::process::id(),
            unique
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn safe_name_sanitizes_uuids() {
        assert_eq!(safe_name("test@example.org"), "test@example.org");
        assert_eq!(safe_name("../evil name"), ".._evil_name");
    }

    #[test]
    fn snapshot_and_restore_round_trip() {
        let root = temp_dir("roundtrip");
        let extension = root.join("extension");
        std::fs::create_dir_all(extension.join("nested")).unwrap();
        std::fs::write(extension.join("metadata.json"), "good").unwrap();
        std::fs::write(extension.join("nested/file.txt"), "payload").unwrap();

        let copy = root.join("copy");
        copy_tree(&extension, &copy).unwrap();
        std::fs::write(extension.join("metadata.json"), "broken").unwrap();
        restore(&copy.to_string_lossy(), &extension.to_string_lossy()).unwrap();

        assert_eq!(
            std::fs::read_to_string(extension.join("metadata.json")).unwrap(),
            "good"
        );
        assert_eq!(
            std::fs::read_to_string(extension.join("nested/file.txt")).unwrap(),
            "payload"
        );
    }

    #[test]
    fn snapshot_ignores_missing_directories() {
        assert_eq!(snapshot("", "test@example.org").unwrap(), None);
        assert_eq!(snapshot("/definitely/missing/path", "test").unwrap(), None);
    }
}
