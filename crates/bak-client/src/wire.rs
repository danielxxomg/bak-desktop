//! Strict `wire/v1` response types and exact-key JSON parsers.

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Map, Value};

use crate::error::ClientError;
use crate::validate::{
    is_valid_confirm_token, is_valid_snapshot_id, is_valid_utc_timestamp, sanitize_display_text,
    sanitize_single_line,
};

/// Frozen `wire/v1` schema version.
pub const SCHEMA_VERSION: u64 = 1;

const ENVELOPE_KEYS: [&str; 6] = [
    "schema_version",
    "ok",
    "command",
    "data",
    "warnings",
    "error",
];

const ERROR_KEYS: [&str; 4] = ["code", "message", "retryable", "hint"];

/// Exact 9 keys required by `restore.schema.json#/$defs/data`.
pub const RESTORE_DATA_KEYS: [&str; 9] = [
    "phase",
    "target_snapshot_id",
    "confirm_token",
    "expires_at",
    "safety_snapshot_id",
    "restored_count",
    "skipped_credential_count",
    "files",
    "warnings",
];

/// Exact 3 keys required by `restore.schema.json#/$defs/restoreFile`.
pub const RESTORE_FILE_KEYS: [&str; 3] = ["path", "action", "is_credential"];

const REDACTED_MARKERS: [&str; 2] = [
    "[REDACTED: credential file]",
    "[REDACTED: credential file excluded from MCP output]",
];

/// Top-level `bak` command identifiers emitted in `envelope.command`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WireCommand {
    /// `bak status`.
    Status,
    /// `bak snap`.
    Snap,
    /// `bak list`.
    List,
    /// `bak diff`.
    Diff,
    /// `bak restore`.
    Restore,
    /// `bak undo`.
    Undo,
    /// `bak export`.
    Export,
    /// `bak import`.
    Import,
    /// `bak doctor`.
    Doctor,
    /// `bak init`.
    Init,
    /// `bak schedule`.
    Schedule,
    /// `bak hook`.
    Hook,
    /// `bak config`.
    Config,
}

impl WireCommand {
    /// Returns the lowercase wire command string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Status => "status",
            Self::Snap => "snap",
            Self::List => "list",
            Self::Diff => "diff",
            Self::Restore => "restore",
            Self::Undo => "undo",
            Self::Export => "export",
            Self::Import => "import",
            Self::Doctor => "doctor",
            Self::Init => "init",
            Self::Schedule => "schedule",
            Self::Hook => "hook",
            Self::Config => "config",
        }
    }
}

/// Canonical 11 error codes from `schemas/v1/error.schema.json`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum WireErrorCode {
    /// Live config changed after preview.
    DriftConflict,
    /// Confirmation token expired, missing, or mismatched.
    TokenExpired,
    /// Credential policy blocked the operation.
    CredentialPolicyBlocked,
    /// `age` encryption required for this operation.
    EncryptionRequired,
    /// Invalid usage, argument, path, or config value.
    ValidationError,
    /// Filesystem or atomic replace failure.
    IoError,
    /// Missing blob, digest mismatch, or malformed manifest.
    CasCorrupt,
    /// Store write lock held by another process.
    LockBusy,
    /// Store missing/unwritable or native scheduler unavailable.
    EnvMissing,
    /// Operation unsupported on current platform or mode.
    UnsupportedOperation,
    /// Export scanner detected secrets in a plain export.
    ScanFoundSecrets,
}

/// Parsed error object from `envelope.error`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WireError {
    /// Canonical machine-readable code.
    pub code: WireErrorCode,
    /// Lowercase contextual message.
    pub message: String,
    /// Whether retrying after refresh is safe.
    pub retryable: bool,
    /// Optional remediation hint.
    pub hint: Option<String>,
}

/// Parsed successful envelope payload paired with non-fatal warnings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WireResponse<T> {
    /// Command identifier echoed by `bak`.
    pub command: WireCommand,
    /// Strongly typed payload.
    pub data: T,
    /// Sanitized non-fatal warnings.
    pub warnings: Vec<String>,
}

/// Snapshot trigger reason enum shared by `status`, `snap`, and `list`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SnapshotReason {
    /// Explicit user checkpoint.
    Manual,
    /// Background scheduler checkpoint.
    Scheduled,
    /// Agent hook checkpoint.
    Hook,
    /// Automatic safety snapshot before restore.
    PreRestore,
    /// Automatic safety snapshot before export.
    PreExport,
}

impl SnapshotReason {
    /// Returns the CLI string representation.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Manual => "manual",
            Self::Scheduled => "scheduled",
            Self::Hook => "hook",
            Self::PreRestore => "pre-restore",
            Self::PreExport => "pre-export",
        }
    }
}

