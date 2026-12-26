//! Pure UI state models and formatters decoupled from GPUI rendering.

use std::fmt::Write as _;

use bak_client::{
    ConfigData, ConfigSaveTracker, DiffData, DiffStatus, DoctorData, InitData, ListData, RepoState,
    RequestGuard, RestoreData, RestoreTokenContext, ScheduleData, ScheduleInterval,
    SnapshotSummaryWire, StatusData, SymlinkPolicy,
};

/// Top-level persistent sidebar destinations.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub(crate) enum NavSection {
    /// Summary cards, credential posture, scheduler health, quick snap.
    #[default]
    Overview,
    /// Paginated snapshot history paired with redacted unified diff viewer.
    Timeline,
    /// Read-only diagnostics, legacy-v1 warning, Omarchy exclusions, broken symlinks.
    Doctor,
    /// Allowlisted `bak config`, `binaryPath`, scheduler cadence, tray/hotkey, export/import.
    Settings,
}

impl NavSection {
    /// Stable navigation label shown in the sidebar.
    #[must_use]
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::Timeline => "Timeline",
            Self::Doctor => "Doctor",
            Self::Settings => "Settings",
        }
    }

    /// Stable domain identifier for `ElementId`.
    #[must_use]
    pub(crate) const fn id(self) -> &'static str {
        match self {
            Self::Overview => "nav-overview",
            Self::Timeline => "nav-timeline",
            Self::Doctor => "nav-doctor",
            Self::Settings => "nav-settings",
        }
    }
}

/// Explicit async loading lifecycle for view data.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) enum LoadState<T> {
    /// Not yet fetched.
    #[default]
    Idle,
    /// Request in flight while optionally retaining previous data.
    Loading(Option<T>),
    /// Fresh data loaded successfully.
    Loaded(T),
    /// Request failed with a sanitized error message.
    Failed(String),
}

impl<T> LoadState<T> {
    /// Returns the currently displayable value, preserving prior data during refresh.
    #[must_use]
    pub(crate) const fn value(&self) -> Option<&T> {
        match self {
            Self::Loading(v) => v.as_ref(),
            Self::Loaded(v) => Some(v),
            Self::Idle | Self::Failed(_) => None,
        }
    }

    /// Returns `true` when an async operation is currently pending.
    #[must_use]
    pub(crate) const fn is_loading(&self) -> bool {
        matches!(self, Self::Loading(_))
    }

    /// Returns the failure message, if in the `Failed` state.
    #[must_use]
    pub(crate) fn error(&self) -> Option<&str> {
        match self {
            Self::Failed(msg) => Some(msg),
            _ => None,
        }
    }
}

/// Visual posture reflected on the OS tray icon and tooltip.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum TrayPosture {
    /// Clean state with credentials OFF.
    #[default]
    Clean,
    /// Local drift detected.
    Drifted,
    /// Degraded, uninitialized, or overdue scheduler.
    Degraded,
    /// `include_credentials` is ON (highest visibility warning).
    CredsOn,
}

impl TrayPosture {
    /// Derives the tray posture from the latest `bak status --json` payload.
    #[must_use]
    pub(crate) const fn from_status(status: &StatusData) -> Self {
        if status.security.include_credentials {
            Self::CredsOn
        } else if matches!(status.state, RepoState::Degraded | RepoState::Uninitialized)
            || status.scheduler.stale
        {
            Self::Degraded
        } else if matches!(status.state, RepoState::Drifted) || status.drifted_count > 0 {
            Self::Drifted
        } else {
            Self::Clean
        }
    }

    /// Returns a concise, secret-free tooltip string.
    #[must_use]
    pub(crate) const fn tooltip(self) -> &'static str {
        match self {
            Self::Clean => "bak — clean",
            Self::Drifted => "bak — drift detected",
            Self::Degraded => "bak — attention needed",
            Self::CredsOn => "bak — CREDS ON",
        }
    }
}

/// Local desktop app preferences (never holds passphrases, keys, or tokens).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AppPreferences {
    /// Machine-local `bak` executable path.
    pub(crate) binary_path: String,
    /// Enable OS notifications for errors/overdue/actions.
    pub(crate) notifications_enabled: bool,
    /// Opt-in global hotkey (`Ctrl+Shift+Alt+B`).
    pub(crate) hotkey_enabled: bool,
}

impl Default for AppPreferences {
    fn default() -> Self {
        Self {
            binary_path: default_binary_path(),
            notifications_enabled: true,
            hotkey_enabled: false,
        }
    }
}

/// State owned by the Timeline & Diff screen.
#[derive(Debug, Default)]
pub(crate) struct TimelineViewState {
    /// Loaded snapshot summaries across fetched pages (never hard-capped at 25).
    pub(crate) snapshots: Vec<SnapshotSummaryWire>,
    /// Pagination cursor returned by the last `bak list` call.
    pub(crate) next_cursor: Option<String>,
    /// Optional agent slug filter applied to `bak list`.
    pub(crate) agent_filter: Option<String>,
    /// Loading state for list pagination/refresh.
    pub(crate) list_status: LoadState<()>,
    /// Currently selected snapshot ID.
    pub(crate) selected_snapshot_id: Option<String>,
    /// Diff payload for the selected snapshot compared to `live`.
    pub(crate) diff: LoadState<DiffData>,
    /// Monotonic guard for list requests.
    pub(crate) list_guard: RequestGuard,
    /// Monotonic guard for diff requests.
    pub(crate) diff_guard: RequestGuard,
}

