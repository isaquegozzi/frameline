#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BIN_DIR="${HOME}/.local/bin"
APP_DIR="${HOME}/.local/share/applications"
ICON_DIR="${HOME}/.local/share/icons/hicolor/256x256/apps"

DESKTOP_SRC="${ROOT_DIR}/apps/desktop/src-tauri/target/release/frameline-desktop"
CLI_SRC="${ROOT_DIR}/target/release/frameline"
ICON_SRC="${ROOT_DIR}/apps/desktop/src-tauri/icons/icon.png"

if [[ ! -x "${DESKTOP_SRC}" ]]; then
  echo "Building standalone frameline-desktop (custom-protocol)..."
  (cd "${ROOT_DIR}/apps/desktop" && pnpm build)
  (cd "${ROOT_DIR}/apps/desktop/src-tauri" && cargo build --release --bin frameline-desktop --features tauri/custom-protocol)
fi

if [[ ! -x "${CLI_SRC}" ]]; then
  echo "Building frameline CLI..."
  (cd "${ROOT_DIR}" && cargo build --release --bin frameline)
fi

mkdir -p "${BIN_DIR}" "${APP_DIR}" "${ICON_DIR}"

install -m 0755 "${DESKTOP_SRC}" "${BIN_DIR}/frameline-desktop"
install -m 0755 "${CLI_SRC}" "${BIN_DIR}/frameline"
install -m 0644 "${ICON_SRC}" "${ICON_DIR}/frameline.png"

cat > "${APP_DIR}/frameline.desktop" <<EOF
[Desktop Entry]
Version=1.0
Type=Application
Name=Frameline
GenericName=Screen Recorder & Demo Studio
Comment=Native Rust + wgpu screen recorder and demo studio
Exec=${BIN_DIR}/frameline-desktop
TryExec=${BIN_DIR}/frameline-desktop
Icon=${ICON_DIR}/frameline.png
Terminal=false
Categories=AudioVideo;Video;Recorder;
Keywords=screen;recorder;video;studio;capture;demo;
StartupWMClass=frameline-desktop
StartupNotify=true
EOF

chmod 0644 "${APP_DIR}/frameline.desktop"

if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database "${APP_DIR}" >/dev/null 2>&1 || true
fi

if command -v gtk-update-icon-cache >/dev/null 2>&1; then
  gtk-update-icon-cache -f -t "${HOME}/.local/share/icons/hicolor" >/dev/null 2>&1 || true
fi

if command -v desktop-file-validate >/dev/null 2>&1; then
  desktop-file-validate "${APP_DIR}/frameline.desktop"
fi

echo "Installed Frameline desktop app and CLI:"
echo "  Binary  : ${BIN_DIR}/frameline-desktop"
echo "  CLI     : ${BIN_DIR}/frameline"
echo "  Icon    : ${ICON_DIR}/frameline.png"
echo "  Launcher: ${APP_DIR}/frameline.desktop"
