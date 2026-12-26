//! Pure, validated `argv` builders for `bak --json` subcommands.

use std::time::Duration;

use zeroize::Zeroizing;

use crate::error::ClientError;
use crate::validate::{
    validate_agent_slug, validate_confirm_token, validate_cursor, validate_fs_path_arg,
    validate_label, validate_list_limit, validate_max_lines, validate_profile_slug,
    validate_recipient, validate_relative_path, validate_snapshot_id, validate_snapshot_ref,
};
use crate::wire::{ConfigKey, SnapshotReason, SymlinkPolicy, WireCommand};

/// Default timeout for fast local `bak` operations.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);

/// Extended timeout for encrypted bundle export/import operations.
pub const BUNDLE_TIMEOUT: Duration = Duration::from_secs(120);

/// Supported cadence values for `bak schedule install` and `bak init`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ScheduleInterval {
    /// Every 5 minutes.
    FiveMinutes,
    /// Every 15 minutes.
    #[default]
    FifteenMinutes,
    /// Every 30 minutes.
    ThirtyMinutes,
    /// Every hour.
    OneHour,
}

impl ScheduleInterval {
    /// Returns the CLI string expected by `--interval=`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::FiveMinutes => "5m",
            Self::FifteenMinutes => "15m",
            Self::ThirtyMinutes => "30m",
            Self::OneHour => "1h",
        }
    }
}

/// Typed value updates permitted for allowlisted `bak config set` keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigValueUpdate {
    /// Toggle `include_credentials`.
    IncludeCredentials(bool),
    /// Update `debounce_seconds`.
    DebounceSeconds(u64),
    /// Update `volatile_debounce_seconds`.
    VolatileDebounceSeconds(u64),
    /// Update `symlink_policy`.
    SymlinkPolicy(SymlinkPolicy),
}

impl ConfigValueUpdate {
    /// Returns the allowlisted configuration key.
    #[must_use]
    pub const fn key(self) -> ConfigKey {
        match self {
            Self::IncludeCredentials(_) => ConfigKey::IncludeCredentials,
            Self::DebounceSeconds(_) => ConfigKey::DebounceSeconds,
            Self::VolatileDebounceSeconds(_) => ConfigKey::VolatileDebounceSeconds,
            Self::SymlinkPolicy(_) => ConfigKey::SymlinkPolicy,
        }
    }

    /// Returns the canonical CLI string representation for the value.
    #[must_use]
    pub fn to_cli_value(self) -> String {
        match self {
            Self::IncludeCredentials(v) => v.to_string(),
            Self::DebounceSeconds(v) | Self::VolatileDebounceSeconds(v) => v.to_string(),
            Self::SymlinkPolicy(p) => p.as_str().to_string(),
        }
    }
}

/// Encryption authentication material for `bak export`.
///
/// Passphrases are held in [`Zeroizing`] buffers and written strictly to `stdin`.
#[derive(Debug)]
pub enum ExportAuth {
    /// Hybrid post-quantum or standard `age` public recipient.
    Recipient(String),
    /// Passphrase sent strictly over `stdin` (`--passphrase-stdin`).
    PassphraseStdin(Zeroizing<String>),
}

/// Request parameters for `bak export --to=<dir> --json`.
#[derive(Debug)]
pub struct ExportRequest {
    /// Destination directory for the immutable timestamped bundle and `.sha256` sidecar.
    pub to_dir: String,
    /// Mandatory encryption authentication.
    pub auth: ExportAuth,
    /// Explicitly include Tier-1 credential files (requires `confirm_credentials = true`).
    pub include_credentials: bool,
    /// Secondary explicit confirmation flag required with `include_credentials`.
    pub confirm_credentials: bool,
    /// Run policy checks without writing output.
    pub dry_run: bool,
}