impl TimelineViewState {
    /// Replaces snapshot list with the first page and preserves selection if still present.
    pub(crate) fn replace_first_page(&mut self, page: ListData) {
        self.next_cursor = page.next_cursor;
        self.snapshots = page.snapshots;
        let still_exists = self
            .selected_snapshot_id
            .as_deref()
            .is_some_and(|id| self.snapshots.iter().any(|s| s.id == id));
        if !still_exists {
            self.selected_snapshot_id = self.snapshots.first().map(|s| s.id.clone());
        }
        self.list_status = LoadState::Loaded(());
    }

    /// Appends a paginated batch of snapshots while deduplicating by snapshot ID.
    pub(crate) fn append_page(&mut self, page: ListData) {
        self.next_cursor = page.next_cursor;
        for snap in page.snapshots {
            if !self.snapshots.iter().any(|existing| existing.id == snap.id) {
                self.snapshots.push(snap);
            }
        }
        self.list_status = LoadState::Loaded(());
    }
}

/// State owned by the two-phase Restore/Undo confirmation workflow.
#[derive(Debug, Default)]
pub(crate) struct RestoreFlowState {
    /// Active preview context carrying the one-time `confirm_token`.
    pub(crate) active_preview: Option<RestoreTokenContext>,
    /// True when the confirmation flow targets `bak undo` rather than `bak restore`.
    pub(crate) is_undo: bool,
    /// True while a preview or apply request is in flight.
    pub(crate) in_flight: bool,
    /// Last applied restore/undo result for feedback banners.
    pub(crate) last_applied: Option<RestoreData>,
    /// Monotonic request guard.
    pub(crate) guard: RequestGuard,
}

/// State owned by the Settings screen.
#[derive(Debug, Default)]
pub(crate) struct SettingsViewState {
    /// Allowlisted `bak config show` response.
    pub(crate) config: LoadState<ConfigData>,
    /// Managed `bak schedule status` response.
    pub(crate) schedule: LoadState<ScheduleData>,
    /// Tracks save sequence to avoid false-save races.
    pub(crate) save_tracker: ConfigSaveTracker,
    /// Draft symlink policy matching `config` until edited.
    pub(crate) selected_symlink_policy: Option<SymlinkPolicy>,
    /// Selected schedule cadence for install/update.
    pub(crate) selected_interval: ScheduleInterval,
    /// Last feedback string from config/schedule/export/import action.
    pub(crate) status_feedback: Option<String>,
    /// Last error string from config/schedule/export/import action.
    pub(crate) error_feedback: Option<String>,
    /// Request guard for read refreshes.
    pub(crate) refresh_guard: RequestGuard,
}

/// Aggregate headless-testable domain snapshot owned by `BakShell`.
#[derive(Debug, Default)]
pub(crate) struct ShellModel {
    /// Active sidebar destination.
    pub(crate) section: NavSection,
    /// Machine-local desktop preferences.
    pub(crate) prefs: AppPreferences,
    /// Latest `bak status` payload.
    pub(crate) status: LoadState<StatusData>,
    /// Latest `bak doctor` payload.
    pub(crate) doctor: LoadState<DoctorData>,
    /// Latest `bak init --dry-run` preview payload.
    pub(crate) init_preview: LoadState<InitData>,
    /// Timeline & Diff state.
    pub(crate) timeline: TimelineViewState,
    /// Two-phase Restore/Undo state.
    pub(crate) restore: RestoreFlowState,
    /// Settings state.
    pub(crate) settings: SettingsViewState,
    /// Status request guard.
    pub(crate) status_guard: RequestGuard,
    /// Doctor request guard.
    pub(crate) doctor_guard: RequestGuard,
    /// True while a manual snapshot is executing.
    pub(crate) snap_in_flight: bool,
    /// Last status line displayed in the bottom `StatusBar`.
    pub(crate) status_bar_message: String,
}

/// Formats byte counts cleanly for desktop metadata tiles.
#[must_use]
pub(crate) fn format_bytes(bytes: u64) -> String {
    const KIB: u64 = 1024;
    const MIB: u64 = KIB * 1024;
    const GIB: u64 = MIB * 1024;
    if bytes >= GIB {
        format!("{}.{:02} GiB", bytes / GIB, ((bytes % GIB) * 100) / GIB)
    } else if bytes >= MIB {
        format!("{}.{:02} MiB", bytes / MIB, ((bytes % MIB) * 100) / MIB)
    } else if bytes >= KIB {
        format!("{}.{} KiB", bytes / KIB, ((bytes % KIB) * 10) / KIB)
    } else {
        format!("{bytes} B")
    }
}