/// Repository health state reported by `bak status`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RepoState {
    /// Live configs match latest snapshot.
    Clean,
    /// Live configs diverge from latest snapshot.
    Drifted,
    /// Store has not been initialized yet.
    Uninitialized,
    /// Store or scheduler is degraded.
    Degraded,
}

/// Native OS scheduler backend name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SchedulerBackend {
    /// Linux systemd user timer.
    SystemdUser,
    /// macOS launchd agent.
    Launchd,
    /// Windows Task Scheduler.
    TaskScheduler,
    /// No scheduler backend installed or available.
    None,
}

/// Latest snapshot summary inside `bak status`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LastSnapshotWire {
    /// Snapshot ID.
    pub id: String,
    /// UTC timestamp.
    pub created_at: String,
    /// Snapshot trigger reason.
    pub reason: SnapshotReason,
    /// Tracked file count.
    pub file_count: u64,
    /// Compressed CAS byte total.
    pub dedup_bytes: u64,
    /// Whether credentials were captured.
    pub contains_credentials: bool,
}

/// Scheduler status section inside `bak status`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StatusSchedulerWire {
    /// Whether a managed timer is installed.
    pub installed: bool,
    /// Platform scheduler backend.
    pub backend: SchedulerBackend,
    /// Cadence in seconds if known.
    pub interval_seconds: Option<u64>,
    /// Last recorded run timestamp.
    pub last_run_at: Option<String>,
    /// True when heartbeat is overdue.
    pub stale: bool,
}

/// Security posture section inside `bak status`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StatusSecurityWire {
    /// Credential opt-in flag.
    pub include_credentials: bool,
    /// Timestamp when credentials were enabled, if enabled.
    pub include_credentials_enabled_at: Option<String>,
    /// Store permission indicator (`0700`, `user-sid-dacl`, etc.).
    pub store_mode: String,
}

/// Payload for `bak status --json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StatusData {
    /// Overall repository state.
    pub state: RepoState,
    /// Tracked agent slugs.
    pub tracked_agents: Vec<String>,
    /// Number of drifted files relative to latest snapshot.
    pub drifted_count: u64,
    /// Latest snapshot metadata, if any.
    pub last_snapshot: Option<LastSnapshotWire>,
    /// Scheduler health metadata.
    pub scheduler: StatusSchedulerWire,
    /// Security posture metadata.
    pub security: StatusSecurityWire,
}

/// Payload for `bak snap --json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SnapData {
    /// True when a new snapshot was written.
    pub created: bool,
    /// Trigger reason recorded.
    pub reason: SnapshotReason,
    /// New or latest snapshot ID.
    pub snapshot_id: Option<String>,
    /// Whether credentials were included.
    pub contains_credentials: bool,
    /// Count of skipped files.
    pub skipped_count: u64,
    /// Compressed bytes stored (`0` when unchanged).
    pub dedup_bytes: u64,
}

/// Single snapshot entry in `bak list --json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SnapshotSummaryWire {
    /// Snapshot ID.
    pub id: String,
    /// UTC timestamp.
    pub created_at: String,
    /// Trigger reason.
    pub reason: SnapshotReason,
    /// Optional human label.
    pub label: Option<String>,
    /// Tracked agent slugs included.
    pub agents: Vec<String>,
    /// Number of captured files.
    pub file_count: u64,
    /// Compressed CAS byte count.
    pub dedup_bytes: u64,
    /// True when credential files were captured.
    pub contains_credentials: bool,
    /// True when rotating auth files were captured.
    pub contains_rotating_auth: bool,
}

/// Payload for `bak list --json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ListData {
    /// Effective page size.
    pub limit: u32,
    /// Cursor for fetching the next page, or `None` when exhausted.
    pub next_cursor: Option<String>,
    /// Newest-first snapshot summaries.
    pub snapshots: Vec<SnapshotSummaryWire>,
}

/// Diff status for a single file in `bak diff --json`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiffStatus {
    /// File added in target.
    Added,
    /// File removed in target.
    Removed,
    /// File contents modified.
    Modified,
    /// File type changed (e.g., regular vs symlink).
    TypeChanged,
    /// Credential file skipped/redacted.
    SkippedCredential,
    /// File unchanged.
    Unchanged,
}

/// Single file diff entry in `bak diff --json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileDiffWire {
    /// Canonical forward-slash relative path.
    pub path: String,
    /// Owning agent slug, if known.
    pub agent: Option<String>,
    /// Diff classification.
    pub status: DiffStatus,
    /// True when file is binary.
    pub binary: bool,
    /// True when contents were redacted.
    pub redacted: bool,
    /// Byte size when disclosed.
    pub size_bytes: Option<u64>,
    /// Leading SHA-256 hex digest prefix when disclosed.
    pub sha256_prefix: Option<String>,
    /// Unified diff hunk, redaction marker, or `None`.
    pub hunk: Option<String>,
    /// Added line count.
    pub lines_added: u64,
    /// Removed line count.
    pub lines_removed: u64,
}

