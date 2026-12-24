#!/usr/bin/env bash
# Created by BuffloBuildTest because this project had no build-release.sh.
# --run-only: run the already-built release binary.
# The binary name is fixed to this project (bufflodownloadmanager); a shared cargo
# target folder must never run another program's binary.
set -euo pipefail
cd "$(dirname "$0")"
BIN_NAME="${BUFFLO_BIN_NAME:-bufflodownloadmanager}"
if [ "${1:-}" = "--run-only" ]; then
  TARGET_DIR=$(cargo metadata --format-version 1 --no-deps 2>/dev/null | sed -n 's/.*"target_directory":"\([^"]*\)".*/\1/p' || true)
  BIN=""
  for cand in "target/release/$BIN_NAME" "${TARGET_DIR:-/nonexistent}/release/$BIN_NAME"; do
    if [ -x "$cand" ]; then BIN="$cand"; break; fi
  done
  if [ -z "$BIN" ]; then
    echo "release binary '$BIN_NAME' not found (looked in target/release and ${TARGET_DIR:-?}/release); run cargo build --release first"
    exit 1
  fi
  echo "running $BIN (expected binary: $BIN_NAME)"
  exec "$BIN"
fi
cargo build --release
