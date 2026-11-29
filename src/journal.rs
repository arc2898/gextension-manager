// SPDX-License-Identifier: GPL-3.0-or-later

//! Persistent journal of pending extension changes.
//!
//! A change is recorded *before* it is applied, so a Shell crash can still be
//! detected and rolled back on the next launch of the application.

use std::path::PathBuf;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChangeKind {
    Install,
    Update,
    Toggle,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Change {
    pub uuid: String,
    pub kind: ChangeKind,
    pub timestamp: u64,
    pub previous_enabled: bool,
    pub previous_version: Option<i64>,
    pub previous_path: String,
    pub snapshot: Option<String>,
}

fn state_home() -> PathBuf {
    std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/state")))
        .unwrap_or_else(|| PathBuf::from("state"))
}

#[derive(Debug, Default)]
pub struct Journal {
    path: PathBuf,
    changes: Vec<Change>,
}

impl Journal {
    pub fn load() -> Result<Self> {
        let dir = state_home().join("gextension-manager");
        std::fs::create_dir_all(&dir).context("cannot create application state directory")?;
        let path = dir.join("journal.json");
        let changes = match std::fs::read_to_string(&path) {
            Ok(contents) => serde_json::from_str(&contents).unwrap_or_default(),
            Err(_) => Vec::new(),
        };
        Ok(Self { path, changes })
    }

    pub fn pending(&self) -> &[Change] {
        &self.changes
    }

    /// Record a new pending change, replacing any older pending change for
    /// the same extension.
    pub fn begin(&mut self, change: Change) -> Result<()> {
        self.changes.retain(|existing| existing.uuid != change.uuid);
        self.changes.push(change);
        self.save()
    }

    pub fn resolve(&mut self, uuid: &str) -> Result<()> {
        self.changes.retain(|change| change.uuid != uuid);
        self.save()
    }

    fn save(&self) -> Result<()> {
        let contents = serde_json::to_string_pretty(&self.changes)?;
        std::fs::write(&self.path, contents).context("cannot write the change journal")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(uuid: &str) -> Change {
        Change {
            uuid: uuid.to_string(),
            kind: ChangeKind::Toggle,
            timestamp: 1,
            previous_enabled: true,
            previous_version: Some(4),
            previous_path: "/tmp/old".to_string(),
            snapshot: None,
        }
    }

    #[test]
    fn change_serializes_round_trip() {
        let json = serde_json::to_string(&change("test@example.org")).unwrap();
        let back: Change = serde_json::from_str(&json).unwrap();
        assert_eq!(back.uuid, "test@example.org");
        assert_eq!(back.kind, ChangeKind::Toggle);
        assert_eq!(back.previous_version, Some(4));
    }

    #[test]
    fn pending_changes_are_tracked_and_resolved() {
        let mut journal = Journal {
            path: PathBuf::from("/tmp/never-written-journal.json"),
            changes: Vec::new(),
        };
        journal.begin(change("a@example.org")).unwrap();
        journal.begin(change("b@example.org")).unwrap();
        assert_eq!(journal.pending().len(), 2);
        journal.resolve("a@example.org").unwrap();
        assert_eq!(journal.pending().len(), 1);
        assert_eq!(journal.pending()[0].uuid, "b@example.org");
    }

    #[test]
    fn a_new_change_replaces_the_previous_one_for_the_same_uuid() {
        let mut journal = Journal {
            path: PathBuf::from("/tmp/never-written-journal.json"),
            changes: Vec::new(),
        };
        journal.begin(change("a@example.org")).unwrap();
        let mut newer = change("a@example.org");
        newer.kind = ChangeKind::Update;
        journal.begin(newer).unwrap();
        assert_eq!(journal.pending().len(), 1);
        assert_eq!(journal.pending()[0].kind, ChangeKind::Update);
    }
}
