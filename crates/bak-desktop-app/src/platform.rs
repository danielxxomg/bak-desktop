//! Isolated OS desktop adapters for tray icon, global hotkey, notifications, and file pickers.

use std::path::PathBuf;

use bak_client::validate::{redact_home_paths, sanitize_single_line};
use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use notify_rust::Notification;
use rfd::AsyncFileDialog;
use tray_icon::menu::{Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

use crate::state::TrayPosture;

/// Semantic commands dispatched from the system tray menu or global hotkey.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DesktopEvent {
    /// Bring the main window to the foreground or reopen it.
    ShowWindow,
    /// Trigger `bak snap --if-changed --reason=manual`.
    TakeSnapshot,
    /// Switch to Doctor view and refresh diagnostics.
    RunDoctor,
    /// Exit the desktop application cleanly.
    Quit,
}

/// System tray icon and menu controller.
///
/// Degrades cleanly when the host desktop lacks a `StatusNotifierWatcher` / tray service.
pub(crate) struct TrayService {
    tray: Option<TrayIcon>,
    show_id: MenuId,
    snap_id: MenuId,
    doctor_id: MenuId,
    quit_id: MenuId,
    last_posture: TrayPosture,
    status_message: String,
}

impl TrayService {
    /// Attempts to initialize the system tray icon without failing app startup if unavailable.
    #[must_use]
    pub(crate) fn init(initial_posture: TrayPosture) -> Self {
        let menu = Menu::new();
        let show = MenuItem::new("Open bak Desktop", true, None);
        let snap = MenuItem::new("Take Snapshot (If Changed)", true, None);
        let doctor = MenuItem::new("Run Doctor", true, None);
        let sep = PredefinedMenuItem::separator();
        let quit = MenuItem::new("Quit", true, None);

        let show_id = show.id().clone();
        let snap_id = snap.id().clone();
        let doctor_id = doctor.id().clone();
        let quit_id = quit.id().clone();

        let _ = menu.append(&show);
        let _ = menu.append(&snap);
        let _ = menu.append(&doctor);
        let _ = menu.append(&sep);
        let _ = menu.append(&quit);

        let icon = build_status_icon(initial_posture);
        let builder = icon.and_then(|img| {
            TrayIconBuilder::new()
                .with_menu(Box::new(menu))
                .with_tooltip(initial_posture.tooltip())
                .with_icon(img)
                .build()
                .map_err(|err| sanitize_single_line(&err.to_string()))
        });

        let (tray, status_message) = match builder {
            Ok(icon) => (Some(icon), "system tray active".to_string()),
            Err(err) => (None, format!("system tray unavailable: {err}")),
        };

        Self {
            tray,
            show_id,
            snap_id,
            doctor_id,
            quit_id,
            last_posture: initial_posture,
            status_message,
        }
    }

    /// Creates an inert tray adapter for headless UI tests (zero D-Bus/OS side effects).
    #[cfg(test)]
    pub(crate) fn disabled() -> Self {
        Self {
            tray: None,
            show_id: MenuId::new("test-show"),
            snap_id: MenuId::new("test-snap"),
            doctor_id: MenuId::new("test-doctor"),
            quit_id: MenuId::new("test-quit"),
            last_posture: TrayPosture::default(),
            status_message: "system tray disabled (test)".to_string(),
        }
    }

    /// Returns a sanitized human-readable status message for Settings.
    #[must_use]
    pub(crate) fn status_message(&self) -> &str {
        &self.status_message
    }

    /// Updates tray icon tint and tooltip when the repository posture changes.
    pub(crate) fn update_posture(&mut self, posture: TrayPosture) {
        if posture == self.last_posture {
            return;
        }
        self.last_posture = posture;
        if let Some(tray) = &self.tray {
            let _ = tray.set_tooltip(Some(posture.tooltip()));
            if let Ok(icon) = build_status_icon(posture) {
                let _ = tray.set_icon(Some(icon));
            }
        }
    }

    /// Polls any pending tray menu clicks without blocking the UI thread.
    #[must_use]
    pub(crate) fn poll_event(&self) -> Option<DesktopEvent> {
        let ev = MenuEvent::receiver().try_recv().ok()?;
        if ev.id == self.show_id {
            Some(DesktopEvent::ShowWindow)
        } else if ev.id == self.snap_id {
            Some(DesktopEvent::TakeSnapshot)
        } else if ev.id == self.doctor_id {
            Some(DesktopEvent::RunDoctor)
        } else if ev.id == self.quit_id {
            Some(DesktopEvent::Quit)
        } else {
            None
        }
    }
}

/// Optional global hotkey controller (disabled by default).
pub(crate) struct HotkeyService {
    manager: Option<GlobalHotKeyManager>,
    registered: Option<HotKey>,
    status_message: String,
}

impl Default for HotkeyService {
    fn default() -> Self {
        Self::disabled()
    }
}

