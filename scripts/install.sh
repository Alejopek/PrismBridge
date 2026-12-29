#!/usr/bin/env bash
set -euo pipefail

YES=0
ENABLE=0
BUILD=1

usage() {
  cat <<'EOF'
Usage: scripts/install.sh [--yes] [--enable] [--no-build]

Build PrismBridge in release mode (--locked) and install it for the current user:
  binary: ~/.local/bin/prismbridge
  unit:   ${XDG_CONFIG_HOME:-~/.config}/systemd/user/prismbridge.service

Options:
  --yes       Overwrite differing existing files without prompting
  --enable    Run systemctl --user daemon-reload and enable --now prismbridge
  --no-build  Skip cargo build (use an existing target/release/prismbridge)
  -h, --help  Show this help
EOF
}

while [ $# -gt 0 ]; do
  case "$1" in
    --yes) YES=1 ;;
    --enable) ENABLE=1 ;;
    --no-build) BUILD=0 ;;
    -h|--help) usage; exit 0 ;;
    *) printf 'install.sh: unknown option: %s\n' "$1" >&2; usage >&2; exit 2 ;;
  esac
  shift
done

if [ "$(id -u)" -eq 0 ]; then
  printf 'install.sh: do not run as root; this installs for one user.\n' >&2
  exit 1
fi

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BIN_DIR="${HOME}/.local/bin"
CONFIG_HOME="${XDG_CONFIG_HOME:-${HOME}/.config}"
if [[ "${CONFIG_HOME}" != /* ]]; then
  CONFIG_HOME="${HOME}/.config"
fi
UNIT_DIR="${CONFIG_HOME}/systemd/user"

BIN_SRC="${REPO_ROOT}/target/release/prismbridge"
UNIT_SRC="${REPO_ROOT}/systemd/prismbridge.service"
BIN_DST="${BIN_DIR}/prismbridge"
UNIT_DST="${UNIT_DIR}/prismbridge.service"

if [ "${BUILD}" -eq 1 ]; then
  if ! command -v cargo >/dev/null 2>&1; then
    printf 'install.sh: cargo not found in PATH.\n' >&2
    exit 1
  fi
  (cd "${REPO_ROOT}" && cargo build --release --locked)
fi

if [ ! -f "${BIN_SRC}" ]; then
  printf 'install.sh: built binary not found at %s\n' "${BIN_SRC}" >&2
  exit 1
fi

if [ ! -f "${UNIT_SRC}" ]; then
  printf 'install.sh: unit template not found at %s\n' "${UNIT_SRC}" >&2
  exit 1
fi

confirm_overwrite() {
  local dst="$1"
  if [ "${YES}" -eq 1 ]; then
    return 0
  fi
  if [ ! -t 0 ]; then
    printf 'install.sh: %s exists and differs (re-run with --yes to overwrite).\n' "${dst}" >&2
    return 1
  fi
  local reply
  printf '%s exists and differs. Overwrite? [y/N] ' "${dst}" >&2
  read -r reply
  case "${reply}" in
    y|Y|yes|YES) return 0 ;;
    *) printf 'install.sh: skipped %s\n' "${dst}"; return 1 ;;
  esac
}

install_if_changed() {
  local src="$1"
  local dst="$2"
  local mode="$3"

  if [ -e "${dst}" ] && cmp -s "${src}" "${dst}"; then
    printf 'Unchanged: %s\n' "${dst}"
    return 0
  fi
  if [ -e "${dst}" ]; then
    confirm_overwrite "${dst}" || return 0
  fi
  mkdir -p "$(dirname "${dst}")"
  install -m "${mode}" "${src}" "${dst}"
  printf 'Installed: %s\n' "${dst}"
}

TMP_UNIT="$(mktemp)"
trap 'rm -f "${TMP_UNIT}"' EXIT

sed "s|^ExecStart=.*|ExecStart=${BIN_DST} daemon|" "${UNIT_SRC}" > "${TMP_UNIT}"

install_if_changed "${BIN_SRC}" "${BIN_DST}" 0755
install_if_changed "${TMP_UNIT}" "${UNIT_DST}" 0644

if [ "${ENABLE}" -eq 1 ]; then
  if ! command -v systemctl >/dev/null 2>&1; then
    printf 'install.sh: systemctl not found; cannot enable service.\n' >&2
    exit 1
  fi
  systemctl --user daemon-reload
  systemctl --user enable --now prismbridge.service
  printf 'Enabled and started prismbridge.service.\n'
else
  cat <<EOF

Next steps:
  1. Ensure ${BIN_DIR} is in your PATH.
  2. Reload and start the user service:
       systemctl --user daemon-reload
       systemctl --user enable --now prismbridge.service
  3. Pair with Aeri and Prism:
       prismbridge pair aeri
       prismbridge pair phone
       prismbridge pair phone --live   # optional, for live view and control
  4. Check status:
       prismbridge doctor
EOF
fi
