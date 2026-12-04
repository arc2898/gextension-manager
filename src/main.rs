// SPDX-License-Identifier: GPL-3.0-or-later

//! Gextension Manager — manage, audit, and develop GNOME Shell extensions.

// Compatibility logic is exercised by unit tests and wired into the install
// flow in the next milestone.
#[allow(dead_code)]
use gextension_manager::audit;
use gextension_manager::compat;
use gextension_manager::dev;
use gextension_manager::ego;
use gextension_manager::fuzzy;
use gextension_manager::icons;
use gextension_manager::journal;
use gextension_manager::maintenance;
use gextension_manager::rollback;
use gextension_manager::shell;
use gextension_manager::theme;

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;

use adw::prelude::*;
use gtk4::gio;

use ego::EgoClient;
use journal::{Change, ChangeKind, Journal};
use shell::{ExtensionState, ShellClient};

const APP_ID: &str = "io.github.arc2898.GextensionManager";

struct InstalledRow {
    row: adw::ExpanderRow,
    switch: gtk4::Switch,
}

fn main() -> glib::ExitCode {
    let app = adw::Application::builder().application_id(APP_ID).build();
    app.connect_activate(build_ui);
    app.run()
}

fn build_ui(app: &adw::Application) {
    let toasts = adw::ToastOverlay::new();
    let journal = Rc::new(RefCell::new(Journal::load().unwrap_or_default()));
    let auto_update = Rc::new(Cell::new(true));
    let translucent = Rc::new(Cell::new(false));
    let shell = ShellClient::connect().ok().map(Rc::new);
    let ego = EgoClient::new().ok().map(Rc::new);
    let shell_version = shell
        .as_ref()
        .and_then(|client| client.shell_version().ok())
        .unwrap_or_default();

    if let Some(client) = &shell {
        recover_pending(&journal, client, &toasts);
    }

    let installed_group = adw::PreferencesGroup::builder()
        .title("Installed Extensions")
        .build();
    let installed_page = adw::PreferencesPage::new();
    installed_page.add(&installed_group);
    let installed_scroll = gtk4::ScrolledWindow::new();
    installed_scroll.set_child(Some(&installed_page));
    installed_scroll.set_vexpand(true);
    installed_scroll.set_min_content_height(360);

    let installed_rows = Rc::new(RefCell::new(Vec::new()));
    let installed_switches = Rc::new(RefCell::new(HashMap::new()));
    let syncing = Rc::new(Cell::new(false));
    let refresh_list: Rc<dyn Fn()> = Rc::new({
        let group = installed_group.clone();
        let toasts = toasts.clone();
        let rows = installed_rows.clone();
        let journal = journal.clone();
        let shell = shell.clone();
        let ego = ego.clone();
        let switches = installed_switches.clone();
        let syncing = syncing.clone();
        move || {
            load_installed(
                &group,
                &toasts,
                &rows,
                &journal,
                shell.clone(),
                ego.clone(),
                &switches,
                &syncing,
            )
        }
    });
    refresh_list();

    // Keep the Installed view in sync with changes made in GNOME Shell itself
    // (toggles from the Shell overview, other tools, or another instance).
    let sync_shell = shell.clone();
    let sync_switches = installed_switches.clone();
    let syncing_flag = syncing.clone();
    let sync_refresh = refresh_list.clone();
    glib::timeout_add_seconds_local(2, move || {
        let Some(client) = &sync_shell else {
            return glib::ControlFlow::Continue;
        };
        let Ok(extensions) = client.list() else {
            return glib::ControlFlow::Continue;
        };
        let current: HashSet<String> = extensions.iter().map(|item| item.uuid.clone()).collect();
        let known: HashSet<String> = sync_switches.borrow().keys().cloned().collect();
        if current != known {
            sync_refresh();
            return glib::ControlFlow::Continue;
        }
        syncing_flag.set(true);
        for extension in extensions {
            if let Some(row) = sync_switches.borrow().get(&extension.uuid) {
                let active = extension.state == ExtensionState::Active;
                if row.switch.is_active() != active {
                    row.switch.set_active(active);
                }
                let mut subtitle = extension.state.label().to_string();
                if let Some(version) = extension.version {
                    subtitle.push_str(&format!(" · v{version}"));
                }
                if extension.is_system {
                    subtitle.push_str(" · system extension");
                }
                if extension.state == ExtensionState::Error
                    && let Some(error) = &extension.error
                {
                    subtitle.push_str(&format!(" — {error}"));
                }
                row.row.set_subtitle(&subtitle);
            }
        }
        syncing_flag.set(false);
        glib::ControlFlow::Continue
    });

    let header = adw::HeaderBar::new();
    header.set_title_widget(Some(&adw::WindowTitle::new(
        "Gextension Manager",
        "GNOME Shell extensions",
    )));
    header.set_show_start_title_buttons(false);
    header.set_show_end_title_buttons(false);

    install_window_control_css();

    let window_ref: Rc<RefCell<Option<adw::ApplicationWindow>>> = Rc::new(RefCell::new(None));

    for (class, action) in [
        ("gextension-window-close", "close"),
        ("gextension-window-min", "min"),
        ("gextension-window-max", "max"),
    ] {
        let button = gtk4::Button::new();
        button.set_size_request(16, 16);
        button.set_halign(gtk4::Align::Center);
        button.set_valign(gtk4::Align::Center);
        button.add_css_class("gextension-window-control");
        button.add_css_class(class);
        button.set_tooltip_text(Some(action));
        let target = window_ref.clone();
        button.connect_clicked(move |_| {
            let Some(window) = target.borrow().clone() else {
                return;
            };
            match action {
                "close" => window.close(),
                "min" => window.minimize(),
                "max" => {
                    if window.is_maximized() {
                        window.unmaximize();
                    } else {
                        window.maximize();
                    }
                }
                _ => {}
            }
        });
        header.pack_start(&button);
    }

    let refresh = gtk4::Button::from_icon_name("view-refresh-symbolic");
    refresh.set_tooltip_text(Some("Refresh extension list"));
    let refresh_handler = refresh_list.clone();
    refresh.connect_clicked(move |_| refresh_handler());
    header.pack_start(&refresh);

    let menu = gio::Menu::new();
    menu.append_item(&gio::MenuItem::new(
        Some("Check for Updates"),
        Some("app.check-updates"),
    ));
    menu.append_item(&gio::MenuItem::new(
        Some("Automatic Updates"),
        Some("app.auto-updates"),
    ));
    menu.append_item(&gio::MenuItem::new(
        Some("Use GTK Theme"),
        Some("app.use-gtk-theme"),
    ));
    menu.append_item(&gio::MenuItem::new(
        Some("Translucent Window"),
        Some("app.translucent"),
    ));
    menu.append_item(&gio::MenuItem::new(
        Some("Custom Font…"),
        Some("app.custom-font"),
    ));
    menu.append_item(&gio::MenuItem::new(
        Some("Accent Colour…"),
        Some("app.accent-color"),
    ));
    menu.append_item(&gio::MenuItem::new(Some("Settings"), Some("app.settings")));
    menu.append_item(&gio::MenuItem::new(
        Some("Developer"),
        Some("win.developer"),
    ));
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

    let update_ego = EgoClient::new().ok().map(Rc::new);
    let discover = build_discover_page(
        &shell_version,
        &toasts,
        &journal,
        shell.as_deref(),
        refresh_list.clone(),
    );
    let view_stack = adw::ViewStack::new();
    view_stack.add_titled_with_icon(
        &installed_scroll,
        Some("installed"),
        "Installed",
        "application-x-addon-symbolic",
    );
    view_stack.add_titled_with_icon(
        &discover,
        Some("discover"),
        "Browse",
        "web-browser-symbolic",
    );
    if std::env::var("GEXTENSION_MANAGER_TAB").as_deref() == Ok("discover") {
        view_stack.set_visible_child(&discover);
    }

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
    window.set_size_request(900, 640);
    *window_ref.borrow_mut() = Some(window.clone());

    // Native GTK/libadwaita theming only — no injected CSS overrides.
    add_settings_action(app, &window, &toasts, &auto_update);
    add_developer_action(&window, &toasts, shell.as_deref(), &refresh_list);
    add_update_actions(
        app,
        &shell,
        &update_ego,
        &journal,
        &toasts,
        &auto_update,
        &shell_version,
    );

    if let Some(client) = shell.clone() {
        let check_ego = update_ego.clone();
        let check_journal = journal.clone();
        let check_toasts = toasts.clone();
        let check_auto = auto_update.clone();
        let check_version = shell_version.clone();
        glib::timeout_add_seconds_local(6 * 3600, move || {
            if let Some(ego) = &check_ego {
                check_updates(
                    ego,
                    &client,
                    &check_journal,
                    &check_toasts,
                    &check_auto,
                    &check_version,
                );
            }
            glib::ControlFlow::Continue
        });
    }

    window.present();
}

