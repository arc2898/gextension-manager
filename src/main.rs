// SPDX-License-Identifier: GPL-3.0-or-later

//! Gextension Manager — manage, audit, and develop GNOME Shell extensions.

// Compatibility logic is exercised by unit tests and wired into the install
// flow in the next milestone.
#[allow(dead_code)]
mod compat;
mod shell;

use std::rc::Rc;

use adw::prelude::*;
use gtk4::gio;

use shell::{ExtensionState, ShellClient};

const APP_ID: &str = "io.github.arc2898.GextensionManager";

fn main() -> glib::ExitCode {
    let app = adw::Application::builder().application_id(APP_ID).build();
    app.connect_activate(build_ui);
    app.run()
}

fn build_ui(app: &adw::Application) {
    let toasts = adw::ToastOverlay::new();

    let installed_group = adw::PreferencesGroup::builder()
        .title("Installed Extensions")
        .build();
    let installed_page = adw::PreferencesPage::new();
    installed_page.add(&installed_group);
    let installed_scroll = gtk4::ScrolledWindow::new();
    installed_scroll.set_child(Some(&installed_page));
    installed_scroll.set_vexpand(true);

    let refresh_list: Rc<dyn Fn()> = Rc::new({
        let group = installed_group.clone();
        let toasts = toasts.clone();
        move || load_installed(&group, &toasts)
    });
    refresh_list();

    let header = adw::HeaderBar::new();
    header.set_title_widget(Some(&adw::WindowTitle::new(
        "Gextension Manager",
        "GNOME Shell extensions",
    )));

    let refresh = gtk4::Button::from_icon_name("view-refresh-symbolic");
    refresh.set_tooltip_text(Some("Refresh extension list"));
    let refresh_handler = refresh_list.clone();
    refresh.connect_clicked(move |_| refresh_handler());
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

    let shell_version = ShellClient::connect()
        .ok()
        .and_then(|client| client.shell_version().ok())
        .unwrap_or_else(|| "your Shell".to_string());
    let discover = placeholder_page(
        "system-search-symbolic",
        "Discover Extensions",
        &format!(
            "Search extensions.gnome.org for Shell {shell_version}, check compatibility, and review an audit report before installing."
        ),
    );
    let developer = placeholder_page(
        "utilities-terminal-symbolic",
        "Developer Tools",
        "Scaffold, pack, reload and debug extensions without leaving the app.",
    );

    let view_stack = adw::ViewStack::new();
    view_stack.add_titled(&installed_scroll, Some("installed"), "Installed");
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

/// Populate the Installed view from GNOME Shell's D-Bus API. When the Shell is
/// not running (for example inside a build container), show a clear message
/// instead of an empty, misleading list.
fn load_installed(group: &adw::PreferencesGroup, toasts: &adw::ToastOverlay) {
    while let Some(child) = group.first_child() {
        group.remove(&child);
    }

    let client = match ShellClient::connect() {
        Ok(client) => client,
        Err(err) => {
            let page = adw::StatusPage::builder()
                .icon_name("dialog-warning-symbolic")
                .title("GNOME Shell is not reachable")
                .description(format!("{err}"))
                .build();
            group.add(&page);
            return;
        }
    };

    let extensions = match client.list() {
        Ok(extensions) => extensions,
        Err(err) => {
            toasts.add_toast(adw::Toast::new(&format!(
                "Could not list extensions: {err}"
            )));
            return;
        }
    };

    if extensions.is_empty() {
        group.add(
            &adw::ActionRow::builder()
                .title("No extensions installed")
                .build(),
        );
        return;
    }

    for extension in extensions {
        let mut subtitle = format!("{} · {}", extension.uuid, extension.state.label());
        if extension.state == ExtensionState::Error
            && let Ok(errors) = client.errors(&extension.uuid)
            && let Some(error) = errors.first().or(extension.error.as_ref())
        {
            subtitle.push_str(&format!(" — {error}"));
        }
        if let Some(version) = extension.version {
            subtitle.push_str(&format!(" · v{version}"));
        }
        if extension.is_system {
            subtitle.push_str(" · system extension");
        }

        let row = adw::SwitchRow::builder()
            .title(&extension.name)
            .subtitle(&subtitle)
            .active(extension.state == ExtensionState::Active)
            .build();
        if !extension.description.is_empty() {
            row.set_tooltip_text(Some(&extension.description));
        }

        let switch_client = client.clone();
        let switch_uuid = extension.uuid.clone();
        let switch_toasts = toasts.clone();
        row.connect_active_notify(move |row| {
            let enabled = row.is_active();
            match switch_client.set_enabled(&switch_uuid, enabled) {
                Ok(true) => {}
                Ok(false) => {
                    switch_toasts.add_toast(adw::Toast::new("GNOME Shell refused the change"))
                }
                Err(err) => switch_toasts.add_toast(adw::Toast::new(&err.to_string())),
            }
        });

        if !extension.path.is_empty() {
            let reveal = gtk4::Button::from_icon_name("folder-open-symbolic");
            reveal.set_tooltip_text(Some("Reveal install folder"));
            let reveal_client = client.clone();
            let reveal_path = extension.path.clone();
            let reveal_toasts = toasts.clone();
            reveal.connect_clicked(move |_| {
                if let Err(err) = reveal_client.reveal_path(&reveal_path) {
                    reveal_toasts.add_toast(adw::Toast::new(&err.to_string()));
                }
            });
            row.add_suffix(&reveal);
        }

        if extension.has_prefs {
            let prefs = gtk4::Button::from_icon_name("emblem-system-symbolic");
            prefs.set_tooltip_text(Some("Extension preferences"));
            let prefs_client = client.clone();
            let prefs_uuid = extension.uuid.clone();
            let prefs_toasts = toasts.clone();
            prefs.connect_clicked(move |_| {
                if let Err(err) = prefs_client.open_prefs(&prefs_uuid) {
                    prefs_toasts.add_toast(adw::Toast::new(&err.to_string()));
                }
            });
            row.add_suffix(&prefs);
        }

        if !extension.is_system {
            let remove = gtk4::Button::from_icon_name("user-trash-symbolic");
            remove.set_tooltip_text(Some("Uninstall extension"));
            let remove_client = client.clone();
            let remove_uuid = extension.uuid.clone();
            let remove_group = group.clone();
            let remove_toasts = toasts.clone();
            remove.connect_clicked(move |_| {
                let dialog = adw::MessageDialog::builder()
                    .heading("Uninstall extension?")
                    .body("The extension directory will be deleted from your home folder.")
                    .build();
                dialog.add_response("cancel", "Cancel");
                dialog.add_response("remove", "Uninstall");
                dialog.set_response_appearance("remove", adw::ResponseAppearance::Destructive);
                let dialog_client = remove_client.clone();
                let dialog_uuid = remove_uuid.clone();
                let dialog_group = remove_group.clone();
                let dialog_toasts = remove_toasts.clone();
                dialog.connect_response(None, move |_, response| {
                    if response == "remove" {
                        match dialog_client.uninstall(&dialog_uuid) {
                            Ok(true) => {
                                dialog_toasts.add_toast(adw::Toast::new("Extension uninstalled"));
                                load_installed(&dialog_group, &dialog_toasts);
                            }
                            Ok(false) => dialog_toasts.add_toast(adw::Toast::new(
                                "GNOME Shell refused to uninstall this extension",
                            )),
                            Err(err) => dialog_toasts.add_toast(adw::Toast::new(&err.to_string())),
                        }
                    }
                });
                dialog.present();
            });
            row.add_suffix(&remove);
        }

        group.add(&row);
    }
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
