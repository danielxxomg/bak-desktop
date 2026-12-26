//! Error types for the `bak-client` `wire/v1` adapter.

use thiserror::Error;

use crate::wire::WireErrorCode;

/// Failures produced when validating arguments, invoking `bak`, or parsing `wire/v1` output.
///
/// Error messages start lowercase, describe operation context, and never contain
/// secrets, passphrases, confirmation tokens, or raw home directory paths.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum ClientError {
    /// Caller supplied an invalid CLI argument value.
    #[error("invalid argument for {field}: {reason}")]
    InvalidArgument {
        /// Argument or option name that failed validation.
        field: &'static str,
        /// Lowercase explanation without raw secret values.
        reason: &'static str,
    },

    /// Configured `bak` binary path is empty or contains unsafe characters.
    #[error("invalid bak binary path: {reason}")]
    InvalidBinaryPath {
        /// Lowercase explanation of the validation failure.
        reason: &'static str,
    },

    /// Underlying process spawn or pipe I/O failure.
    #[error("failed to execute bak command: {detail}")]
    Io {
        /// Sanitized lowercase failure description.
        detail: String,
    },

    /// Process exceeded its configured execution deadline and was killed.
    #[error("bak {command} timed out after {timeout_ms}ms")]
    Timeout {
        /// Top-level command name that timed out.
        command: String,
        /// Configured timeout in milliseconds.
        timeout_ms: u64,
    },

    /// Process output exceeded the configured byte bound.
    #[error("bak {stream} exceeded maximum allowed size of {max_bytes} bytes")]
    OutputLimitExceeded {
        /// Stream name (`stdout` or `stderr`).
        stream: &'static str,
        /// Configured byte cap.
        max_bytes: usize,
    },

    /// Process output contained invalid UTF-8 bytes.
    #[error("bak {stream} contained invalid utf-8")]
    InvalidUtf8 {
        /// Stream name (`stdout` or `stderr`).
        stream: &'static str,
    },

    /// Stdout could not be parsed as valid JSON.
    #[error("failed to parse bak wire/v1 json: {detail}")]
    MalformedJson {
        /// Lowercase parser error detail.
        detail: String,
    },

    /// Parsed JSON violated the strict `wire/v1` contract.
    #[error("bak wire/v1 contract violation: {detail}")]
    ContractViolation {
        /// Lowercase description of the violated invariant.
        detail: String,
    },

    /// `bak` returned a structured `ok: false` error envelope.
    #[error("{message}")]
    CommandFailed {
        /// Process exit code if available.
        exit_code: Option<i32>,
        /// Canonical `wire/v1` error code.
        code: WireErrorCode,
        /// Sanitized lowercase error message from `bak`.
        message: String,
        /// Whether the caller may safely retry after refreshing state.
        retryable: bool,
        /// Optional remediation hint.
        hint: Option<String>,
    },

    /// `bak` exited non-zero without emitting a valid `wire/v1` error envelope.
    #[error("bak exited with status {exit_code:?}: {stderr_summary}")]
    ProcessFailed {
        /// Process exit code if available.
        exit_code: Option<i32>,
        /// Sanitized stderr excerpt.
        stderr_summary: String,
    },
}

impl ClientError {
    /// Returns `true` when the error indicates a stale or conflicted restore/import token.
    #[must_use]
    pub const fn is_token_or_drift_error(&self) -> bool {
        matches!(
            self,
            Self::CommandFailed {
                code: WireErrorCode::TokenExpired | WireErrorCode::DriftConflict,
                ..
            }
        )
    }

    /// Returns the canonical `wire/v1` error code if this error came from a JSON envelope.
    #[must_use]
    pub const fn wire_code(&self) -> Option<WireErrorCode> {
        match self {
            Self::CommandFailed { code, .. } => Some(*code),
            _ => None,
        }
    }
}
