#!/bin/sh
# whatRust one-line installer — Linux & macOS.
#
#   curl -fsSL https://raw.githubusercontent.com/karem505/whatRust/master/install.sh | sh
#
# Downloads the latest published GitHub release and installs it
# (AppImage on Linux, .app into /Applications on macOS). No build toolchain needed.
#
# Downloads are staged in a temporary directory and verified against the
# release's SHA256SUMS before anything is moved into place. A .bak copy of
# the previous binary is retained, so `./install.sh --rollback` restores it.
set -eu

REPO="karem505/whatRust"
APP="whatRust"
API="https://api.github.com/repos/${REPO}/releases/latest"

red() { printf '\033[31m%s\033[0m\n' "$*" >&2; }
grn() { printf '\033[32m%s\033[0m\n' "$*"; }
have() { command -v "$1" >/dev/null 2>&1; }

fetch() {
  if have curl; then curl -fsSL "$1"
  elif have wget; then wget -qO- "$1"
  else red "This installer needs 'curl' or 'wget'."; exit 1
  fi
}
download() {
  if have curl; then curl -fL --progress-bar -o "$2" "$1"
  else wget -O "$2" "$1"
  fi
}
# First asset download URL matching regex $1 (empty if none).
pick() { printf '%s\n' "$ASSETS" | grep -iE "$1" | head -n1 || true; }

# SHA-256 of a file: sha256sum on Linux, shasum on macOS.
sha256_of() {
  if have sha256sum; then sha256sum "$1" | awk '{print $1}';
  elif have shasum; then shasum -a 256 "$1" | awk '{print $1}';
  else red "This installer needs 'sha256sum' (Linux) or 'shasum' (macOS) to verify checksums."; return 1; fi
}

# Verify the release asset $1 (the file at $2 in staging dir $3) against the
# release's SHA256SUMS, downloading the sums file when the release carries one.
verify_sums() {
  file="$1"; path="$2"; dir="$3"
  SUMS_URL=$(pick 'SHA256SUMS')
  if [ -z "$SUMS_URL" ]; then
    red "Warning: the release has no SHA256SUMS; cannot verify ${file}."
    return 0
  fi
  download "$SUMS_URL" "$dir/SHA256SUMS"
  expected=$(sed -n "s/^\([0-9a-f]\{64\}\)  ${file}\$/\1/p" "$dir/SHA256SUMS")
  if [ -z "$expected" ]; then
    red "No SHA256SUMS entry for ${file}; refusing to install (target left untouched)."
    exit 1
  fi
  actual=$(sha256_of "$path") || exit 1
  if [ "$actual" != "$expected" ]; then
    red "Checksum mismatch for ${file}: expected ${expected}, got ${actual}. Aborting."
    exit 1
  fi
  grn "SHA-256 verified: ${file}"
}

# Restore the previous binary from its .bak copy (one-command rollback).
rollback() {
  OS=$(uname -s)
  case "$OS" in
    Linux)
      OUT="${HOME}/.local/bin/${APP}.AppImage"
      if [ -f "${OUT}.bak" ]; then
        mv -f "${OUT}.bak" "$OUT"
        grn "Rolled back to the previous version (${OUT} restored from .bak)."
        exit 0
      fi
      red "No .bak copy found at ${OUT}.bak; nothing to roll back."
      exit 1
      ;;
    Darwin)
      for d in /Applications/*.app; do
        [ -e "$d" ] || continue
        b="${d}.bak"
        if [ -e "$b" ]; then
          rm -rf "$d"
          mv "$b" "$d"
          grn "Rolled back to the previous version ($(basename "$d") restored from .bak)."
          exit 0
        fi
      done
      red "No .bak copy found in /Applications."
      exit 1
      ;;
  esac
}

if [ "${1:-}" = "--rollback" ]; then
  rollback
fi

OS=$(uname -s)
ARCH=$(uname -m)
grn "Installing ${APP} (latest) for ${OS}/${ARCH}…"

JSON=$(fetch "$API") || { red "Couldn't reach the GitHub release. Is ${REPO} public with a published release?"; exit 1; }
ASSETS=$(printf '%s' "$JSON" | tr ',' '\n' | grep browser_download_url | sed -E 's/.*"(https:[^"]+)".*/\1/')
[ -n "$ASSETS" ] || { red "No release assets found — the release build may still be running. Try again shortly."; exit 1; }

