#!/bin/bash
# Onspec installer: installs the latest release, or updates the copy you have.
#
#   curl -fsSL https://hold-baby.github.io/onspec/install.sh | bash
#
# It downloads the DMG for this Mac's chip from GitHub Releases, checks the app inside, quits a running Onspec,
# puts the new one in /Applications and opens it. Guides and settings are kept. No sudo.
#
# Options, set in front of `bash`:
#   ONSPEC_VERSION=0.1.0                install this version instead of the latest
#   ONSPEC_INSTALL_DIR=~/Applications   install somewhere else
set -euo pipefail

REPO="https://github.com/hold-baby/onspec"
BUNDLE_ID="io.github.hold-baby.onspec"

say() { printf '==> %s\n' "$*"; }
fail() {
  printf 'Onspec was not installed: %s\n' "$*" >&2
  exit 1
}

WORK=""
STAGED=""
DEST=""
cleanup() {
  # Stopped between taking the old app away and putting the new one there: the old one goes back.
  if [ -n "$STAGED" ] && [ -e "$STAGED/old.app" ] && [ ! -e "$DEST" ]; then
    mv "$STAGED/old.app" "$DEST" || { echo "Your previous Onspec is in $STAGED/old.app" >&2 && STAGED=""; }
  fi
  if [ -n "$WORK" ]; then
    hdiutil detach "$WORK/dmg" -quiet -force >/dev/null 2>&1 || true
    rm -rf "$WORK"
  fi
  if [ -n "$STAGED" ]; then rm -rf "$STAGED"; fi
}

# SIGTERM is a normal quit for Onspec: it saves and stops screen capture first.
quit_running() {
  pgrep -x -U "$(id -u)" Onspec >/dev/null || return 0
  say "Quitting the running Onspec"
  pkill -TERM -x -U "$(id -u)" Onspec || true
  for _ in $(seq 1 40); do
    pgrep -x -U "$(id -u)" Onspec >/dev/null || return 0
    sleep 0.25
  done
  fail "the running Onspec didn't quit. Quit it from its menu bar icon and run this again."
}

# Everything is in a function, called on the last line: a download cut off halfway runs nothing.
main() {
  [ "$(uname -s)" = Darwin ] || fail "it only runs on macOS."
  [ "$(id -u)" -ne 0 ] || fail "run this without sudo."
  local macos chip url dir version updating=""
  macos=$(sw_vers -productVersion)
  [ "${macos%%.*}" -ge 14 ] || fail "it needs macOS 14 or later, and this Mac has $macos."

  # Not `uname -m`: in a terminal running under Rosetta that says x86_64 on Apple silicon.
  if [ "$(sysctl -n hw.optional.arm64 2>/dev/null || true)" = 1 ]; then chip=apple-silicon; else chip=intel; fi

  if [ -n "${ONSPEC_INSTALL_DIR:-}" ]; then
    dir=$ONSPEC_INSTALL_DIR
  elif [ -w /Applications ]; then
    dir=/Applications
  else
    dir="$HOME/Applications" # an account that isn't an administrator
  fi
  mkdir -p "$dir" 2>/dev/null && [ -w "$dir" ] || fail "can't write to $dir."
  dir=$(cd "$dir" && pwd)
  DEST="$dir/Onspec.app"

  if [ -n "${ONSPEC_VERSION:-}" ]; then
    url="$REPO/releases/download/v${ONSPEC_VERSION#v}/Onspec-$chip.dmg"
  else
    url="$REPO/releases/latest/download/Onspec-$chip.dmg"
  fi

  trap cleanup EXIT
  trap 'exit 130' INT TERM
  WORK=$(mktemp -d)
  mkdir "$WORK/dmg"
  say "Downloading $url"
  curl --proto '=https' --proto-redir '=https' -fL --retry 3 --progress-bar -o "$WORK/Onspec.dmg" "$url" ||
    fail "the download failed. Check your connection, or see $REPO/releases."

  hdiutil attach "$WORK/Onspec.dmg" -nobrowse -readonly -noautoopen -quiet -mountpoint "$WORK/dmg" </dev/null ||
    fail "the downloaded DMG can't be opened."
  # Copy next to the destination first, so that the swap below is two renames and never leaves half an app.
  STAGED=$(mktemp -d "$dir/.onspec-install.XXXXXX")
  ditto "$WORK/dmg/Onspec.app" "$STAGED/Onspec.app" || fail "copying the app to $dir failed."
  codesign --verify --strict "$STAGED/Onspec.app" 2>/dev/null || fail "the downloaded app is damaged."
  [ "$(defaults read "$STAGED/Onspec.app/Contents/Info" CFBundleIdentifier 2>/dev/null)" = "$BUNDLE_ID" ] ||
    fail "the download doesn't contain Onspec."
  version=$(defaults read "$STAGED/Onspec.app/Contents/Info" CFBundleShortVersionString)

  quit_running
  if [ -e "$DEST" ]; then
    updating=1
    mv "$DEST" "$STAGED/old.app" ||
      fail "macOS didn't allow replacing $DEST. Allow your terminal in System Settings > Privacy & Security > App Management, or move the old app to the Trash, and run this again."
  fi
  mv "$STAGED/Onspec.app" "$DEST" || fail "couldn't move the app to $DEST."

  say "Installed Onspec $version in $dir"
  open "$DEST" || say "Open it from $dir."
  if [ -n "$updating" ]; then
    echo "    If the magnifier and snapping stay off, remove Onspec from System Settings > Privacy & Security >"
    echo "    Screen Recording with the - button, then allow it again: macOS may take an update for a new app."
  else
    echo "    It lives in the menu bar. Allow Screen Recording when macOS asks."
  fi
}

main "$@"
