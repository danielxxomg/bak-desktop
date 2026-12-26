# Security Policy

## Scope

`bak-desktop` is a thin desktop client over `bak` (`wire/v1` JSON CLI). It does
not store, parse, or duplicate CAS blobs, `age` keys, or credentials.

## Security Invariants

- All subprocess calls use explicit `argv` with `shell: false` and attached
  option forms (`--label=`, `--path=`, `--cursor=`, `--agent=`).
- `bak diff` never passes `--show-secrets`; credential-flagged diffs remain
  redacted.
- Export and import passphrases are passed strictly via stdin (`Zeroizing`),
  never via `argv`, logs, notifications, or persisted settings.
- `RestoreData` (9 keys) and `RestoreFileWire` (3 keys) enforce exact key
  matching and two-phase `preview` -> `confirm_token` semantics.
- OS notifications never include secret content, tokens, or raw home paths.
- `gpui-kit` `driver` UI automation feature is OFF by default and forbidden in
  release builds (`driver-in-release` is never enabled).

## Reporting a Vulnerability

Please report security issues privately through GitHub Security Advisories on
`danielxxomg/bak-desktop` once the repository is published, or contact the
maintainer directly before opening a public issue. Do not include secrets,
tokens, or private config files in reports.
