#!/usr/bin/env sh
set -eu

SCRIPT_DIR="$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)"
BIN_DIR="${HOME}/.local/bin"
APP_DIR="${HOME}/.local/share/applications"
ICON_PNG_DIR="${HOME}/.local/share/icons/hicolor/512x512/apps"
ICON_SVG_DIR="${HOME}/.local/share/icons/hicolor/scalable/apps"

mkdir -p "$BIN_DIR" "$APP_DIR" "$ICON_PNG_DIR" "$ICON_SVG_DIR"

install -m 0755 "$SCRIPT_DIR/CrateRun" "$BIN_DIR/CrateRun"
if [ -f "$SCRIPT_DIR/craterun" ]; then
  install -m 0755 "$SCRIPT_DIR/craterun" "$BIN_DIR/craterun"
fi
install -m 0644 "$SCRIPT_DIR/craterun.png" "$ICON_PNG_DIR/craterun.png"
install -m 0644 "$SCRIPT_DIR/craterun.svg" "$ICON_SVG_DIR/craterun.svg"
sed "s|^Exec=.*|Exec=$BIN_DIR/CrateRun|" "$SCRIPT_DIR/craterun.desktop" > "$APP_DIR/craterun.desktop"
chmod 0644 "$APP_DIR/craterun.desktop"

if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database "$APP_DIR" >/dev/null 2>&1 || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
  gtk-update-icon-cache -f -t "${HOME}/.local/share/icons/hicolor" >/dev/null 2>&1 || true
fi

echo "CrateRun installed to $BIN_DIR/CrateRun with desktop launcher and icon."