/// Decryption authentication material for `bak import`.
///
/// Passphrases are held in [`Zeroizing`] buffers and written strictly to `stdin`.
#[derive(Debug)]
pub enum ImportAuth {
    /// Path to an `age` private identity file.
    IdentityFile(String),
    /// Passphrase sent strictly over `stdin` (`--passphrase-stdin`).
    PassphraseStdin(Zeroizing<String>),
}

/// Request parameters for `bak import --json`.
#[derive(Debug)]
pub struct ImportRequest {
    /// Path to the `.bakbundle.age` file.
    pub bundle_path: String,
    /// Mandatory decryption authentication.
    pub auth: ImportAuth,
    /// Optional agent slug filters.
    pub agents: Vec<String>,
    /// Explicitly allow credential-flagged entries from the bundle.
    pub include_credentials: bool,
}

/// Validated argv specification ready to pass to a [`crate::runner::CommandRunner`].
#[derive(Debug)]
pub struct CommandSpec {
    /// Explicit argv tokens (`shell: false`).
    pub args: Vec<String>,
    /// Optional stdin payload (zeroized on drop).
    pub stdin: Option<Zeroizing<Vec<u8>>>,
    /// Execution timeout.
    pub timeout: Duration,
    /// Expected `envelope.command` value.
    pub expected_command: WireCommand,
}

/// Builds argv for `bak status --json`.
#[must_use]
pub fn build_status() -> CommandSpec {
    CommandSpec {
        args: vec!["status".into(), "--json".into()],
        stdin: None,
        timeout: DEFAULT_TIMEOUT,
        expected_command: WireCommand::Status,
    }
}

/// Builds argv for `bak list`.
///
/// # Errors
///
/// Returns [`ClientError::InvalidArgument`] if `limit`, `cursor`, or `agent` is invalid.
pub fn build_list(
    limit: u32,
    cursor: Option<&str>,
    agent: Option<&str>,
) -> Result<CommandSpec, ClientError> {
    validate_list_limit(limit)?;
    let mut args = vec![
        "list".to_string(),
        format!("--limit={limit}"),
        "--json".to_string(),
    ];
    if let Some(cur) = cursor {
        validate_cursor(cur)?;
        args.push(format!("--cursor={cur}"));
    }
    if let Some(slug) = agent {
        validate_agent_slug(slug)?;
        args.push(format!("--agent={slug}"));
    }
    Ok(CommandSpec {
        args,
        stdin: None,
        timeout: DEFAULT_TIMEOUT,
        expected_command: WireCommand::List,
    })
}

/// Builds argv for `bak diff` with forced redaction (never passes `--show-secrets`).
///
/// # Errors
///
/// Returns [`ClientError::InvalidArgument`] if any reference, path, or line bound is invalid.
pub fn build_diff(
    from: Option<&str>,
    to: Option<&str>,
    path: Option<&str>,
    stat_only: bool,
    max_lines: u32,
) -> Result<CommandSpec, ClientError> {
    validate_max_lines(max_lines)?;
    let mut args = vec![
        "diff".to_string(),
        format!("--max-lines={max_lines}"),
        "--json".to_string(),
    ];
    if stat_only {
        args.push("--stat".to_string());
    }
    if let Some(rel) = path {
        validate_relative_path(rel)?;
        args.push(format!("--path={rel}"));
    }
    if let Some(from_ref) = from {
        validate_snapshot_ref(from_ref)?;
        args.push("--".to_string());
        args.push(from_ref.to_string());
        if let Some(to_ref) = to {
            validate_snapshot_ref(to_ref)?;
            args.push(to_ref.to_string());
        }
    } else if to.is_some() {
        return Err(ClientError::InvalidArgument {
            field: "from",
            reason: "from snapshot ref is required when specifying to",
        });
    }
    Ok(CommandSpec {
        args,
        stdin: None,
        timeout: DEFAULT_TIMEOUT,
        expected_command: WireCommand::Diff,
    })
}

