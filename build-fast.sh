#!/usr/bin/env bash
# 빠른 테스트 빌드 (프로젝트 폴더 안에 넣고 실행) — OMA-DownloadManager 내장 템플릿
#
#   ./build-fast.sh            디버그 빌드, AppImage 없이 실행 파일만 (가장 빠름)
#   ./build-fast.sh release    릴리스 빌드, AppImage 없이 실행 파일만
#   ./build-fast.sh appimage   기존 build-appimage.sh 로 설치까지 (--install-deps 없음)
#   ./build-fast.sh --dry-run  실행할 명령만 출력
#
# 핵심:
# - 테스트할 때마다 AppImage(squashfs 압축)를 만들지 않습니다.
# - 같은 target 폴더를 재사용해 증분 빌드합니다. target 을 지우지 마세요.
# - mold 링커가 있으면 자동으로 씁니다 (링크 단계가 빨라집니다).
# - sccache 는 기본 꺼짐입니다. USE_SCCACHE=1 일 때만 켜고, 그때는
#   증분 빌드를 끕니다 (둘을 같이 쓰면 sccache 가 증분을 막습니다).
#   sccache 는 폴더를 새로 풀거나 프로젝트를 오갈 때 유리하고,
#   같은 폴더에서 조금씩 고칠 때는 증분 빌드가 보통 더 빠릅니다.
set -euo pipefail
cd "$(dirname "$0")"

# v12 트레이 아이콘 빌드 의존성 확인 (없으면 빌드 실패 전에 안내)
if command -v pkg-config >/dev/null 2>&1; then
  if ! pkg-config --exists ayatana-appindicator3-0.1 2>/dev/null \
     && ! pkg-config --exists appindicator3-0.1 2>/dev/null; then
    echo "주의: appindicator 개발 라이브러리가 없습니다 (트레이 아이콘 빌드에 필요)."
    echo "  Ubuntu: sudo apt install libayatana-appindicator3-dev"
    echo "  Arch:   sudo pacman -S libayatana-appindicator"
  fi
fi

MODE="debug"
DRY_RUN=0
for arg in "$@"; do
  case "$arg" in
    debug|release|appimage) MODE="$arg" ;;
    --dry-run) DRY_RUN=1 ;;
    -h|--help) sed -n '2,17p' "$0"; exit 0 ;;
    *) echo "모르는 옵션: $arg (debug / release / appimage / --dry-run)"; exit 1 ;;
  esac
done

if [ "$MODE" = "appimage" ]; then
  CMD=(./build-appimage.sh --install)
else
  # 링커: mold 가 있으면 사용
  if command -v mold >/dev/null 2>&1; then
    export RUSTFLAGS="${RUSTFLAGS:-} -C link-arg=-fuse-ld=mold"
    echo "mold 링커 사용"
  else
    echo "mold 없음 — 기본 링커 사용 (설치하면 링크가 빨라집니다)"
  fi

  if [ "${USE_SCCACHE:-0}" = "1" ] && command -v sccache >/dev/null 2>&1; then
    export RUSTC_WRAPPER=sccache
    export CARGO_INCREMENTAL=0
    echo "sccache 사용 (증분 빌드 끔)"
  else
    export CARGO_INCREMENTAL=1
    echo "증분 빌드 사용"
  fi

  if [ "$MODE" = "debug" ]; then
    CMD=(cargo tauri build --debug --no-bundle)
  else
    CMD=(cargo tauri build --no-bundle)
  fi
fi


# aria2c 동봉 준비: 시스템 aria2c를 src-tauri/binaries/에 복사해 둡니다.
# (AppImage 빌드는 이걸 externalBin으로 넣고, 빠른 빌드는 빌드 후
#  실행 파일 옆에 복사해 멀티 다운로드·토렌트가 바로 되게 합니다.)
stage_aria2c() {
  local triple src
  triple="$(rustc -vV 2>/dev/null | sed -n 's/^host: //p' || true)"
  [ -n "$triple" ] || triple="x86_64-unknown-linux-gnu"
  src="$(command -v aria2c || true)"
  if [ -n "$src" ]; then
    mkdir -p src-tauri/binaries
    cp "$src" "src-tauri/binaries/aria2c-$triple"
    chmod +x "src-tauri/binaries/aria2c-$triple"
    echo "aria2c 준비: src-tauri/binaries/aria2c-$triple"
  else
    echo "주의: aria2c 없음 — 멀티 다운로드·토렌트에는 aria2 설치가 필요합니다."
  fi
}
stage_aria2c

echo "실행: ${CMD[*]}"
if [ "$DRY_RUN" = "1" ]; then
  exit 0
fi

time "${CMD[@]}"

if [ "$MODE" != "appimage" ]; then
  TARGET_DIR="$(cargo metadata --manifest-path src-tauri/Cargo.toml \
    --format-version 1 --no-deps 2>/dev/null \
    | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])' \
    2>/dev/null || true)"
  if [ -n "${TARGET_DIR:-}" ]; then
    BIN="$(ls -t "$TARGET_DIR/$MODE"/* 2>/dev/null | grep -v '\.d$' | head -1)"
    if [ -f "$BIN" ]; then
      echo "실행 파일: $BIN"
      # aria2c를 실행 파일 옆에 두면 앱이 PATH보다 먼저 찾습니다.
      for staged in src-tauri/binaries/aria2c-*; do
        [ -f "$staged" ] && cp "$staged" "$(dirname "$BIN")/aria2c" && chmod +x "$(dirname "$BIN")/aria2c"
      done
    fi
  fi
fi
