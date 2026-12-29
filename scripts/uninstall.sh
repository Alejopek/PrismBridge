#!/usr/bin/env bash
set -euo pipefail

PURGE=0

usage() {
  cat <<'EOF'
Usage: scripts/uninstall.sh [--purge]

Remove what scripts/install.sh placed for the current user:
  ~/.local/bin/prismbridge
  ${XDG_CONFIG_HOME:-~/.config}/systemd/user/prismbridge.service

Pairings and settings are kept unless --purge is passed.
EOF
}

while [ $# -gt 0 ]; do
  case "$1" in
    --purge) PURGE=1 ;;
    -h|--help) usage; exit 0 ;;
    *) printf 'uninstall.sh: unknown option: %s\n' "$1" >&2; usage >&2; exit 2 ;;
  esac
  shift
done

if [ "$(id -u)" -eq 0 ]; then
  printf 'uninstall.sh: do not run as root; this removes a per-user install.\n' >&2
  exit 1
fi

CONFIG_HOME="${XDG_CONFIG_HOME:-${HOME}/.config}"
if [[ "${CONFIG_HOME}" != /* ]]; then
  CONFIG_HOME="${HOME}/.config"
fi
STATE_HOME="${XDG_STATE_HOME:-${HOME}/.local/state}"
if [[ "${STATE_HOME}" != /* ]]; then
  STATE_HOME="${HOME}/.local/state"
fi

BIN_DST="${HOME}/.local/bin/prismbridge"
UNIT_DST="${CONFIG_HOME}/systemd/user/prismbridge.service"
CONFIG_DIR="${CONFIG_HOME}/prismbridge"
STATE_DIR="${STATE_HOME}/prismbridge"

if command -v systemctl >/dev/null 2>&1 && [ -e "${UNIT_DST}" ]; then
  systemctl --user disable --now prismbridge.service >/dev/null 2>&1 || true
fi

removed_any=0
for f in "${BIN_DST}" "${UNIT_DST}"; do
  if [ -e "${f}" ] || [ -L "${f}" ]; then
    rm -f "${f}"
    printf 'Removed: %s\n' "${f}"
    removed_any=1
  fi
done

if [ "${removed_any}" -eq 1 ] && command -v systemctl >/dev/null 2>&1; then
  systemctl --user daemon-reload >/dev/null 2>&1 || true
fi

if [ "${PURGE}" -eq 1 ]; then
  for d in "${CONFIG_DIR}" "${STATE_DIR}"; do
    if [ -e "${d}" ]; then
      rm -rf "${d}"
      printf 'Removed: %s\n' "${d}"
    fi
  done
  if command -v secret-tool >/dev/null 2>&1; then
    printf 'Note: if pairings were stored in the desktop keyring, clear them with:\n'
    printf '  secret-tool clear application prismbridge type pairings\n'
  fi
else
  printf 'Kept settings (%s) and state (%s). Use --purge to remove them.\n' "${CONFIG_DIR}" "${STATE_DIR}"
fi
