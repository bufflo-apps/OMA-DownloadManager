#!/usr/bin/env bash
# OMA-DownloadManager v18 패키징 도우미
#   ./build-packages.sh            deb + rpm + AppImage (tauri bundle)
#   ./build-packages.sh deb|rpm|appimage|flatpak
#   ./build-packages.sh --dry-run  실행할 명령만 출력
set -euo pipefail
cd "$(dirname "$0")"
export PATH="$HOME/.cargo/bin:$PATH"

TARGET="${1:-all}"
DRY=0
[ "$TARGET" = "--dry-run" ] && { DRY=1; TARGET=all; }
[ "${2:-}" = "--dry-run" ] && DRY=1

run() { echo "+ $*"; [ "$DRY" = 1 ] || "$@"; }

case "$TARGET" in
  deb|rpm|appimage)
    # 번들 실패를 바이너리 빌드 성공으로 숨기지 않는다: 실패하면
    # 그 종료 코드와 로그를 그대로 보여주고 멈춘다.
    if ! cargo tauri --version >/dev/null 2>&1; then
      echo "cargo-tauri CLI가 없습니다. 설치: cargo install tauri-cli --version '^2'"
      [ "$DRY" = 1 ] || exit 1
    fi
    run cargo tauri build --bundles "$TARGET" --manifest-path src-tauri/Cargo.toml
    ;;
  flatpak)
    if command -v flatpak-builder >/dev/null 2>&1; then
      run flatpak-builder --user --install --force-clean build-flatpak \
        packaging/com.bufflo.bufflodownloadmanager.yml
    else
      echo "flatpak-builder가 없습니다. 설치: sudo apt install flatpak-builder (또는 pacman -S flatpak-builder)"
      echo "매니페스트: packaging/com.bufflo.bufflodownloadmanager.yml"
      [ "$DRY" = 1 ] || exit 1
    fi
    ;;
  all)
    # tauri.conf.json bundle.targets = appimage, deb, rpm
    if cargo tauri --version >/dev/null 2>&1; then
      run cargo tauri build
    else
      echo "cargo-tauri CLI가 없습니다. 설치: cargo install tauri-cli --version '^2'"
      echo "대신 릴리스 바이너리만 빌드합니다."
      run bash -c "cd src-tauri && cargo build --release"
    fi
    echo "Flatpak은 따로: ./build-packages.sh flatpak"
    ;;
  *) echo "사용법: $0 [all|deb|rpm|appimage|flatpak] [--dry-run]"; exit 1 ;;
esac
