#!/usr/bin/env bash
set -euo pipefail

# SwiftBar / xbar macOS menu bar wrapper over `bak status --json`.
# Install into your SwiftBar plugin directory as `bak.5m.sh` (executable).

BAK_BIN="${BAK_BIN:-bak}"

if ! command -v jq >/dev/null 2>&1; then
  printf 'bak ? | color=#f38ba8\n---\njq is required to parse bak wire/v1 JSON\n'
  exit 0
fi

if ! command -v "$BAK_BIN" >/dev/null 2>&1; then
  printf 'bak ? | color=#f38ba8\n---\nbak binary not found in PATH (set BAK_BIN)\n'
  exit 0
fi

bak_path="$(command -v "$BAK_BIN")"
raw_json=""
if ! raw_json="$("$bak_path" status --json 2>/dev/null)"; then
  printf 'bak ! | color=#f38ba8\n---\nbak status returned an error\n'
  exit 0
fi

if ! jq -e '.schema_version == 1 and .ok == true and .command == "status" and (.data | type == "object")' >/dev/null 2>&1 <<<"$raw_json"; then
  printf 'bak ! | color=#f38ba8\n---\nbak status emitted unexpected wire/v1 output\n'
  exit 0
fi

jq -r --arg bin "$bak_path" '
  .data as $d
  | ($d.state // "degraded") as $state
  | ($d.drifted_count // 0) as $drifted
  | ($d.tracked_agents // [] | length) as $agents
  | ($d.scheduler.stale // false) as $stale
  | ($d.scheduler.backend // "none") as $backend
  | ($d.security.include_credentials // false) as $creds
  | ($d.last_snapshot.created_at // "never") as $last_at
  | (if $state == "clean" then "bak ok | color=#40a02b"
     elif $state == "drifted" then "bak Δ\($drifted) | color=#df8e1d"
     elif $state == "uninitialized" then "bak init | color=#1e66f5"
     else "bak ! | color=#d20f39"
     end)
  , "---"
  , "State: \($state)"
  , "Drifted files: \($drifted)"
  , "Tracked agents: \($agents)"
  , "Last snapshot: \($last_at)"
  , ("Scheduler: \($backend)" + (if $stale then " (OVERDUE)" else "" end))
  , ("Credentials: " + (if $creds then "ON (warning) | color=#d20f39" else "OFF" end))
  , "---"
  , "Take Snapshot (If Changed) | shell=\($bin) param1=snap param2=--if-changed param3=--reason=manual param4=--json terminal=false refresh=true"
  , "Run Doctor | shell=\($bin) param1=doctor terminal=true"
' <<<"$raw_json"
