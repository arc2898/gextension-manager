Name:           gextension-manager
Version:        0.1.5
Release:        1%{?dist}
Summary:        Discover, audit, and manage GNOME Shell extensions

License:        GPL-3.0-or-later
URL:            https://github.com/arc2898/gextension-manager
Source0:        %{url}/archive/refs/tags/v%{version}/%{name}-%{version}.tar.gz

BuildRequires:  cargo
BuildRequires:  rust
BuildRequires:  gcc
BuildRequires:  meson
BuildRequires:  ninja-build
BuildRequires:  pkgconf-pkg-config
BuildRequires:  gtk4-devel
BuildRequires:  libadwaita-devel
BuildRequires:  glib2-devel
BuildRequires:  desktop-file-utils
BuildRequires:  appstream

Requires:       gtk4
Requires:       libadwaita

%description
Gextension Manager is a native GTK application for browsing, installing, and managing
GNOME Shell extensions. It checks Shell-version compatibility, presents an
audit report before installation, warns about poorly maintained extensions,
and supports automatic rollback when an extension breaks the Shell.

%prep
%autosetup -n %{name}-%{version}

%build
%meson
%meson_build

%install
%meson_install

%check
desktop-file-validate %{buildroot}%{_datadir}/applications/io.github.arc2898.GextensionManager.desktop
appstreamcli validate --strict %{buildroot}%{_datadir}/metainfo/io.github.arc2898.GextensionManager.metainfo.xml

%files
%license LICENSE
%doc README.md
%{_bindir}/gextension-manager
%{_datadir}/applications/io.github.arc2898.GextensionManager.desktop
%{_datadir}/metainfo/io.github.arc2898.GextensionManager.metainfo.xml
%{_datadir}/icons/hicolor/scalable/apps/io.github.arc2898.GextensionManager.svg

%changelog
* Mon Nov 30 2026 arc2898 <arc2898@users.noreply.github.com> - 0.1.5-1
- Fix developer dialog parent and replace unclear icon downloads with local symbolic icons