/// Payload for `bak diff --json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DiffData {
    /// Baseline snapshot ref or `None` for empty store.
    pub from: Option<String>,
    /// Target snapshot ref (`live` or snapshot ID).
    pub to: String,
    /// True when emitted with `--stat`.
    pub stat_only: bool,
    /// Applied line bound per file.
    pub max_lines: u32,
    /// True when payload or hunk output was truncated.
    pub truncated: bool,
    /// File diff entries.
    pub files: Vec<FileDiffWire>,
}

/// Phase of a two-phase restore, undo, or import operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RestorePhase {
    /// Read-only preview emitting a one-time `confirm_token`.
    Preview,
    /// Mutating apply completed with a `safety_snapshot_id`.
    Applied,
}

/// Action planned or executed on a single file during restore/undo/import.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RestoreAction {
    /// Overwrite existing file from snapshot/bundle.
    Restore,
    /// Delete file absent from target snapshot.
    Delete,
    /// Create missing file from snapshot/bundle.
    Create,
    /// Skip credential-flagged file.
    SkipCredential,
    /// Leave file unchanged.
    Unchanged,
}

/// Exact 3-key file entry in `bak restore --json` and `bak undo --json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RestoreFileWire {
    /// Canonical relative path.
    pub path: String,
    /// Planned or completed action.
    pub action: RestoreAction,
    /// True when classified as a credential file.
    pub is_credential: bool,
}

/// Exact 9-key payload for `bak restore --json` and `bak undo --json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RestoreData {
    /// Preview or applied phase.
    pub phase: RestorePhase,
    /// Target snapshot ID.
    pub target_snapshot_id: String,
    /// One-time confirmation token (`Some` in preview, `None` in applied).
    pub confirm_token: Option<String>,
    /// Token expiry UTC timestamp (`Some` in preview, `None` in applied).
    pub expires_at: Option<String>,
    /// Safety pre-restore snapshot ID (`None` in preview, `Some` in applied).
    pub safety_snapshot_id: Option<String>,
    /// Number of files restored (`0` in preview).
    pub restored_count: u64,
    /// Number of skipped credential files.
    pub skipped_credential_count: u64,
    /// Affected file entries.
    pub files: Vec<RestoreFileWire>,
    /// Operation-scoped warnings.
    pub warnings: Vec<String>,
}

/// Health check status in `bak doctor --json`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DoctorCheckStatus {
    /// Check passed.
    Pass,
    /// Non-fatal warning.
    Warn,
    /// Failure requiring attention.
    Fail,
    /// Check skipped on this host.
    Skip,
}

/// Single diagnostic check entry in `bak doctor --json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DoctorCheckWire {
    /// Stable check identifier.
    pub id: String,
    /// Outcome status.
    pub status: DoctorCheckStatus,
    /// Contextual diagnostic message.
    pub message: String,
    /// Optional remediation hint.
    pub hint: Option<String>,
}

/// Omarchy exclusion report in `bak doctor --json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OmarchyExclusionsWire {
    /// True when Omarchy layout was detected.
    pub detected: bool,
    /// Number of stock symlinks excluded.
    pub skipped_symlink_count: u64,
    /// True when Omarchy Tier-0 account stores are excluded.
    pub account_store_excluded: bool,
    /// Exclusion rules reported.
    pub rules: Vec<String>,
}

/// Broken symlink entry in `bak doctor --json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BrokenSymlinkWire {
    /// Relative path to dangling symlink.
    pub path: String,
    /// Owning agent slug, if known.
    pub agent: Option<String>,
    /// Human-readable reason.
    pub reason: String,
}

/// Payload for `bak doctor --json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DoctorData {
    /// Overall health indicator.
    pub healthy: bool,
    /// Ordered diagnostic check list.
    pub checks: Vec<DoctorCheckWire>,
    /// True when legacy v1 config was detected read-only.
    pub v1_detected_read_only: bool,
    /// Omarchy exclusion details.
    pub omarchy_exclusions: OmarchyExclusionsWire,
    /// Broken symlinks detected.
    pub broken_symlinks: Vec<BrokenSymlinkWire>,
    /// Credential opt-in flag.
    pub include_credentials: bool,
    /// Timestamp when credentials were enabled, if enabled.
    pub include_credentials_enabled_at: Option<String>,
}

