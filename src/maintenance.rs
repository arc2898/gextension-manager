// SPDX-License-Identifier: GPL-3.0-or-later

//! Maintenance/abandonment classification for remote extensions.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Maintenance {
    Maintained,
    Stale,
    Abandoned,
    Unknown,
}

impl Maintenance {
    /// Classify an extension by the number of days since its upstream repo
    /// was last pushed. Missing data is reported as Unknown, never guessed.
    pub fn from_days(days: Option<i64>) -> Self {
        match days {
            Some(days) if days <= 180 => Self::Maintained,
            Some(days) if days <= 730 => Self::Stale,
            Some(_) => Self::Abandoned,
            None => Self::Unknown,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Maintained => "Maintained",
            Self::Stale => "Stale",
            Self::Abandoned => "Abandoned",
            Self::Unknown => "Unknown",
        }
    }

    pub fn warning(self) -> Option<&'static str> {
        match self {
            Self::Stale => Some("No upstream activity for over 6 months."),
            Self::Abandoned => Some(
                "No upstream activity for over 2 years. This extension may be unmaintained and incompatible with future Shell releases.",
            ),
            Self::Unknown => Some("Maintenance status could not be determined."),
            Self::Maintained => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recent_activity_is_maintained() {
        assert_eq!(Maintenance::from_days(Some(30)), Maintenance::Maintained);
    }

    #[test]
    fn one_year_old_is_stale() {
        let status = Maintenance::from_days(Some(365));
        assert_eq!(status, Maintenance::Stale);
        assert!(status.warning().is_some());
    }

    #[test]
    fn three_years_old_is_abandoned() {
        assert_eq!(Maintenance::from_days(Some(1100)), Maintenance::Abandoned);
    }

    #[test]
    fn missing_data_is_unknown() {
        assert_eq!(Maintenance::from_days(None), Maintenance::Unknown);
    }

    #[test]
    fn maintained_extensions_have_no_warning() {
        assert_eq!(Maintenance::Maintained.warning(), None);
    }
}
