// SPDX-License-Identifier: GPL-3.0-or-later

//! Shell version compatibility resolution.
//!
//! extensions.gnome.org publishes a `shell_version_map` whose keys are either
//! exact versions (`"51"`) or major series (`"45"`). GNOME Shell itself accepts
//! exact matches and, when version validation is relaxed, same-series builds.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Compatibility {
    /// An exact version match is published.
    Exact,
    /// A match within the same major series exists.
    SameSeries,
    /// No supported version matches.
    Unsupported,
}

impl Compatibility {
    pub fn is_installable(self) -> bool {
        self != Compatibility::Unsupported
    }
}

/// Compare a running Shell version against the versions an extension declares.
pub fn check(shell_version: &str, supported: &[String]) -> Compatibility {
    if supported.iter().any(|v| v == shell_version) {
        return Compatibility::Exact;
    }

    fn major(v: &str) -> &str {
        v.split('.').next().unwrap_or(v)
    }
    let shell_major = major(shell_version);
    if supported.iter().any(|v| major(v) == shell_major) {
        return Compatibility::SameSeries;
    }

    Compatibility::Unsupported
}

#[cfg(test)]
mod tests {
    use super::*;

    fn versions(values: &[&str]) -> Vec<String> {
        values.iter().map(|v| v.to_string()).collect()
    }

    #[test]
    fn exact_version_match() {
        assert_eq!(check("51", &versions(&["45", "51"])), Compatibility::Exact);
    }

    #[test]
    fn same_series_fallback() {
        assert_eq!(check("51.2", &versions(&["51"])), Compatibility::SameSeries);
    }

    #[test]
    fn unsupported_version() {
        assert_eq!(
            check("51", &versions(&["45", "46"])),
            Compatibility::Unsupported
        );
    }

    #[test]
    fn empty_version_list_is_unsupported() {
        assert_eq!(check("51", &[]), Compatibility::Unsupported);
    }

    #[test]
    fn installable_matches_expectations() {
        assert!(Compatibility::Exact.is_installable());
        assert!(Compatibility::SameSeries.is_installable());
        assert!(!Compatibility::Unsupported.is_installable());
    }
}