/// Hook configuration snippet emitted by `bak hook install` and `bak init`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HookSnippetWire {
    /// Target agent slug.
    pub agent: String,
    /// Relative config file destination hint.
    pub target_path: String,
    /// Read-only snippet text.
    pub snippet: String,
}

/// Scheduler action reported by `bak init --json`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum InitSchedulerAction {
    /// Scheduler was installed.
    Installed,
    /// Scheduler was already installed.
    AlreadyInstalled,
    /// Scheduler installation was skipped.
    Skipped,
}

/// Payload for `bak init --json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InitData {
    /// True when run in preview mode.
    pub dry_run: bool,
    /// Detected agent slugs.
    pub detected_agents: Vec<String>,
    /// True when snapshot store is ready.
    pub store_ready: bool,
    /// Scheduler installation outcome.
    pub scheduler_action: InitSchedulerAction,
    /// Hook configuration snippets.
    pub hook_snippets: Vec<HookSnippetWire>,
    /// MCP server snippet.
    pub mcp_snippet: String,
    /// Non-fatal warnings.
    pub warnings: Vec<String>,
}

/// Action performed by `bak config`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ConfigAction {
    /// Show all allowlisted settings.
    Show,
    /// Get one allowlisted setting.
    Get,
    /// Set one allowlisted setting.
    Set,
}

/// Allowlisted configuration keys in `bak/v2/config.toml`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConfigKey {
    /// Tier-1 credential capture opt-in (OFF by default).
    IncludeCredentials,
    /// Standard hook debounce window in seconds.
    DebounceSeconds,
    /// Volatile file debounce window in seconds.
    VolatileDebounceSeconds,
    /// Cross-OS symlink handling policy.
    SymlinkPolicy,
}

impl ConfigKey {
    /// Returns the wire/CLI key name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::IncludeCredentials => "include_credentials",
            Self::DebounceSeconds => "debounce_seconds",
            Self::VolatileDebounceSeconds => "volatile_debounce_seconds",
            Self::SymlinkPolicy => "symlink_policy",
        }
    }
}

/// Supported symlink policies in `bak/v2/config.toml`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SymlinkPolicy {
    /// Use platform-default symlink handling.
    PlatformDefault,
    /// Preserve relative symlinks.
    PreserveRelative,
    /// Copy symlink target content instead of linking.
    CopyContent,
    /// Skip symlinks during capture/restore.
    Skip,
}

impl SymlinkPolicy {
    /// Returns the wire/CLI value string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PlatformDefault => "platform-default",
            Self::PreserveRelative => "preserve-relative",
            Self::CopyContent => "copy-content",
            Self::Skip => "skip",
        }
    }
}

/// Payload for `bak config <show|get|set> --json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConfigData {
    /// Config action executed.
    pub action: ConfigAction,
    /// Credential opt-in flag.
    pub include_credentials: bool,
    /// Timestamp when credentials were enabled, if enabled.
    pub include_credentials_enabled_at: Option<String>,
    /// Debounce seconds for normal configs.
    pub debounce_seconds: u64,
    /// Debounce seconds for volatile JSON files.
    pub volatile_debounce_seconds: u64,
    /// Symlink policy.
    pub symlink_policy: SymlinkPolicy,
    /// Single key targeted by `get`/`set`.
    pub key: Option<ConfigKey>,
    /// Value returned/updated by `get`/`set`.
    pub value: Option<String>,
}

/// Action performed by `bak schedule`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ScheduleAction {
    /// Install or update timer.
    Install,
    /// Remove timer.
    Remove,
    /// Query timer status.
    Status,
}

/// Payload for `bak schedule <install|remove|status> --json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScheduleData {
    /// Action executed.
    pub action: ScheduleAction,
    /// Profile slug.
    pub profile: String,
    /// Native OS backend.
    pub backend: SchedulerBackend,
    /// Whether timer is installed.
    pub installed: bool,
    /// Whether timer is enabled, if known.
    pub enabled: Option<bool>,
    /// Cadence in seconds, if known.
    pub interval_seconds: Option<u64>,
}

/// Export mode reported by `bak export --json`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ExportMode {
    /// Encrypted `age` bundle.
    Age,
    /// Plain directory (only when credentials OFF and zero secrets detected).
    PlainDir,
}

/// Payload for `bak export --json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExportData {
    /// Export mode.
    pub mode: ExportMode,
    /// Source snapshot ID.
    pub snapshot_id: String,
    /// True when run with `--dry-run`.
    pub dry_run: bool,
    /// Entry count exported.
    pub entry_count: u64,
    /// Plaintext byte count.
    pub plaintext_bytes: u64,
    /// Ciphertext byte count (`None` for plain-dir/dry-run).
    pub ciphertext_bytes: Option<u64>,
    /// True when credential files were included.
    pub contains_credentials: bool,
    /// Number of skipped credential files.
    pub skipped_credential_count: u64,
    /// Bundle basename emitted for `--to <dir>`.
    pub bundle_filename: Option<String>,
    /// Lowercase 64-hex SHA-256 digest emitted for `--to <dir>`.
    pub bundle_sha256: Option<String>,
    /// Whether the companion `.sha256` sidecar was written.
    pub checksum_file_written: Option<bool>,
}

