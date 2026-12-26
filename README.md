# bak-desktop

Cross-OS desktop companion and tray app for [`bak`](https://github.com/danielxxomg/bak-cli), built with GPUI Kit (`gpui-kit 1.1.0`).

All storage, diffing, `age` post-quantum encryption, secret scanning, and scheduling remain inside `bak`. `bak-desktop` communicates strictly over `bak --json` (`wire/v1`) with `shell: false`.

## Architecture

- `crates/bak-client` — Pure `wire/v1` client library (zero UI/desktop dependencies). Enforces exact keys (`RestoreData` 9 keys, `RestoreFileWire` 3 keys), attached argv flags (`--label=`, `--path=`, `--cursor=`, `--agent=`), forced diff redaction, stdin-only passphrases, bounded stdout/stderr, timeout watchdog, and `RequestGuard` / `ConfigSaveTracker` / `RestoreTokenContext`.
- `crates/bak-desktop-app` — GPUI Kit shell with 5 cohesive views (**Overview**, **Timeline / Diff**, **Restore Confirm**, **Doctor**, **Settings**) plus isolated OS adapters for `tray-icon` (pure-Rust KSNI D-Bus on Linux, native on macOS/Windows), `global-hotkey`, `notify-rust`, and `rfd`.
- `companions/` — Thin wrappers over `bak --json`:
  - `waybar/` (`bak-waybar.sh`, `style.css`, `config.jsonc`)
  - `swiftbar/` (`bak.5m.sh` for macOS)
  - `raycast/` (TypeScript command stubs)
  - `vicinae/` (TypeScript adapter stubs)

### Waybar Setup

```sh
mkdir -p ~/.config/waybar/scripts
install -m 755 companions/waybar/bak-waybar.sh ~/.config/waybar/scripts/bak-waybar.sh
# Merge companions/waybar/config.jsonc into your Waybar config
# Import companions/waybar/style.css into your Waybar stylesheet
```

Verify read-only against your installed `bak` binary (`BAK_BIN` overrides `PATH`):

```sh
BAK_BIN="$HOME/.local/bin/bak" ~/.config/waybar/scripts/bak-waybar.sh
```

## Build Dependencies

### Rust

- Rust `1.100+` (`edition = "2024"`, `resolver = "3"`)
- `bak` v2.0.0+ installed in `PATH` (or configured via `binaryPath` in Settings)

### Linux (Arch / Omarchy)

```sh
sudo pacman -S --needed pkgconf fontconfig freetype2 libxkbcommon libxkbcommon-x11 wayland libxcb vulkan-icd-loader dbus
```

*(Uses `tray-icon`'s pure-Rust `ksni` D-Bus backend on Linux — no GTK3 or `libappindicator` runtime loop required.)*

### Linux (Debian / Ubuntu)

```sh
sudo apt-get install -y pkg-config libfontconfig1-dev libfreetype-dev libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libxcb1-dev libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev libvulkan-dev libdbus-1-dev
```

### macOS & Windows

- **macOS:** Xcode Command Line Tools (AppKit / Metal / native menu bar tray).
- **Windows:** MSVC Build Tools (Win32 / DirectX / native system tray).

## Commands

```sh
cargo test -p bak-client --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo build --release -p bak-desktop-app --locked
```

> **Note on UI automation:** The `driver` feature (`gpui-kit/driver`) is OFF by default and rejected at compile time in release builds (`driver-in-release` is never enabled).

## Security

See [`SECURITY.md`](SECURITY.md). Licensed under [`Apache-2.0`](LICENSE).
