#!/usr/bin/env bash
set -euo pipefail

# Thin Waybar custom-module wrapper over `bak status --json` (and optional `--snap`).
# Zero duplicated CAS, crypto, or diff logic.

BAK_BIN="${BAK_BIN:-bak}"

emit_unavailable() {
  local reason="$1"
  jq -cn --arg reason "$reason" \
    '{text: "bak ?", alt: "unavailable", tooltip: $reason, class: ["unavailable"]}'
}

if ! command -v jq >/dev/null 2>&1; then
  printf '%s\n' '{"text":"bak ?","alt":"unavailable","tooltip":"jq is required for bak-waybar","class":["unavailable"]}'
  exit 0
fi

if [[ "${1:-}" == "--snap" ]]; then
  if command -v "$BAK_BIN" >/dev/null 2>&1; then
    "$BAK_BIN" snap --if-changed --reason=manual --json >/dev/null 2>&1 || true
  fi
  exit 0
fi

if ! command -v "$BAK_BIN" >/dev/null 2>&1; then
  emit_unavailable "bak binary not found in PATH (set BAK_BIN)"
  exit 0
fi

raw_json=""
if ! raw_json="$("$BAK_BIN" status --json 2>/dev/null)"; then
  emit_unavailable "bak status returned an error"
  exit 0
fi

if ! jq -e '.schema_version == 1 and .ok == true and .command == "status" and (.data | type == "object")' >/dev/null 2>&1 <<<"$raw_json"; then
  emit_unavailable "bak status emitted unexpected wire/v1 output"
  exit 0
fi

jq -c '
  .data as $d
  | ($d.state // "degraded") as $state
  | ($d.drifted_count // 0) as $drifted
  | ($d.tracked_agents // [] | length) as $agents
  | ($d.scheduler.stale // false) as $stale
  | ($d.scheduler.backend // "none") as $backend
  | ($d.security.include_credentials // false) as $creds
  | ($d.last_snapshot.created_at // "never") as $last_at
  | (if $state == "clean" then "bak ok"
     elif $state == "drifted" then "bak Δ\($drifted)"
     elif $state == "uninitialized" then "bak init"
     else "bak !"
     end) as $text
  | ([$state]
     + (if $stale then ["stale"] else [] end)
     + (if $creds then ["creds-on"] else [] end)) as $classes
  | (
      "bak: \($state)\n"
      + "Drifted files: \($drifted)\n"
      + "Tracked agents: \($agents)\n"
      + "Last snapshot: \($last_at)\n"
      + "Scheduler: \($backend)"
      + (if $stale then " (OVERDUE)" else "" end)
      + "\nCredentials: "
      + (if $creds then "ON (warning)" else "OFF" end)
    ) as $tooltip
  | {
      text: $text,
      alt: $state,
      tooltip: $tooltip,
      class: $classes
    }
' <<<"$raw_json"