/// Platform identifier emitted in `bak import --json`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PlatformKind {
    /// Linux.
    Linux,
    /// macOS.
    Macos,
    /// Windows.
    Windows,
}

/// File entry in `bak import --json` (extends restore file with optional `mapped_target`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportFileWire {
    /// Canonical relative path.
    pub path: String,
    /// Planned or applied action.
    pub action: RestoreAction,
    /// True when classified as a credential file.
    pub is_credential: bool,
    /// Optional redacted placeholder target (`{{HOME}}/...`).
    pub mapped_target: Option<String>,
}

/// Payload for `bak import --json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportData {
    /// Preview or applied phase.
    pub phase: RestorePhase,
    /// Target snapshot ID inside bundle.
    pub target_snapshot_id: String,
    /// One-time confirmation token (`Some` in preview).
    pub confirm_token: Option<String>,
    /// Token expiry timestamp (`Some` in preview).
    pub expires_at: Option<String>,
    /// Safety snapshot ID (`Some` in applied).
    pub safety_snapshot_id: Option<String>,
    /// Files restored count.
    pub restored_count: u64,
    /// Skipped credential files count.
    pub skipped_credential_count: u64,
    /// Affected file entries.
    pub files: Vec<ImportFileWire>,
    /// Warnings.
    pub warnings: Vec<String>,
    /// Source OS platform metadata, if provided.
    pub source_platform: Option<PlatformKind>,
    /// Target OS platform metadata, if provided.
    pub target_platform: Option<PlatformKind>,
    /// Optional agent filters applied.
    pub filtered_agents: Option<Vec<String>>,
}

/// Verifies that a JSON object has the exact expected key set (no missing or extra keys).
///
/// # Errors
///
/// Returns [`ClientError::ContractViolation`] if any key is missing or unexpected.
pub fn assert_exact_keys(
    obj: &Map<String, Value>,
    expected: &[&str],
    context: &str,
) -> Result<(), ClientError> {
    for &key in expected {
        if !obj.contains_key(key) {
            return Err(ClientError::ContractViolation {
                detail: format!("{context} missing required key '{key}'"),
            });
        }
    }
    for key in obj.keys() {
        if !expected.contains(&key.as_str()) {
            return Err(ClientError::ContractViolation {
                detail: format!("{context} contained unexpected key '{key}'"),
            });
        }
    }
    Ok(())
}

/// Parses a `wire/v1` envelope and extracts the raw `data` object for command-specific validation.
///
/// Returns `Ok(WireResponse<Value>)` when `ok == true`, or `Err(ClientError::CommandFailed { .. })`
/// when `ok == false`.
///
/// # Errors
///
/// Returns [`ClientError::MalformedJson`] or [`ClientError::ContractViolation`] when the JSON
/// envelope does not match `schemas/v1/envelope.schema.json`.
pub fn parse_envelope_raw(
    raw: &str,
    expected_command: WireCommand,
    exit_code: Option<i32>,
) -> Result<WireResponse<Value>, ClientError> {
    let root: Value = serde_json::from_str(raw).map_err(|err| ClientError::MalformedJson {
        detail: sanitize_single_line(&err.to_string()).to_lowercase(),
    })?;
    let obj = root
        .as_object()
        .ok_or_else(|| ClientError::ContractViolation {
            detail: "envelope must be a json object".to_string(),
        })?;
    assert_exact_keys(obj, &ENVELOPE_KEYS, "envelope")?;

    let version = obj.get("schema_version").and_then(Value::as_u64);
    if version != Some(SCHEMA_VERSION) {
        return Err(ClientError::ContractViolation {
            detail: format!("unsupported schema_version {version:?}, expected {SCHEMA_VERSION}"),
        });
    }

    let command_val = obj
        .get("command")
        .ok_or_else(|| ClientError::ContractViolation {
            detail: "envelope missing command".to_string(),
        })?;
    let command: WireCommand = serde_json::from_value(command_val.clone()).map_err(|_| {
        ClientError::ContractViolation {
            detail: "envelope command is not a known wire/v1 command".to_string(),
        }
    })?;
    if command != expected_command {
        return Err(ClientError::ContractViolation {
            detail: format!(
                "expected command '{}', got '{}'",
                expected_command.as_str(),
                command.as_str()
            ),
        });
    }

    let ok =
        obj.get("ok")
            .and_then(Value::as_bool)
            .ok_or_else(|| ClientError::ContractViolation {
                detail: "envelope ok field must be boolean".to_string(),
            })?;

    let warnings_val = obj
        .get("warnings")
        .and_then(Value::as_array)
        .ok_or_else(|| ClientError::ContractViolation {
            detail: "envelope warnings field must be an array".to_string(),
        })?;
    let mut warnings = Vec::with_capacity(warnings_val.len());
    for item in warnings_val {
        let s = item
            .as_str()
            .ok_or_else(|| ClientError::ContractViolation {
                detail: "envelope warnings entries must be strings".to_string(),
            })?;
        warnings.push(sanitize_display_text(s));
    }

    let data = obj
        .get("data")
        .ok_or_else(|| ClientError::ContractViolation {
            detail: "envelope missing data".to_string(),
        })?;
    let error = obj
        .get("error")
        .ok_or_else(|| ClientError::ContractViolation {
            detail: "envelope missing error".to_string(),
        })?;

    if ok {
        if !error.is_null() {
            return Err(ClientError::ContractViolation {
                detail: "envelope error must be null when ok is true".to_string(),
            });
        }
        if !data.is_object() {
            return Err(ClientError::ContractViolation {
                detail: "envelope data must be an object when ok is true".to_string(),
            });
        }
        Ok(WireResponse {
            command,
            data: data.clone(),
            warnings,
        })
    } else {
        if !data.is_null() {
            return Err(ClientError::ContractViolation {
                detail: "envelope data must be null when ok is false".to_string(),
            });
        }
        Err(parse_envelope_error(error, exit_code))
    }
}

