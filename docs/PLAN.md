# Gextension Manager implementation plan

Distribution targets: **Flathub** and **Fedora** only. Snap has been removed
from scope: snapd strict confinement denies access to the GNOME Shell
extensions D-Bus API and there is no snapd interface for it; classic
confinement is not an accepted category for third-party extension installers.

## Verified technical foundations

- GNOME Shell exposes `org.gnome.Shell.Extensions` on the session bus with
  `ListExtensions`, `GetExtensionInfo`, `GetExtensionErrors`,
  `InstallRemoteExtension`, `UninstallExtension`, `EnableExtension`,
  `DisableExtension`, `ReloadExtension`, `LaunchExtensionPrefs`,
  `OpenExtensionPrefs`, and `CheckForUpdates`, plus the
  `ExtensionStateChanged` / `ExtensionStatusChanged` signals.
- The same interface is available as a sandbox-friendly proxy D-Bus service
  (`org.gnome.Shell.Extensions`, `/org/gnome/Shell/Extensions`) shipped by
  GNOME, so Flatpak needs `--talk-name=org.gnome.Shell.Extensions`, not
  `--socket=session-bus`.
- `GetExtensionInfo` returns `path`, `type` (1 = system, 2 = per-user),
  `state` (1 active, 2 inactive, 3 error, 4 out-of-date, 99 uninstalled), and
  `error`, so paths can be revealed without broad filesystem access.
- extensions.gnome.org provides `/extension-query/`, `/extension-info/`, and a
  deterministic `download-extension/...zip?version_tag=N` download URL.

## Milestones

1. **Bootstrap (in progress)** — repository, app ID, theme-aware Adw UI,
   metainfo, desktop file, icon, CI, Meson + Cargo build. Evidence:
   `cargo fmt --check`, `cargo clippy -D warnings`, `cargo test`.
2. **Shell integration** — zbus proxy, installed list, toggles, live error
   monitoring, reveal path, handling of system extensions.
3. **Discovery (done)** — EGO search, in-memory caching, compatibility badges, install via D-Bus. Details/screenshots panel is still pending.
4. **Audit and maintenance** — zip validation (zip-slip, size limits),
   metadata validation, static JS checks, abandonment heuristics.
5. **Safety** — pre-change journal, error watchdog, automatic rollback,
   background update checks with opt-in automatic updates.
6. **Developer mode** — project scaffolding, pack, install-from-folder,
   reload, error feed.
7. **Packaging** — Flathub manifest and submission, Fedora COPR spec,
   documentation, screenshots, translations.

## Explicit limitations

- Static auditing is best-effort: GNOME extensions run unconfined inside the
  Shell process, so no sandbox can be provided by this application.
- Abandonment detection is heuristic where upstream APIs expose no dates.
- System extensions are owned by packages; removal guidance must point at the
  package manager rather than pretending the app can uninstall them.