/// Converts a `bak diff --json` payload into unified patch text for `gpui_kit::component::diff::Diff`.
///
/// Honors redaction markers verbatim so secret contents are never fabricated or exposed.
#[must_use]
pub(crate) fn build_unified_patch(diff: &DiffData) -> String {
    let mut patch = String::new();
    for file in &diff.files {
        if file.status == DiffStatus::Unchanged {
            continue;
        }
        if file.redacted {
            let marker = file
                .hunk
                .as_deref()
                .unwrap_or("[REDACTED: credential file]");
            let _ = writeln!(patch, "diff --git a/{0} b/{0}", file.path);
            let _ = writeln!(patch, "--- a/{}", file.path);
            let _ = writeln!(patch, "+++ b/{}", file.path);
            let _ = writeln!(patch, "@@ -0,0 +1,1 @@");
            let _ = writeln!(patch, "+{marker}");
            continue;
        }
        let Some(hunk) = &file.hunk else {
            continue;
        };
        let _ = writeln!(patch, "diff --git a/{0} b/{0}", file.path);
        match file.status {
            DiffStatus::Added => {
                let _ = writeln!(patch, "--- /dev/null");
                let _ = writeln!(patch, "+++ b/{}", file.path);
            }
            DiffStatus::Removed => {
                let _ = writeln!(patch, "--- a/{}", file.path);
                let _ = writeln!(patch, "+++ /dev/null");
            }
            DiffStatus::Modified
            | DiffStatus::TypeChanged
            | DiffStatus::SkippedCredential
            | DiffStatus::Unchanged => {
                let _ = writeln!(patch, "--- a/{}", file.path);
                let _ = writeln!(patch, "+++ b/{}", file.path);
            }
        }
        let _ = writeln!(patch, "{hunk}");
    }
    patch
}

fn default_binary_path() -> String {
    "bak".to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use bak_client::wire::{LastSnapshotWire, StatusSchedulerWire, StatusSecurityWire};

    #[test]
    fn tray_posture_prioritizes_credentials_on_warning() {
        let status = StatusData {
            state: RepoState::Clean,
            tracked_agents: vec!["claude".into()],
            drifted_count: 0,
            last_snapshot: Some(LastSnapshotWire {
                id: "snap_20261225T041812Z_a1b2c3d4".into(),
                created_at: "2026-12-25T04:18:12Z".into(),
                reason: bak_client::SnapshotReason::Manual,
                file_count: 10,
                dedup_bytes: 512,
                contains_credentials: true,
            }),
            scheduler: StatusSchedulerWire {
                installed: true,
                backend: bak_client::SchedulerBackend::SystemdUser,
                interval_seconds: Some(900),
                last_run_at: Some("2026-12-25T04:18:12Z".into()),
                stale: false,
            },
            security: StatusSecurityWire {
                include_credentials: true,
                include_credentials_enabled_at: Some("2026-12-25T04:00:00Z".into()),
                store_mode: "0700".into(),
            },
        };
        assert_eq!(TrayPosture::from_status(&status), TrayPosture::CredsOn);
    }

    #[test]
    fn timeline_append_page_deduplicates_snapshots() {
        let mut state = TimelineViewState::default();
        let snap = SnapshotSummaryWire {
            id: "snap_20261225T041812Z_a1b2c3d4".into(),
            created_at: "2026-12-25T04:18:12Z".into(),
            reason: bak_client::SnapshotReason::Hook,
            label: None,
            agents: vec!["claude".into()],
            file_count: 10,
            dedup_bytes: 100,
            contains_credentials: false,
            contains_rotating_auth: false,
        };
        state.replace_first_page(ListData {
            limit: 20,
            next_cursor: Some("cur_1".into()),
            snapshots: vec![snap.clone()],
        });
        state.append_page(ListData {
            limit: 20,
            next_cursor: None,
            snapshots: vec![snap],
        });
        assert_eq!(state.snapshots.len(), 1);
        assert!(state.next_cursor.is_none());
    }

    #[test]
    fn build_unified_patch_preserves_redacted_markers() {
        let diff = DiffData {
            from: Some("snap_20261225T041812Z_a1b2c3d4".into()),
            to: "live".into(),
            stat_only: false,
            max_lines: 200,
            truncated: false,
            files: vec![bak_client::FileDiffWire {
                path: ".codex/auth.json".into(),
                agent: Some("codex".into()),
                status: DiffStatus::SkippedCredential,
                binary: false,
                redacted: true,
                size_bytes: None,
                sha256_prefix: None,
                hunk: Some("[REDACTED: credential file]".into()),
                lines_added: 0,
                lines_removed: 0,
            }],
        };
        let patch = build_unified_patch(&diff);
        assert!(patch.contains("[REDACTED: credential file]"));
        assert!(patch.contains(".codex/auth.json"));
    }

    #[test]
    fn format_bytes_scales_cleanly() {
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(2048), "2.0 KiB");
        assert_eq!(format_bytes(2 * 1024 * 1024), "2.00 MiB");
    }
}
