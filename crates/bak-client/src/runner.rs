//! Subprocess execution boundary (`shell: false`), bounded I/O, timeout watchdog, and `FakeRunner`.

use std::collections::VecDeque;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use zeroize::Zeroizing;

use crate::error::ClientError;
use crate::validate::sanitize_single_line;

/// Default maximum stdout size (`1 MiB`).
pub const MAX_STDOUT_BYTES: usize = 1024 * 1024;

/// Default maximum stderr size (`64 KiB`).
pub const MAX_STDERR_BYTES: usize = 64 * 1024;

const POLL_INTERVAL: Duration = Duration::from_millis(10);

/// Explicit subprocess request (`shell: false`).
#[derive(Debug)]
pub struct CommandRequest {
    /// Executable path to spawn directly.
    pub binary_path: PathBuf,
    /// Explicit argument list passed directly without a shell.
    pub args: Vec<String>,
    /// Optional stdin payload written once and closed immediately (zeroized on drop).
    pub stdin: Option<Zeroizing<Vec<u8>>>,
    /// Wall-clock timeout before killing the child process.
    pub timeout: Duration,
    /// Maximum allowed stdout bytes before aborting.
    pub max_stdout_bytes: usize,
    /// Maximum allowed stderr bytes before aborting.
    pub max_stderr_bytes: usize,
}

/// Captured UTF-8 output from a completed `bak` invocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandOutput {
    /// Process exit code, or `None` if terminated by signal.
    pub exit_code: Option<i32>,
    /// Bounded UTF-8 stdout payload.
    pub stdout: String,
    /// Bounded UTF-8 stderr payload.
    pub stderr: String,
}

/// Seam separating `bak-client` protocol logic from OS subprocess execution.
pub trait CommandRunner: Send + Sync {
    /// Executes a validated `bak` subprocess request.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError`] on spawn failure, timeout, invalid UTF-8, or oversized output.
    fn run(&self, request: &CommandRequest) -> Result<CommandOutput, ClientError>;
}

/// Real OS subprocess runner enforcing `shell: false`, bounded reads, and a timeout watchdog.
#[derive(Debug, Default, Clone, Copy)]
pub struct ProcessRunner;

impl CommandRunner for ProcessRunner {
    fn run(&self, request: &CommandRequest) -> Result<CommandOutput, ClientError> {
        let mut cmd = Command::new(&request.binary_path);
        cmd.args(&request.args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .stdin(if request.stdin.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            });

        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt as _;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        let mut child = cmd.spawn().map_err(|err| ClientError::Io {
            detail: sanitize_single_line(&err.to_string()).to_lowercase(),
        })?;

        let stdout_pipe = child.stdout.take().ok_or_else(|| ClientError::Io {
            detail: "failed to capture child stdout pipe".to_string(),
        })?;
        let stderr_pipe = child.stderr.take().ok_or_else(|| ClientError::Io {
            detail: "failed to capture child stderr pipe".to_string(),
        })?;

        let stdin_writer = match (request.stdin.clone(), child.stdin.take()) {
            (Some(payload), Some(mut pipe)) => Some(thread::spawn(move || {
                let _ = pipe.write_all(&payload);
                drop(pipe);
            })),
            _ => None,
        };

        let max_out = request.max_stdout_bytes;
        let max_err = request.max_stderr_bytes;
        let stdout_handle = thread::spawn(move || read_bounded(stdout_pipe, "stdout", max_out));
        let stderr_handle = thread::spawn(move || read_bounded(stderr_pipe, "stderr", max_err));

        let deadline = Instant::now() + request.timeout;
        let command_name = request
            .args
            .first()
            .cloned()
            .unwrap_or_else(|| "bak".to_string());

        let exit_status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) => {
                    if Instant::now() >= deadline {
                        let _ = child.kill();
                        let _ = child.wait();
                        let _ = stdout_handle.join();
                        let _ = stderr_handle.join();
                        if let Some(writer) = stdin_writer {
                            let _ = writer.join();
                        }
                        return Err(ClientError::Timeout {
                            command: command_name,
                            timeout_ms: u64::try_from(request.timeout.as_millis())
                                .unwrap_or(u64::MAX),
                        });
                    }
                    thread::sleep(POLL_INTERVAL);
                }
                Err(err) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(ClientError::Io {
                        detail: sanitize_single_line(&err.to_string()).to_lowercase(),
                    });
                }
            }
        };

        if let Some(writer) = stdin_writer {
            let _ = writer.join();
        }
        let stdout = stdout_handle.join().map_err(|_| ClientError::Io {
            detail: "stdout reader thread terminated unexpectedly".to_string(),
        })??;
        let stderr = stderr_handle.join().map_err(|_| ClientError::Io {
            detail: "stderr reader thread terminated unexpectedly".to_string(),
        })??;

        Ok(CommandOutput {
            exit_code: exit_status.code(),
            stdout,
            stderr,
        })
    }
}