fn parse_envelope_error(error: &Value, exit_code: Option<i32>) -> ClientError {
    let Some(err_obj) = error.as_object() else {
        return ClientError::ContractViolation {
            detail: "envelope error must be an object when ok is false".to_string(),
        };
    };
    if let Err(err) = assert_exact_keys(err_obj, &ERROR_KEYS, "error") {
        return err;
    }
    let Ok(parsed) = serde_json::from_value::<WireError>(error.clone()) else {
        return ClientError::ContractViolation {
            detail: "envelope error failed schema validation".to_string(),
        };
    };
    if parsed.message.is_empty() {
        return ClientError::ContractViolation {
            detail: "envelope error message must be non-empty".to_string(),
        };
    }
    ClientError::CommandFailed {
        exit_code,
        code: parsed.code,
        message: sanitize_display_text(&parsed.message),
        retryable: parsed.retryable,
        hint: parsed.hint.map(|h| sanitize_display_text(&h)),
    }
}

/// Parses a `wire/v1` response whose payload uses standard `deny_unknown_fields` deserialization.
///
/// # Errors
///
/// Returns [`ClientError`] on malformed JSON, contract violations, or `ok: false` error envelopes.
pub fn parse_envelope<T: DeserializeOwned>(
    raw: &str,
    expected_command: WireCommand,
    exit_code: Option<i32>,
) -> Result<WireResponse<T>, ClientError> {
    let env = parse_envelope_raw(raw, expected_command, exit_code)?;
    let data: T =
        serde_json::from_value(env.data).map_err(|err| ClientError::ContractViolation {
            detail: format!(
                "{} data failed schema validation: {}",
                expected_command.as_str(),
                sanitize_single_line(&err.to_string()).to_lowercase()
            ),
        })?;
    Ok(WireResponse {
        command: env.command,
        data,
        warnings: env.warnings,
    })
}

/// Parses and strictly validates a `bak restore --json` or `bak undo --json` response.
///
/// Enforces exact 9 keys on `RestoreData`, exact 3 keys on every `RestoreFileWire`,
/// snapshot/token regex formats, and preview/applied phase invariants.
///
/// # Errors
///
/// Returns [`ClientError`] if any key is missing/extra, invariants fail, or `ok == false`.
pub fn parse_restore_envelope(
    raw: &str,
    expected_command: WireCommand,
    exit_code: Option<i32>,
) -> Result<WireResponse<RestoreData>, ClientError> {
    let env = parse_envelope_raw(raw, expected_command, exit_code)?;
    let obj = env
        .data
        .as_object()
        .ok_or_else(|| ClientError::ContractViolation {
            detail: "restore data must be a json object".to_string(),
        })?;
    assert_exact_keys(obj, &RESTORE_DATA_KEYS, "restore.data")?;

    let files = obj.get("files").and_then(Value::as_array).ok_or_else(|| {
        ClientError::ContractViolation {
            detail: "restore.data.files must be an array".to_string(),
        }
    })?;
    for (ix, file) in files.iter().enumerate() {
        let file_obj = file
            .as_object()
            .ok_or_else(|| ClientError::ContractViolation {
                detail: format!("restore.data.files[{ix}] must be a json object"),
            })?;
        assert_exact_keys(file_obj, &RESTORE_FILE_KEYS, "restore.data.files[]")?;
    }

    let data: RestoreData =
        serde_json::from_value(env.data).map_err(|err| ClientError::ContractViolation {
            detail: format!(
                "restore data failed schema validation: {}",
                sanitize_single_line(&err.to_string()).to_lowercase()
            ),
        })?;

    validate_restore_invariants(&data)?;

    Ok(WireResponse {
        command: env.command,
        data,
        warnings: env.warnings,
    })
}

