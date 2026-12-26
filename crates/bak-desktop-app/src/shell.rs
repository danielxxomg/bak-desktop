//! Main GPUI Kit shell coordinating navigation, async `bak-client` calls, dialogs, and tray events.

use std::sync::Arc;
use std::time::Duration;

use bak_client::{
    BakClient, ClientError, CommandRequest, CommandRunner, ConfigValueUpdate, ProcessRunner,
    RestoreTokenContext, SnapshotReason, SymlinkPolicy,
};
use gpui_kit::component::dialog::DialogContent;
use gpui_kit::component::diff::{DiffFile, DiffState};
use gpui_kit::component::input::InputState;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::sidebar::{
    Sidebar, SidebarGroup, SidebarHeader, SidebarMenu, SidebarMenuItem,
};
use gpui_kit::component::status_bar::StatusBar;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme as _, IconName, StyledExt as _, TitleBar, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, AsyncApp, Context, Entity, FocusHandle, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, Styled as _, Window, div,
};

use crate::platform::{
    DesktopEvent, HotkeyService, TrayService, pick_export_directory, pick_import_bundle,
    send_sanitized_notification,
};
use crate::state::{LoadState, NavSection, ShellModel, TrayPosture, build_unified_patch};
use crate::views::{doctor, overview, restore, settings, timeline};

const DEFAULT_PAGE_LIMIT: u32 = 50;
const DIFF_MAX_LINES: u32 = 200;
const DESKTOP_POLL_INTERVAL: Duration = Duration::from_millis(250);

/// Shared dynamic [`CommandRunner`] wrapper enabling `FakeRunner` injection in UI tests.
#[derive(Clone)]
pub(crate) struct SharedRunner(pub Arc<dyn CommandRunner>);

impl CommandRunner for SharedRunner {
    fn run(&self, request: &CommandRequest) -> Result<bak_client::CommandOutput, ClientError> {
        self.0.run(request)
    }
}

/// Top-level retained view owning domain state, stateful component entities, and desktop adapters.
pub(crate) struct BakShell {
    /// Pure UI view state.
    pub(crate) model: ShellModel,
    /// Shared subprocess runner seam.
    runner: SharedRunner,
    /// Retained diff viewer state (`RenderOnce` `Diff` borrows this).
    pub(crate) diff_state: Entity<DiffState>,
    /// Retained `binaryPath` input state.
    pub(crate) binary_path_input: Entity<InputState>,
    /// Retained `debounce_seconds` input state.
    pub(crate) debounce_input: Entity<InputState>,
    /// Retained `volatile_debounce_seconds` input state.
    pub(crate) volatile_debounce_input: Entity<InputState>,
    /// System tray integration (gracefully degrades when desktop lacks SNI/tray).
    pub(crate) tray: TrayService,
    /// Opt-in global hotkey integration.
    pub(crate) hotkey: HotkeyService,
    /// Window focus anchor for keyboard navigation.
    focus_handle: FocusHandle,
}

impl BakShell {
    /// Builds the shell using the real [`ProcessRunner`] and initializes desktop adapters.
    #[must_use]
    pub(crate) fn new(window: &mut Window, cx: &mut Context<'_, Self>) -> Self {
        Self::with_runner(
            SharedRunner(Arc::new(ProcessRunner)),
            TrayService::init(TrayPosture::default()),
            HotkeyService::disabled(),
            window,
            cx,
        )
    }

    /// Builds the shell with an injected [`CommandRunner`] and explicit desktop adapters.
    #[must_use]
    pub(crate) fn with_runner(
        runner: SharedRunner,
        tray: TrayService,
        hotkey: HotkeyService,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Self {
        let model = ShellModel {
            status_bar_message: "ready".to_string(),
            ..ShellModel::default()
        };
        let initial_binary = model.prefs.binary_path.clone();

        let diff_state = cx.new(|cx| DiffState::new(Vec::new(), cx));
        let binary_path_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("bak")
                .default_value(initial_binary)
        });
        let debounce_input = cx.new(|cx| InputState::new(window, cx).placeholder("30"));
        let volatile_debounce_input = cx.new(|cx| InputState::new(window, cx).placeholder("900"));
        let focus_handle = cx.focus_handle().tab_stop(true);

