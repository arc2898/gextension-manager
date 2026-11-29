// SPDX-License-Identifier: GPL-3.0-or-later

//! Gextension Manager — manage, audit, and develop GNOME Shell extensions.

// Compatibility logic is exercised by unit tests and wired into the install
// flow in the next milestone.
#[allow(dead_code)]
mod audit;
mod compat;
mod ego;
mod journal;
mod maintenance;
mod rollback;
mod shell;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gtk4::gio;

use ego::EgoClient;
use journal::{Change, ChangeKind, Journal};
use shell::{ExtensionState, ShellClient};

const APP_ID: &str = "io.github.arc2898.GextensionManager";

fn main() -> glib::ExitCode {
    let app = adw::Application::builder().application_id(APP_ID).build();
    app.connect_activate(build_ui);
    app.run()
}

fn build_ui(app: &adw::Application) {
    let toasts = adw::ToastOverlay::new();
    let journal = Rc::new(RefCell::new(Journal::load().unwrap_or_default()));
    let auto_update = Rc::new(Cell::new(true));
    let shell = ShellClient::connect().ok().map(Rc::new);
    let shell_version = shell
        .as_ref()
        .and_then(|client| client.shell_version().ok())
        .unwrap_or_else(|| "your Shell".to_string());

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

    let installed_rows = Rc::new(RefCell::new(Vec::new()));
    let refresh_list: Rc<dyn Fn()> = Rc::new({
        let group = installed_group.clone();
        let toasts = toasts.clone();
        let rows = installed_rows.clone();
        let journal = journal.clone();
        let shell = shell.clone();
        move || load_installed(&group, &toasts, &rows, &journal, shell.clone())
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
        Some("Check for Updates"),
        Some("app.check-updates"),
    ));
    menu.append_item(&gio::MenuItem::new(
        Some("Automatic Updates"),
        Some("app.auto-updates"),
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
    let discover = build_discover_page(&shell_version, &toasts, &journal, shell.as_deref());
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
fn load_installed(
    group: &adw::PreferencesGroup,
    toasts: &adw::ToastOverlay,
    rows: &RefCell<Vec<gtk4::Widget>>,
    journal: &Rc<RefCell<Journal>>,
    shell: Option<Rc<ShellClient>>,
) {
    clear_rows(group, rows);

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

    let extensions = match client.list() {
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
        let switch_journal = journal.clone();
        row.connect_active_notify(move |row| {
            let enabled = row.is_active();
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

/// Browse extensions.gnome.org and install compatible extensions directly.
fn build_discover_page(
    shell_version: &str,
    toasts: &adw::ToastOverlay,
    journal: &Rc<RefCell<Journal>>,
    shell: Option<&ShellClient>,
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

    let result_rows = Rc::new(RefCell::new(Vec::new()));
    let run_search: Rc<dyn Fn()> = Rc::new({
        let search = search.clone();
        let results = results.clone();
        let ego = ego.clone();
        let shell = shell.clone();
        let toasts = toasts.clone();
        let rows = result_rows.clone();
        let journal = journal.clone();
        let shell_version = shell_version.to_string();
        move || {
            clear_rows(&results, &rows);
            let query = search.text().to_string();
            if query.trim().is_empty() {
                add_row(
                    &results,
                    &rows,
                    &adw::ActionRow::builder()
                        .title("Type a name to search extensions.gnome.org")
                        .build(),
                );
                return;
            }

            let extensions = match ego.search(&query, &shell_version) {
                Ok(extensions) => extensions,
                Err(err) => {
                    toasts.add_toast(adw::Toast::new(&err.to_string()));
                    return;
                }
            };
            if extensions.is_empty() {
                add_row(
                    &results,
                    &rows,
                    &adw::ActionRow::builder()
                        .title("No extensions found")
                        .build(),
                );
                return;
            }

            for extension in extensions {
                let compatibility = compat::check(&shell_version, &extension.supported_versions());
                let subtitle = format!(
                    "by {} · {} downloads",
                    extension.creator, extension.downloads
                );
                let row = adw::ActionRow::builder()
                    .title(&extension.name)
                    .subtitle(&subtitle)
                    .build();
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
                        dialog.connect_response(None, move |_, response| {
                            if response != "install" {
                                return;
                            }
                            match dialog_client.install_remote(&dialog_uuid) {
                                Ok(_) => {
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
        }
    });

    let search_activate = run_search.clone();
    search.connect_activate(move |_| search_activate());
    let search_clicked = run_search.clone();
    button.connect_clicked(move |_| search_clicked());
    run_search();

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
