//! High-level typed `wire/v1` client facade over a [`CommandRunner`].

use std::path::{Path, PathBuf};

use crate::commands::{
    CommandSpec, ConfigValueUpdate, ExportRequest, ImportRequest, ScheduleInterval,
    build_config_get, build_config_set, build_config_show, build_diff, build_doctor, build_export,
    build_import, build_init, build_list, build_restore_apply, build_restore_preview,
    build_schedule_install, build_schedule_remove, build_schedule_status, build_snap, build_status,
    build_undo_apply, build_undo_preview,
};
use crate::error::ClientError;
use crate::runner::{
    CommandOutput, CommandRequest, CommandRunner, MAX_STDERR_BYTES, MAX_STDOUT_BYTES,
};
use crate::validate::{sanitize_single_line, validate_binary_path};
use crate::wire::{
    ConfigData, ConfigKey, DiffData, DoctorData, ExportData, ImportData, InitData, ListData,
    RestoreData, ScheduleData, SnapData, SnapshotReason, StatusData, WireCommand, WireResponse,
    parse_diff_envelope, parse_doctor_envelope, parse_envelope, parse_import_envelope,
    parse_list_envelope, parse_restore_envelope, parse_snap_envelope, parse_status_envelope,
};

/// Typed client invoking `bak --json` exclusively through a [`CommandRunner`].
#[derive(Debug, Clone)]
pub struct BakClient<R: CommandRunner> {
    binary_path: PathBuf,
    runner: R,
}

impl<R: CommandRunner> BakClient<R> {
    /// Creates a client using the validated machine-local `bak` executable path.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError::InvalidBinaryPath`] if `binary_path` fails validation.
    pub fn new(binary_path: impl Into<String>, runner: R) -> Result<Self, ClientError> {
        let raw = binary_path.into();
        validate_binary_path(&raw)?;
        Ok(Self {
            binary_path: PathBuf::from(raw),
            runner,
        })
    }

    /// Returns the configured binary path.
    #[must_use]
    pub fn binary_path(&self) -> &Path {
        &self.binary_path
    }

    /// Queries `bak status --json`.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError`] on subprocess, contract, or command failure.
    pub fn status(&self) -> Result<WireResponse<StatusData>, ClientError> {
        let out = self.execute(build_status())?;
        parse_status_envelope(&out.stdout, out.exit_code)
    }

    /// Queries `bak list --json` with bounded pagination.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError`] on invalid arguments, subprocess, contract, or command failure.
    pub fn list(
        &self,
        limit: u32,
        cursor: Option<&str>,
        agent: Option<&str>,
    ) -> Result<WireResponse<ListData>, ClientError> {
        let out = self.execute(build_list(limit, cursor, agent)?)?;
        parse_list_envelope(&out.stdout, out.exit_code)
    }

    /// Queries `bak diff --json` with forced redaction (never passes `--show-secrets`).
    ///
    /// # Errors
    ///
    /// Returns [`ClientError`] on invalid arguments, subprocess, contract, or command failure.
    pub fn diff(
        &self,
        from: Option<&str>,
        to: Option<&str>,
        path: Option<&str>,
        stat_only: bool,
        max_lines: u32,
    ) -> Result<WireResponse<DiffData>, ClientError> {
        let out = self.execute(build_diff(from, to, path, stat_only, max_lines)?)?;
        parse_diff_envelope(&out.stdout, out.exit_code)
    }

    /// Runs `bak snap --json`.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError`] on invalid arguments, subprocess, contract, or command failure.
    pub fn snap(
        &self,
        label: Option<&str>,
        reason: SnapshotReason,
        if_changed: bool,
    ) -> Result<WireResponse<SnapData>, ClientError> {
        let out = self.execute(build_snap(label, reason, if_changed)?)?;
        parse_snap_envelope(&out.stdout, out.exit_code)
    }

    /// Runs `bak restore --dry-run --json` and returns a preview token.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError`] on invalid arguments, subprocess, contract, or command failure.
    pub fn restore_preview(
        &self,
        snapshot_id: Option<&str>,
        paths: &[String],
    ) -> Result<WireResponse<RestoreData>, ClientError> {
        let out = self.execute(build_restore_preview(snapshot_id, paths)?)?;
        parse_restore_envelope(&out.stdout, WireCommand::Restore, out.exit_code)
    }

    /// Runs `bak restore --confirm-token=<token> --json`.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError`] on invalid arguments, expired/conflicted token, or failure.
    pub fn restore_apply(
        &self,
        snapshot_id: Option<&str>,
        paths: &[String],
        confirm_token: &str,
    ) -> Result<WireResponse<RestoreData>, ClientError> {
        let out = self.execute(build_restore_apply(snapshot_id, paths, confirm_token)?)?;
        parse_restore_envelope(&out.stdout, WireCommand::Restore, out.exit_code)
    }

    /// Runs `bak undo --dry-run --json`.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError`] on subprocess, contract, or command failure.
    pub fn undo_preview(&self) -> Result<WireResponse<RestoreData>, ClientError> {
        let out = self.execute(build_undo_preview())?;
        parse_restore_envelope(&out.stdout, WireCommand::Undo, out.exit_code)
    }

    /// Runs `bak undo --confirm-token=<token> --json`.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError`] on invalid token, drift conflict, or failure.
    pub fn undo_apply(
        &self,
        confirm_token: &str,
    ) -> Result<WireResponse<RestoreData>, ClientError> {
        let out = self.execute(build_undo_apply(confirm_token)?)?;
        parse_restore_envelope(&out.stdout, WireCommand::Undo, out.exit_code)
    }

