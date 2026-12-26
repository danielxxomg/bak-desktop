//! Input validation and display-string sanitization for `bak-client`.

use crate::error::ClientError;

/// Maximum allowed snapshot label length in Unicode scalar values.
pub const MAX_LABEL_CHARS: usize = 128;

/// Maximum allowed filesystem path argument length in bytes.
pub const MAX_PATH_ARG_BYTES: usize = 4096;

/// Maximum allowed cursor length in bytes.
pub const MAX_CURSOR_BYTES: usize = 256;

/// Maximum allowed `age` recipient string length in bytes.
pub const MAX_RECIPIENT_BYTES: usize = 2048;

/// Maximum allowed `list --limit` value per `wire/v1`.
pub const MAX_LIST_LIMIT: u32 = 200;

/// Maximum allowed `diff --max-lines` value per `wire/v1`.
pub const MAX_DIFF_LINES: u32 = 200;

/// Validates a `bak` snapshot ID (`^snap_[0-9]{8}T[0-9]{6}Z_[0-9a-f]{8}$`).
///
/// # Errors
///
/// Returns [`ClientError::InvalidArgument`] if `id` does not match the `wire/v1` pattern.
pub fn validate_snapshot_id(id: &str) -> Result<(), ClientError> {
    if is_valid_snapshot_id(id) {
        Ok(())
    } else {
        Err(ClientError::InvalidArgument {
            field: "snapshot_id",
            reason: "must match snap_YYYYMMDDTHHMMSSZ_<8 hex>",
        })
    }
}

/// Validates a `bak diff` reference (`live` or a snapshot ID).
///
/// # Errors
///
/// Returns [`ClientError::InvalidArgument`] if `reference` is neither `live` nor a valid snapshot ID.
pub fn validate_snapshot_ref(reference: &str) -> Result<(), ClientError> {
    if reference == "live" || is_valid_snapshot_id(reference) {
        Ok(())
    } else {
        Err(ClientError::InvalidArgument {
            field: "snapshot_ref",
            reason: "must be 'live' or a valid snapshot id",
        })
    }
}

/// Validates a one-time confirmation token (`^ctok_[0-9a-f]{16}$`).
///
/// # Errors
///
/// Returns [`ClientError::InvalidArgument`] if `token` does not match the `wire/v1` pattern.
pub fn validate_confirm_token(token: &str) -> Result<(), ClientError> {
    if is_valid_confirm_token(token) {
        Ok(())
    } else {
        Err(ClientError::InvalidArgument {
            field: "confirm_token",
            reason: "must match ctok_<16 lowercase hex>",
        })
    }
}

/// Validates a scheduler profile slug (`^[a-z0-9][a-z0-9_-]{0,31}$`).
///
/// # Errors
///
/// Returns [`ClientError::InvalidArgument`] if `slug` is empty, too long, or contains invalid characters.
pub fn validate_profile_slug(slug: &str) -> Result<(), ClientError> {
    let bytes = slug.as_bytes();
    if bytes.is_empty() || bytes.len() > 32 {
        return Err(ClientError::InvalidArgument {
            field: "profile",
            reason: "must be 1..=32 lowercase slug characters",
        });
    }
    if !is_lower_alnum(bytes[0])
        || !bytes
            .iter()
            .all(|&b| is_lower_alnum(b) || b == b'-' || b == b'_')
    {
        return Err(ClientError::InvalidArgument {
            field: "profile",
            reason: "must start with [a-z0-9] and contain only [a-z0-9_-]",
        });
    }
    Ok(())
}

/// Validates an agent slug filter (`^[a-z0-9][a-z0-9_-]{0,63}$`).
///
/// # Errors
///
/// Returns [`ClientError::InvalidArgument`] if `agent` is malformed.
pub fn validate_agent_slug(agent: &str) -> Result<(), ClientError> {
    let bytes = agent.as_bytes();
    if bytes.is_empty() || bytes.len() > 64 {
        return Err(ClientError::InvalidArgument {
            field: "agent",
            reason: "must be 1..=64 lowercase slug characters",
        });
    }
    if !is_lower_alnum(bytes[0])
        || !bytes
            .iter()
            .all(|&b| is_lower_alnum(b) || b == b'-' || b == b'_')
    {
        return Err(ClientError::InvalidArgument {
            field: "agent",
            reason: "must start with [a-z0-9] and contain only [a-z0-9_-]",
        });
    }
    Ok(())
}

/// Validates a snapshot label (1..=128 chars, no control characters).
///
/// # Errors
///
/// Returns [`ClientError::InvalidArgument`] if `label` is empty, over length, or contains control characters.
pub fn validate_label(label: &str) -> Result<(), ClientError> {
    let count = label.chars().count();
    if count == 0 || count > MAX_LABEL_CHARS {
        return Err(ClientError::InvalidArgument {
            field: "label",
            reason: "must be 1..=128 characters",
        });
    }
    if label.chars().any(char::is_control) {
        return Err(ClientError::InvalidArgument {
            field: "label",
            reason: "must not contain control characters",
        });
    }
    Ok(())
}

