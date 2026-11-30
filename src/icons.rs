// SPDX-License-Identifier: GPL-3.0-or-later

//! Locally generated extension icons.
//!
//! Using symbolic/adwaita icons avoids broken or visually unclear artwork
//! from third-party sources and works in every theme.

/// Pick a themed symbolic icon for an extension using a stable hash of its
/// name. All icon names exist in the Adwaita icon theme shipped with GNOME.
pub fn symbolic_icon(name: &str) -> &'static str {
    let mut hash = 0u32;
    for byte in name.bytes() {
        hash = hash.wrapping_mul(31).wrapping_add(byte as u32);
    }
    const ICONS: [&str; 12] = [
        "extension-symbolic",
        "application-x-addon-symbolic",
        "applications-utilities-symbolic",
        "preferences-system-symbolic",
        "utilities-terminal-symbolic",
        "weather-clear-symbolic",
        "folder-symbolic",
        "audio-speakers-symbolic",
        "accessories-calculator-symbolic",
        "system-run-symbolic",
        "document-properties-symbolic",
        "network-workgroup-symbolic",
    ];
    ICONS[(hash as usize) % ICONS.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icons_are_stable_and_nonempty() {
        let first = symbolic_icon("Dash to Dock");
        assert_eq!(first, symbolic_icon("Dash to Dock"));
        assert!(!first.is_empty());
    }

    #[test]
    fn different_names_can_get_different_icons() {
        let mut unique = std::collections::HashSet::new();
        for name in [
            "Dash to Dock",
            "User Themes",
            "Blur my Shell",
            "Vitals",
            "Caffeine",
            "Apps Menu",
            "ArcMenu",
            "Just Perfection",
        ] {
            unique.insert(symbolic_icon(name));
        }
        assert!(unique.len() > 1);
    }
}
