// SPDX-License-Identifier: GPL-3.0-or-later

//! Gextension Manager — manage, audit, and develop GNOME Shell extensions.

// Compatibility logic is exercised by unit tests and wired into the install
// flow in the next milestone.
#[allow(dead_code)]
mod audit;
mod compat;
mod dev;
mod ego;
mod fuzzy;
mod journal;
mod maintenance;
mod rollback;
mod shell;
mod theme;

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
    let developer = build_developer_page(&shell_version, &toasts, shell.as_deref());

    let view_stack = adw::ViewStack::new();
    view_stack.add_titled(&installed_scroll, Some("installed"), "Installed");
    view_stack.add_titled(&discover, Some("discover"), "Discover");
    view_stack.add_titled(&developer, Some("developer"), "Developer");
    match std::env::var("GEXTENSION_MANAGER_TAB").as_deref() {
        Ok("developer") => view_stack.set_visible_child(&developer),
        Ok("discover") => view_stack.set_visible_child(&discover),
        _ => {}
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

    theme::apply_user_theme();
    if let Ok(font) = std::env::var("GEXTENSION_MANAGER_FONT") {
        theme::set_font(&font);
    }
    if let Ok(accent) = std::env::var("GEXTENSION_MANAGER_ACCENT") {
        theme::set_accent(&accent);
    }
    if std::env::var("GEXTENSION_MANAGER_TRANSLUCENT").as_deref() == Ok("1") {
        translucent.set(true);
        theme::set_translucent(&window, true);
    }

    add_theme_actions(app, &window, &toasts, &translucent);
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
        if let Some(ego) = &ego
            && let Ok(remote) = ego.info(&extension.uuid, "")
            && let Some(url) = EgoClient::asset_url(&remote.icon)
            && let Some(image) = asset_image(ego, &url, 32)
        {
            row.add_prefix(&image);
        }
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

/// Cache and load an EGO icon/screenshot as a GTK image.
fn asset_image(ego: &EgoClient, url: &str, pixel_size: i32) -> Option<gtk4::Image> {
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
    let image = gtk4::Image::from_file(&path);
    image.set_pixel_size(pixel_size);
    Some(image)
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
            let query = search.text().to_string();
            let extensions: Vec<ego::RemoteExtension> = if query.trim().is_empty() {
                results.set_title("Top repositories by downloads");
                match ego.top_page(&shell_version, page, page_size) {
                    Ok(extensions) => extensions,
                    Err(err) => {
                        eprintln!("top extensions request failed: {err}");
                        toasts.add_toast(adw::Toast::new(&err.to_string()));
                        return;
                    }
                }
            } else {
                results.set_title("Search results");
                let mut found = match ego.search_page(&query, &shell_version, page) {
                    Ok(extensions) => extensions,
                    Err(err) => {
                        eprintln!("search request failed: {err}");
                        toasts.add_toast(adw::Toast::new(&err.to_string()));
                        return;
                    }
                };
                fuzzy::sort_by_score(&query, &mut found, |extension| &extension.name);
                if found.is_empty() {
                    // The remote site has no useful match; try a local fuzzy
                    // match over the most popular extensions so typos still
                    // return similar suggestions.
                    let mut candidates = ego.top(&shell_version, page_size * 5).unwrap_or_default();
                    fuzzy::sort_by_score(&query, &mut candidates, |extension| &extension.name);
                    candidates.into_iter().take(12).collect()
                } else {
                    found
                }
            };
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
                let compatibility = compat::check(&shell_version, &extension.supported_versions());
                let subtitle = format!(
                    "by {} · {} downloads",
                    extension.creator, extension.downloads
                );
                let row = adw::ExpanderRow::builder()
                    .title(&extension.name)
                    .subtitle(&subtitle)
                    .build();
                if let Some(url) = EgoClient::asset_url(&extension.icon)
                    && let Some(image) = asset_image(&ego, &url, 32)
                {
                    row.add_prefix(&image);
                }
                if let Some(url) = EgoClient::asset_url(&extension.screenshot)
                    && let Some(image) = asset_image(&ego, &url, 220)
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

fn build_developer_page(
    shell_version: &str,
    toasts: &adw::ToastOverlay,
    shell: Option<&ShellClient>,
) -> gtk4::Widget {
    let uuid_entry = gtk4::Entry::builder()
        .placeholder_text("hello@example.org")
        .hexpand(true)
        .build();
    let name_entry = gtk4::Entry::builder()
        .placeholder_text("Hello World")
        .hexpand(true)
        .build();
    let description_entry = gtk4::Entry::builder()
        .placeholder_text("What your extension does")
        .hexpand(true)
        .build();

    let templates = gtk4::StringList::new(&[
        dev::Template::Blank.label(),
        dev::Template::PanelButton.label(),
        dev::Template::Preferences.label(),
        dev::Template::Settings.label(),
    ]);
    let template_row = adw::ComboRow::builder()
        .title("Template")
        .model(&templates)
        .build();

    let uuid_row = adw::ActionRow::builder().title("UUID").build();
    uuid_row.add_suffix(&uuid_entry);
    let name_row = adw::ActionRow::builder().title("Name").build();
    name_row.add_suffix(&name_entry);
    let description_row = adw::ActionRow::builder().title("Description").build();
    description_row.add_suffix(&description_entry);

    let create = gtk4::Button::with_label("Create project");
    let create_row = adw::ActionRow::builder()
        .title("Scaffold a new extension")
        .subtitle("Creates metadata, source, build files, and optionally preferences and schemas")
        .build();
    create_row.add_suffix(&create);

    let form = adw::PreferencesGroup::builder()
        .title("New extension")
        .build();
    form.add(&uuid_row);
    form.add(&name_row);
    form.add(&description_row);
    form.add(&template_row);
    form.add(&create_row);

    let results = adw::PreferencesGroup::builder()
        .title("Projects created in this session")
        .build();
    let result_rows = Rc::new(RefCell::new(Vec::new()));
    let page = adw::PreferencesPage::new();
    page.add(&form);
    page.add(&results);
    let scroll = gtk4::ScrolledWindow::new();
    scroll.set_child(Some(&page));
    scroll.set_vexpand(true);
    let container = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    container.append(&scroll);

    let data_home = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share")))
        .unwrap_or_else(|| PathBuf::from("."));
    let projects_root = data_home.join("gextension-manager/projects");
    let shell = shell.cloned().map(Rc::new);
    let shell_version = shell_version.to_string();
    let toasts_for_create = toasts.clone();

    create.connect_clicked(move |_| {
        let uuid = uuid_entry.text().trim().to_string();
        let name = name_entry.text().trim().to_string();
        let description = description_entry.text().trim().to_string();
        if !uuid.contains('@') || name.is_empty() {
            toasts_for_create.add_toast(adw::Toast::new(
                "Enter a name and a UUID such as hello@example.org",
            ));
            return;
        }
        let template = match template_row.selected() {
            1 => dev::Template::PanelButton,
            2 => dev::Template::Preferences,
            3 => dev::Template::Settings,
            _ => dev::Template::Blank,
        };
        let project = match dev::create_project(
            &projects_root,
            &uuid,
            &name,
            &description,
            &shell_version,
            template,
        ) {
            Ok(project) => project,
            Err(err) => {
                toasts_for_create.add_toast(adw::Toast::new(&err.to_string()));
                return;
            }
        };

        let row = adw::ActionRow::builder()
            .title(&name)
            .subtitle(project.to_string_lossy())
            .build();

        let validate = gtk4::Button::with_label("Validate");
        let validate_project = project.clone();
        let validate_version = shell_version.clone();
        let validate_toasts = toasts_for_create.clone();
        validate.connect_clicked(move |_| {
            match dev::validate_project(&validate_project, &validate_version) {
                Ok(issues) if issues.is_empty() => {
                    validate_toasts.add_toast(adw::Toast::new("No issues found"));
                }
                Ok(issues) => {
                    let body = issues
                        .iter()
                        .map(|issue| format!("{:?}: {}", issue.level, issue.message))
                        .collect::<Vec<_>>()
                        .join("\n");
                    let dialog = adw::MessageDialog::builder()
                        .heading("Validation results")
                        .body(&body)
                        .build();
                    dialog.add_response("ok", "OK");
                    dialog.present();
                }
                Err(err) => validate_toasts.add_toast(adw::Toast::new(&err.to_string())),
            }
        });
        row.add_suffix(&validate);

        let pack = gtk4::Button::with_label("Pack zip");
        let pack_project = project.clone();
        let pack_uuid = uuid.clone();
        let pack_toasts = toasts_for_create.clone();
        pack.connect_clicked(move |_| {
            let zip_path = pack_project
                .parent()
                .unwrap_or(&pack_project)
                .join(format!("{pack_uuid}.zip"));
            match dev::pack_project(&pack_project, &zip_path) {
                Ok(path) => {
                    pack_toasts.add_toast(adw::Toast::new(&format!("Packed to {}", path.display())))
                }
                Err(err) => pack_toasts.add_toast(adw::Toast::new(&err.to_string())),
            }
        });
        row.add_suffix(&pack);

        if let Some(client) = &shell {
            let install = gtk4::Button::with_label("Install locally");
            let install_project = project.clone();
            let install_uuid = uuid.clone();
            let install_client = client.clone();
            let install_toasts = toasts_for_create.clone();
            install.connect_clicked(move |_| {
                match dev::install_local(&install_project, &install_uuid) {
                    Ok(path) => {
                        if let Err(err) = install_client.reload(&install_uuid) {
                            install_toasts.add_toast(adw::Toast::new(&err.to_string()));
                        }
                        install_toasts.add_toast(adw::Toast::new(&format!(
                            "Installed to {}",
                            path.display()
                        )));
                    }
                    Err(err) => install_toasts.add_toast(adw::Toast::new(&err.to_string())),
                }
            });
            row.add_suffix(&install);

            let errors = gtk4::Button::with_label("Check errors");
            let errors_client = client.clone();
            let errors_uuid = uuid.clone();
            let errors_toasts = toasts_for_create.clone();
            errors.connect_clicked(move |_| match errors_client.errors(&errors_uuid) {
                Ok(list) if list.is_empty() => {
                    errors_toasts.add_toast(adw::Toast::new("No Shell errors reported"))
                }
                Ok(list) => {
                    let dialog = adw::MessageDialog::builder()
                        .heading("Shell errors")
                        .body(list.join("\n"))
                        .build();
                    dialog.add_response("ok", "OK");
                    dialog.present();
                }
                Err(err) => errors_toasts.add_toast(adw::Toast::new(&err.to_string())),
            });
            row.add_suffix(&errors);

            let reveal = gtk4::Button::from_icon_name("folder-open-symbolic");
            reveal.set_tooltip_text(Some("Reveal project folder"));
            let reveal_client = client.clone();
            let reveal_path = project.clone();
            let reveal_toasts = toasts_for_create.clone();
            reveal.connect_clicked(move |_| {
                if let Err(err) = reveal_client.reveal_path(&reveal_path.to_string_lossy()) {
                    reveal_toasts.add_toast(adw::Toast::new(&err.to_string()));
                }
            });
            row.add_suffix(&reveal);
        }

        clear_rows(&results, &result_rows);
        add_row(&results, &result_rows, &row);
    });

    container.upcast()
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
