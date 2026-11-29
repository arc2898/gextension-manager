# Gextension Manager

A native GNOME application for discovering, auditing, and managing GNOME Shell
extensions, written in Rust with GTK 4 and libadwaita.

**Application ID:** `io.github.arc2898.GextensionManager`
**License:** GPL-3.0-or-later

## Scope

Supported distribution targets:

- **Flathub** — primary distribution channel.
- **Fedora** — native build and COPR package.

Snap packaging is deliberately **out of scope**. Strictly confined snaps cannot
access the `org.gnome.Shell.Extensions` D-Bus interface (snapd has no interface
for it), and classic confinement is not an accepted category for third-party
extension installers.

## Features (implementation status)

| Feature | Status |
| --- | --- |
| GTK 4 / libadwaita UI following the system theme | Implemented (skeleton) |
| Installed view with live extension state | Implemented |
| Discover view: EGO search, compatibility badges, install button, cached results | Implemented |
| Developer view: scaffold, validate, pack, install locally, check errors | Implemented |
| Toggle, uninstall, preferences via GNOME Shell D-Bus | Implemented |
| Reveal install folder via desktop portal | Implemented |
| Compatibility check before installation | Logic implemented, UI pending |
| Pre-install static audit report (zip-slip, metadata, code patterns) | Implemented |
| Automatic rollback on extension failure | Implemented (journal, 90 s watchdog, startup recovery) |
| Reliable background updates | Implemented (periodic check, opt-in auto-update via GNOME Shell) |
| Abandonment / maintenance warnings (GitHub activity heuristic) | Implemented |
| Developer scaffolding, packing, reloading | Planned |
| Handle system extensions (read-only + package-manager guidance + path reveal) | Implemented |

## Building from source

Requires Rust, GTK 4, libadwaita, and their development headers:

```sh
cargo build --release
cargo test
```

Or with Meson:

```sh
meson setup build
meson compile -C build
meson install -C build
```

The `main` branch is source-only: no binaries, build outputs, or generated
package repositories are committed.
