// SPDX-License-Identifier: GPL-3.0-or-later

//! Gextension Manager — manage, audit, and develop GNOME Shell extensions.

// Compatibility logic is exercised by unit tests and wired into the install
// flow in the next milestone.
#[allow(dead_code)]
mod compat;

use adw::prelude::*;
use gtk4::gio;

const APP_ID: &str = "io.github.arc2898.GextensionManager";

fn main() -> glib::ExitCode {
    let app = adw::Application::builder().application_id(APP_ID).build();
    app.connect_activate(build_ui);
    app.run()
}

fn build_ui(app: &adw::Application) {
    let toasts = adw::ToastOverlay::new();

    let header = adw::HeaderBar::new();
    header.set_title_widget(Some(&adw::WindowTitle::new(
        "Gextension Manager",
        "GNOME Shell extensions",
    )));

    let refresh = gtk4::Button::from_icon_name("view-refresh-symbolic");
    refresh.set_tooltip_text(Some("Refresh extension list"));
    let refresh_toasts = toasts.clone();
    refresh.connect_clicked(move |_| {
        refresh_toasts.add_toast(adw::Toast::new("Refreshing…"));
    });
    header.pack_start(&refresh);

    let menu = gio::Menu::new();
    menu.append_item(&gio::MenuItem::new(
        Some("Follow System Theme"),
        Some("app.theme-system"),
    ));
    menu.append_item(&gio::MenuItem::new(
        Some("Force Light Theme"),
        Some("app.theme-light"),
    ));
    menu.append_item(&gio::MenuItem::new(
        Some("Force Dark Theme"),
        Some("app.theme-dark"),
    ));
    let menu_button = gtk4::MenuButton::new();
    menu_button.set_icon_name("open-menu-symbolic");
    menu_button.set_tooltip_text(Some("Preferences"));
    menu_button.set_menu_model(Some(&menu));
    header.pack_end(&menu_button);

    let installed = placeholder_page(
        "extensions-symbolic",
        "Installed Extensions",
        "Your installed extensions will appear here. Enable, disable, audit and roll back them from one place.",
    );
    let discover = placeholder_page(
        "system-search-symbolic",
        "Discover Extensions",
        "Search extensions.gnome.org, check compatibility with your Shell version, and review an audit report before installing.",
    );
    let developer = placeholder_page(
        "utilities-terminal-symbolic",
        "Developer Tools",
        "Scaffold, pack, reload and debug extensions without leaving the app.",
    );

    let view_stack = adw::ViewStack::new();
    view_stack.add_titled(&installed, Some("installed"), "Installed");
    view_stack.add_titled(&discover, Some("discover"), "Discover");
    view_stack.add_titled(&developer, Some("developer"), "Developer");

    let switcher = adw::ViewSwitcher::builder()
        .stack(&view_stack)
        .policy(adw::ViewSwitcherPolicy::Wide)
        .build();

    let content = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    content.append(&switcher);
    content.append(&view_stack);
    toasts.set_child(Some(&content));

    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&header);
    toolbar.set_content(Some(&toasts));

    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title("Gextension Manager")
        .default_width(900)
        .default_height(680)
        .content(&toolbar)
        .build();

    add_theme_actions(app);
    window.present();
}

fn placeholder_page(icon: &str, title: &str, description: &str) -> adw::StatusPage {
    adw::StatusPage::builder()
        .icon_name(icon)
        .title(title)
        .description(description)
        .build()
}

/// libadwaita follows the user's GTK theme by default; these actions let the
/// user override it without the app hardcoding any colours of its own.
fn add_theme_actions(app: &adw::Application) {
    app.add_action_entries([
        gio::ActionEntry::builder("theme-system")
            .activate(|_, _, _| {
                adw::StyleManager::default().set_color_scheme(adw::ColorScheme::Default)
            })
            .build(),
        gio::ActionEntry::builder("theme-light")
            .activate(|_, _, _| {
                adw::StyleManager::default().set_color_scheme(adw::ColorScheme::ForceLight)
            })
            .build(),
        gio::ActionEntry::builder("theme-dark")
            .activate(|_, _, _| {
                adw::StyleManager::default().set_color_scheme(adw::ColorScheme::ForceDark)
            })
            .build(),
    ]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_id_is_reverse_dns() {
        assert!(APP_ID.starts_with("io.github."));
        assert!(APP_ID.split('.').count() >= 3);
    }
}
