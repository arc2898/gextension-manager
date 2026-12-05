 <div align="center">

<img src="screenshots/logo.svg" alt="Gextension Manager Logo" width="128" height="128" />

# Gextension Manager

### Discover. Inspect. Manage. Develop.

**A native GNOME Shell Extension Manager built for developers and everyday GNOME users.**

Discover extensions, manage installations, audit extension packages, monitor compatibility, and develop GNOME Shell extensions — all from one native desktop application.

[![Rust](https://img.shields.io/badge/Rust-Native-orange?logo=rust)](https://www.rust-lang.org/)
[![GTK 4](https://img.shields.io/badge/GTK-4-4A86CF?logo=gtk)](https://www.gtk.org/)
[![libadwaita](https://img.shields.io/badge/libadwaita-Native%20GNOME-3584E4?logo=gnome)](https://gnome.pages.gitlab.gnome.org/libadwaita/)
[![License](https://img.shields.io/badge/License-GPL--3.0--or--later-blue)](LICENSE)
[![Platform](https://img.shields.io/badge/Platform-GNOME%20Linux-4A86CF?logo=gnome)](https://www.gnome.org/)

**Application ID:** `io.github.arc2898.GextensionManager`

</div>

---

## Overview

**Gextension Manager** is an open-source, native GNOME application designed to provide a unified environment for discovering, managing, auditing, and developing GNOME Shell extensions.

Built with **Rust, GTK 4, and libadwaita**, it integrates directly with GNOME Shell through its D-Bus extension interface, providing real extension management rather than relying on browser-based workflows.

Beyond basic extension installation and removal, Gextension Manager introduces developer-oriented tooling, pre-installation security auditing, compatibility verification, automatic rollback, maintenance indicators, and background update monitoring.

The application combines four essential workflows:

- **Discover** — Find GNOME Shell extensions through the GNOME Extensions ecosystem.
- **Manage** — Install, enable, disable, update, and uninstall extensions.
- **Audit** — Inspect extension packages before installation and identify potentially unsafe patterns.
- **Develop** — Create, validate, package, and locally install GNOME Shell extensions.

The objective is to make GNOME extension management safer, more accessible, and more convenient through a single desktop application.

## Screenshots

<div align="center">

| Installed Extensions | Discover Extensions |
|:---:|:---:|
| <img src="screenshots/Installed.png" width="420"/> | <img src="screenshots/Browse.png" width="420"/> |
| **Developer Tools** | **Settings** |
| <img src="screenshots/Dev.png" width="420"/> | <img src="screenshots/Settings.png" width="420"/> |

</div>

## Updates
**This app is no longer update** until i find any errors or bugs
if you got any make a request or contact my mail

## Features

### 1. Extension Management

- Installed extension listing with automatic synchronization.
- Live GNOME Shell state synchronization every 2 seconds.
- Enable and disable extensions through GNOME Shell D-Bus.
- Uninstall user-installed extensions.
- View extension descriptions, metadata, and developer information.
- Reveal extension installation directories.
- Manage system extensions with read-only access and package-manager guidance.

### 2. Extension Discovery

- Search extensions from GNOME Extensions (EGO).
- Browse top extension repositories.
- Fuzzy search with typo tolerance.
- Real developer-published extension icons.
- Symbolic icon fallback when artwork is unavailable.
- GNOME Shell compatibility badges.
- Cached search results for improved responsiveness.

### 3. Developer Toolkit

A dedicated environment for GNOME Shell extension development.

- Generate extension project scaffolds.
- Validate extension metadata.
- Check extension structure and common errors.
- Package extensions into distributable archives.
- Install locally developed extensions.
- Inspect validation results and development errors.

### 4. Security Auditing

Gextension Manager performs static inspection of extension archives before installation.

Current audit checks include:

- ZIP-slip and archive path traversal patterns.
- Extension metadata validation.
- Suspicious code-pattern detection.
- Pre-installation audit reporting.

**Important:** Static analysis identifies potential risks but cannot guarantee that an extension is safe. A clean audit does not establish that the extension is trustworthy or free from malicious behavior.

### 5. Automatic Rollback & Recovery

Extension failures can leave the GNOME desktop in an undesirable state. Gextension Manager includes a recovery mechanism.

- Installation transaction journal.
- 90-second failure watchdog.
- Automatic rollback on detected extension failure.
- Startup recovery for interrupted transactions.

### 6. Background Update Monitoring

- Periodic extension update checks.
- Optional automatic updates through GNOME Shell.
- Background update monitoring.
- Cached discovery and update information.

### 7. Extension Maintenance Intelligence

Evaluate extension maintenance activity using GitHub activity heuristics.

- Identify potentially abandoned projects.
- Display maintenance warnings.
- Use repository activity as an additional maintenance signal.

These indicators are heuristic assessments, not definitive statements about project health.

### 8. Native GNOME Experience

- GTK 4 and libadwaita interface.
- Automatic system light/dark theme support.
- Optional GTK theme CSS loading.
- Translucent window styling.
- GTK_THEME-aware menu actions.
- Fixed minimum window dimensions.
- Expandable descriptions with automatic text wrapping.
- Native GNOME desktop integration.

## Implementation Status

| Feature | Status | Feature | Status |
|---|---|---|---|
| GTK 4 / libadwaita interface | Implemented | Compatibility indicators | Implemented |
| System light/dark theme | Implemented | EGO extension icons | Implemented |
| Optional GTK theme CSS | Implemented | Installed extension management | Implemented |
| 2-second live synchronization | Implemented | EGO discovery and search | Implemented |
| Fuzzy typo matching | Implemented | Cached discovery results | Implemented |
| Developer project scaffolding | Implemented | Extension validation and packaging | Implemented |
| Local extension installation | Implemented | D-Bus extension management | Implemented |
| Installation directory reveal | Implemented | Compatibility verification | Implemented |
| Pre-installation static auditing | Implemented | Automatic rollback and recovery | Implemented |
| Background update monitoring | Implemented | Optional automatic updates | Implemented |
| Abandonment indicators | Implemented | System extension inspection | Implemented |



## Technical Architecture

| Component | Technology / Interface |
|---|---|
| Programming language | Rust |
| User interface | GTK 4 |
| GNOME integration | libadwaita |
| Extension management | GNOME Shell D-Bus |
| Extension discovery | GNOME Extensions (EGO) |
| Package inspection | Static archive and metadata analysis |
| Recovery | Transaction journal and watchdog |
| Development tools | Scaffold, validation and packaging |
| Repository maintenance signals | GitHub activity heuristics |

### GNOME Shell Integration

Gextension Manager communicates with GNOME Shell through:

`org.gnome.Shell.Extensions`

This provides the integration required to inspect and manage GNOME Shell extensions.

### Installation Safety

The installation workflow includes compatibility verification, archive inspection, transaction journaling, and recovery handling.

The application is designed to reduce installation risks while keeping the user informed about potential problems.

## Distribution

Gextension Manager targets Linux distributions using GNOME Shell.

| Distribution | Support | Distribution method |
|---|---|---|
| Flathub | Primary target | Flatpak |
| Fedora | Supported target | Native build / COPR |

### Why Not Snap?

Snap packaging is deliberately out of scope.

Strictly confined snaps cannot access the `org.gnome.Shell.Extensions` D-Bus interface because snapd does not provide the required interface.

Classic confinement is not an accepted distribution approach for this third-party extension manager.

## Requirements

- Linux operating system running GNOME Shell.
- GTK 4.
- libadwaita.
- GNOME Shell extension D-Bus interface.
- Rust toolchain for source builds.

## Build From Source

### Prerequisites

Install Rust, GTK 4, libadwaita, and their development headers.

### Cargo

```bash
git clone https://github.com/arc2898/GextensionManager.git
cd GextensionManager

cargo build --release
cargo test
```

### Meson

```bash
meson setup build
meson compile -C build
meson install -C build
```

## Project Structure

The project is organized around its native application, GNOME integration, extension discovery, developer tooling, and installation safety workflows.

Refer to the repository source for the current module structure and implementation details.

## Privacy & Security

Gextension Manager is designed around direct desktop integration and local extension management.

- No browser extension dependency for core management.
- No cloud account required for local extension management.
- Static package inspection before installation.
- Compatibility checks before installation.
- Recovery mechanisms for failed extension operations.

Online discovery and GitHub maintenance checks require access to their respective services. These capabilities should not be interpreted as offline functionality.

## Contributing

Contributions, bug reports, feature requests, and improvements are welcome.

1. Fork the repository.
2. Create a feature branch.
3. Implement and test your changes.
4. Submit a pull request with a clear description.

Please include reproduction steps for bug reports and relevant GNOME Shell version information.

## License

Gextension Manager is distributed under the **GNU General Public License v3.0 or later (GPL-3.0-or-later)**.

See [LICENSE](LICENSE) for details.

---

<div align="center">

**Gextension Manager**

*One native workspace for the GNOME extension ecosystem.*

Built with Rust and GTK 4.

</div>