/// Remove only rows we added ourselves — `AdwPreferencesGroup` has internal
/// children that must not be removed directly.
fn clear_rows(group: &adw::PreferencesGroup, rows: &RefCell<Vec<gtk4::Widget>>) {
    for row in rows.borrow_mut().drain(..) {
        group.remove(&row);
    }
}

fn add_row(
    group: &adw::PreferencesGroup,
    rows: &RefCell<Vec<gtk4::Widget>>,
    widget: &impl IsA<gtk4::Widget>,
) {
    group.add(widget);
    rows.borrow_mut().push(widget.clone().upcast());
}

/// Populate the Installed view from GNOME Shell's D-Bus API. When the Shell is
/// not running (for example inside a build container), show a clear message
/// instead of an empty, misleading list.
fn sort_installed(extensions: &mut [shell::InstalledExtension]) {
    extensions.sort_by_key(|extension| extension.name.to_lowercase());
}

#[allow(clippy::too_many_arguments)]
fn load_installed(
    group: &adw::PreferencesGroup,
    toasts: &adw::ToastOverlay,
    rows: &RefCell<Vec<gtk4::Widget>>,
    journal: &Rc<RefCell<Journal>>,
    shell: Option<Rc<ShellClient>>,
    ego: Option<Rc<EgoClient>>,
    switches: &Rc<RefCell<HashMap<String, InstalledRow>>>,
    syncing: &Rc<Cell<bool>>,
) {
    clear_rows(group, rows);
    switches.borrow_mut().clear();

    let Some(client) = shell else {
        add_row(
            group,
            rows,
            &adw::StatusPage::builder()
                .icon_name("dialog-warning-symbolic")
                .title("GNOME Shell is not reachable")
                .description("Start a GNOME Shell session to manage extensions.")
                .build(),
        );
        return;
    };

    let mut extensions = match client.list() {
        Ok(extensions) => extensions,
        Err(err) => {
            add_row(
                group,
                rows,
                &adw::StatusPage::builder()
                    .icon_name("dialog-warning-symbolic")
                    .title("GNOME Shell is not responding")
                    .description(format!("{err}"))
                    .build(),
            );
            return;
        }
    };

    if extensions.is_empty() {
        add_row(
            group,
            rows,
            &adw::ActionRow::builder()
                .title("No extensions installed")
                .build(),
        );
        return;
    }

    sort_installed(&mut extensions);

    for extension in extensions {
        let mut subtitle = extension.state.label().to_string();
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

        let row = adw::ExpanderRow::builder()
            .title(&extension.name)
            .subtitle(&subtitle)
            .build();
        if !extension.description.is_empty() {
            row.set_tooltip_text(Some(&extension.description));
        }
        row.add_prefix(&remote_icon(&ego, &extension.uuid, &extension.name));
        let switch = gtk4::Switch::new();
        switch.set_active(extension.state == ExtensionState::Active);
        switch.set_valign(gtk4::Align::Center);
        row.add_suffix(&switch);

        let switch_client = client.clone();
        let switch_uuid = extension.uuid.clone();
        let switch_toasts = toasts.clone();
        let switch_journal = journal.clone();
        let switch_syncing = syncing.clone();
        switches.borrow_mut().insert(
            extension.uuid.clone(),
            InstalledRow {
                row: row.clone(),
                switch: switch.clone(),
            },
        );
        switch.connect_active_notify(move |switch| {
            if switch_syncing.get() {
                return;
            }
            let enabled = switch.is_active();
            if enabled {
                begin_change(
                    &switch_journal,
                    &switch_client,
                    &switch_uuid,
                    ChangeKind::Toggle,
                    &switch_toasts,
                );
            }
            match switch_client.set_enabled(&switch_uuid, enabled) {
                Ok(true) => {
                    if enabled {
                        watch_change(
                            switch_client.clone(),
                            switch_journal.clone(),
                            switch_uuid.clone(),
                            switch_toasts.clone(),
                        );
                    } else {
                        let _ = switch_journal.borrow_mut().resolve(&switch_uuid);
                    }
                }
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

        if extension.is_system {
            let info = gtk4::Button::from_icon_name("dialog-information-symbolic");
            info.set_tooltip_text(Some("About this system extension"));
            let info_uuid = extension.uuid.clone();
            let info_path = extension.path.clone();
            let info_client = client.clone();
            let info_toasts = toasts.clone();
            info.connect_clicked(move |_| {
                let body = format!(
                    "{info_uuid} was installed by your distribution at:\n{info_path}\n\nGNOME Shell will not delete system extensions, and the package manager will restore removed files. Disable it with the switch above, or remove the owning package (for example: sudo dnf remove <package>)."
                );
                let dialog = adw::MessageDialog::builder()
                    .heading("Managed by the system")
                    .body(&body)
                    .build();
                dialog.add_response("cancel", "Close");
                dialog.add_response("reveal", "Reveal folder");
                let dialog_client = info_client.clone();
                let dialog_path = info_path.clone();
                let dialog_toasts = info_toasts.clone();
                dialog.connect_response(None, move |_, response| {
                    if response == "reveal"
                        && let Err(err) = dialog_client.reveal_path(&dialog_path)
                    {
                        dialog_toasts.add_toast(adw::Toast::new(&err.to_string()));
                    }
                });
                dialog.present();
            });
            row.add_suffix(&info);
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
            let remove_rows = rows.clone();
            let remove_journal = journal.clone();
            let remove_ego = ego.clone();
            let remove_switches = switches.clone();
            let remove_syncing = syncing.clone();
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
                let dialog_rows = remove_rows.clone();
                let dialog_journal = remove_journal.clone();
                let dialog_ego = remove_ego.clone();
                let dialog_switches = remove_switches.clone();
                let dialog_syncing = remove_syncing.clone();
                let dialog_client_for_reload = dialog_client.clone();
                dialog.connect_response(None, move |_, response| {
                    if response == "remove" {
                        match dialog_client.uninstall(&dialog_uuid) {
                            Ok(true) => {
                                let _ = dialog_journal.borrow_mut().resolve(&dialog_uuid);
                                dialog_toasts.add_toast(adw::Toast::new("Extension uninstalled"));
                                load_installed(
                                    &dialog_group,
                                    &dialog_toasts,
                                    &dialog_rows,
                                    &dialog_journal,
                                    Some(dialog_client_for_reload.clone()),
                                    dialog_ego.clone(),
                                    &dialog_switches,
                                    &dialog_syncing,
                                );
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

        let uuid_row = adw::ActionRow::builder().title("UUID").build();
        let uuid_label = gtk4::Label::builder()
            .label(&extension.uuid)
            .selectable(true)
            .wrap(true)
            .xalign(0.0)
            .hexpand(true)
            .build();
        uuid_row.add_suffix(&uuid_label);
        row.add_row(&uuid_row);

        if !extension.description.is_empty() {
            let label = gtk4::Label::builder()
                .label(&extension.description)
                .wrap(true)
                .xalign(0.0)
                .margin_top(6)
                .margin_bottom(6)
                .hexpand(true)
                .build();
            let details_row = adw::ActionRow::new();
            details_row.add_suffix(&label);
            row.add_row(&details_row);
        }
        if !extension.path.is_empty() {
            let label = gtk4::Label::builder()
                .label(&extension.path)
                .selectable(true)
                .wrap(true)
                .xalign(0.0)
                .margin_top(6)
                .margin_bottom(6)
                .hexpand(true)
                .build();
            let details_row = adw::ActionRow::builder().title("Installed at").build();
            details_row.add_suffix(&label);
            row.add_row(&details_row);
        }

        add_row(group, rows, &row);
    }
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// Record a change before applying it so a broken Shell can be rolled back.
fn begin_change(
    journal: &Rc<RefCell<Journal>>,
    client: &ShellClient,
    uuid: &str,
    kind: ChangeKind,
    toasts: &adw::ToastOverlay,
) {
    let previous = client.info(uuid).ok();
    let snapshot = previous
        .as_ref()
        .and_then(|extension| rollback::snapshot(&extension.path, uuid).ok())
        .flatten();
    let change = Change {
        uuid: uuid.to_string(),
        kind,
        timestamp: now_secs(),
        previous_enabled: previous
            .as_ref()
            .is_some_and(|extension| extension.state == ExtensionState::Active),
        previous_version: previous.as_ref().and_then(|extension| extension.version),
        previous_path: previous
            .as_ref()
            .map(|extension| extension.path.clone())
            .unwrap_or_default(),
        snapshot,
    };
    if let Err(err) = journal.borrow_mut().begin(change) {
        toasts.add_toast(adw::Toast::new(&err.to_string()));
    }
}

fn perform_rollback(client: &ShellClient, change: &Change, toasts: &adw::ToastOverlay) {
    let _ = client.set_enabled(&change.uuid, false);
    if let Some(snapshot) = &change.snapshot {
        match rollback::restore(snapshot, &change.previous_path) {
            Ok(()) => {
                let _ = client.reload(&change.uuid);
                if change.previous_enabled {
                    let _ = client.set_enabled(&change.uuid, true);
                }
                toasts.add_toast(adw::Toast::new(&format!(
                    "Rolled back {} after an error",
                    change.uuid
                )));
            }
            Err(err) => toasts.add_toast(adw::Toast::new(&err.to_string())),
        }
    } else {
        toasts.add_toast(adw::Toast::new(&format!(
            "Disabled {} after an error; no snapshot was available",
            change.uuid
        )));
    }
}

/// Watch a recently changed extension for 90 seconds. An ERROR state triggers
/// an automatic restore of the previous version.
fn watch_change(
    client: Rc<ShellClient>,
    journal: Rc<RefCell<Journal>>,
    uuid: String,
    toasts: adw::ToastOverlay,
) {
    glib::timeout_add_seconds_local(5, move || {
        let Some(change) = journal
            .borrow()
            .pending()
            .iter()
            .find(|change| change.uuid == uuid)
            .cloned()
        else {
            return glib::ControlFlow::Break;
        };

        match client.info(&uuid) {
            Ok(extension) if extension.state == ExtensionState::Error => {
                perform_rollback(&client, &change, &toasts);
                let _ = journal.borrow_mut().resolve(&uuid);
                glib::ControlFlow::Break
            }
            Ok(_) if now_secs().saturating_sub(change.timestamp) < 90 => {
                glib::ControlFlow::Continue
            }
            _ => {
                let _ = journal.borrow_mut().resolve(&uuid);
                glib::ControlFlow::Break
            }
        }
    });
}

/// On startup, finish any change whose watchdog was interrupted by a crash.
fn recover_pending(
    journal: &Rc<RefCell<Journal>>,
    client: &ShellClient,
    toasts: &adw::ToastOverlay,
) {
    let pending: Vec<Change> = journal.borrow().pending().to_vec();
    for change in pending {
        match client.info(&change.uuid) {
            Ok(extension) if extension.state == ExtensionState::Error => {
                perform_rollback(client, &change, toasts)
            }
            Ok(_) => {}
            Err(_) => toasts.add_toast(adw::Toast::new(&format!(
                "Could not verify the pending change for {}",
                change.uuid
            ))),
        }
        let _ = journal.borrow_mut().resolve(&change.uuid);
    }
}

fn check_updates(
    ego: &EgoClient,
    client: &Rc<ShellClient>,
    journal: &Rc<RefCell<Journal>>,
    toasts: &adw::ToastOverlay,
    auto: &Cell<bool>,
    shell_version: &str,
) {
    let Ok(installed) = client.list() else {
        return;
    };
    let mut outdated = Vec::new();
    for extension in installed {
        if let Ok(remote) = ego.info(&extension.uuid, shell_version)
            && remote.version.unwrap_or(0) > extension.version.unwrap_or(0)
        {
            outdated.push(extension.uuid);
        }
    }

    if outdated.is_empty() {
        toasts.add_toast(adw::Toast::new("All extensions are up to date"));
        return;
    }

    if auto.get() {
        for uuid in &outdated {
            begin_change(journal, client, uuid, ChangeKind::Update, toasts);
        }
        match client.check_for_updates() {
            Ok(()) => {
                for uuid in &outdated {
                    watch_change(
                        client.clone(),
                        journal.clone(),
                        uuid.clone(),
                        toasts.clone(),
                    );
                }
                toasts.add_toast(adw::Toast::new(&format!(
                    "Updating {} extension(s)",
                    outdated.len()
                )));
            }
            Err(err) => toasts.add_toast(adw::Toast::new(&err.to_string())),
        }
    } else {
        toasts.add_toast(adw::Toast::new(&format!(
            "{} update(s) available",
            outdated.len()
        )));
    }
}

fn add_update_actions(
    app: &adw::Application,
    shell: &Option<Rc<ShellClient>>,
    ego: &Option<Rc<EgoClient>>,
    journal: &Rc<RefCell<Journal>>,
    toasts: &adw::ToastOverlay,
    auto: &Rc<Cell<bool>>,
    shell_version: &str,
) {
    let check_shell = shell.clone();
    let check_ego = ego.clone();
    let check_journal = journal.clone();
    let check_toasts = toasts.clone();
    let check_auto = auto.clone();
    let check_version = shell_version.to_string();
    app.add_action_entries([gio::ActionEntry::builder("check-updates")
        .activate(move |_, _, _| {
            if let (Some(client), Some(ego)) = (&check_shell, &check_ego) {
                check_updates(
                    ego,
                    client,
                    &check_journal,
                    &check_toasts,
                    &check_auto,
                    &check_version,
                );
            }
        })
        .build()]);

    let action = gio::SimpleAction::new_stateful("auto-updates", None, &true.to_variant());
    let flag = auto.clone();
    action.connect_activate(move |action, _| {
        let next = !flag.get();
        flag.set(next);
        action.set_state(&next.to_variant());
    });
    app.add_action(&action);
}

/// Cache an EGO asset and return its local path without touching GTK.
fn cache_asset(ego: &EgoClient, url: &str) -> Option<PathBuf> {
    let cache_home = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache")))?;
    let dir = cache_home.join("gextension-manager/assets");
    std::fs::create_dir_all(&dir).ok()?;
    let safe: String = url
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let path = dir.join(safe);
    if !path.exists() {
        let bytes = ego.fetch(url).ok()?;
        std::fs::write(&path, bytes).ok()?;
    }
    Some(path)
}

/// Show a themed icon immediately, then replace it with the developer's real
/// EGO icon in the background so startup never waits on the network.
fn remote_icon(ego: &Option<Rc<EgoClient>>, uuid: &str, name: &str) -> gtk4::Image {
    let image = gtk4::Image::from_icon_name(icons::symbolic_icon(name));
    image.set_icon_size(gtk4::IconSize::Large);
    let Some(ego) = ego.clone() else {
        return image;
    };
    let uuid = uuid.to_string();
    let ego = ego.as_ref().clone();
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let path = ego
            .info(&uuid, "")
            .ok()
            .and_then(|remote| EgoClient::asset_url(&remote.icon))
            .and_then(|url| cache_asset(&ego, &url));
        let _ = sender.send(path);
    });
    let target = image.clone();
    glib::timeout_add_local(
        std::time::Duration::from_millis(50),
        move || match receiver.try_recv() {
            Ok(Some(path)) => {
                target.set_from_file(Some(path));
                glib::ControlFlow::Break
            }
            Ok(None) | Err(std::sync::mpsc::TryRecvError::Disconnected) => glib::ControlFlow::Break,
            Err(std::sync::mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
        },
    );
    image
}

fn asset_image(ego: &EgoClient, url: &str, pixel_size: i32) -> Option<gtk4::Image> {
    let path = cache_asset(ego, url)?;
    let image = gtk4::Image::from_file(&path);
    image.set_pixel_size(pixel_size);
    Some(image)
}

enum FetchResult {
    Data(Vec<ego::RemoteExtension>),
    Error(String),
}

fn fetch_ego_page(
    ego: EgoClient,
    query: String,
    shell_version: String,
    page: u32,
    page_size: usize,
    done: Box<dyn FnOnce(FetchResult) + 'static>,
) {
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let result = if query.trim().is_empty() {
            ego.top_page(&shell_version, page, page_size)
                .map_err(|err| err.to_string())
        } else {
            match ego.search_page(&query, &shell_version, page) {
                Ok(mut found) => {
                    fuzzy::sort_by_score(&query, &mut found, |item| &item.name);
                    if found.is_empty() {
                        let mut candidates =
                            ego.top(&shell_version, page_size * 5).unwrap_or_default();
                        fuzzy::sort_by_score(&query, &mut candidates, |item| &item.name);
                        found = candidates.into_iter().take(12).collect();
                    }
                    Ok(found)
                }
                Err(err) => Err(err.to_string()),
            }
        };
        let _ = sender.send(result);
    });

    let mut done = Some(done);
    glib::timeout_add_local(
        std::time::Duration::from_millis(50),
        move || match receiver.try_recv() {
            Ok(Ok(data)) => {
                if let Some(callback) = done.take() {
                    callback(FetchResult::Data(data));
                }
                glib::ControlFlow::Break
            }
            Ok(Err(err)) => {
                if let Some(callback) = done.take() {
                    callback(FetchResult::Error(err));
                }
                glib::ControlFlow::Break
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                if let Some(callback) = done.take() {
                    callback(FetchResult::Error(
                        "EGO request ended unexpectedly".to_string(),
                    ));
                }
                glib::ControlFlow::Break
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
        },
    );
}

fn install_window_control_css() {
    let provider = gtk4::CssProvider::new();
    provider.load_from_string(
        ".gextension-window-control { \
            min-width: 16px; min-height: 16px; \
            border-radius: 8px; border: none; padding: 0; \
            margin: 0 4px; box-shadow: none; outline: none; \
         } \
         .gextension-window-close { background-color: #ff5f57; } \
         .gextension-window-min { background-color: #febc2e; } \
         .gextension-window-max { background-color: #28c840; } \
         .gextension-window-control:hover { filter: brightness(1.15); }",
    );
    if let Some(display) = gtk4::gdk::Display::default() {
        gtk4::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk4::STYLE_PROVIDER_PRIORITY_USER,
        );
    }
}

/// Proper preferences page, opened from the application menu.
fn add_settings_action(
    app: &adw::Application,
    window: &adw::ApplicationWindow,
    toasts: &adw::ToastOverlay,
    auto_update: &Rc<Cell<bool>>,
) {
    let settings_window = window.clone();
    let settings_toasts = toasts.clone();
    let update_flag = auto_update.clone();
    app.add_action_entries([gio::ActionEntry::builder("settings")
        .activate(move |_, _, _| {
            let dialog_ref: Rc<RefCell<Option<adw::Dialog>>> = Rc::new(RefCell::new(None));
            let dialog_clone = dialog_ref.clone();
            let page = adw::PreferencesPage::new();

            let appearance = adw::PreferencesGroup::builder().title("Appearance").build();
            let light = gtk4::CheckButton::with_label("Light");
            let dark = gtk4::CheckButton::with_label("Dark");
            light.set_group(Some(&dark));
            dark.set_active(
                adw::StyleManager::default().color_scheme() == adw::ColorScheme::ForceDark,
            );
            if adw::StyleManager::default().color_scheme() != adw::ColorScheme::ForceDark {
                light.set_active(true);
            }
            light.connect_active_notify(|button| {
                if button.is_active() {
                    adw::StyleManager::default().set_color_scheme(adw::ColorScheme::ForceLight);
                }
            });
            dark.connect_active_notify(|button| {
                if button.is_active() {
                    adw::StyleManager::default().set_color_scheme(adw::ColorScheme::ForceDark);
                }
            });
            let scheme_row = adw::ActionRow::builder().title("Colour scheme").build();
            let scheme_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            scheme_box.append(&light);
            scheme_box.append(&dark);
            scheme_row.add_suffix(&scheme_box);
            appearance.add(&scheme_row);

            let theme_row = adw::ActionRow::builder()
                .title("GTK theme")
                .subtitle("Load the current GTK 4 theme stylesheet")
                .build();
            let theme_button = gtk4::Button::with_label("Apply");
            let theme_toasts = settings_toasts.clone();
            theme_button.connect_clicked(move |_| match theme::apply_user_theme() {
                Some(name) => {
                    theme_toasts.add_toast(adw::Toast::new(&format!("Using GTK theme: {name}")))
                }
                None => theme_toasts.add_toast(adw::Toast::new("No GTK 4 theme stylesheet found")),
            });
            theme_row.add_suffix(&theme_button);
            appearance.add(&theme_row);

            let font_row = adw::ActionRow::builder().title("Font").build();
            let font_entry = gtk4::Entry::builder()
                .placeholder_text("Cantarell 11")
                .build();
            font_row.add_suffix(&font_entry);
            appearance.add(&font_row);

            let accent_row = adw::ActionRow::builder().title("Accent colour").build();
            let accent_entry = gtk4::Entry::builder().placeholder_text("#3584e4").build();
            accent_row.add_suffix(&accent_entry);
            appearance.add(&accent_row);

            let transparency = adw::SwitchRow::builder()
                .title("Translucent window")
                .subtitle("Semi-transparent window background")
                .active(transparency_flag.get())
                .build();
            let transparency_window = settings_window.clone();
            let transparency_flag = transparency_flag.clone();
            transparency.connect_active_notify(move |row| {
                transparency_flag.set(row.is_active());
                theme::set_translucent(&transparency_window, row.is_active());
            });
            appearance.add(&transparency);
            page.add(&appearance);

            let updates = adw::PreferencesGroup::builder().title("Updates").build();
            let auto = adw::SwitchRow::builder()
                .title("Automatic updates")
                .subtitle("Check every six hours and update with rollback protection")
                .active(update_flag.get())
                .build();
            let auto_flag = update_flag.clone();
            auto.connect_active_notify(move |row| auto_flag.set(row.is_active()));
            updates.add(&auto);

            let check = adw::ActionRow::builder()
                .title("Check now")
                .subtitle("Ask GNOME Shell to look for extension updates")
                .build();
            let check_button = gtk4::Button::with_label("Check");
            let check_toasts = settings_toasts.clone();
            check_button.connect_clicked(move |_| {
                check_toasts.add_toast(adw::Toast::new(
                    "Use Check for Updates from the application menu",
                ));
            });
            check.add_suffix(&check_button);
            updates.add(&check);
            page.add(&updates);

            let safety = adw::PreferencesGroup::builder().title("Safety").build();
            let safety_row = adw::ActionRow::builder()
                .title("Pre-install audit")
                .subtitle("Zip path validation, metadata checks and static JavaScript patterns")
                .build();
            safety.add(&safety_row);
            let rollback_row = adw::ActionRow::builder()
                .title("Automatic rollback")
                .subtitle("Watch changed extensions for 90 seconds and restore on error")
                .build();
            safety.add(&rollback_row);
            page.add(&safety);

            let apply = gtk4::Button::with_label("Apply appearance");
            let apply_font = font_entry.clone();
            let apply_accent = accent_entry.clone();
            let apply_toasts = settings_toasts.clone();
            apply.connect_clicked(move |_| {
                theme::set_font(&apply_font.text());
                if !theme::set_accent(&apply_accent.text()) {
                    apply_toasts
                        .add_toast(adw::Toast::new("Accent colour must be hex, e.g. #3584e4"));
                }
            });
            let box_ = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
            box_.append(&page);
            box_.append(&apply);
            let dialog = adw::MessageDialog::builder().heading("Settings").build();
            dialog.set_extra_child(Some(&box_));
            dialog.set_transient_for(Some(&settings_window));
            dialog.add_response("close", "Close");
            dialog.present();
        })
        .build()]);
}

/// Browse extensions.gnome.org and install compatible extensions directly.
fn build_discover_page(
    shell_version: &str,
    toasts: &adw::ToastOverlay,
    journal: &Rc<RefCell<Journal>>,
    shell: Option<&ShellClient>,
    refresh_installed: Rc<dyn Fn()>,
) -> gtk4::Widget {
    let ego = match EgoClient::new() {
        Ok(client) => Rc::new(client),
        Err(err) => {
            return placeholder_page(
                "dialog-warning-symbolic",
                "Cannot reach extensions.gnome.org",
                &err.to_string(),
            )
            .upcast();
        }
    };
    let shell = shell.cloned().map(Rc::new);

    let search = gtk4::SearchEntry::builder()
        .placeholder_text("Search extensions.gnome.org")
        .hexpand(true)
        .build();
    let button = gtk4::Button::with_label("Search");
    let controls = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
    controls.append(&search);
    controls.append(&button);
    controls.set_margin_top(12);
    controls.set_margin_bottom(6);
    controls.set_margin_start(12);
    controls.set_margin_end(12);

    let results = adw::PreferencesGroup::builder()
        .title("Search results")
        .build();
    let page = adw::PreferencesPage::new();
    page.add(&results);
    let scroll = gtk4::ScrolledWindow::new();
    scroll.set_child(Some(&page));
    scroll.set_vexpand(true);

    let container = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    container.append(&controls);
    container.append(&scroll);

    if let Ok(query) = std::env::var("GEXTENSION_MANAGER_QUERY") {
        search.set_text(&query);
    }

    let page_size = std::env::var("GEXTENSION_MANAGER_PAGE_SIZE")
        .ok()
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(12);
    let result_rows = Rc::new(RefCell::new(Vec::new()));
    let accumulated = Rc::new(RefCell::new(Vec::new()));
    let current_page = Rc::new(Cell::new(1u32));
    let load_more = gtk4::Button::with_label("Load More");
    let load_more_row = adw::ActionRow::builder()
        .title("More extensions")
        .subtitle("Fetch the next page from extensions.gnome.org")
        .build();
    load_more_row.add_suffix(&load_more);

    let run_search: Rc<dyn Fn(u32, bool)> = Rc::new({
        let search = search.clone();
        let results = results.clone();
        let ego = ego.clone();
        let shell = shell.clone();
        let toasts = toasts.clone();
        let rows = result_rows.clone();
        let accumulated = accumulated.clone();
        let current_page = current_page.clone();
        let load_more_row = load_more_row.clone();
        let journal = journal.clone();
        let refresh_installed = refresh_installed.clone();
        let shell_version = shell_version.to_string();
        move |page: u32, append: bool| {
            if !append {
                accumulated.borrow_mut().clear();
            }
            current_page.set(page);
            clear_rows(&results, &rows);
            add_row(
                &results,
                &rows,
                &adw::ActionRow::builder()
                    .title("Loading extensions…")
                    .build(),
            );
            let query = search.text().to_string();
            results.set_title(if query.trim().is_empty() {
                "Top repositories by downloads"
            } else {
                "Search results"
            });

            let done_ego = ego.clone();
            let done_shell = shell.clone();
            let done_toasts = toasts.clone();
            let done_results = results.clone();
            let done_rows = rows.clone();
            let done_accumulated = accumulated.clone();
            let done_load_more = load_more_row.clone();
            let done_journal = journal.clone();
            let done_refresh = refresh_installed.clone();
            let done_version = shell_version.clone();

            fetch_ego_page(
                ego.as_ref().clone(),
                query,
                shell_version.clone(),
                page,
                page_size,
                Box::new(move |result| {
                    clear_rows(&done_results, &done_rows);
                    let extensions = match result {
                        FetchResult::Data(data) => data,
                        FetchResult::Error(err) => {
                            eprintln!("EGO request failed: {err}");
                            done_toasts.add_toast(adw::Toast::new(&err));
                            return;
                        }
                    };
                    let ego = done_ego;
                    let shell = done_shell;
                    let toasts = done_toasts;
                    let results = done_results;
                    let rows = done_rows;
                    let accumulated = done_accumulated;
                    let load_more_row = done_load_more;
                    let journal = done_journal;
                    let refresh_installed = done_refresh;
                    let shell_version = done_version;
                    let installed_uuids: HashSet<String> = shell
                        .as_ref()
                        .and_then(|client| client.list().ok())
                        .map(|list| list.into_iter().map(|item| item.uuid).collect())
                        .unwrap_or_default();
                    let new_results: Vec<_> = extensions
                        .into_iter()
                        .filter(|extension| !installed_uuids.contains(&extension.uuid))
                        .collect();
                    if !append && new_results.is_empty() {
                        add_row(
                            &results,
                            &rows,
                            &adw::ActionRow::builder()
                                .title("No extensions found")
                                .build(),
                        );
                        return;
                    }
                    accumulated.borrow_mut().extend(new_results);

                    let all_results = accumulated.borrow().clone();
                    if all_results.is_empty() {
                        return;
                    }

                    for extension in all_results {
                        let compatibility =
                            compat::check(&shell_version, &extension.supported_versions());
                        let subtitle = format!(
                            "by {} · {} downloads",
                            extension.creator, extension.downloads
                        );
                        let row = adw::ExpanderRow::builder()
                            .title(&extension.name)
                            .subtitle(&subtitle)
                            .build();
                        row.add_prefix(&remote_icon(
                            &Some(ego.clone()),
                            &extension.uuid,
                            &extension.name,
                        ));
                        if let Some(url) = EgoClient::asset_url(&extension.screenshot)
                            && let Some(image) = asset_image(&ego, &url, 220)
                            && image.file().is_some()
                        {
                            let image_row = adw::ActionRow::new();
                            image_row.add_suffix(&image);
                            row.add_row(&image_row);
                        }
                        if !extension.description.is_empty() {
                            let description = gtk4::Label::builder()
                                .label(&extension.description)
                                .wrap(true)
                                .xalign(0.0)
                                .margin_top(6)
                                .margin_bottom(6)
                                .hexpand(true)
                                .build();
                            let description_row = adw::ActionRow::new();
                            description_row.add_suffix(&description);
                            row.add_row(&description_row);
                        }
                        let badge = gtk4::Label::new(Some(match compatibility {
                            compat::Compatibility::Exact => "Compatible",
                            compat::Compatibility::SameSeries => "Same series",
                            compat::Compatibility::Unsupported => "Unsupported",
                        }));
                        row.add_suffix(&badge);

                        if compatibility.is_installable()
                            && let Some(client) = &shell
                        {
                            let install = gtk4::Button::with_label("Install");
                            let install_client = client.clone();
                            let install_uuid = extension.uuid.clone();
                            let install_extension = extension.clone();
                            let install_toasts = toasts.clone();
                            let install_ego = ego.clone();
                            let install_journal = journal.clone();
                            let install_refresh = refresh_installed.clone();
                            let install_version = shell_version.clone();
                            let install_source = extension.url.clone();
                            install.connect_clicked(move |_| {
                                        let Some(tag) = install_extension.version_tag_for(&install_version) else {
                                            install_toasts.add_toast(adw::Toast::new(
                                                "No published version matches this Shell",
                                            ));
                                            return;
                                        };
                                        let url = EgoClient::download_url(&install_uuid, tag);
                                        let bundle = match install_ego.fetch(&url) {
                                            Ok(bundle) => bundle,
                                            Err(err) => {
                                                install_toasts.add_toast(adw::Toast::new(&err.to_string()));
                                                return;
                                            }
                                        };
                                        let report = match audit::audit(&bundle, &install_version) {
                                            Ok(report) => report,
                                            Err(err) => {
                                                install_toasts.add_toast(adw::Toast::new(&err.to_string()));
                                                return;
                                            }
                                        };

                                        let status = maintenance::Maintenance::from_days(
                                            install_ego.last_activity_days(&install_source),
                                        );
                                        let mut body = report.summary();
                                        for finding in report.findings.iter().take(6) {
                                            body.push_str(&format!(
                                                "\n[{}] {}",
                                                finding.severity.label(),
                                                finding.message
                                            ));
                                        }
                                        match status.warning() {
                                            Some(warning) => {
                                                body.push_str(&format!("\n[{}] {}", status.label(), warning))
                                            }
                                            None => body.push_str("\n[Maintained] No maintenance warnings."),
                                        }
                                        if report.has_critical() {
                                            body.push_str(
                                                "\n\nCritical issues found - installation is not recommended.",
                                            );
                                        }

                                        let dialog = adw::MessageDialog::builder()
                                            .heading("Audit before installing")
                                            .body(&body)
                                            .build();
                                        dialog.add_response("cancel", "Cancel");
                                        dialog.add_response(
                                            "install",
                                            if report.has_critical() {
                                                "Install anyway"
                                            } else {
                                                "Install"
                                            },
                                        );
                                        if report.has_critical() {
                                            dialog.set_response_appearance(
                                                "install",
                                                adw::ResponseAppearance::Destructive,
                                            );
                                        }
                                        let dialog_client = install_client.clone();
                                        let dialog_uuid = install_uuid.clone();
                                        let dialog_toasts = install_toasts.clone();
                                        let dialog_journal = install_journal.clone();
                                        let dialog_refresh = install_refresh.clone();
                                        dialog.connect_response(None, move |_, response| {
                                            if response != "install" {
                                                return;
                                            }
                                            match dialog_client.install_remote(&dialog_uuid) {
                                                Ok(result) => {
                                                            // GNOME Shell returns a status string; verify the
                                                            // extension actually exists before reporting success.
                                                            let installed = dialog_client
                                                                .info(&dialog_uuid)
                                                                .map(|info| !info.path.is_empty())
                                                                .unwrap_or(false);
                                                            if !installed {
                                                                dialog_toasts.add_toast(adw::Toast::new(&format!(
                                                                    "Installation failed: {result}"
                                                                )));
                                                                return;
                                                            }
                                                            begin_change(
                                                                &dialog_journal,
                                                                &dialog_client,
                                                                &dialog_uuid,
                                                                ChangeKind::Install,
                                                                &dialog_toasts,
                                                            );
                                                            watch_change(
                                                                dialog_client.clone(),
                                                                dialog_journal.clone(),
                                                                dialog_uuid.clone(),
                                                                dialog_toasts.clone(),
                                                            );
                                                            dialog_refresh();
                                                            dialog_toasts.add_toast(adw::Toast::new(&format!(
                                                                "Installed {}",
                                                                dialog_uuid
                                                            )));
                                                }
                                                Err(err) => {
                                                            dialog_toasts.add_toast(adw::Toast::new(&err.to_string()))
                                                }
                                            }
                                        });
                                        dialog.present();
                            });
                            row.add_suffix(&install);
                        }
                        add_row(&results, &rows, &row);
                    }
                    add_row(&results, &rows, &load_more_row);
                }),
            );
        }
    });

    let search_activate = run_search.clone();
    search.connect_activate(move |_| search_activate(1, false));
    let search_clicked = run_search.clone();
    button.connect_clicked(move |_| search_clicked(1, false));
    let more_search = run_search.clone();
    let more_page = current_page.clone();
    load_more.connect_clicked(move |_| {
        let next = more_page.get() + 1;
        more_search(next, true);
    });
    run_search(1, false);

    container.upcast()
}

fn show_developer_dialog(
    window: &adw::ApplicationWindow,
    toasts: &adw::ToastOverlay,
    shell: Option<&ShellClient>,
    refresh_installed: &Rc<dyn Fn()>,
) {
    let drop = gtk4::DropTarget::new(
        gtk4::gdk::FileList::static_type(),
        gtk4::gdk::DragAction::COPY,
    );
    let drop_toasts = toasts.clone();
    let drop_client = shell.cloned().map(Rc::new);
    let drop_refresh = refresh_installed.clone();
    drop.connect_drop(move |_, value, _, _| {
        let mut installed = false;
        if let Ok(file) = value.get::<gio::File>() {
            install_local_file(&file, &drop_toasts, drop_client.as_deref(), &drop_refresh);
            installed = true;
        } else if let Ok(files) = value.get::<gtk4::gdk::FileList>() {
            for file in files.files() {
                install_local_file(&file, &drop_toasts, drop_client.as_deref(), &drop_refresh);
                installed = true;
            }
        }
        installed
    });

    let drop_area = gtk4::Label::builder()
        .label("Drop a folder or .zip extension here")
        .margin_top(32)
        .margin_bottom(32)
        .margin_start(32)
        .margin_end(32)
        .build();
    drop_area.add_controller(drop);

    let pick = gtk4::Button::with_label("Choose folder or zip…");
    let pick_toasts = toasts.clone();
    let pick_client = shell.cloned().map(Rc::new);
    let pick_refresh = refresh_installed.clone();
    let pick_parent = window.clone();
    pick.connect_clicked(move |_| {
        let dialog = gtk4::FileDialog::builder()
            .title("Select an extension folder or .shell-extension.zip")
            .build();
        let toasts = pick_toasts.clone();
        let client = pick_client.clone();
        let refresh = pick_refresh.clone();
        let parent = pick_parent.clone();
        dialog.open(Some(&parent), gio::Cancellable::NONE, move |result| {
            if let Ok(file) = result {
                install_local_file(&file, &toasts, client.as_deref(), &refresh);
            }
        });
    });

    let box_ = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    box_.set_margin_top(12);
    box_.set_margin_bottom(12);
    box_.set_margin_start(12);
    box_.set_margin_end(12);
    box_.append(&drop_area);
    box_.append(&pick);

    let dialog = adw::MessageDialog::builder()
        .heading("Developer — install local extension")
        .body("Drop a folder or a .shell-extension.zip here, or choose one. The extension is installed directly into your GNOME Shell extensions directory and reloaded.")
        .transient_for(window)
        .build();
    dialog.set_extra_child(Some(&box_));
    dialog.add_response("close", "Close");
    dialog.present();
}

fn add_developer_action(
    window: &adw::ApplicationWindow,
    toasts: &adw::ToastOverlay,
    shell: Option<&ShellClient>,
    refresh_installed: &Rc<dyn Fn()>,
) {
    let dialog_window = window.clone();
    let dialog_toasts = toasts.clone();
    let dialog_shell = shell.cloned().map(Rc::new);
    let dialog_refresh = refresh_installed.clone();
    window.add_action_entries([gio::ActionEntry::builder("developer")
        .activate(move |_, _, _| {
            show_developer_dialog(
                &dialog_window,
                &dialog_toasts,
                dialog_shell.as_deref(),
                &dialog_refresh,
            );
        })
        .build()]);
    if std::env::var("GEXTENSION_MANAGER_OPEN_DEVELOPER").as_deref() == Ok("1") {
        let open_window = window.clone();
        let open_toasts = toasts.clone();
        let open_shell = shell.cloned().map(Rc::new);
        let open_refresh = refresh_installed.clone();
        glib::timeout_add_seconds_local(1, move || {
            show_developer_dialog(
                &open_window,
                &open_toasts,
                open_shell.as_deref(),
                &open_refresh,
            );
            glib::ControlFlow::Break
        });
    }
    if std::env::var("GEXTENSION_MANAGER_OPEN_SETTINGS").as_deref() == Ok("1") {
        let app_for_settings = window.application().unwrap();
        glib::timeout_add_seconds_local(1, move || {
            app_for_settings.activate_action("settings", None);
            glib::ControlFlow::Break
        });
    }
}

fn install_local_file(
    file: &gio::File,
    toasts: &adw::ToastOverlay,
    shell: Option<&ShellClient>,
    refresh: &Rc<dyn Fn()>,
) {
    let path = file.path();
    let Some(path) = path else {
        toasts.add_toast(adw::Toast::new("Could not read that location"));
        return;
    };
    let result = if path.is_dir() {
        let metadata = path.join("metadata.json");
        serde_json::from_slice::<serde_json::Value>(&std::fs::read(&metadata).unwrap_or_default())
            .ok()
            .and_then(|value| {
                value
                    .get("uuid")
                    .and_then(|v| v.as_str())
                    .map(str::to_string)
            })
            .ok_or_else(|| anyhow::anyhow!("Folder has no valid metadata.json"))
            .and_then(|uuid| {
                let target = dev::install_local(&path, &uuid)?;
                Ok((uuid, target))
            })
    } else if path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
    {
        std::fs::read(&path)
            .map_err(anyhow::Error::from)
            .and_then(|bytes| dev::read_bundle(&bytes))
            .and_then(|bundle| {
                let uuid = bundle.uuid.clone();
                let target = dev::install_bundle(&bundle)?;
                Ok((uuid, target))
            })
    } else {
        Err(anyhow::anyhow!("Choose a folder or a .zip file"))
    };

    match result {
        Ok((uuid, target)) => {
            if let Some(client) = shell {
                // The files are already in place — never uninstall here,
                // that would delete the extension we just installed.
                if let Err(err) = client.reload(&uuid) {
                    eprintln!("reload after local install failed: {err}");
                }
                if let Err(err) = client.set_enabled(&uuid, true) {
                    toasts.add_toast(adw::Toast::new(&format!(
                        "Installed, but GNOME Shell could not enable it: {err}"
                    )));
                }
            }
            refresh();
            toasts.add_toast(adw::Toast::new(&format!(
                "Installed to {}",
                target.display()
            )));
        }
        Err(err) => toasts.add_toast(adw::Toast::new(&err.to_string())),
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
fn add_theme_actions(
    app: &adw::Application,
    window: &adw::ApplicationWindow,
    toasts: &adw::ToastOverlay,
    translucent: &Rc<Cell<bool>>,
) {
    let gtk_theme_toasts = toasts.clone();
    let accent_toasts = toasts.clone();
    let theme_window = window.clone();
    let transparency_flag = translucent.clone();
    app.add_action_entries([
        gio::ActionEntry::builder("use-gtk-theme")
            .activate(move |_, _, _| match theme::apply_user_theme() {
                Some(name) => {
                    gtk_theme_toasts.add_toast(adw::Toast::new(&format!("Using GTK theme: {name}")))
                }
                None => gtk_theme_toasts.add_toast(adw::Toast::new(
                    "No GTK 4 theme stylesheet found for the current theme",
                )),
            })
            .build(),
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
        gio::ActionEntry::builder("custom-font")
            .activate(|_, _, _| {
                let entry = gtk4::Entry::builder()
                    .placeholder_text("Cantarell 11")
                    .build();
                let dialog = adw::MessageDialog::builder()
                    .heading("Custom font")
                    .body("Font family with an optional point size, for example: Inter 12")
                    .build();
                dialog.set_extra_child(Some(&entry));
                dialog.add_response("cancel", "Cancel");
                dialog.add_response("apply", "Apply");
                let font_entry = entry.clone();
                dialog.connect_response(None, move |_, response| {
                    if response == "apply" {
                        theme::set_font(&font_entry.text());
                    }
                });
                dialog.present();
            })
            .build(),
        gio::ActionEntry::builder("accent-color")
            .activate(move |_, _, _| {
                let entry = gtk4::Entry::builder().placeholder_text("#3584e4").build();
                let dialog = adw::MessageDialog::builder()
                    .heading("Accent colour")
                    .body("Enter a hex colour such as #3584e4")
                    .build();
                dialog.set_extra_child(Some(&entry));
                dialog.add_response("cancel", "Cancel");
                dialog.add_response("apply", "Apply");
                let color_entry = entry.clone();
                let color_toasts = accent_toasts.clone();
                dialog.connect_response(None, move |_, response| {
                    if response == "apply" && !theme::set_accent(&color_entry.text()) {
                        color_toasts.add_toast(adw::Toast::new("Use a hex colour like #3584e4"));
                    }
                });
                dialog.present();
            })
            .build(),
    ]);

    let action = gio::SimpleAction::new_stateful("translucent", None, &false.to_variant());
    let flag = transparency_flag.clone();
    action.connect_activate(move |action, _| {
        let next = !flag.get();
        flag.set(next);
        theme::set_translucent(&theme_window, next);
        action.set_state(&next.to_variant());
    });
    app.add_action(&action);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installed_extensions_are_sorted_alphabetically() {
        fn item(name: &str) -> shell::InstalledExtension {
            shell::InstalledExtension {
                uuid: format!("{name}@example.org"),
                name: name.to_string(),
                description: String::new(),
                state: ExtensionState::Inactive,
                is_system: false,
                version: None,
                path: String::new(),
                error: None,
                has_prefs: false,
            }
        }
        let mut list = vec![item("Zebra"), item("alpha"), item("Middle")];
        sort_installed(&mut list);
        assert_eq!(
            list.iter()
                .map(|item| item.name.as_str())
                .collect::<Vec<_>>(),
            vec!["alpha", "Middle", "Zebra"]
        );
    }

    #[test]
    fn app_id_is_reverse_dns() {
        assert!(APP_ID.starts_with("io.github."));
        assert!(APP_ID.split('.').count() >= 3);
    }
}
