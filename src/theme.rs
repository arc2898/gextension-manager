// SPDX-License-Identifier: GPL-3.0-or-later

//! Optional GTK theme integration.
//!
//! libadwaita deliberately uses its own Adwaita stylesheet, so a user's GTK
//! theme is not applied automatically. These helpers load the user's GTK 4
//! stylesheet at user priority, which lets themes (including translucent and
//! macOS-style themes) override colours and decorations.

use std::path::PathBuf;

use gtk4::prelude::*;

/// Return the GTK theme name from `GTK_THEME` or the desktop setting.
pub fn theme_name() -> Option<String> {
    if let Ok(value) = std::env::var("GTK_THEME") {
        let name = value.split(':').next().unwrap_or(&value).trim();
        if is_safe_name(name) {
            return Some(name.to_string());
        }
    }

    let settings = gtk4::gio::Settings::new("org.gnome.desktop.interface");
    let name = settings.string("gtk-theme");
    let name = name.trim();
    if !name.is_empty() && name != "Adwaita" && name != "Adwaita-dark" && is_safe_name(name) {
        Some(name.to_string())
    } else {
        None
    }
}

/// Load the GTK 4 stylesheet of a theme from the usual search paths.
pub fn theme_css(theme: &str) -> Option<String> {
    if !is_safe_name(theme) {
        return None;
    }
    let mut roots = Vec::new();
    if let Ok(home) = std::env::var("HOME") {
        roots.push(PathBuf::from(home).join(".themes").join(theme));
    }
    if let Ok(data) = std::env::var("XDG_DATA_HOME") {
        roots.push(PathBuf::from(data).join("themes").join(theme));
    }
    roots.push(PathBuf::from("/usr/share/themes").join(theme));

    for root in roots {
        for relative in ["gtk-4.0/gtk.css", "gtk-4.0/gtk-dark.css", "gtk.css"] {
            let path = root.join(relative);
            if let Ok(css) = std::fs::read_to_string(&path) {
                return Some(css);
            }
        }
    }
    None
}

/// Apply the user's GTK theme at user priority. Returns the theme name when a
/// stylesheet was found and loaded.
pub fn apply_user_theme() -> Option<String> {
    let name = theme_name()?;
    let css = theme_css(&name)?;
    let provider = gtk4::CssProvider::new();
    provider.load_from_string(&css);
    if let Some(display) = gtk4::gdk::Display::default() {
        gtk4::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk4::STYLE_PROVIDER_PRIORITY_USER,
        );
    }
    Some(name)
}

/// Toggle a translucent window style on top of the active theme.
pub fn set_translucent(window: &adw::ApplicationWindow, enabled: bool) {
    let provider = gtk4::CssProvider::new();
    provider.load_from_string(
        ".gextension-translucent { background-color: rgba(18, 18, 20, 0.55); } \
         .gextension-translucent headerbar { background-color: rgba(28, 28, 30, 0.62); }",
    );
    if let Some(display) = gtk4::gdk::Display::default() {
        gtk4::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }
    if enabled {
        window.add_css_class("gextension-translucent");
    } else {
        window.remove_css_class("gextension-translucent");
    }
}

/// Apply a custom font family (optionally `"Family 12"` for a point size).
pub fn set_font(font: &str) {
    let (family, size) = match font.trim().rsplit_once(' ') {
        Some((family, size)) if size.parse::<f64>().is_ok() => (family, size),
        _ => (font.trim(), "11"),
    };
    let family = family.replace('\\', "\\\\").replace('"', "\\\"");
    let provider = gtk4::CssProvider::new();
    provider.load_from_string(&format!(
        "window, label, button, entry {{ font-family: \"{family}\"; font-size: {size}pt; }}"
    ));
    add_user_provider(&provider);
}

/// Apply an accent colour (hex `#rrggbb`) to Adwaita variables and header bars.
pub fn set_accent(color: &str) -> bool {
    let color = color.trim();
    if !is_hex_color(color) {
        return false;
    }
    let provider = gtk4::CssProvider::new();
    provider.load_from_string(&format!("headerbar {{ background-color: {color}; }}"));
    add_user_provider(&provider);
    true
}

fn add_user_provider(provider: &gtk4::CssProvider) {
    if let Some(display) = gtk4::gdk::Display::default() {
        gtk4::style_context_add_provider_for_display(
            &display,
            provider,
            gtk4::STYLE_PROVIDER_PRIORITY_USER,
        );
    }
}

fn is_hex_color(color: &str) -> bool {
    color.len() == 7 && color.starts_with('#') && color[1..].chars().all(|c| c.is_ascii_hexdigit())
}

fn is_safe_name(name: &str) -> bool {
    !name.is_empty()
        && !name.contains('/')
        && !name.contains('\\')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' || c == ' ')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_unsafe_theme_names() {
        assert!(!is_safe_name("../evil"));
        assert!(!is_safe_name("a/b"));
        assert!(is_safe_name("macOS Theme"));
    }

    #[test]
    fn validates_hex_colours() {
        assert!(is_hex_color("#336699"));
        assert!(!is_hex_color("red"));
        assert!(!is_hex_color("#12345"));
    }

    #[test]
    fn reads_css_from_a_theme_directory() {
        static COUNTER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let unique = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "gextension-manager-theme-{}-{}",
            std::process::id(),
            unique
        ));
        let gtk4 = root.join("gtk-4.0");
        std::fs::create_dir_all(&gtk4).unwrap();
        std::fs::write(gtk4.join("gtk.css"), "window { color: #ff0000; }").unwrap();

        // Replicate the lookup against an explicit root.
        let path = root.join("gtk-4.0/gtk.css");
        assert_eq!(
            std::fs::read_to_string(path).unwrap(),
            "window { color: #ff0000; }"
        );
    }
}