fn read_bounded<R: Read>(
    reader: R,
    stream: &'static str,
    max_bytes: usize,
) -> Result<String, ClientError> {
    let limit = max_bytes.saturating_add(1);
    let mut buf = Vec::new();
    reader
        .take(u64::try_from(limit).unwrap_or(u64::MAX))
        .read_to_end(&mut buf)
        .map_err(|err| ClientError::Io {
            detail: format!(
                "failed reading {stream}: {}",
                sanitize_single_line(&err.to_string()).to_lowercase()
            ),
        })?;
    if buf.len() > max_bytes {
        return Err(ClientError::OutputLimitExceeded { stream, max_bytes });
    }
    String::from_utf8(buf).map_err(|_| ClientError::InvalidUtf8 { stream })
}

/// Recorded invocation captured by [`FakeRunner`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordedInvocation {
    /// Executable path requested.
    pub binary_path: PathBuf,
    /// Exact argv passed.
    pub args: Vec<String>,
    /// Whether stdin bytes were supplied (never stores raw secret bytes in logs).
    pub had_stdin: bool,
    /// Length of stdin bytes supplied, if any.
    pub stdin_len: usize,
}

#[derive(Debug, Default)]
struct FakeState {
    responses: VecDeque<Result<CommandOutput, ClientError>>,
    recorded: Vec<RecordedInvocation>,
}

/// Deterministic in-memory [`CommandRunner`] for headless unit and UI integration tests.
#[derive(Debug, Clone, Default)]
pub struct FakeRunner {
    state: Arc<Mutex<FakeState>>,
}

impl FakeRunner {
    /// Creates an empty fake runner.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Enqueues a canned subprocess response.
    pub fn push_response(&self, response: Result<CommandOutput, ClientError>) {
        if let Ok(mut guard) = self.state.lock() {
            guard.responses.push_back(response);
        }
    }

    /// Enqueues a successful exit-0 stdout JSON response.
    pub fn push_ok_stdout(&self, stdout: impl Into<String>) {
        self.push_response(Ok(CommandOutput {
            exit_code: Some(0),
            stdout: stdout.into(),
            stderr: String::new(),
        }));
    }

    /// Enqueues a non-zero stdout JSON error response.
    pub fn push_err_stdout(&self, exit_code: i32, stdout: impl Into<String>) {
        self.push_response(Ok(CommandOutput {
            exit_code: Some(exit_code),
            stdout: stdout.into(),
            stderr: String::new(),
        }));
    }

    /// Returns a snapshot of recorded invocations in execution order.
    #[must_use]
    pub fn recorded(&self) -> Vec<RecordedInvocation> {
        self.state
            .lock()
            .map_or_default(|guard| guard.recorded.clone())
    }
}

impl CommandRunner for FakeRunner {
    fn run(&self, request: &CommandRequest) -> Result<CommandOutput, ClientError> {
        let mut guard = self.state.lock().map_err(|_| ClientError::Io {
            detail: "fake runner mutex poisoned".to_string(),
        })?;
        guard.recorded.push(RecordedInvocation {
            binary_path: request.binary_path.clone(),
            args: request.args.clone(),
            had_stdin: request.stdin.is_some(),
            stdin_len: request.stdin.as_ref().map_or(0, |s| s.len()),
        });
        guard.responses.pop_front().ok_or_else(|| ClientError::Io {
            detail: "fake runner had no queued response".to_string(),
        })?
    }
}