/// Validates a canonical forward-slash relative path for `--path=`.
///
/// Rejects empty strings, leading slashes, backslashes, Windows drive prefixes,
/// traversal segments (`..`), and control characters.
///
/// # Errors
///
/// Returns [`ClientError::InvalidArgument`] if `path` is not a safe relative path.
pub fn validate_relative_path(path: &str) -> Result<(), ClientError> {
    if path.is_empty() || path.len() > MAX_PATH_ARG_BYTES {
        return Err(ClientError::InvalidArgument {
            field: "path",
            reason: "must be non-empty and within path length bounds",
        });
    }
    if path.chars().any(char::is_control) {
        return Err(ClientError::InvalidArgument {
            field: "path",
            reason: "must not contain control characters",
        });
    }
    if path.starts_with('/') || path.contains('\\') || has_windows_drive_prefix(path) {
        return Err(ClientError::InvalidArgument {
            field: "path",
            reason: "must be a canonical forward-slash relative path",
        });
    }
    if path.split('/').any(|seg| seg.is_empty() || seg == "..") {
        return Err(ClientError::InvalidArgument {
            field: "path",
            reason: "must not contain empty or parent traversal segments",
        });
    }
    Ok(())
}

/// Validates an opaque pagination cursor for `--cursor=`.
///
/// # Errors
///
/// Returns [`ClientError::InvalidArgument`] if `cursor` is empty, over length, or contains whitespace/control chars.
pub fn validate_cursor(cursor: &str) -> Result<(), ClientError> {
    if cursor.is_empty() || cursor.len() > MAX_CURSOR_BYTES {
        return Err(ClientError::InvalidArgument {
            field: "cursor",
            reason: "must be 1..=256 bytes",
        });
    }
    if cursor.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(ClientError::InvalidArgument {
            field: "cursor",
            reason: "must not contain control characters or whitespace",
        });
    }
    Ok(())
}

/// Validates an `age` public recipient (`age1pq1...` or `age1...`).
///
/// # Errors
///
/// Returns [`ClientError::InvalidArgument`] if `recipient` is not a well-formed ASCII bech32-like recipient.
pub fn validate_recipient(recipient: &str) -> Result<(), ClientError> {
    if recipient.len() < 16 || recipient.len() > MAX_RECIPIENT_BYTES {
        return Err(ClientError::InvalidArgument {
            field: "recipient",
            reason: "must be a valid age recipient string",
        });
    }
    if !recipient.starts_with("age1") {
        return Err(ClientError::InvalidArgument {
            field: "recipient",
            reason: "must start with age1",
        });
    }
    if !recipient
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
    {
        return Err(ClientError::InvalidArgument {
            field: "recipient",
            reason: "must contain only lowercase alphanumeric characters",
        });
    }
    Ok(())
}

/// Validates a local filesystem path passed as an export directory, bundle file, or identity file.
///
/// # Errors
///
/// Returns [`ClientError::InvalidArgument`] if `path` is empty, over length, or contains control characters.
pub fn validate_fs_path_arg(path: &str, field: &'static str) -> Result<(), ClientError> {
    if path.is_empty() || path.len() > MAX_PATH_ARG_BYTES {
        return Err(ClientError::InvalidArgument {
            field,
            reason: "must be non-empty and within path length bounds",
        });
    }
    if path.chars().any(char::is_control) {
        return Err(ClientError::InvalidArgument {
            field,
            reason: "must not contain control characters",
        });
    }
    Ok(())
}

/// Validates the configured machine-local `bak` binary path.
///
/// # Errors
///
/// Returns [`ClientError::InvalidBinaryPath`] if `path` is empty, over length, or contains control characters.
pub fn validate_binary_path(path: &str) -> Result<(), ClientError> {
    if path.is_empty() || path.len() > MAX_PATH_ARG_BYTES {
        return Err(ClientError::InvalidBinaryPath {
            reason: "must be non-empty and within path length bounds",
        });
    }
    if path.chars().any(char::is_control) {
        return Err(ClientError::InvalidBinaryPath {
            reason: "must not contain control characters",
        });
    }
    Ok(())
}

/// Validates `list --limit` bounds (`1..=200`).
///
/// # Errors
///
/// Returns [`ClientError::InvalidArgument`] if `limit` is outside `1..=200`.
pub const fn validate_list_limit(limit: u32) -> Result<(), ClientError> {
    if limit == 0 || limit > MAX_LIST_LIMIT {
        Err(ClientError::InvalidArgument {
            field: "limit",
            reason: "must be within 1..=200",
        })
    } else {
        Ok(())
    }
}

