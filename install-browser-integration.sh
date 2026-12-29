#!/usr/bin/env bash
# Install the oma-download:// protocol handler for OMA-DownloadManager.
#
#   ./install-browser-integration.sh [path-to-app-or-AppImage]
#
# With no argument it looks for oma-downloadmanager / bufflodownloadmanager
# on PATH, then for an AppImage next to this script. It writes a desktop
# file to ~/.local/share/applications, registers x-scheme-handler/oma-download
# as the default, and prints the browser-extension install steps.
set -euo pipefail
cd "$(dirname "$0")"

APP="${1:-}"
if [ -z "$APP" ]; then
  APP="$(command -v oma-downloadmanager || command -v bufflodownloadmanager || true)"
fi
if [ -z "$APP" ]; then
  APP="$(ls -t ./OMA-DownloadManager*.AppImage ./*.AppImage 2>/dev/null | head -1 || true)"
fi
if [ -z "$APP" ] || [ ! -e "$APP" ]; then
  echo "앱 실행 파일/AppImage 경로를 인자로 주세요:" >&2
  echo "  ./install-browser-integration.sh /path/to/OMA-DownloadManager.AppImage" >&2
  exit 1
fi
APP="$(cd "$(dirname "$APP")" && pwd)/$(basename "$APP")"
chmod +x "$APP" 2>/dev/null || true

APPS_DIR="$HOME/.local/share/applications"
ICON_DIR="$HOME/.local/share/icons/hicolor/512x512/apps"
mkdir -p "$APPS_DIR" "$ICON_DIR"
sed "s|__APP_PATH__|$APP|g" packaging/oma-downloadmanager.desktop \
  > "$APPS_DIR/oma-downloadmanager.desktop"
if [ -f src-tauri/icons/512x512.png ]; then
  cp src-tauri/icons/512x512.png "$ICON_DIR/oma-downloadmanager.png"
fi
command -v update-desktop-database >/dev/null 2>&1 \
  && update-desktop-database "$APPS_DIR" || true
if command -v xdg-mime >/dev/null 2>&1; then
  xdg-mime default oma-downloadmanager.desktop x-scheme-handler/oma-download || true
fi

cat <<EOF
설치 완료: $APPS_DIR/oma-downloadmanager.desktop
  Exec=$APP %u
  oma-download:// 링크 기본 앱으로 등록했습니다.

브라우저 확장 설치:
  1) 앱 실행 → "브라우저 연동" 영역에서 토큰 복사
  2) Chrome/Brave/Edge: chrome://extensions → 개발자 모드 → 압축해제된 확장 로드
     → 이 폴더의 browser-extension/ 선택
  3) 확장 옵션에 토큰 붙여넣기 → 저장 → 연결 테스트
  Firefox는 browser-extension/README.md의 임시 설치 안내를 보세요.
EOF