/// Builds argv for `bak snap`.
///
/// # Errors
///
/// Returns [`ClientError::InvalidArgument`] if `label` fails validation.
pub fn build_snap(
    label: Option<&str>,
    reason: SnapshotReason,
    if_changed: bool,
) -> Result<CommandSpec, ClientError> {
    let mut args = vec![
        "snap".to_string(),
        format!("--reason={}", reason.as_str()),
        "--json".to_string(),
    ];
    if let Some(lbl) = label {
        validate_label(lbl)?;
        args.push(format!("--label={lbl}"));
    }
    if if_changed {
        args.push("--if-changed".to_string());
    }
    Ok(CommandSpec {
        args,
        stdin: None,
        timeout: DEFAULT_TIMEOUT,
        expected_command: WireCommand::Snap,
    })
}

/// Builds argv for `bak restore --dry-run`.
///
/// # Errors
///
/// Returns [`ClientError::InvalidArgument`] if `snapshot_id` or any path fails validation.
pub fn build_restore_preview(
    snapshot_id: Option<&str>,
    paths: &[String],
) -> Result<CommandSpec, ClientError> {
    build_restore_inner(snapshot_id, paths, None)
}

/// Builds argv for `bak restore --confirm-token=<token>`.
///
/// # Errors
///
/// Returns [`ClientError::InvalidArgument`] if `snapshot_id`, any path, or `confirm_token` is invalid.
pub fn build_restore_apply(
    snapshot_id: Option<&str>,
    paths: &[String],
    confirm_token: &str,
) -> Result<CommandSpec, ClientError> {
    validate_confirm_token(confirm_token)?;
    build_restore_inner(snapshot_id, paths, Some(confirm_token))
}

fn build_restore_inner(
    snapshot_id: Option<&str>,
    paths: &[String],
    confirm_token: Option<&str>,
) -> Result<CommandSpec, ClientError> {
    let mut args = vec!["restore".to_string(), "--json".to_string()];
    if let Some(tok) = confirm_token {
        args.push(format!("--confirm-token={tok}"));
    } else {
        args.push("--dry-run".to_string());
    }
    for rel in paths {
        validate_relative_path(rel)?;
        args.push(format!("--path={rel}"));
    }
    if let Some(id) = snapshot_id {
        validate_snapshot_id(id)?;
        args.push("--".to_string());
        args.push(id.to_string());
    }
    Ok(CommandSpec {
        args,
        stdin: None,
        timeout: DEFAULT_TIMEOUT,
        expected_command: WireCommand::Restore,
    })
}

/// Builds argv for `bak undo --dry-run --json`.
#[must_use]
pub fn build_undo_preview() -> CommandSpec {
    CommandSpec {
        args: vec!["undo".into(), "--dry-run".into(), "--json".into()],
        stdin: None,
        timeout: DEFAULT_TIMEOUT,
        expected_command: WireCommand::Undo,
    }
}

/// Builds argv for `bak undo --confirm-token=<token> --json`.
///
/// # Errors
///
/// Returns [`ClientError::InvalidArgument`] if `confirm_token` fails validation.
pub fn build_undo_apply(confirm_token: &str) -> Result<CommandSpec, ClientError> {
    validate_confirm_token(confirm_token)?;
    Ok(CommandSpec {
        args: vec![
            "undo".into(),
            format!("--confirm-token={confirm_token}"),
            "--json".into(),
        ],
        stdin: None,
        timeout: DEFAULT_TIMEOUT,
        expected_command: WireCommand::Undo,
    })
}

/// Builds argv for `bak doctor --json`.
#[must_use]
pub fn build_doctor() -> CommandSpec {
    CommandSpec {
        args: vec!["doctor".into(), "--json".into()],
        stdin: None,
        timeout: DEFAULT_TIMEOUT,
        expected_command: WireCommand::Doctor,
    }
}