/// Validates `diff --max-lines` bounds (`1..=200`).
///
/// # Errors
///
/// Returns [`ClientError::InvalidArgument`] if `max_lines` is outside `1..=200`.
pub const fn validate_max_lines(max_lines: u32) -> Result<(), ClientError> {
    if max_lines == 0 || max_lines > MAX_DIFF_LINES {
        Err(ClientError::InvalidArgument {
            field: "max_lines",
            reason: "must be within 1..=200",
        })
    } else {
        Ok(())
    }
}

/// Returns `true` when `id` matches `^snap_[0-9]{8}T[0-9]{6}Z_[0-9a-f]{8}$`.
#[must_use]
pub fn is_valid_snapshot_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    if bytes.len() != 30 {
        return false;
    }
    &bytes[0..5] == b"snap_"
        && bytes[5..13].iter().all(u8::is_ascii_digit)
        && bytes[13] == b'T'
        && bytes[14..20].iter().all(u8::is_ascii_digit)
        && bytes[20] == b'Z'
        && bytes[21] == b'_'
        && bytes[22..30].iter().all(|&b| is_lower_hex(b))
}

/// Returns `true` when `token` matches `^ctok_[0-9a-f]{16}$`.
#[must_use]
pub fn is_valid_confirm_token(token: &str) -> bool {
    let bytes = token.as_bytes();
    bytes.len() == 21 && &bytes[0..5] == b"ctok_" && bytes[5..21].iter().all(|&b| is_lower_hex(b))
}

/// Returns `true` when `ts` matches `^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}(\.[0-9]+)?Z$`.
#[must_use]
pub fn is_valid_utc_timestamp(ts: &str) -> bool {
    let bytes = ts.as_bytes();
    if bytes.len() < 20 || *bytes.last().unwrap_or(&0) != b'Z' {
        return false;
    }
    let prefix_ok = bytes[0..4].iter().all(u8::is_ascii_digit)
        && bytes[4] == b'-'
        && bytes[5..7].iter().all(u8::is_ascii_digit)
        && bytes[7] == b'-'
        && bytes[8..10].iter().all(u8::is_ascii_digit)
        && bytes[10] == b'T'
        && bytes[11..13].iter().all(u8::is_ascii_digit)
        && bytes[13] == b':'
        && bytes[14..16].iter().all(u8::is_ascii_digit)
        && bytes[16] == b':'
        && bytes[17..19].iter().all(u8::is_ascii_digit);
    if !prefix_ok {
        return false;
    }
    let rest = &bytes[19..bytes.len() - 1];
    rest.is_empty()
        || (rest.len() >= 2 && rest[0] == b'.' && rest[1..].iter().all(u8::is_ascii_digit))
}

/// Strips ANSI escape sequences and non-printable control characters while keeping `\n` and `\t`.
#[must_use]
pub fn sanitize_display_text(input: &str) -> String {
    let normalized = input.replace("\r\n", "\n");
    let mut out = String::with_capacity(normalized.len());
    let mut chars = normalized.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\x1b' {
            skip_escape_sequence(&mut chars);
            continue;
        }
        if ch == '\n' || ch == '\t' || !ch.is_control() {
            out.push(ch);
        }
    }
    out
}

/// Strips ANSI escape sequences and collapses all control characters and newlines into single spaces.
#[must_use]
pub fn sanitize_single_line(input: &str) -> String {
    let multi = sanitize_display_text(input);
    let mut out = String::with_capacity(multi.len());
    let mut prev_space = true;
    for ch in multi.chars() {
        if ch == '\n' || ch == '\t' || ch.is_whitespace() {
            if !prev_space {
                out.push(' ');
                prev_space = true;
            }
        } else {
            out.push(ch);
            prev_space = false;
        }
    }
    if out.ends_with(' ') {
        out.pop();
    }
    out
}

/// Replaces recognizable absolute home directory prefixes with `~` for notification safety.
#[must_use]
pub fn redact_home_paths(input: &str) -> String {
    let mut out = input.to_string();
    for prefix in ["/home/", "/Users/"] {
        out = redact_unix_prefix(&out, prefix);
    }
    redact_windows_users_prefix(&out)
}

fn redact_unix_prefix(input: &str, prefix: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(pos) = rest.find(prefix) {
        out.push_str(&rest[..pos]);
        let after_prefix = &rest[pos + prefix.len()..];
        let user_end = after_prefix
            .find(|c: char| {
                c == '/' || c.is_whitespace() || matches!(c, '"' | '\'' | ':' | ',' | ')')
            })
            .unwrap_or(after_prefix.len());
        if user_end > 0 {
            out.push('~');
            rest = &after_prefix[user_end..];
        } else {
            out.push_str(prefix);
            rest = after_prefix;
        }
    }
    out.push_str(rest);
    out
}

