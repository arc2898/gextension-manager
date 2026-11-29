// SPDX-License-Identifier: GPL-3.0-or-later

//! Best-effort static audit of an extension zip before installation.
//!
//! GNOME extensions execute unconfined inside the Shell process, so this is a
//! warning system, not a sandbox. It catches common mistakes and hostile
//! patterns but cannot guarantee safety.

use std::io::{Cursor, Read};
use std::path::Component;

use anyhow::{Context, Result};
use serde::Deserialize;
use zip::ZipArchive;

const MAX_TOTAL_UNCOMPRESSED: u64 = 32 * 1024 * 1024;
const MAX_SOURCE_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Info,
    Warning,
    Critical,
}

impl Severity {
    pub fn label(self) -> &'static str {
        match self {
            Self::Info => "Info",
            Self::Warning => "Warning",
            Self::Critical => "Critical",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Finding {
    pub severity: Severity,
    pub message: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Metadata {
    #[serde(default)]
    pub uuid: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub version: Option<i64>,
    #[serde(default, rename = "shell-version")]
    pub shell_versions: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct AuditReport {
    pub findings: Vec<Finding>,
    pub metadata: Option<Metadata>,
    pub file_count: usize,
    pub uncompressed_bytes: u64,
}

impl AuditReport {
    pub fn has_critical(&self) -> bool {
        self.findings
            .iter()
            .any(|finding| finding.severity == Severity::Critical)
    }

    pub fn summary(&self) -> String {
        let warnings = self
            .findings
            .iter()
            .filter(|finding| finding.severity == Severity::Warning)
            .count();
        let critical = self
            .findings
            .iter()
            .filter(|finding| finding.severity == Severity::Critical)
            .count();
        format!(
            "{} file(s), {} bytes uncompressed, {critical} critical, {warnings} warning(s)",
            self.file_count, self.uncompressed_bytes
        )
    }
}

const JS_PATTERNS: [(&str, &str); 6] = [
    ("eval(", "Uses eval() to execute generated code"),
    ("new Function(", "Builds executable code at runtime"),
    (
        "imports.searchPath.unshift",
        "Modifies the Shell import path",
    ),
    ("global.context", "Reaches into internal Shell state"),
    ("GLib.spawn_command_line_async", "Spawns host processes"),
    ("Gio.Subprocess", "Spawns host processes"),
];

/// Audit a `.shell-extension.zip` payload from extensions.gnome.org.
pub fn audit(data: &[u8], shell_version: &str) -> Result<AuditReport> {
    let mut archive = ZipArchive::new(Cursor::new(data)).context("not a valid zip archive")?;
    let mut report = AuditReport::default();
    let mut has_metadata = false;

    for index in 0..archive.len() {
        let mut file = archive
            .by_index(index)
            .with_context(|| format!("cannot read zip entry {index}"))?;
        let name = file.name().context("invalid zip entry name")?.into_owned();
        report.file_count += 1;
        report.uncompressed_bytes += file.size();

        if name.starts_with('/') || std::path::Path::new(&name).components().any(is_parent) {
            report.findings.push(Finding {
                severity: Severity::Critical,
                message: format!("Unsafe archive path: {name}"),
            });
        }

        if report.uncompressed_bytes > MAX_TOTAL_UNCOMPRESSED {
            report.findings.push(Finding {
                severity: Severity::Critical,
                message: "Archive expands beyond the safe size limit".to_string(),
            });
            break;
        }

        if name == "metadata.json" {
            let mut contents = String::new();
            file.read_to_string(&mut contents)
                .context("metadata.json is not valid UTF-8")?;
            let metadata: Metadata =
                serde_json::from_str(&contents).context("cannot parse metadata.json")?;
            if metadata.uuid.is_empty() {
                report.findings.push(Finding {
                    severity: Severity::Critical,
                    message: "metadata.json has no uuid".to_string(),
                });
            }
            if metadata.shell_versions.is_empty() {
                report.findings.push(Finding {
                    severity: Severity::Warning,
                    message: "metadata.json declares no supported Shell versions".to_string(),
                });
            } else if !crate::compat::check(shell_version, &metadata.shell_versions)
                .is_installable()
            {
                report.findings.push(Finding {
                    severity: Severity::Critical,
                    message: format!("Extension does not support Shell {shell_version}"),
                });
            }
            report.metadata = Some(metadata);
            has_metadata = true;
        } else if name.ends_with(".js") && file.size() <= MAX_SOURCE_BYTES {
            let mut contents = String::new();
            file.take(MAX_SOURCE_BYTES)
                .read_to_string(&mut contents)
                .context("JavaScript source is not valid UTF-8")?;
            for (pattern, message) in JS_PATTERNS {
                if contents.contains(pattern) {
                    report.findings.push(Finding {
                        severity: Severity::Warning,
                        message: format!("{name}: {message}"),
                    });
                }
            }
        }
    }

    if !has_metadata {
        report.findings.push(Finding {
            severity: Severity::Critical,
            message: "Archive has no metadata.json".to_string(),
        });
    }
    Ok(report)
}

fn is_parent(component: Component<'_>) -> bool {
    matches!(component, Component::ParentDir)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn make_zip(entries: &[(&str, &str)]) -> Vec<u8> {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default();
        for (name, contents) in entries {
            writer.start_file(*name, options).unwrap();
            writer.write_all(contents.as_bytes()).unwrap();
        }
        writer.finish().unwrap().into_inner()
    }

    const GOOD_METADATA: &str =
        r#"{"uuid":"test@example.org","name":"Test","version":1,"shell-version":["51"]}"#;

    #[test]
    fn accepts_a_clean_extension() {
        let data = make_zip(&[
            ("metadata.json", GOOD_METADATA),
            ("extension.js", "// hello"),
        ]);
        let report = audit(&data, "51").unwrap();
        assert!(!report.has_critical());
        assert_eq!(report.metadata.unwrap().name, "Test");
    }

    #[test]
    fn rejects_zip_slip() {
        let data = make_zip(&[("metadata.json", GOOD_METADATA), ("../evil.js", "alert(1)")]);
        let report = audit(&data, "51").unwrap();
        assert!(report.has_critical());
        assert!(
            report
                .findings
                .iter()
                .any(|f| f.message.contains("Unsafe archive path"))
        );
    }

    #[test]
    fn flags_runtime_code_execution() {
        let data = make_zip(&[
            ("metadata.json", GOOD_METADATA),
            ("extension.js", "eval('danger')"),
        ]);
        let report = audit(&data, "51").unwrap();
        assert!(report.findings.iter().any(|f| f.message.contains("eval()")));
    }

    #[test]
    fn flags_incompatible_shell() {
        let data = make_zip(&[("metadata.json", GOOD_METADATA)]);
        let report = audit(&data, "45").unwrap();
        assert!(report.has_critical());
    }

    #[test]
    fn detects_missing_metadata() {
        let data = make_zip(&[("extension.js", "// hello")]);
        let report = audit(&data, "51").unwrap();
        assert!(report.has_critical());
    }
}