/// Builds argv for `bak init`.
///
/// # Errors
///
/// Returns [`ClientError::InvalidArgument`] if `slug` is invalid or both `dry_run` and `yes` are true.
pub fn build_init(
    dry_run: bool,
    yes: bool,
    interval: ScheduleInterval,
    slug: &str,
) -> Result<CommandSpec, ClientError> {
    if dry_run && yes {
        return Err(ClientError::InvalidArgument {
            field: "init",
            reason: "cannot combine dry_run and yes",
        });
    }
    validate_profile_slug(slug)?;
    let mut args = vec![
        "init".to_string(),
        format!("--interval={}", interval.as_str()),
        format!("--slug={slug}"),
        "--json".to_string(),
    ];
    if dry_run {
        args.push("--dry-run".to_string());
    }
    if yes {
        args.push("--yes".to_string());
    }
    Ok(CommandSpec {
        args,
        stdin: None,
        timeout: DEFAULT_TIMEOUT,
        expected_command: WireCommand::Init,
    })
}

/// Builds argv for `bak config show --json`.
#[must_use]
pub fn build_config_show() -> CommandSpec {
    CommandSpec {
        args: vec!["config".into(), "show".into(), "--json".into()],
        stdin: None,
        timeout: DEFAULT_TIMEOUT,
        expected_command: WireCommand::Config,
    }
}

/// Builds argv for `bak config get <key> --json`.
#[must_use]
pub fn build_config_get(key: ConfigKey) -> CommandSpec {
    CommandSpec {
        args: vec![
            "config".into(),
            "get".into(),
            "--json".into(),
            key.as_str().into(),
        ],
        stdin: None,
        timeout: DEFAULT_TIMEOUT,
        expected_command: WireCommand::Config,
    }
}

/// Builds argv for `bak config set <key> <value> --json`.
#[must_use]
pub fn build_config_set(update: ConfigValueUpdate) -> CommandSpec {
    CommandSpec {
        args: vec![
            "config".into(),
            "set".into(),
            "--json".into(),
            update.key().as_str().into(),
            update.to_cli_value(),
        ],
        stdin: None,
        timeout: DEFAULT_TIMEOUT,
        expected_command: WireCommand::Config,
    }
}

/// Builds argv for `bak schedule status --profile=<slug> --json`.
///
/// # Errors
///
/// Returns [`ClientError::InvalidArgument`] if `profile` is invalid.
pub fn build_schedule_status(profile: &str) -> Result<CommandSpec, ClientError> {
    validate_profile_slug(profile)?;
    Ok(CommandSpec {
        args: vec![
            "schedule".into(),
            "status".into(),
            format!("--profile={profile}"),
            "--json".into(),
        ],
        stdin: None,
        timeout: DEFAULT_TIMEOUT,
        expected_command: WireCommand::Schedule,
    })
}

/// Builds argv for `bak schedule install --interval=<interval> --profile=<slug> --json`.
///
/// # Errors
///
/// Returns [`ClientError::InvalidArgument`] if `profile` is invalid.
pub fn build_schedule_install(
    interval: ScheduleInterval,
    profile: &str,
) -> Result<CommandSpec, ClientError> {
    validate_profile_slug(profile)?;
    Ok(CommandSpec {
        args: vec![
            "schedule".into(),
            "install".into(),
            format!("--interval={}", interval.as_str()),
            format!("--profile={profile}"),
            "--json".into(),
        ],
        stdin: None,
        timeout: DEFAULT_TIMEOUT,
        expected_command: WireCommand::Schedule,
    })
}

/// Builds argv for `bak schedule remove --profile=<slug> --json`.
///
/// # Errors
///
/// Returns [`ClientError::InvalidArgument`] if `profile` is invalid.
pub fn build_schedule_remove(profile: &str) -> Result<CommandSpec, ClientError> {
    validate_profile_slug(profile)?;
    Ok(CommandSpec {
        args: vec![
            "schedule".into(),
            "remove".into(),
            format!("--profile={profile}"),
            "--json".into(),
        ],
        stdin: None,
        timeout: DEFAULT_TIMEOUT,
        expected_command: WireCommand::Schedule,
    })
}

