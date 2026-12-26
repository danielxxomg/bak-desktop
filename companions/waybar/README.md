# bak Waybar Module

Thin read-only Waybar wrapper over `bak status --json` (`wire/v1`). Clicking runs
`bak snap --if-changed --reason=manual --json`.

## Requirements

- `bak` v2.0.0+ (`BAK_BIN` overrides binary lookup; default: `bak`)
- `jq`

## Setup

1. Copy `bak-waybar.sh` to `~/.config/waybar/scripts/bak-waybar.sh` and `chmod +x`.
2. Merge `config.jsonc` into your Waybar config.
3. Import or copy `style.css` into your Waybar stylesheet.

## Removal

Remove the `custom/bak` block, stylesheet rules, and `~/.config/waybar/scripts/bak-waybar.sh`.