/// Parses and validates `bak status --json`, including credential timestamp consistency.
///
/// # Errors
///
/// Returns [`ClientError`] on schema violation or command error.
pub fn parse_status_envelope(
    raw: &str,
    exit_code: Option<i32>,
) -> Result<WireResponse<StatusData>, ClientError> {
    let resp: WireResponse<StatusData> = parse_envelope(raw, WireCommand::Status, exit_code)?;
    if let Some(last) = &resp.data.last_snapshot {
        ensure_snapshot_id(&last.id, "status.last_snapshot.id")?;
        ensure_timestamp(&last.created_at, "status.last_snapshot.created_at")?;
    }
    ensure_cred_timestamp_pair(
        resp.data.security.include_credentials,
        resp.data.security.include_credentials_enabled_at.as_deref(),
        "status.security",
    )?;
    Ok(resp)
}

/// Parses and validates `bak diff --json`, guaranteeing redacted entries never expose raw hunks.
///
/// # Errors
///
/// Returns [`ClientError`] if redacted invariants fail or envelope is invalid.
pub fn parse_diff_envelope(
    raw: &str,
    exit_code: Option<i32>,
) -> Result<WireResponse<DiffData>, ClientError> {
    let resp: WireResponse<DiffData> = parse_envelope(raw, WireCommand::Diff, exit_code)?;
    for file in &resp.data.files {
        if file.status == DiffStatus::SkippedCredential && !file.redacted {
            return Err(ClientError::ContractViolation {
                detail: "skipped_credential diff entry must have redacted=true".to_string(),
            });
        }
        if file.redacted
            && let Some(hunk) = &file.hunk
            && !REDACTED_MARKERS.contains(&hunk.as_str())
        {
            return Err(ClientError::ContractViolation {
                detail: "redacted diff entry contained non-marker hunk text".to_string(),
            });
        }
    }
    Ok(resp)
}

/// Parses and validates `bak snap --json`.
///
/// # Errors
///
/// Returns [`ClientError`] if `created == true` without a valid `snapshot_id`.
pub fn parse_snap_envelope(
    raw: &str,
    exit_code: Option<i32>,
) -> Result<WireResponse<SnapData>, ClientError> {
    let resp: WireResponse<SnapData> = parse_envelope(raw, WireCommand::Snap, exit_code)?;
    if resp.data.created && resp.data.snapshot_id.is_none() {
        return Err(ClientError::ContractViolation {
            detail: "snap response with created=true must include snapshot_id".to_string(),
        });
    }
    if let Some(id) = &resp.data.snapshot_id {
        ensure_snapshot_id(id, "snap.snapshot_id")?;
    }
    Ok(resp)
}

/// Parses and validates `bak list --json`.
///
/// # Errors
///
/// Returns [`ClientError`] if pagination bounds or snapshot IDs are invalid.
pub fn parse_list_envelope(
    raw: &str,
    exit_code: Option<i32>,
) -> Result<WireResponse<ListData>, ClientError> {
    let resp: WireResponse<ListData> = parse_envelope(raw, WireCommand::List, exit_code)?;
    if resp.data.limit == 0 || resp.data.limit > 200 || resp.data.snapshots.len() > 200 {
        return Err(ClientError::ContractViolation {
            detail: "list response exceeded wire/v1 page bounds".to_string(),
        });
    }
    for snap in &resp.data.snapshots {
        ensure_snapshot_id(&snap.id, "list.snapshots[].id")?;
        ensure_timestamp(&snap.created_at, "list.snapshots[].created_at")?;
    }
    Ok(resp)
}

/// Parses and validates `bak doctor --json`.
///
/// # Errors
///
/// Returns [`ClientError`] if checks are empty or credential timestamps mismatch.
pub fn parse_doctor_envelope(
    raw: &str,
    exit_code: Option<i32>,
) -> Result<WireResponse<DoctorData>, ClientError> {
    let resp: WireResponse<DoctorData> = parse_envelope(raw, WireCommand::Doctor, exit_code)?;
    if resp.data.checks.is_empty() {
        return Err(ClientError::ContractViolation {
            detail: "doctor response must include at least one check".to_string(),
        });
    }
    ensure_cred_timestamp_pair(
        resp.data.include_credentials,
        resp.data.include_credentials_enabled_at.as_deref(),
        "doctor",
    )?;
    Ok(resp)
}

