#!/bin/sh
# whatRust Flatpak installer.
#
#   curl -fsSL https://raw.githubusercontent.com/karem505/whatRust/master/install-flatpak.sh | sh
#   ./install-flatpak.sh --update
#   ./install-flatpak.sh --uninstall
set -eu

APP_ID="io.github.karem505.whatRust"
BASE_URL="https://github.com/karem505/whatRust/releases/latest/download"
FLATHUB_REPO="https://dl.flathub.org/repo/flathub.flatpakrepo"

usage() {
  cat <<EOF
Usage: install-flatpak.sh [--install|--update|--uninstall]

  --install    Download the latest bundle and install it for the current user (default).
  --update     Download the latest bundle and reinstall it, updating runtime deps.
  --uninstall  Remove whatRust from the current user's Flatpak installation.
EOF
}

MODE="install"
case "${1:-}" in
  ""|--install) MODE="install" ;;
  --update) MODE="update" ;;
  --uninstall) MODE="uninstall" ;;
  -h|--help) usage; exit 0 ;;
  *)
    printf 'Unknown option: %s\n\n' "$1" >&2
    usage >&2
    exit 2
    ;;
esac
if [ "$#" -gt 1 ]; then
  printf '%s\n\n' "Too many arguments." >&2
  usage >&2
  exit 2
fi

# Verify the Flatpak CLI before doing anything else. Fresh installs may not have
# it, and a clear message beats a confusing "command not found" later.
if ! command -v flatpak >/dev/null 2>&1; then
  printf '%s\n' "Flatpak is required. Install it from https://flatpak.org/setup/ and run this installer again." >&2
  exit 1
fi

# The app bundle relies on a runtime (org.gnome.Platform) that is pulled from
# Flathub. Without a configured remote, `flatpak install` fails on a fresh
# Ubuntu/Fedora/Arch install, so make sure the user remote exists first.
ensure_flathub() {
  # A user or system remote both work for pulling the runtime, so only add one
  # when neither installation already knows about Flathub.
  if flatpak remotes --user --columns=name 2>/dev/null | grep -qx flathub; then
    return 0
  fi
  if flatpak remotes --system --columns=name 2>/dev/null | grep -qx flathub; then
    return 0
  fi
  printf '%s\n' "Configuring the Flathub remote for the current user..."
  if ! flatpak remote-add --if-not-exists --user flathub "$FLATHUB_REPO"; then
    printf '%s\n' "Could not add the Flathub remote. Check your network connection and permissions, then try again." >&2
    exit 1
  fi
}

# Make sure the runtime the installed bundle asks for is actually present. The
# bundle normally pulls it automatically, but an interrupted install or a
# missing remote can leave the app unlaunchable.
ensure_runtime() {
  RUNTIME="$(flatpak info --user --show-runtime "$APP_ID" 2>/dev/null || true)"
  [ -n "$RUNTIME" ] || return 0
  if flatpak info --user "$RUNTIME" >/dev/null 2>&1; then
    return 0
  fi
  printf 'Installing required runtime %s from Flathub...\n' "$RUNTIME"
  flatpak install --user -y "$RUNTIME"
}

if [ "$MODE" = "uninstall" ]; then
  if flatpak info --user "$APP_ID" >/dev/null 2>&1; then
    flatpak uninstall --user -y "$APP_ID"
  elif flatpak info --system "$APP_ID" >/dev/null 2>&1; then
    printf '%s\n' "whatRust is installed system-wide; uninstalling it requires administrator privileges."
    flatpak uninstall --system -y "$APP_ID"
  else
    printf '%s\n' "whatRust is not installed."
  fi
  exit 0
fi

if ! command -v curl >/dev/null 2>&1; then
  printf '%s\n' "curl is required to download whatRust." >&2
  exit 1
fi

# Match the release asset names for both supported architectures.
case "$(uname -m)" in
  x86_64|amd64) ARCH="x86_64" ;;
  aarch64|arm64) ARCH="aarch64" ;;
  *)
    printf 'Unsupported architecture: %s\n' "$(uname -m)" >&2
    exit 1
    ;;
esac

TMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/whatrust-flatpak.XXXXXX")"
TMP="$TMP_DIR/whatRust_${ARCH}.flatpak"
cleanup() {
  rm -f "$TMP"
  rmdir "$TMP_DIR" 2>/dev/null || :
}
trap cleanup EXIT
trap 'exit 1' HUP INT TERM

ensure_flathub

curl -fL --retry 3 --progress-bar \
  "$BASE_URL/whatRust_${ARCH}.flatpak" -o "$TMP"
if flatpak info --user "$APP_ID" >/dev/null 2>&1; then
  flatpak install --user --reinstall -y "$TMP"
else
  flatpak install --user -y "$TMP"
fi
ensure_runtime

# Every Flatpak app fails to start ("bwrap: Can't find source path
# .../doc/by-app/...") when the document portal is running but its FUSE mount
# at $XDG_RUNTIME_DIR/doc has gone away. Restarting the portal remounts it.
DOC_DIR="${XDG_RUNTIME_DIR:-/run/user/$(id -u)}/doc"
if [ -d "$DOC_DIR" ] && command -v mountpoint >/dev/null 2>&1 \
  && ! mountpoint -q "$DOC_DIR"; then
  printf '%s\n' "The Flatpak document portal is not mounted; restarting it."
  systemctl --user restart xdg-document-portal.service 2>/dev/null || :
  sleep 1
  if ! mountpoint -q "$DOC_DIR"; then
    printf '%s\n' "Could not remount $DOC_DIR. If whatRust does not open, log out and back in." >&2
  fi
fi

if [ "$MODE" = "update" ]; then
  printf '%s\n' "whatRust is updated. Launch it from your application menu or run:"
else
  printf '%s\n' "whatRust is installed. Launch it from your application menu or run:"
fi
printf '  flatpak run %s\n' "$APP_ID"