impl HotkeyService {
    /// Creates an inactive hotkey service (default safe posture).
    #[must_use]
    pub(crate) fn disabled() -> Self {
        Self {
            manager: None,
            registered: None,
            status_message: "global shortcut disabled".to_string(),
        }
    }

    /// Registers or unregisters the default opt-in shortcut (`Ctrl+Shift+Alt+B`).
    pub(crate) fn set_enabled(&mut self, enabled: bool) {
        if !enabled {
            self.unregister();
            self.status_message = "global shortcut disabled".to_string();
            return;
        }
        if self.registered.is_some() {
            return;
        }
        let manager = match self
            .manager
            .take()
            .map_or_else(GlobalHotKeyManager::new, Ok)
        {
            Ok(m) => m,
            Err(err) => {
                self.status_message = format!(
                    "global shortcut unavailable: {}",
                    sanitize_single_line(&err.to_string())
                );
                return;
            }
        };
        let hotkey = HotKey::new(
            Some(Modifiers::CONTROL | Modifiers::SHIFT | Modifiers::ALT),
            Code::KeyB,
        );
        match manager.register(hotkey) {
            Ok(()) => {
                self.registered = Some(hotkey);
                self.status_message = "registered Ctrl+Shift+Alt+B".to_string();
            }
            Err(err) => {
                self.status_message = format!(
                    "shortcut registration conflict: {}",
                    sanitize_single_line(&err.to_string())
                );
            }
        }
        self.manager = Some(manager);
    }

    /// Returns a sanitized human-readable hotkey registration status.
    #[must_use]
    pub(crate) fn status_message(&self) -> &str {
        &self.status_message
    }

    /// Polls any pending global hotkey press events.
    #[must_use]
    pub(crate) fn poll_event(&self) -> Option<DesktopEvent> {
        let registered = self.registered?;
        let ev = GlobalHotKeyEvent::receiver().try_recv().ok()?;
        if ev.id() == registered.id() && ev.state() == HotKeyState::Pressed {
            Some(DesktopEvent::ShowWindow)
        } else {
            None
        }
    }

    fn unregister(&mut self) {
        if let (Some(manager), Some(hotkey)) = (&self.manager, self.registered.take()) {
            let _ = manager.unregister(hotkey);
        }
    }
}

/// Sends a sanitized OS notification that never exposes secrets, tokens, or raw home paths.
pub(crate) fn send_sanitized_notification(enabled: bool, title: &str, body: &str) {
    if !enabled {
        return;
    }
    let clean_title = redact_home_paths(&sanitize_single_line(title));
    let clean_body = redact_home_paths(&sanitize_single_line(body));
    let _ = Notification::new()
        .summary(&clean_title)
        .body(&clean_body)
        .appname("bak")
        .show();
}

/// Opens a native folder picker for `bak export --to=<dir>` (invoke off the UI thread).
pub(crate) async fn pick_export_directory() -> Option<PathBuf> {
    AsyncFileDialog::new()
        .set_title("Choose Encrypted Export Directory")
        .pick_folder()
        .await
        .map(|handle| handle.path().to_path_buf())
}

/// Opens a native file picker for `bak import <bundle.bakbundle.age>` (invoke off the UI thread).
pub(crate) async fn pick_import_bundle() -> Option<PathBuf> {
    AsyncFileDialog::new()
        .set_title("Choose Encrypted bak Bundle")
        .add_filter("Encrypted bak bundle", &["age"])
        .pick_file()
        .await
        .map(|handle| handle.path().to_path_buf())
}

// Raster icon bitmap RGBA data (explicitly permitted physical pixel boundary for OS tray icon).
fn build_status_icon(posture: TrayPosture) -> Result<Icon, String> {
    const SIZE: usize = 16;
    let [r, g, b] = match posture {
        TrayPosture::Clean => [102_u8, 217_u8, 138_u8],
        TrayPosture::Drifted => [245_u8, 194_u8, 92_u8],
        TrayPosture::Degraded => [242_u8, 110_u8, 126_u8],
        TrayPosture::CredsOn => [250_u8, 152_u8, 86_u8],
    };
    let mut rgba = Vec::with_capacity(SIZE * SIZE * 4);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let border = x == 0 || y == 0 || x == SIZE - 1 || y == SIZE - 1;
            let corner = (x == 0 || x == SIZE - 1) && (y == 0 || y == SIZE - 1);
            if corner {
                rgba.extend_from_slice(&[0, 0, 0, 0]);
            } else if border {
                rgba.extend_from_slice(&[24, 24, 32, 255]);
            } else {
                let inner_ring = (4..12).contains(&x) && (4..12).contains(&y);
                if inner_ring {
                    rgba.extend_from_slice(&[r, g, b, 255]);
                } else {
                    rgba.extend_from_slice(&[38, 42, 54, 255]);
                }
            }
        }
    }
    Icon::from_rgba(rgba, 16, 16).map_err(|err| sanitize_single_line(&err.to_string()))
}