case "$OS" in
  Linux)
    case "$ARCH" in
      aarch64|arm64) PAT='_aarch64\.AppImage$' ;;
      *)             PAT='_(amd64|x86_64)\.AppImage$' ;;
    esac
    URL=$(pick "$PAT")
    [ -n "$URL" ] || { red "No ${ARCH} .AppImage asset in the latest release."; exit 1; }
    DEST="${HOME}/.local/bin"; mkdir -p "$DEST"
    OUT="${DEST}/${APP}.AppImage"
    # Rollback first: restore the previous binary from its .bak copy.
    if [ -f "${OUT}.bak" ]; then
      mv -f "${OUT}.bak" "$OUT"
      grn "Rolled back to the previous version (${OUT} restored from .bak)."
      exit 0
    fi
    # Stage the download in a temp dir inside DEST so the move below is an
    # atomic rename on the same filesystem.
    STAGE=$(mktemp -d "${DEST}/.whatrust-install.XXXXXX")
    trap 'rm -rf "$STAGE"' EXIT
    ASSET_NAME=$(basename "$URL")
    grn "Downloading $(basename "$URL")…"
    download "$URL" "${STAGE}/${ASSET_NAME}"
    verify_sums "$ASSET_NAME" "${STAGE}/${ASSET_NAME}" "$STAGE"
    # Retain a .bak copy of the previous binary before replacing it.
    if [ -f "$OUT" ]; then
      cp -p "$OUT" "${OUT}.bak"
      grn "Previous version saved to ${OUT}.bak (rollback with: install.sh --rollback)"
    fi
    chmod +x "${STAGE}/${ASSET_NAME}"
    mv -f "${STAGE}/${ASSET_NAME}" "$OUT"
    rm -rf "$STAGE"
    APPS="${HOME}/.local/share/applications"; mkdir -p "$APPS"
    cat > "${APPS}/whatrust.desktop" <<EOF
[Desktop Entry]
Version=1.0
Type=Application
Name=${APP}
Comment=Lightweight unofficial WhatsApp Web client
Icon=whatrust
Exec=${OUT} %u
Terminal=false
Categories=Network;InstantMessaging;
Keywords=WhatsApp;WhatsApp Web;chat;messaging;multi-account;
MimeType=x-scheme-handler/whatsapp;
StartupWMClass=io.github.karem505.whatRust
X-GNOME-UsesNotifications=true
EOF
    # Open whatsapp:// links ("Open app" buttons on websites) in whatRust, unless
    # the user already picked another handler.
    have update-desktop-database && update-desktop-database "$APPS" >/dev/null 2>&1 || true
    if have xdg-mime && [ -z "$(xdg-mime query default x-scheme-handler/whatsapp 2>/dev/null)" ]; then
      xdg-mime default whatrust.desktop x-scheme-handler/whatsapp >/dev/null 2>&1 || true
    fi
    grn "Installed to ${OUT}"
    grn "Launch '${APP}' from your app menu, or run: ${OUT}"
    grn "(If it won't start, your system may need FUSE: 'sudo apt install libfuse2', or run with --appimage-extract-and-run.)"
    ;;
  Darwin)
    case "$ARCH" in
      arm64|aarch64) PAT='aarch64|arm64' ;;
      *)             PAT='x64|x86_64|intel' ;;
    esac
    # Prefer the universal DMG (one signed, notarized build for both
    # architectures); fall back to an architecture-specific one, then any DMG.
    URL=$(pick 'universal.*\.dmg$')
    [ -n "$URL" ] || URL=$(pick "(${PAT}).*\.dmg$")
    [ -n "$URL" ] || URL=$(pick '\.dmg$')
    [ -n "$URL" ] || { red "No .dmg asset in the latest release."; exit 1; }
    TMP=$(mktemp -d); DMG="${TMP}/${APP}.dmg"
    # Mount at a private path instead of parsing hdiutil's output: with the
    # image already open, macOS picks "/Volumes/whatRust 1", whose space the old
    # parsing split on (#58). The trap detaches and cleans up on every exit.
    MNT="${TMP}/mnt"
    mkdir "$MNT"
    trap 'hdiutil detach "$MNT" >/dev/null 2>&1 || true; rm -rf "$TMP"' EXIT
    trap 'exit 1' HUP INT TERM
    grn "Downloading $(basename "$URL")…"
    download "$URL" "$DMG"
    verify_sums "$(basename "$URL")" "$DMG" "$TMP"
    hdiutil attach -nobrowse -readonly -mountpoint "$MNT" "$DMG" >/dev/null
    BUNDLE=$(find "$MNT" -maxdepth 1 -name '*.app' | head -n1)
    [ -n "$BUNDLE" ] || { red "No .app inside the dmg."; exit 1; }
    NAME=$(basename "$BUNDLE")
    TARGET="/Applications/${NAME}"
    BAK="${TARGET}.bak"
    # Retain a .bak copy of the previous install before replacing it.
    if [ -d "$TARGET" ]; then
      rm -rf "$BAK"
      cp -R "$TARGET" "$BAK"
      grn "Previous version saved to ${BAK} (rollback with: install.sh --rollback)"
    fi
    grn "Installing ${NAME} to /Applications…"
    rm -rf "$TARGET"
    cp -R "$BUNDLE" "$TARGET"
    # A notarized build passes Gatekeeper on its own. If this release was built
    # without Apple credentials it is unsigned, so clear the quarantine flag.
    xattr -dr com.apple.quarantine "$TARGET" 2>/dev/null || true
    grn "Installed to ${TARGET}"
    grn "Launch it from Launchpad or /Applications."
    ;;
  *)
    red "Unsupported OS: ${OS}. See the README for manual install."
    exit 1
    ;;
esac
grn "Done. ✅"
