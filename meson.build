project(
  'gextension-manager',
  'c',
  version: '0.1.7',
  meson_version: '>= 1.2.0',
)

cargo = find_program('cargo')
sh = find_program('sh')
bindir = get_option('bindir')
datadir = get_option('datadir')

gextension_manager = custom_target(
  'gextension-manager',
  input: files(
    'Cargo.toml',
    'src/main.rs',
    'src/lib.rs',
    'src/compat.rs',
    'src/shell.rs',
    'src/ego.rs',
    'src/audit.rs',
    'src/maintenance.rs',
    'src/journal.rs',
    'src/rollback.rs',
    'src/dev.rs',
    'src/fuzzy.rs',
    'src/theme.rs',
    'src/icons.rs',
    'tests/dev_install.rs',
  ),
  output: 'gextension-manager',
  command: [
    sh,
    files('build-aux/cargo-build.sh'),
    meson.project_source_root() / 'Cargo.toml',
    meson.project_build_root() / 'cargo-target',
    '@OUTPUT@',
  ],
  install: true,
  install_dir: bindir,
  build_by_default: true,
  console: true,
)

install_data(
  'data/io.github.arc2898.GextensionManager.desktop',
  install_dir: datadir / 'applications',
)
install_data(
  'data/io.github.arc2898.GextensionManager.metainfo.xml',
  install_dir: datadir / 'metainfo',
)
install_data(
  'data/io.github.arc2898.GextensionManager.svg',
  install_dir: datadir / 'icons/hicolor/scalable/apps',
  rename: 'io.github.arc2898.GextensionManager.svg',
)