/// Builds argv for encrypted `bak export --to=<dir> --json`.
///
/// Never places passphrases on argv; writes them strictly via `stdin`.
///
/// # Errors
///
/// Returns [`ClientError::InvalidArgument`] if paths, recipients, passphrases, or credential flags are invalid.
pub fn build_export(request: &ExportRequest) -> Result<CommandSpec, ClientError> {
    validate_fs_path_arg(&request.to_dir, "to")?;
    if request.include_credentials && !request.confirm_credentials {
        return Err(ClientError::InvalidArgument {
            field: "confirm_credentials",
            reason: "secondary confirmation is required when include_credentials is enabled",
        });
    }
    let mut args = vec![
        "export".to_string(),
        format!("--to={}", request.to_dir),
        "--json".to_string(),
    ];
    let stdin = match &request.auth {
        ExportAuth::Recipient(recipient) => {
            validate_recipient(recipient)?;
            args.push(format!("--recipient={recipient}"));
            None
        }
        ExportAuth::PassphraseStdin(passphrase) => {
            if passphrase.is_empty() {
                return Err(ClientError::InvalidArgument {
                    field: "passphrase",
                    reason: "must not be empty",
                });
            }
            args.push("--passphrase-stdin".to_string());
            let mut bytes = passphrase.as_bytes().to_vec();
            bytes.push(b'\n');
            Some(Zeroizing::new(bytes))
        }
    };
    if request.include_credentials {
        args.push("--include-credentials".to_string());
        args.push("--confirm-credentials".to_string());
    }
    if request.dry_run {
        args.push("--dry-run".to_string());
    }
    Ok(CommandSpec {
        args,
        stdin,
        timeout: BUNDLE_TIMEOUT,
        expected_command: WireCommand::Export,
    })
}

/// Builds argv for `bak import --dry-run` or `bak import --confirm-token=<token>`.
///
/// Never places passphrases on argv; writes them strictly via `stdin`.
///
/// # Errors
///
/// Returns [`ClientError::InvalidArgument`] if paths, agent slugs, passphrase, or token fail validation.
pub fn build_import(
    request: &ImportRequest,
    confirm_token: Option<&str>,
) -> Result<CommandSpec, ClientError> {
    validate_fs_path_arg(&request.bundle_path, "bundle_path")?;
    let mut args = vec!["import".to_string(), "--json".to_string()];
    let stdin = match &request.auth {
        ImportAuth::IdentityFile(identity) => {
            validate_fs_path_arg(identity, "identity")?;
            args.push(format!("--identity={identity}"));
            None
        }
        ImportAuth::PassphraseStdin(passphrase) => {
            if passphrase.is_empty() {
                return Err(ClientError::InvalidArgument {
                    field: "passphrase",
                    reason: "must not be empty",
                });
            }
            args.push("--passphrase-stdin".to_string());
            let mut bytes = passphrase.as_bytes().to_vec();
            bytes.push(b'\n');
            Some(Zeroizing::new(bytes))
        }
    };
    for agent in &request.agents {
        validate_agent_slug(agent)?;
        args.push(format!("--agent={agent}"));
    }
    if request.include_credentials {
        args.push("--include-credentials".to_string());
    }
    if let Some(tok) = confirm_token {
        validate_confirm_token(tok)?;
        args.push(format!("--confirm-token={tok}"));
    } else {
        args.push("--dry-run".to_string());
    }
    args.push("--".to_string());
    args.push(request.bundle_path.clone());
    Ok(CommandSpec {
        args,
        stdin,
        timeout: BUNDLE_TIMEOUT,
        expected_command: WireCommand::Import,
    })
}