fn redact_windows_users_prefix(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut ix = 0;
    while ix < bytes.len() {
        if ix + 9 < bytes.len()
            && bytes[ix].is_ascii_alphabetic()
            && bytes[ix + 1] == b':'
            && bytes[ix + 2] == b'\\'
            && input[ix + 3..].len() >= 6
            && input[ix + 3..ix + 9].eq_ignore_ascii_case("Users\\")
        {
            let after_users = &input[ix + 9..];
            let user_end = after_users
                .find(|c: char| {
                    c == '\\' || c == '/' || c.is_whitespace() || matches!(c, '"' | '\'')
                })
                .unwrap_or(after_users.len());
            if user_end > 0 {
                out.push('~');
                ix += 9 + user_end;
                continue;
            }
        }
        if let Some(ch) = input[ix..].chars().next() {
            out.push(ch);
            ix += ch.len_utf8();
        } else {
            break;
        }
    }
    out
}

fn skip_escape_sequence(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) {
    match chars.peek().copied() {
        Some('[') => {
            chars.next();
            for ch in chars.by_ref() {
                if ('@'..='~').contains(&ch) {
                    break;
                }
            }
        }
        Some(']') => {
            chars.next();
            let mut prev_esc = false;
            for ch in chars.by_ref() {
                if ch == '\x07' || (prev_esc && ch == '\\') {
                    break;
                }
                prev_esc = ch == '\x1b';
            }
        }
        Some(_) => {
            chars.next();
        }
        None => {}
    }
}

const fn is_lower_alnum(b: u8) -> bool {
    b.is_ascii_lowercase() || b.is_ascii_digit()
}

const fn is_lower_hex(b: u8) -> bool {
    matches!(b, b'0'..=b'9' | b'a'..=b'f')
}

fn has_windows_drive_prefix(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_id_validates_strict_pattern() {
        assert!(validate_snapshot_id("snap_20261225T041812Z_a1b2c3d4").is_ok());
        assert!(validate_snapshot_id("snap_20261225T041812Z_A1B2C3D4").is_err());
        assert!(validate_snapshot_id("live").is_err());
        assert!(validate_snapshot_id("../snap_20261225T041812Z_a1b2c3d4").is_err());
    }

    #[test]
    fn confirm_token_validates_strict_pattern() {
        assert!(validate_confirm_token("ctok_e5f6a7b8c9d01234").is_ok());
        assert!(validate_confirm_token("ctok_short").is_err());
        assert!(validate_confirm_token("ctok_E5F6A7B8C9D01234").is_err());
    }

    #[test]
    fn relative_path_rejects_traversal_and_absolute_paths() {
        assert!(validate_relative_path(".claude/settings.json").is_ok());
        assert!(validate_relative_path("/etc/passwd").is_err());
        assert!(validate_relative_path("../secret").is_err());
        assert!(validate_relative_path(".claude/../settings.json").is_err());
        assert!(validate_relative_path("C:/Users/me/.claude/settings.json").is_err());
        assert!(validate_relative_path(".claude\\settings.json").is_err());
        assert!(validate_relative_path(".claude//settings.json").is_err());
    }

    #[test]
    fn label_rejects_control_chars_and_long_input() {
        assert!(validate_label("before-mcp-update").is_ok());
        assert!(validate_label("").is_err());
        assert!(validate_label("bad\nlabel").is_err());
        assert!(validate_label(&"a".repeat(129)).is_err());
    }

    #[test]
    fn sanitize_strips_ansi_and_control_characters() {
        let dirty = "\x1b[31merror\x1b[0m:\r\nline\x00two\x1b]0;title\x07!";
        assert_eq!(sanitize_display_text(dirty), "error:\nlinetwo!");
        assert_eq!(sanitize_single_line(dirty), "error: linetwo!");
    }

    #[test]
    fn redact_home_paths_masks_unix_and_windows_prefixes() {
        assert_eq!(
            redact_home_paths("failed reading /home/alice/.claude/settings.json"),
            "failed reading ~/.claude/settings.json"
        );
        assert_eq!(
            redact_home_paths("missing /Users/bob/.codex/config.toml"),
            "missing ~/.codex/config.toml"
        );
        assert_eq!(
            redact_home_paths(r"error at C:\Users\carol\AppData\Roaming\bak"),
            r"error at ~\AppData\Roaming\bak"
        );
    }

    #[test]
    fn utc_timestamp_validator_accepts_z_and_fractional() {
        assert!(is_valid_utc_timestamp("2026-12-25T04:18:12Z"));
        assert!(is_valid_utc_timestamp("2026-12-25T04:18:12.123456Z"));
        assert!(!is_valid_utc_timestamp("2026-12-25T04:18:12+00:00"));
        assert!(!is_valid_utc_timestamp("2026-12-25T04:18:12.Z"));
    }
}