    /// Runs read-only `bak doctor --json`.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError`] on subprocess, contract, or command failure.
    pub fn doctor(&self) -> Result<WireResponse<DoctorData>, ClientError> {
        let out = self.execute(build_doctor())?;
        parse_doctor_envelope(&out.stdout, out.exit_code)
    }

    /// Runs `bak init --json`.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError`] on invalid arguments, subprocess, contract, or command failure.
    pub fn init(
        &self,
        dry_run: bool,
        yes: bool,
        interval: ScheduleInterval,
        slug: &str,
    ) -> Result<WireResponse<InitData>, ClientError> {
        let out = self.execute(build_init(dry_run, yes, interval, slug)?)?;
        parse_envelope(&out.stdout, WireCommand::Init, out.exit_code)
    }

    /// Runs read-only `bak config show --json`.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError`] on subprocess, contract, or command failure.
    pub fn config_show(&self) -> Result<WireResponse<ConfigData>, ClientError> {
        let out = self.execute(build_config_show())?;
        parse_envelope(&out.stdout, WireCommand::Config, out.exit_code)
    }

    /// Runs read-only `bak config get <key> --json`.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError`] on subprocess, contract, or command failure.
    pub fn config_get(&self, key: ConfigKey) -> Result<WireResponse<ConfigData>, ClientError> {
        let out = self.execute(build_config_get(key))?;
        parse_envelope(&out.stdout, WireCommand::Config, out.exit_code)
    }

    /// Runs `bak config set <key> <value> --json` for an allowlisted setting.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError`] on subprocess, contract, or command failure.
    pub fn config_set(
        &self,
        update: ConfigValueUpdate,
    ) -> Result<WireResponse<ConfigData>, ClientError> {
        let out = self.execute(build_config_set(update))?;
        parse_envelope(&out.stdout, WireCommand::Config, out.exit_code)
    }

    /// Queries `bak schedule status --profile=<slug> --json`.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError`] on invalid slug, subprocess, contract, or command failure.
    pub fn schedule_status(
        &self,
        profile: &str,
    ) -> Result<WireResponse<ScheduleData>, ClientError> {
        let out = self.execute(build_schedule_status(profile)?)?;
        parse_envelope(&out.stdout, WireCommand::Schedule, out.exit_code)
    }

    /// Runs `bak schedule install --json`.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError`] on invalid slug, subprocess, contract, or command failure.
    pub fn schedule_install(
        &self,
        interval: ScheduleInterval,
        profile: &str,
    ) -> Result<WireResponse<ScheduleData>, ClientError> {
        let out = self.execute(build_schedule_install(interval, profile)?)?;
        parse_envelope(&out.stdout, WireCommand::Schedule, out.exit_code)
    }

    /// Runs `bak schedule remove --json`.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError`] on invalid slug, subprocess, contract, or command failure.
    pub fn schedule_remove(
        &self,
        profile: &str,
    ) -> Result<WireResponse<ScheduleData>, ClientError> {
        let out = self.execute(build_schedule_remove(profile)?)?;
        parse_envelope(&out.stdout, WireCommand::Schedule, out.exit_code)
    }

    /// Runs encrypted `bak export --to=<dir> --json`.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError`] on invalid request, subprocess, contract, or command failure.
    pub fn export(&self, request: &ExportRequest) -> Result<WireResponse<ExportData>, ClientError> {
        let out = self.execute(build_export(request)?)?;
        parse_envelope(&out.stdout, WireCommand::Export, out.exit_code)
    }

    /// Runs `bak import --dry-run --json`.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError`] on invalid request, subprocess, contract, or command failure.
    pub fn import_preview(
        &self,
        request: &ImportRequest,
    ) -> Result<WireResponse<ImportData>, ClientError> {
        let out = self.execute(build_import(request, None)?)?;
        parse_import_envelope(&out.stdout, out.exit_code)
    }

    /// Runs `bak import --confirm-token=<token> --json`.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError`] on invalid request/token, drift conflict, or failure.
    pub fn import_apply(
        &self,
        request: &ImportRequest,
        confirm_token: &str,
    ) -> Result<WireResponse<ImportData>, ClientError> {
        let out = self.execute(build_import(request, Some(confirm_token))?)?;
        parse_import_envelope(&out.stdout, out.exit_code)
    }

    fn execute(&self, spec: CommandSpec) -> Result<CommandOutput, ClientError> {
        let out = self.runner.run(&CommandRequest {
            binary_path: self.binary_path.clone(),
            args: spec.args,
            stdin: spec.stdin,
            timeout: spec.timeout,
            max_stdout_bytes: MAX_STDOUT_BYTES,
            max_stderr_bytes: MAX_STDERR_BYTES,
        })?;
        // When bak fails with a non-zero exit code it still emits a valid ok:false JSON envelope.
        if out.exit_code != Some(0) && out.stdout.trim_start().is_empty() {
            let summary = sanitize_single_line(&out.stderr);
            return Err(ClientError::ProcessFailed {
                exit_code: out.exit_code,
                stderr_summary: if summary.is_empty() {
                    format!("{} failed with no output", spec.expected_command.as_str())
                } else {
                    summary
                },
            });
        }
        Ok(out)
    }
}