        let mut shell = Self {
            model,
            runner,
            diff_state,
            binary_path_input,
            debounce_input,
            volatile_debounce_input,
            tray,
            hotkey,
            focus_handle,
        };
        shell.refresh_status(cx);
        Self::start_desktop_event_loop(cx);
        shell
    }

    fn client(&self) -> Result<BakClient<SharedRunner>, ClientError> {
        BakClient::new(self.model.prefs.binary_path.clone(), self.runner.clone())
    }

    /// Switches the active sidebar destination and triggers a lazy refresh if idle.
    pub(crate) fn select_section(&mut self, section: NavSection, cx: &mut Context<'_, Self>) {
        self.model.section = section;
        match section {
            NavSection::Overview => {
                if matches!(self.model.status, LoadState::Idle) {
                    self.refresh_status(cx);
                }
            }
            NavSection::Timeline => {
                if self.model.timeline.snapshots.is_empty()
                    && matches!(self.model.timeline.list_status, LoadState::Idle)
                {
                    self.refresh_timeline(cx);
                }
            }
            NavSection::Doctor => {
                if matches!(self.model.doctor, LoadState::Idle) {
                    self.refresh_doctor(cx);
                }
            }
            NavSection::Settings => {
                if matches!(self.model.settings.config, LoadState::Idle) {
                    self.refresh_settings(None, cx);
                }
            }
        }
        cx.notify();
    }

    /// Refreshes `bak status --json` using a monotonic request guard.
    pub(crate) fn refresh_status(&mut self, cx: &mut Context<'_, Self>) {
        let client = match self.client() {
            Ok(c) => c,
            Err(err) => {
                self.model.status = LoadState::Failed(err.to_string());
                cx.notify();
                return;
            }
        };
        let seq = self.model.status_guard.begin();
        let prev = self.model.status.value().cloned();
        self.model.status = LoadState::Loading(prev);
        self.model.status_bar_message = "refreshing status…".to_string();
        cx.notify();

        let task = cx
            .background_executor()
            .spawn(async move { client.status() });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |shell, cx| {
                if !shell.model.status_guard.is_current(seq) {
                    return;
                }
                match result {
                    Ok(resp) => {
                        let posture = TrayPosture::from_status(&resp.data);
                        shell.tray.update_posture(posture);
                        if resp.data.scheduler.stale {
                            send_sanitized_notification(
                                shell.model.prefs.notifications_enabled,
                                "bak scheduler overdue",
                                "Background snapshot heartbeat is overdue.",
                            );
                        }
                        shell.model.status_bar_message = format!(
                            "status: {:?} ({} drifted)",
                            resp.data.state, resp.data.drifted_count
                        );
                        shell.model.status = LoadState::Loaded(resp.data);
                    }
                    Err(err) => {
                        shell.model.status_bar_message = format!("status error: {err}");
                        shell.model.status = LoadState::Failed(err.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Triggers `bak snap --if-changed --reason=manual --json`.
    pub(crate) fn take_snapshot(
        &mut self,
        window: Option<&mut Window>,
        cx: &mut Context<'_, Self>,
    ) {
        if self.model.snap_in_flight {
            return;
        }
        let client = match self.client() {
            Ok(c) => c,
            Err(err) => {
                if let Some(win) = window {
                    win.push_notification(Notification::error(err.to_string()), cx);
                }
                return;
            }
        };
        self.model.snap_in_flight = true;
        self.model.status_bar_message = "taking snapshot…".to_string();
        cx.notify();

        let task = cx
            .background_executor()
            .spawn(async move { client.snap(None, SnapshotReason::Manual, true) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |shell, cx| {
                shell.model.snap_in_flight = false;
                match result {
                    Ok(resp) => {
                        let msg = if resp.data.created {
                            format!(
                                "snapshot created: {}",
                                resp.data.snapshot_id.as_deref().unwrap_or("ok")
                            )
                        } else {
                            "no config changes since last snapshot".to_string()
                        };
                        shell.model.status_bar_message.clone_from(&msg);
                        send_sanitized_notification(
                            shell.model.prefs.notifications_enabled,
                            "bak snapshot",
                            &msg,
                        );
                        shell.refresh_status(cx);
                        if !shell.model.timeline.snapshots.is_empty() {
                            shell.refresh_timeline(cx);
                        }
                    }
                    Err(err) => {
                        let msg = format!("snapshot failed: {err}");
                        shell.model.status_bar_message.clone_from(&msg);
                        send_sanitized_notification(
                            shell.model.prefs.notifications_enabled,
                            "bak snapshot failed",
                            &msg,
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Refreshes the first page of `bak list --json` and fetches diff for the selected snapshot.
    pub(crate) fn refresh_timeline(&mut self, cx: &mut Context<'_, Self>) {
        let client = match self.client() {
            Ok(c) => c,
            Err(err) => {
                self.model.timeline.list_status = LoadState::Failed(err.to_string());
                cx.notify();
                return;
            }
        };
        let seq = self.model.timeline.list_guard.begin();
        let agent = self.model.timeline.agent_filter.clone();
        self.model.timeline.list_status = LoadState::Loading(Some(()));
        cx.notify();

        let task = cx
            .background_executor()
            .spawn(async move { client.list(DEFAULT_PAGE_LIMIT, None, agent.as_deref()) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |shell, cx| {
                if !shell.model.timeline.list_guard.is_current(seq) {
                    return;
                }
                match result {
                    Ok(resp) => {
                        shell.model.timeline.replace_first_page(resp.data);
                        if let Some(id) = shell.model.timeline.selected_snapshot_id.clone() {
                            shell.load_diff_for(id, cx);
                        }
                    }
                    Err(err) => {
                        shell.model.timeline.list_status = LoadState::Failed(err.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Loads the next page of snapshots using `next_cursor`.
    pub(crate) fn load_more_snapshots(&mut self, cx: &mut Context<'_, Self>) {
        let Some(cursor) = self.model.timeline.next_cursor.clone() else {
            return;
        };
        let client = match self.client() {
            Ok(c) => c,
            Err(err) => {
                self.model.timeline.list_status = LoadState::Failed(err.to_string());
                cx.notify();
                return;
            }
        };
        let seq = self.model.timeline.list_guard.begin();
        let agent = self.model.timeline.agent_filter.clone();
        self.model.timeline.list_status = LoadState::Loading(Some(()));
        cx.notify();

        let task = cx.background_executor().spawn(async move {
            client.list(DEFAULT_PAGE_LIMIT, Some(cursor.as_str()), agent.as_deref())
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |shell, cx| {
                if !shell.model.timeline.list_guard.is_current(seq) {
                    return;
                }
                match result {
                    Ok(resp) => shell.model.timeline.append_page(resp.data),
                    Err(err) => {
                        shell.model.timeline.list_status = LoadState::Failed(err.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Selects a snapshot row and fetches its redacted unified diff against `live`.
    pub(crate) fn select_snapshot(&mut self, snapshot_id: String, cx: &mut Context<'_, Self>) {
        self.model.timeline.selected_snapshot_id = Some(snapshot_id.clone());
        self.load_diff_for(snapshot_id, cx);
        cx.notify();
    }

    fn load_diff_for(&mut self, snapshot_id: String, cx: &mut Context<'_, Self>) {
        let client = match self.client() {
            Ok(c) => c,
            Err(err) => {
                self.model.timeline.diff = LoadState::Failed(err.to_string());
                cx.notify();
                return;
            }
        };
        let seq = self.model.timeline.diff_guard.begin();
        let prev = self.model.timeline.diff.value().cloned();
        self.model.timeline.diff = LoadState::Loading(prev);
        cx.notify();

        let task = cx.background_executor().spawn(async move {
            client.diff(
                Some(&snapshot_id),
                Some("live"),
                None,
                false,
                DIFF_MAX_LINES,
            )
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |shell, cx| {
                if !shell.model.timeline.diff_guard.is_current(seq) {
                    return;
                }
                match result {
                    Ok(resp) => {
                        let patch = build_unified_patch(&resp.data);
                        let files = DiffFile::parse(&patch).unwrap_or_default();
                        shell.diff_state.update(cx, |state, cx| {
                            state.set_files(files, cx);
                        });
                        shell.model.timeline.diff = LoadState::Loaded(resp.data);
                    }
                    Err(err) => {
                        shell.diff_state.update(cx, |state, cx| {
                            state.set_files(Vec::new(), cx);
                        });
                        shell.model.timeline.diff = LoadState::Failed(err.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Runs `bak restore --dry-run --json` and opens the confirmation dialog.
    pub(crate) fn start_restore_preview(
        &mut self,
        snapshot_id: String,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.launch_restore_preview(Some(snapshot_id), false, window, cx);
    }

    /// Runs `bak undo --dry-run --json` and opens the confirmation dialog.
    pub(crate) fn start_undo_preview(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.launch_restore_preview(None, true, window, cx);
    }

    fn launch_restore_preview(
        &mut self,
        snapshot_id: Option<String>,
        is_undo: bool,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let client = match self.client() {
            Ok(c) => c,
            Err(err) => {
                window.push_notification(Notification::error(err.to_string()), cx);
                return;
            }
        };
        let seq = self.model.restore.guard.begin();
        self.model.restore.is_undo = is_undo;
        self.model.restore.in_flight = true;
        self.model.status_bar_message = "preparing restore preview…".to_string();
        cx.notify();

        let window_handle = window.window_handle();
        let shell_entity = cx.entity();
        let task = cx.background_executor().spawn(async move {
            if is_undo {
                client.undo_preview()
            } else {
                client.restore_preview(snapshot_id.as_deref(), &[])
            }
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |shell, cx| {
                if !shell.model.restore.guard.is_current(seq) {
                    return;
                }
                shell.model.restore.in_flight = false;
                match result {
                    Ok(resp) => {
                        if let Some(preview) =
                            RestoreTokenContext::from_preview(&resp.data, Vec::new())
                        {
                            shell.model.restore.active_preview = Some(preview.clone());
                            shell.model.status_bar_message =
                                format!("preview ready for {}", preview.target_snapshot_id);
                            let _ = window_handle.update(cx, |_, window, cx| {
                                restore::open_restore_confirm_dialog(
                                    shell_entity.clone(),
                                    &preview,
                                    is_undo,
                                    window,
                                    cx,
                                );
                            });
                        } else {
                            shell.model.status_bar_message =
                                "restore preview did not emit a confirm token".to_string();
                        }
                    }
                    Err(err) => {
                        shell.model.status_bar_message = format!("preview failed: {err}");
                        let _ = window_handle.update(cx, |_, window, cx| {
                            window.push_notification(Notification::error(err.to_string()), cx);
                        });
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Applies the active restore/undo preview using its one-time `confirm_token`.
    pub(crate) fn apply_active_restore(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let Some(preview) = self.model.restore.active_preview.clone() else {
            return;
        };
        let Some(token) = preview.confirm_token.clone() else {
            return;
        };
        let client = match self.client() {
            Ok(c) => c,
            Err(err) => {
                window.push_notification(Notification::error(err.to_string()), cx);
                return;
            }
        };
        let is_undo = self.model.restore.is_undo;
        let target_id = preview.target_snapshot_id.clone();
        let scoped = preview.scoped_paths;
        let seq = self.model.restore.guard.begin();
        self.model.restore.in_flight = true;
        self.model.status_bar_message = "applying restore…".to_string();
        cx.notify();

        let window_handle = window.window_handle();
        let shell_entity = cx.entity();
        let task = cx.background_executor().spawn(async move {
            if is_undo {
                client.undo_apply(&token)
            } else {
                client.restore_apply(Some(&target_id), &scoped, &token)
            }
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |shell, cx| {
                if !shell.model.restore.guard.is_current(seq) {
                    return;
                }
                shell.model.restore.in_flight = false;
                match result {
                    Ok(resp) => {
                        let msg = format!(
                            "restored {} files (safety snapshot: {})",
                            resp.data.restored_count,
                            resp.data
                                .safety_snapshot_id
                                .as_deref()
                                .unwrap_or("recorded")
                        );
                        shell.model.restore.active_preview = None;
                        shell.model.restore.last_applied = Some(resp.data);
                        shell.model.status_bar_message.clone_from(&msg);
                        send_sanitized_notification(
                            shell.model.prefs.notifications_enabled,
                            "bak restore complete",
                            &msg,
                        );
                        shell.refresh_status(cx);
                        shell.refresh_timeline(cx);
                    }
                    Err(err) => {
                        shell.model.status_bar_message = format!("restore failed: {err}");
                        if err.is_token_or_drift_error()
                            && let Some(active) = shell.model.restore.active_preview.as_mut()
                        {
                            active.record_apply_error(&err);
                            let retry_preview = active.clone();
                            let _ = window_handle.update(cx, |_, window, cx| {
                                restore::open_restore_confirm_dialog(
                                    shell_entity.clone(),
                                    &retry_preview,
                                    is_undo,
                                    window,
                                    cx,
                                );
                            });
                        } else {
                            let _ = window_handle.update(cx, |_, window, cx| {
                                window.push_notification(Notification::error(err.to_string()), cx);
                            });
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Runs read-only `bak doctor --json`.
    pub(crate) fn refresh_doctor(&mut self, cx: &mut Context<'_, Self>) {
        let client = match self.client() {
            Ok(c) => c,
            Err(err) => {
                self.model.doctor = LoadState::Failed(err.to_string());
                cx.notify();
                return;
            }
        };
        let seq = self.model.doctor_guard.begin();
        let prev = self.model.doctor.value().cloned();
        self.model.doctor = LoadState::Loading(prev);
        cx.notify();

        let task = cx
            .background_executor()
            .spawn(async move { client.doctor() });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |shell, cx| {
                if !shell.model.doctor_guard.is_current(seq) {
                    return;
                }
                match result {
                    Ok(resp) => {
                        shell.model.status_bar_message = if resp.data.healthy {
                            "doctor: healthy".to_string()
                        } else {
                            "doctor: issues detected".to_string()
                        };
                        shell.model.doctor = LoadState::Loaded(resp.data);
                    }
                    Err(err) => {
                        shell.model.doctor = LoadState::Failed(err.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Runs read-only `bak init --dry-run --json` and displays detected agents in a dialog.
    pub(crate) fn preview_init(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let client = match self.client() {
            Ok(c) => c,
            Err(err) => {
                window.push_notification(Notification::error(err.to_string()), cx);
                return;
            }
        };
        let interval = self.model.settings.selected_interval;
        let window_handle = window.window_handle();
        let task = cx
            .background_executor()
            .spawn(async move { client.init(true, false, interval, "default") });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |shell, cx| {
                match result {
                    Ok(resp) => {
                        let summary = format!(
                            "Detected agents: {}. Run `bak init --yes` when ready to initialize.",
                            resp.data.detected_agents.join(", ")
                        );
                        shell.model.init_preview = LoadState::Loaded(resp.data);
                        let _ = window_handle.update(cx, |_, window, cx| {
                            window.open_dialog(cx, move |dialog, _, _| {
                                let text = summary.clone();
                                dialog.title("bak init Preview").content(move |_, _, _| {
                                    DialogContent::new().child(text.clone())
                                })
                            });
                        });
                    }
                    Err(err) => {
                        shell.model.init_preview = LoadState::Failed(err.to_string());
                        let _ = window_handle.update(cx, |_, window, cx| {
                            window.push_notification(Notification::error(err.to_string()), cx);
                        });
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Loads `bak config show --json` and `bak schedule status --json`.
    pub(crate) fn refresh_settings(&mut self, window: Option<&Window>, cx: &mut Context<'_, Self>) {
        let client = match self.client() {
            Ok(c) => c,
            Err(err) => {
                self.model.settings.error_feedback = Some(err.to_string());
                cx.notify();
                return;
            }
        };
        let seq = self.model.settings.refresh_guard.begin();
        let window_handle = window.map(Window::window_handle);
        let task = cx.background_executor().spawn(async move {
            let cfg = client.config_show();
            let sched = client.schedule_status("default");
            (cfg, sched)
        });
        cx.spawn(async move |this, cx| {
            let (cfg_res, sched_res) = task.await;
            let _ = this.update(cx, |shell, cx| {
                if !shell.model.settings.refresh_guard.is_current(seq) {
                    return;
                }
                match cfg_res {
                    Ok(resp) => {
                        let debounce = resp.data.debounce_seconds.to_string();
                        let volatile = resp.data.volatile_debounce_seconds.to_string();
                        shell.model.settings.selected_symlink_policy =
                            Some(resp.data.symlink_policy);
                        shell.model.settings.config = LoadState::Loaded(resp.data);
                        if let Some(handle) = window_handle {
                            let _ = handle.update(cx, |_, window, cx| {
                                shell.debounce_input.update(cx, |input, cx| {
                                    input.set_value(debounce, window, cx);
                                });
                                shell.volatile_debounce_input.update(cx, |input, cx| {
                                    input.set_value(volatile, window, cx);
                                });
                            });
                        }
                    }
                    Err(err) => {
                        shell.model.settings.config = LoadState::Failed(err.to_string());
                    }
                }
                match sched_res {
                    Ok(resp) => {
                        shell.model.settings.schedule = LoadState::Loaded(resp.data);
                    }
                    Err(err) => {
                        shell.model.settings.schedule = LoadState::Failed(err.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Validates and updates the machine-local `binaryPath` preference.
    pub(crate) fn apply_binary_path(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let candidate = self.binary_path_input.read(cx).value().trim().to_string();
        if let Err(err) = bak_client::validate::validate_binary_path(&candidate) {
            self.model.settings.error_feedback = Some(err.to_string());
            self.model.settings.status_feedback = None;
            cx.notify();
            return;
        }
        self.model.prefs.binary_path = candidate;
        self.model.settings.error_feedback = None;
        self.model.settings.status_feedback = Some("updated binaryPath".to_string());
        self.refresh_status(cx);
        self.refresh_settings(Some(window), cx);
        cx.notify();
    }

    /// Toggles the opt-in global shortcut and surfaces registration conflicts non-fatally.
    pub(crate) fn toggle_hotkey(&mut self, enabled: bool, cx: &mut Context<'_, Self>) {
        self.model.prefs.hotkey_enabled = enabled;
        self.hotkey.set_enabled(enabled);
        self.model.settings.status_feedback = Some(self.hotkey.status_message().to_string());
        cx.notify();
    }

    /// Saves `symlink_policy` via `bak config set`.
    pub(crate) fn save_symlink_policy(
        &mut self,
        policy: SymlinkPolicy,
        cx: &mut Context<'_, Self>,
    ) {
        self.save_config_update(ConfigValueUpdate::SymlinkPolicy(policy), cx);
    }

    /// Saves `include_credentials` via `bak config set`.
    pub(crate) fn save_include_credentials(&mut self, enabled: bool, cx: &mut Context<'_, Self>) {
        self.save_config_update(ConfigValueUpdate::IncludeCredentials(enabled), cx);
    }

    /// Validates and saves `debounce_seconds` and `volatile_debounce_seconds`.
    pub(crate) fn save_debounce_settings(&mut self, cx: &mut Context<'_, Self>) {
        let d_raw = self.debounce_input.read(cx).value().trim().to_string();
        let v_raw = self
            .volatile_debounce_input
            .read(cx)
            .value()
            .trim()
            .to_string();
        let Ok(debounce) = d_raw.parse::<u64>() else {
            self.model.settings.error_feedback =
                Some("debounce_seconds must be a non-negative integer".to_string());
            cx.notify();
            return;
        };
        let Ok(volatile) = v_raw.parse::<u64>() else {
            self.model.settings.error_feedback =
                Some("volatile_debounce_seconds must be a non-negative integer".to_string());
            cx.notify();
            return;
        };
        self.save_config_update(ConfigValueUpdate::DebounceSeconds(debounce), cx);
        self.save_config_update(ConfigValueUpdate::VolatileDebounceSeconds(volatile), cx);
    }

    fn save_config_update(&mut self, update: ConfigValueUpdate, cx: &mut Context<'_, Self>) {
        let client = match self.client() {
            Ok(c) => c,
            Err(err) => {
                self.model.settings.error_feedback = Some(err.to_string());
                cx.notify();
                return;
            }
        };
        let seq = self.model.settings.save_tracker.begin_save();
        self.model.settings.error_feedback = None;
        self.model.settings.status_feedback = None;
        cx.notify();

        let task = cx
            .background_executor()
            .spawn(async move { client.config_set(update) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |shell, cx| {
                let is_active = shell.model.settings.save_tracker.finish_save(seq);
                if !is_active {
                    return;
                }
                match result {
                    Ok(resp) => {
                        shell.model.settings.config = LoadState::Loaded(resp.data);
                        shell.model.settings.status_feedback =
                            Some(format!("saved {}", update.key().as_str()));
                        shell.refresh_status(cx);
                    }
                    Err(err) => {
                        shell.model.settings.error_feedback = Some(err.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Installs or updates the managed native OS background scheduler.
    pub(crate) fn install_scheduler(&mut self, cx: &mut Context<'_, Self>) {
        let client = match self.client() {
            Ok(c) => c,
            Err(err) => {
                self.model.settings.error_feedback = Some(err.to_string());
                cx.notify();
                return;
            }
        };
        let interval = self.model.settings.selected_interval;
        let task = cx
            .background_executor()
            .spawn(async move { client.schedule_install(interval, "default") });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |shell, cx| {
                match result {
                    Ok(resp) => {
                        shell.model.settings.schedule = LoadState::Loaded(resp.data);
                        shell.model.settings.status_feedback =
                            Some(format!("scheduler installed ({})", interval.as_str()));
                        shell.refresh_status(cx);
                    }
                    Err(err) => {
                        shell.model.settings.error_feedback = Some(err.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Removes the managed native OS background scheduler.
    pub(crate) fn remove_scheduler(&mut self, cx: &mut Context<'_, Self>) {
        let client = match self.client() {
            Ok(c) => c,
            Err(err) => {
                self.model.settings.error_feedback = Some(err.to_string());
                cx.notify();
                return;
            }
        };
        let task = cx
            .background_executor()
            .spawn(async move { client.schedule_remove("default") });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |shell, cx| {
                match result {
                    Ok(resp) => {
                        shell.model.settings.schedule = LoadState::Loaded(resp.data);
                        shell.model.settings.status_feedback =
                            Some("scheduler removed".to_string());
                        shell.refresh_status(cx);
                    }
                    Err(err) => {
                        shell.model.settings.error_feedback = Some(err.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Launches a native folder picker off the UI thread for `bak export --to=<dir>`.
    pub(crate) fn pick_export_folder(window: &mut Window, cx: &mut Context<'_, Self>) {
        let window_handle = window.window_handle();
        let task = cx.background_executor().spawn(pick_export_directory());
        cx.spawn(async move |this, cx| {
            let picked = task.await;
            let _ = this.update(cx, |shell, cx| {
                if let Some(dir) = picked {
                    let msg = format!(
                        "Selected export directory: {} (run bak export --to with recipient or --passphrase-stdin)",
                        dir.display()
                    );
                    shell.model.settings.status_feedback = Some(msg.clone());
                    let _ = window_handle.update(cx, |_, window, cx| {
                        window.push_notification(Notification::info(msg), cx);
                    });
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Launches a native file picker off the UI thread for `bak import <bundle.bakbundle.age>`.
    pub(crate) fn pick_import_bundle_file(window: &mut Window, cx: &mut Context<'_, Self>) {
        let window_handle = window.window_handle();
        let task = cx.background_executor().spawn(pick_import_bundle());
        cx.spawn(async move |this, cx| {
            let picked = task.await;
            let _ = this.update(cx, |shell, cx| {
                if let Some(file) = picked {
                    let msg = format!(
                        "Selected bundle: {} (supply identity file or --passphrase-stdin to preview)",
                        file.display()
                    );
                    shell.model.settings.status_feedback = Some(msg.clone());
                    let _ = window_handle.update(cx, |_, window, cx| {
                        window.push_notification(Notification::info(msg), cx);
                    });
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn start_desktop_event_loop(cx: &mut Context<'_, Self>) {
        cx.spawn(async move |this, cx: &mut AsyncApp| {
            loop {
                cx.background_executor().timer(DESKTOP_POLL_INTERVAL).await;
                let keep_running = this.update(cx, |shell, cx| {
                    while let Some(ev) = shell
                        .tray
                        .poll_event()
                        .or_else(|| shell.hotkey.poll_event())
                    {
                        match ev {
                            DesktopEvent::ShowWindow => cx.activate(true),
                            DesktopEvent::TakeSnapshot => shell.take_snapshot(None, cx),
                            DesktopEvent::RunDoctor => {
                                shell.select_section(NavSection::Doctor, cx);
                                shell.refresh_doctor(cx);
                                cx.activate(true);
                            }
                            DesktopEvent::Quit => cx.quit(),
                        }
                    }
                });
                if keep_running.is_err() {
                    break;
                }
            }
        })
        .detach();
    }
}

impl Render for BakShell {
    fn render(&mut self, _: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let active_section = self.model.section;
        let creds_on = self
            .model
            .status
            .value()
            .is_some_and(|s| s.security.include_credentials);

        let nav_items = [
            (NavSection::Overview, IconName::LayoutDashboard),
            (NavSection::Timeline, IconName::Calendar),
            (NavSection::Doctor, IconName::Inspector),
            (NavSection::Settings, IconName::Settings),
        ];
        let mut menu = SidebarMenu::new();
        for (section, icon) in nav_items {
            menu = menu.child(
                SidebarMenuItem::new(section.label())
                    .id(section.id())
                    .icon(icon)
                    .active(active_section == section)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.select_section(section, cx);
                    })),
            );
        }

        let (bg, fg) = {
            let theme = cx.theme();
            (theme.background, theme.foreground)
        };

        let sidebar = Sidebar::new("bak-sidebar")
            .header(
                SidebarHeader::new().child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(
                            div()
                                .text_base()
                                .font_semibold()
                                .text_color(fg)
                                .child("bak"),
                        )
                        .when(creds_on, |el| el.child(Tag::warning().child("CREDS ON"))),
                ),
            )
            .child(SidebarGroup::new("Workspace").child(menu));

        let content = match active_section {
            NavSection::Overview => overview::render_overview(self, cx).into_any_element(),
            NavSection::Timeline => timeline::render_timeline(self, cx).into_any_element(),
            NavSection::Doctor => doctor::render_doctor(self, cx).into_any_element(),
            NavSection::Settings => settings::render_settings(self, cx).into_any_element(),
        };

        v_flex()
            .size_full()
            .track_focus(&self.focus_handle)
            .bg(bg)
            .text_color(fg)
            .child(TitleBar::new().child("bak Desktop"))
            .child(
                h_flex()
                    .flex_1()
                    .items_stretch()
                    .min_h_0()
                    .min_w_0()
                    .child(sidebar)
                    .child(div().flex_1().min_h_0().min_w_0().child(content)),
            )
            .child(
                StatusBar::new()
                    .left(self.model.status_bar_message.clone())
                    .right("wire/v1 • shell: false • driver: off"),
            )
    }
}