/// Parses and validates `bak import --json`.
///
/// # Errors
///
/// Returns [`ClientError`] if phase/token invariants fail.
pub fn parse_import_envelope(
    raw: &str,
    exit_code: Option<i32>,
) -> Result<WireResponse<ImportData>, ClientError> {
    let resp: WireResponse<ImportData> = parse_envelope(raw, WireCommand::Import, exit_code)?;
    validate_phase_invariants(
        resp.data.phase,
        &resp.data.target_snapshot_id,
        resp.data.confirm_token.as_deref(),
        resp.data.expires_at.as_deref(),
        resp.data.safety_snapshot_id.as_deref(),
        resp.data.restored_count,
        "import",
    )?;
    Ok(resp)
}

fn validate_restore_invariants(data: &RestoreData) -> Result<(), ClientError> {
    validate_phase_invariants(
        data.phase,
        &data.target_snapshot_id,
        data.confirm_token.as_deref(),
        data.expires_at.as_deref(),
        data.safety_snapshot_id.as_deref(),
        data.restored_count,
        "restore",
    )
}

fn validate_phase_invariants(
    phase: RestorePhase,
    target_snapshot_id: &str,
    confirm_token: Option<&str>,
    expires_at: Option<&str>,
    safety_snapshot_id: Option<&str>,
    restored_count: u64,
    ctx: &str,
) -> Result<(), ClientError> {
    ensure_snapshot_id(target_snapshot_id, &format!("{ctx}.target_snapshot_id"))?;
    match phase {
        RestorePhase::Preview => {
            let token = confirm_token.ok_or_else(|| ClientError::ContractViolation {
                detail: format!("{ctx} preview missing confirm_token"),
            })?;
            if !is_valid_confirm_token(token) {
                return Err(ClientError::ContractViolation {
                    detail: format!("{ctx} preview confirm_token has invalid format"),
                });
            }
            let expires = expires_at.ok_or_else(|| ClientError::ContractViolation {
                detail: format!("{ctx} preview missing expires_at"),
            })?;
            ensure_timestamp(expires, &format!("{ctx}.expires_at"))?;
            if safety_snapshot_id.is_some() {
                return Err(ClientError::ContractViolation {
                    detail: format!("{ctx} preview must have null safety_snapshot_id"),
                });
            }
            if restored_count != 0 {
                return Err(ClientError::ContractViolation {
                    detail: format!("{ctx} preview must have restored_count == 0"),
                });
            }
        }
        RestorePhase::Applied => {
            if confirm_token.is_some() || expires_at.is_some() {
                return Err(ClientError::ContractViolation {
                    detail: format!("{ctx} applied must have null confirm_token and expires_at"),
                });
            }
            let safety = safety_snapshot_id.ok_or_else(|| ClientError::ContractViolation {
                detail: format!("{ctx} applied missing safety_snapshot_id"),
            })?;
            ensure_snapshot_id(safety, &format!("{ctx}.safety_snapshot_id"))?;
        }
    }
    Ok(())
}

fn ensure_snapshot_id(id: &str, ctx: &str) -> Result<(), ClientError> {
    if is_valid_snapshot_id(id) {
        Ok(())
    } else {
        Err(ClientError::ContractViolation {
            detail: format!("{ctx} is not a valid snapshot id"),
        })
    }
}

fn ensure_timestamp(ts: &str, ctx: &str) -> Result<(), ClientError> {
    if is_valid_utc_timestamp(ts) {
        Ok(())
    } else {
        Err(ClientError::ContractViolation {
            detail: format!("{ctx} is not a valid utc timestamp"),
        })
    }
}

fn ensure_cred_timestamp_pair(
    include_credentials: bool,
    enabled_at: Option<&str>,
    ctx: &str,
) -> Result<(), ClientError> {
    match (include_credentials, enabled_at) {
        (false, None) => Ok(()),
        (true, Some(ts)) => ensure_timestamp(ts, &format!("{ctx}.include_credentials_enabled_at")),
        (false, Some(_)) => Err(ClientError::ContractViolation {
            detail: format!(
                "{ctx} must have null include_credentials_enabled_at when include_credentials is false"
            ),
        }),
        (true, None) => Err(ClientError::ContractViolation {
            detail: format!(
                "{ctx} must include include_credentials_enabled_at when include_credentials is true"
            ),
        }),
    }
}
