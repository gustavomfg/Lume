#!/usr/bin/env bash
# Runs NOCT in development (`cargo tauri dev`) against the data folder of a local install.
# NOCT_DATA_DIR names that folder; it defaults to ~/.local/share/noct. Without it the shell opens the Tauri
# folder (com.nocturne.codex), which is empty once the data has been moved.
#
# Usage: scripts/dev-noct.sh [extra arguments for cargo tauri dev]
set -euo pipefail

data_dir="${NOCT_DATA_DIR:-$HOME/.local/share/noct}"
case "$data_dir" in
  /*) ;;
  *) echo "NOCT_DATA_DIR must be an absolute path: $data_dir" >&2; exit 1 ;;
esac
[ -d "$data_dir" ] || { echo "data folder not found: $data_dir" >&2; exit 1; }

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"
NOCT_DATA_DIR="$data_dir" exec cargo tauri dev "$@"
