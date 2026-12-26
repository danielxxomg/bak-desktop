//! State coordination helpers for async desktop views.

use crate::error::ClientError;
use crate::wire::{RestoreData, RestoreFileWire, RestorePhase};

/// Monotonic sequence guard preventing stale async responses from overwriting newer UI state.
#[derive(Debug, Default, Clone, Copy)]
pub struct RequestGuard {
    latest_seq: u64,
}

impl RequestGuard {
    /// Creates a new guard starting at sequence `0`.
    #[must_use]
    pub const fn new() -> Self {
        Self { latest_seq: 0 }
    }

    /// Allocates and records the next request sequence number.
    pub const fn begin(&mut self) -> u64 {
        self.latest_seq = self.latest_seq.saturating_add(1);
        self.latest_seq
    }

    /// Returns `true` only when `seq` matches the most recently issued request.
    #[must_use]
    pub const fn is_current(&self, seq: u64) -> bool {
        seq != 0 && seq == self.latest_seq
    }
}

/// Tracks save sequencing so a delayed config refresh never falsely marks a failed save as applied.
#[derive(Debug, Default, Clone, Copy)]
pub struct ConfigSaveTracker {
    save_seq: u64,
    in_flight_seq: Option<u64>,
}

impl ConfigSaveTracker {
    /// Creates a new tracker with no in-flight save.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            save_seq: 0,
            in_flight_seq: None,
        }
    }

    /// Starts a new config save operation and returns its monotonic sequence ID.
    pub const fn begin_save(&mut self) -> u64 {
        self.save_seq = self.save_seq.saturating_add(1);
        self.in_flight_seq = Some(self.save_seq);
        self.save_seq
    }

    /// Returns `true` if a config save is currently in flight.
    #[must_use]
    pub const fn is_saving(&self) -> bool {
        self.in_flight_seq.is_some()
    }

    /// Marks the given save sequence complete; returns `true` only when it was the active save.
    pub const fn finish_save(&mut self, seq: u64) -> bool {
        if matches!(self.in_flight_seq, Some(active) if active == seq) {
            self.in_flight_seq = None;
            true
        } else {
            false
        }
    }

    /// Returns the latest save sequence issued.
    #[must_use]
    pub const fn latest_seq(&self) -> u64 {
        self.save_seq
    }
}

/// Retained context for a two-phase restore/undo confirmation flow.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoreTokenContext {
    /// Target snapshot ID for the preview.
    pub target_snapshot_id: String,
    /// Optional scoped relative paths.
    pub scoped_paths: Vec<String>,
    /// Active one-time confirmation token, cleared on `TOKEN_EXPIRED` / `DRIFT_CONFLICT`.
    pub confirm_token: Option<String>,
    /// Expiry UTC timestamp for the active token.
    pub expires_at: Option<String>,
    /// Preview file actions.
    pub files: Vec<RestoreFileWire>,
    /// Preview warnings.
    pub warnings: Vec<String>,
    /// True after `TOKEN_EXPIRED` or `DRIFT_CONFLICT`, signaling the UI to show `Re-run preview`.
    pub needs_rerun_preview: bool,
    /// Human-readable error message from the last failed apply attempt.
    pub last_error: Option<String>,
}

impl RestoreTokenContext {
    /// Constructs a preview context from a `phase == "preview"` [`RestoreData`] response.
    ///
    /// Returns `None` if `data` is not in the `preview` phase or lacks a confirmation token.
    #[must_use]
    pub fn from_preview(data: &RestoreData, scoped_paths: Vec<String>) -> Option<Self> {
        if data.phase != RestorePhase::Preview {
            return None;
        }
        let token = data.confirm_token.clone()?;
        Some(Self {
            target_snapshot_id: data.target_snapshot_id.clone(),
            scoped_paths,
            confirm_token: Some(token),
            expires_at: data.expires_at.clone(),
            files: data.files.clone(),
            warnings: data.warnings.clone(),
            needs_rerun_preview: false,
            last_error: None,
        })
    }

    /// Handles an apply failure: clears any stale token on `TOKEN_EXPIRED` or `DRIFT_CONFLICT`.
    pub fn record_apply_error(&mut self, error: &ClientError) {
        if error.is_token_or_drift_error() {
            self.confirm_token = None;
            self.expires_at = None;
            self.needs_rerun_preview = true;
        }
        self.last_error = Some(error.to_string());
    }

    /// Returns `true` only when a fresh confirmation token is present and ready to submit.
    #[must_use]
    pub const fn has_active_token(&self) -> bool {
        self.confirm_token.is_some() && !self.needs_rerun_preview
    }
}
