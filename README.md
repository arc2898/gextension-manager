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
| Installed / Discover / Developer views | Implemented (placeholders) |
| Install, uninstall, enable, disable via GNOME Shell D-Bus | Planned |
| Compatibility check before installation | Logic implemented, UI pending |
| Pre-install static audit report | Planned |
| Automatic rollback on extension failure | Planned |
| Reliable background updates | Planned |
| Abandonment / maintenance warnings | Planned |
| Developer scaffolding, packing, reloading | Planned |
| Reveal install path, handle system extensions | Planned |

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

See [docs/PLAN.md](docs/PLAN.md) for the implementation plan.
