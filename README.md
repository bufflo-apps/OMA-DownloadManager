# OMA-DownloadManager v18 (0.18.0)

> v18: 전수조사 문제 수정. 업데이트 확인·오류 로그·설정 백업·복원 버튼 4개가 JS 오류(msg 범위)로 백엔드를 부르지 못하던 것, 설정 백업/복원이 프런트 설정(localStorage)을 포함하지 않아 복원해도 재시작하면 옛 값으로 돌아가던 것(백업에 프런트 설정 포함, 복원 즉시 화면·백엔드 적용), 같은 이름·같은 크기 다른 내용 파일을 완료로 처리하고 작은 옛 파일 뒤에 이어붙여 손상시키던 것(출처 기록 해시·ETag·구간 샘플 검증, 검증 불가 시 옛 파일은 옆으로 옮기고 새로 받음), SSRF 내부망 차단 우회(IPv6 리터럴·localhost.·십진/16진 IP 등)와 리다이렉트 홉 검사, 쿠키·토큰의 리다이렉트/프로세스 인자 누출(도메인 고정 쿠키 파일 + 0600 설정 파일), 노래 탭 URL 인자 주입(--exec 등)과 file:// 커버 로컬 파일 유출 차단, RSS enclosure 파싱, 설정 파일 원자 쓰기와 깨진 설정 보존, Flatpak 매니페스트/메타인포, deb/rpm 의존성. 확장 manifest 0.18.0. **Build v18 only; v17 and below are forbidden.**

> v17: 실제 네트워크 테스트에서 찾은 버그 수정. aria2 자동 튜닝 piece-length 256K(aria2 최소 1M 미만)라 64MiB 미만 aria2 다운로드가 전부 실패하던 것, aria2 진행/속도를 파일 길이로 덮어써 속도 0·진행 부풀림이던 것, 링크 검사가 프록시 CONNECT 200만 보고 죽은 링크를 OK로 표시하던 것, yt-dlp 로그를 거꾸로 읽어 변환 전 파일명(.webm)을 잡던 것, 720/1080 포맷 선택에 폴백이 없어 직접 mp4 URL이 실패하던 것, 브라우저 UA를 403으로 막는 사이트에서 curl UA로 1회 재시도, 완료 시 잘못된 HEAD 총량을 실제 파일 크기로 정정. APP_VERSION 0.15.0으로 뒤처져 있던 것도 0.17.0으로 맞춤. 확장 manifest 0.17.0. **Build v17 only; v16 and below are forbidden.**


> v16: aria2가 없어도 기본 다운로드가 됩니다. 엔진이 aria2c로 저장·복원된 일반 파일 작업도 aria2가 없으면 curl 단일 연결로 자동 폴백하고(토렌트·마그넷만 aria2 필요), curl의 HTTP/2·3 강제 옵션은 https에만 붙입니다(로컬 http 서버 다운로드 보호). aria2가 없으면 화면에 "aria2 받기" 버튼이 나옵니다. 누르면 배포판 저장소 패키지(apt/pacman/dnf, 저장소 서명으로 해시 검증)를 sudo 없이 받아 `~/.local/share/oma-downloadmanager/tools`에 풀어 쓰고, 의존 패키지도 함께 받습니다. aria2는 GPL-2.0-or-later이며 패키지의 copyright를 `tools/aria2-COPYRIGHT`에, 출처·버전을 `tools/aria2-source.txt`에 남깁니다. 받기 실패 시에도 curl 기본 다운로드는 계속 됩니다. 확장 manifest 0.16.0. **Build v16 only; v15 and below are forbidden.**


> v15: deep-test bug fixes only (no UI/feature changes). Auto-classify now actually runs (the frontend post-action trigger omitted `classify_enabled`) and the date preset makes a real `YYYY-MM-DD` local-date folder instead of `day-<epoch-days>` (same fix for the `{date}` name rule); classify also works together with a move folder (classify subfolder inside it) and no longer nests an already-classified file. Song tab: a pasted URL candidate search sent `1:https://…` to yt-dlp and always failed — the URL now goes bare. Browser extension: cookie sending now requests host permission together with the cookies permission (cookies alone silently returned none); manifests synced to 0.15.0. Resume: resuming a running/queued job no longer spawns a second downloader for the same file, an already-complete file resumes to "done" instead of a range/416 error, and a full-size aria2-preallocated partial (`.aria2` control file present) is no longer mistaken for complete when re-added. Link check reads the last redirect block (redirect-to-404 was reported OK) and HEAD validators no longer leak across redirects. Page link grabber resolves relative links on a bare-origin page and `../`/`./` paths. Update check compares versions numerically (an older "latest" was announced as new). Restart no longer re-runs completion actions/stats/mirror-retry for restored done/error jobs (stable job key). Category detection adds opus/avi/mov/ts/svg/avif/hwp and no longer treats a dotless file named e.g. `zip` as an archive. **Build v15 only; v14 and below are forbidden.**

> v14: OMA-SongDown integrated (일반 다운로드 / 노래 tabs; existing SongDown settings/history DB paths kept), completion auto-classify presets, browser extension manifest synced to 0.14.0, update check, error-log export (consent first), settings backup/restore, deb/rpm/AppImage/Flatpak packaging. **Build v14 only; v13 and below are forbidden.**
> v13: common speed/security rules + advanced automation.
> aria2 auto-tuning by file size (piece/min-split/disk-cache/preallocation), yt-dlp concurrent fragments + optional aria2 external downloader, changed-row-only list updates with dynamic polling (500ms active / 3s idle, event-driven clipboard/browser), HTTP/2 (optional HTTP/3), torrent DHT/peer tuning, proxy/VPN interface, per-site rules, duplicate URL + same-hash detection, mirror retry, completion extract/rename/move/script/webhook, RSS/page watch, history export/import, time-of-day speed limits, torrent file selection + sequential/streaming priority + seed ratio, browser cookie profiles, speed graph + per-server stats, parallel link checking (max 16) with expiry-first ordering.
> Security: restrictive CSP, withGlobalTauri off (internal IPC), escaped external strings, argument-array/`--` injection guards for curl/aria2/yt-dlp, no shell `which`, poison-safe locks (no non-test unwrap), bridge token 0600 + age/rotation hint + origin check, cookie/Referer host allowlist + log masking, torrent select-file sanitizing, optional private-address (SSRF) blocking, delete/clear previews. Downloaded files are never executed; only a user-configured completion script runs.
> v12.1: build fix for two compile errors in v12 (missing `action` field, test string escaping). Verified with `cargo check --tests`.

## What's new in v12 — autostart, start minimized, system tray

- **Start at login**: the new "Start / tray" area has a "Start at
  login" toggle. It writes an XDG autostart entry
  (`~/.config/autostart/oma-downloadmanager.desktop`, respecting
  `XDG_CONFIG_HOME`); for AppImage builds the `Exec` line uses
  `$APPIMAGE` so it still works after reboot. Turning it off removes
  the file. The toggle reflects the actual file on disk.
- **Start minimized (tray only)**: "Start minimized" makes both login
  autostart (adds `--minimized` to the autostart `Exec`) and manual
  launches start hidden in the system tray, with no window flash
  (the window is created hidden and only shown when not minimized).
  `--minimized` / `--tray` / `--hidden` flags force it for one launch.
  A browser `oma-download://` launch still shows the window unless
  the flag is given. Launching the app again while it sits in the
  tray brings the window back (no second window).
- **System tray icon**: always present while running. Left-click
  toggles show/hide; right-click menu: Show, Hide, Pause all,
  Resume all, Quit (labels follow the Korean/English switch). If no
  tray host is available the app simply shows its window as before
  and the status chip says the tray is unavailable.
- **Close/minimize to tray** (both default off): "Close button hides
  to tray" and "Minimize hides to tray". While hidden, downloads,
  clipboard watch and the browser bridge keep running, and a backend
  thread keeps the queue advancing even if webview timers throttle.
  Quit from the tray menu really exits.
- Honest limits: building needs the appindicator dev library
  (Ubuntu `libayatana-appindicator3-dev`, Arch
  `libayatana-appindicator`; `--install-deps` covers it, and the
  AppImage bundles the runtime library). On stock GNOME the tray
  icon itself may only appear with the AppIndicator extension
  installed; KDE/XFCE/etc. show it natively. Autostart is XDG/Linux
  only.
- Check: bottom `omadownloadmanager-v12.1 · v0.12.1`; enable "Start at
  login" + "Start minimized", check
  `~/.config/autostart/oma-downloadmanager.desktop` contains
  `--minimized`, log out/in (or run the Exec line) and confirm only
  the tray icon appears; left-click it to show/hide, right-click for
  the menu; enable close-to-tray and close the window (downloads
  continue), then relaunch the app to bring the window back.
  **Do not build v11 or older for distribution.**

## v12에서 좋아진 것 — 자동 실행, 최소화 시작, 시스템 트레이

- **로그인 시 자동 실행**: 새 "시작 / 트레이" 영역의 토글을 켜면
  XDG 자동 실행 파일
  (`~/.config/autostart/oma-downloadmanager.desktop`,
  `XDG_CONFIG_HOME` 존중)이 만들어집니다. AppImage는 재부팅 후에도
  동작하도록 `Exec`에 `$APPIMAGE` 경로를 씁니다. 끄면 파일이
  지워지고, 토글은 실제 파일 상태를 반영합니다.
- **최소화된 상태로 시작 (트레이에만 표시)**: 켜면 로그인 자동
  실행(`Exec`에 `--minimized` 추가)과 직접 실행 모두 창이 번쩍이지
  않고 트레이에만 떠서 시작합니다(창을 숨긴 채 만들고 최소화
  시작이 아닐 때만 보여줍니다). `--minimized` / `--tray` /
  `--hidden` 옵션으로 한 번만 강제할 수도 있습니다. 브라우저
  `oma-download://` 실행은 옵션이 없으면 창을 보여줍니다. 트레이에
  있는 동안 앱을 다시 실행하면 창이 돌아옵니다(두 번째 창 없음).
- **시스템 트레이 아이콘**: 실행 중 항상 떠 있습니다. 왼쪽 클릭은
  보이기/숨기기, 오른쪽 클릭 메뉴는 열기/보이기·숨기기·전부
  일시정지·전부 이어받기·종료(한국어/영어 전환 연동)입니다.
  트레이를 표시할 수 없는 환경에서는 예전처럼 창을 보여주고,
  상태 칩에 트레이 사용 불가라고 표시합니다.
- **닫기/최소화 시 트레이로** (둘 다 기본 꺼짐): "닫기 버튼을
  누르면 트레이로 숨기기", "최소화하면 트레이로 숨기기". 숨겨진
  동안에도 다운로드·클립보드 감시·브라우저 연동이 계속 동작하고,
  백엔드 스레드가 대기열을 계속 진행시킵니다. 트레이 메뉴의
  종료는 실제로 앱을 끝냅니다.
- 솔직한 한계: 빌드에는 appindicator 개발 라이브러리가 필요합니다
  (Ubuntu `libayatana-appindicator3-dev`, Arch
  `libayatana-appindicator`. `--install-deps`에 포함, AppImage에는
  런타임 라이브러리 동봉). 기본 GNOME에서는 AppIndicator 확장이
  있어야 트레이 아이콘이 보일 수 있고, KDE/XFCE 등은 기본으로
  보입니다. 자동 실행은 XDG/Linux 전용입니다.
- 확인: 하단 `omadownloadmanager-v12.1 · v0.12.1`, "로그인 시 자동
  실행"+"최소화된 상태로 시작"을 켜고
  `~/.config/autostart/oma-downloadmanager.desktop`에
  `--minimized`가 있는지 확인, 로그아웃/로그인(또는 Exec 줄 실행)
  후 트레이 아이콘만 뜨는지 확인, 왼쪽 클릭 보이기/숨기기,
  오른쪽 클릭 메뉴, 닫기 시 트레이로 숨기기를 켜고 창 닫기
  (다운로드 계속) 후 앱 재실행으로 창 복귀 확인.
  **v11 이하는 배포용으로 빌드하지 마세요.**

---


## What's new in v11 — clipboard URL recognition + launch from the browser

- **Clipboard recognition (background)**: turning on “Watch clipboard for
  URLs” now uses a native watcher thread (`wl-paste` on Wayland,
  `xclip`/`xsel` on X11, polled ~800ms) so copied download URLs and
  magnet links are recognised even while the app is in the background.
  It is opt-in (default off), clipboard contents are never written to
  disk or logged, and the sidebar shows which backend is available
  (install `wl-clipboard` or `xclip` if none). With **“Auto-add copied
  download URLs”** also on (default off), direct file/magnet/.torrent
  URLs start downloading immediately with the current settings;
  non-direct page URLs are only put in the URL box (or auto-added as
  video/audio when that mode is selected). The same URL is not
  auto-added twice in a row.
- **Browser extension** (`browser-extension/`, Manifest V3): right-click
  a link/image/video/audio or the page → “Download with
  OMA-DownloadManager”, toolbar popup sends the current tab. Optional
  **download interception** (default off) cancels browser http(s)
  downloads and sends them to the app, handing them back to the browser
  if sending fails. Referer is sent by default; **cookies are opt-in**
  (optional permission, target URL only, never persisted by the app).
  Install: `chrome://extensions` → Developer mode → Load unpacked →
  `browser-extension/`, then paste the pairing token in the extension
  options. See `browser-extension/README.md` (incl. Firefox limits).
- **Local bridge**: the app listens on `127.0.0.1:17890`
  (`GET /health`, `POST /add`) for the extension. A pairing token
  (shown in the new “Browser integration” area, copy/regenerate there,
  stored `~/.config/oma-downloadmanager/bridge-token`, mode 0600) is
  required; only extension origins are accepted, other web origins are
  rejected. The bridge can be toggled off in the same area. Browser
  filename/referer/User-Agent/cookie are passed to aria2c/curl for that
  download only and are not saved in the queue.
- **`oma-download://` protocol**: `oma-download://add?url=<encoded>`
  links open in the app (forwarded to the running instance through a
  data-dir inbox, no second window). Run
  `./install-browser-integration.sh /path/to/OMA-DownloadManager.AppImage`
  once to register the desktop handler.
- Honest limits: the extension is not in any web store yet (load it
  unpacked; Firefox release builds need Mozilla signing for permanent
  install, temporary load works). Interception and cookies default
  off. Clipboard background watch needs `wl-paste`/`xclip`/`xsel` on
  Linux. No HLS/DASH grabbing or shutdown-when-done.
- Check: bottom `omadownloadmanager-v11 · v0.11.0`; enable clipboard
  watch, copy a file URL in another app (it lands in the box), enable
  auto-add and copy another (it starts); load the extension, paste the
  token, right-click a link and send it; test the `oma-download://`
  link in the Browser integration area after running the install
  script. **Do not build v10 or older for distribution.**

## v11에서 좋아진 것 — 클립보드 주소 인식 + 브라우저에서 바로 실행

- **클립보드 인식(백그라운드)**: “클립보드 주소 감시”를 켜면 네이티브
  감시 스레드(Wayland `wl-paste`, X11 `xclip`/`xsel`, 약 800ms
  간격)가 앱이 뒤에 있어도 복사한 다운로드 주소와 magnet 링크를
  인식합니다. 기본은 꺼짐(선택 켜기)이고, 클립보드 내용은 디스크에
  저장하거나 기록하지 않으며, 사이드바에 사용 중인 방식이 표시됩니다
  (없으면 `wl-clipboard`나 `xclip` 설치). **“복사한 다운로드 주소
  자동 추가”**까지 켜면(기본 꺼짐) 직접 파일/magnet/.torrent 주소는
  현재 설정으로 바로 다운로드를 시작하고, 일반 페이지 주소는
  입력칸에만 넣습니다(영상/음성 방식일 때는 그 방식으로 자동 추가).
  같은 주소는 연속으로 두 번 자동 추가하지 않습니다.
- **브라우저 확장** (`browser-extension/`, Manifest V3): 링크/이미지/
  영상/음성이나 페이지 우클릭 → “OMA-DownloadManager로 다운로드”,
  도구모음 팝업에서 현재 탭 보내기. 선택 기능인 **다운로드
  가로채기**(기본 꺼짐)는 브라우저 http(s) 다운로드를 취소해 앱으로
  보내고, 실패하면 브라우저로 되돌립니다. Referer는 기본 전송,
  **쿠키는 선택 켜기**(선택 권한, 대상 주소만, 앱이 저장하지 않음)
  입니다. 설치: `chrome://extensions` → 개발자 모드 → 압축해제된
  확장 로드 → `browser-extension/`, 확장 옵션에 페어링 토큰
  붙여넣기. 자세한 내용과 Firefox 한계는
  `browser-extension/README.md`를 보세요.
- **로컬 브리지**: 앱이 확장을 위해 `127.0.0.1:17890`에서 듣습니다
  (`GET /health`, `POST /add`). 페어링 토큰(새 “브라우저 연동”
  영역에서 복사/새로 발급, `~/.config/oma-downloadmanager/bridge-token`
  에 0600 권한으로 저장)이 필요하고, 확장 출처만 받으며 일반 웹
  출처는 거부합니다. 같은 영역에서 브리지를 끌 수도 있습니다.
  브라우저가 보낸 파일명/Referer/User-Agent/쿠키는 그 다운로드에만
  aria2c/curl로 전달되고 대기열에 저장되지 않습니다.
- **`oma-download://` 프로토콜**:
  `oma-download://add?url=<인코딩된 주소>` 링크가 앱으로 열립니다
  (실행 중인 앱으로 수신함을 통해 전달, 두 번째 창 없음).
  `./install-browser-integration.sh /경로/OMA-DownloadManager.AppImage`를
  한 번 실행해 데스크톱 핸들러를 등록하세요.
- 솔직한 한계: 확장은 아직 웹 스토어에 없습니다(압축해제 로드,
  Firefox 정식판 영구 설치는 Mozilla 서명 필요, 임시 로드는 가능).
  가로채기와 쿠키는 기본 꺼짐입니다. 클립보드 백그라운드 감시는
  Linux에서 `wl-paste`/`xclip`/`xsel`이 필요합니다. HLS/DASH 수집과
  완료 후 종료는 없습니다.
- 확인: 하단 `omadownloadmanager-v11 · v0.11.0`, 클립보드 감시를
  켜고 다른 앱에서 파일 주소 복사(입력칸에 들어옴), 자동 추가를 켜고
  또 복사(바로 시작), 확장 로드 후 토큰 붙여넣고 링크 우클릭 전송,
  설치 스크립트 실행 후 “브라우저 연동” 영역의 `oma-download://`
  링크 테스트. **v10 이하는 배포용으로 빌드하지 마세요.**

---

# OMA-DownloadManager v10 (0.10.0)

## What's new in v10 — multi-download, torrent files, IDM-style clean UI

- **Multi-download**: up to **10 downloads at once** (was 5), default
  **16 connections** per file (up to 32). aria2 HTTP tuning: split +
  min-split-size + piece-length 1M, geometric piece selector, adaptive
  URI selector, keep-alive/pipelining. Status chips show active count,
  total speed, and whether aria2 (multi + torrent) is ready.
- **Torrent**: magnet links, http(s) `.torrent` URLs, and now **local
  `.torrent` files** end to end — toolbar/menu file picker (multiple
  selection), drag & drop `.torrent` files or magnet/URL text onto the
  window, paste a magnet anywhere. DHT, peer exchange and local peer
  discovery are on; seeding stops when done; magnet metadata is saved
  so pause/resume is fast. Progress shows real bytes, connections and
  peers parsed from aria2. Torrent contents that are a folder are
  **never recursively deleted** by the app — remove the job, then delete
  the folder yourself.
- **aria2 requirement / bundling**: multi-connection and torrent need
  aria2c. The build scripts copy a system `aria2c` into
  `src-tauri/binaries/aria2c-<target-triple>` and bundle it as a Tauri
  sidecar (`externalBin` config overlay, only when aria2c exists at
  build time, so source builds never break). The app looks for aria2c
  next to its own executable before PATH. If it is neither bundled nor
  installed, the UI says multi/torrent are unavailable and shows the
  install command; single-connection curl downloads still work.
- **UI (reference: classic IDM layout, original icons)**: menu bar,
  large thin outline SVG toolbar with labels underneath (Add URL,
  Torrent, Resume, Stop, Stop All, Delete Done, Options, Scheduler,
  Start Queue, Grabber, Paste, Open folder), left Categories sidebar
  with counts, table-like list (File Name / Size / Status / Time left /
  Transfer rate / Date / Engine) with progress bars and
  engine/connection/peer badges, drag-over overlay, and a per-download
  detail dialog (percent + name title, Download status / Speed Limiter
  / Options on completion tabs, URL, status, size, downloaded + %,
  rate, time left, resume capability, big green bar, Show details,
  Pause/Resume, Cancel). No emoji icons; all 6 themes and Korean-first
  UI kept. New app icon: segmented arcs + download arrow + tray.
- Honest limits: the Speed Limiter tab shows the current limit (the
  Options speed box applies to newly added downloads; a running
  aria2/curl process is not re-limited live). Torrent content name is
  known only after metadata arrives, so a torrent job's path is the
  download folder until then. No browser extension, HLS/DASH grabbing,
  or shutdown-when-done.
- Check: bottom `omadownloadmanager-v10 · v0.10.0`; add 2+ file URLs
  (both run, connections badge shows), open a `.torrent` file and a
  magnet (peers/connections appear), drop a `.torrent` on the window,
  click a file name for the detail dialog, try all 6 themes.
  **Do not build v9 or older for distribution.**

## v10에서 좋아진 것 — 멀티 다운로드, 토렌트 파일, IDM식 깔끔한 화면

- **멀티 다운로드**: 동시 **최대 10개**(기존 5개), 파일당 기본
  **연결 16개**(최대 32개). aria2 HTTP 옵션(split·min-split-size·
  piece-length 1M, 기하학적 조각 선택, 적응형 URI 선택,
  keep-alive/pipelining)을 다듬었고, 상태 칩에 진행 개수·합계 속도·
  aria2(멀티+토렌트) 준비 여부가 보입니다.
- **토렌트**: magnet, http(s) `.torrent` 주소에 더해 **로컬
  `.torrent` 파일**을 끝까지 지원합니다 — 도구모음/메뉴 파일 선택
  (여러 개 선택), 창에 `.torrent` 파일이나 magnet/주소 끌어다 놓기,
  magnet 붙여넣기. DHT·피어 교환·로컬 피어 탐색을 켜고, 완료하면
  시딩은 멈추며, magnet 메타데이터를 저장해 일시정지/이어받기가
  빠릅니다. 진행률은 aria2 출력에서 실제 바이트·연결 수·피어 수를
  읽어 보여줍니다. 토렌트 내용이 폴더인 경우 앱이 **폴더를 통째로
  지우지 않습니다** — 목록에서 제거한 뒤 폴더는 직접 지우세요.
- **aria2 필요 여부/동봉**: 다중 연결과 토렌트에는 aria2c가
  필요합니다. 빌드 스크립트가 시스템 `aria2c`를
  `src-tauri/binaries/aria2c-<target-triple>`로 복사해 Tauri
  사이드카로 동봉합니다(빌드 시 aria2c가 있을 때만 externalBin
  오버레이를 쓰므로 소스 빌드가 깨지지 않습니다). 앱은 실행 파일
  옆의 aria2c를 PATH보다 먼저 찾습니다. 동봉도 설치도 안 돼 있으면
  화면에 멀티/토렌트 불가와 설치 명령이 뜨고, curl 단일 연결
  다운로드는 그대로 됩니다.
- **화면(참고: 고전 IDM 레이아웃, 아이콘은 자체 제작)**: 메뉴바,
  이름이 아래 붙은 큰 얇은 아웃라인 SVG 도구모음(URL 추가, 토렌트,
  이어받기, 중지, 전부 중지, 완료 삭제, 옵션, 예약, 대기열 시작,
  링크 수집, 붙여넣기, 폴더 열기), 개수 표시 분류 사이드바, 표형
  목록(파일명/크기/상태/남은 시간/전송 속도/날짜/엔진)과 진행막대·
  엔진/연결/피어 배지, 끌어다 놓기 오버레이, 다운로드 상세 창
  (%+파일명 제목, 다운로드 상태/속도 제한/완료 시 옵션 탭, 주소,
  상태, 크기, 받은 양+%, 속도, 남은 시간, 이어받기 가능 여부, 큰
  초록 막대, 자세히 보기, 일시정지/이어받기, 취소). 이모지 아이콘은
  없앴고, 테마 6종과 한국어 우선은 그대로입니다. 새 앱 아이콘은
  조각 아크+다운로드 화살표+트레이입니다.
- 솔직한 한계: 속도 제한 탭은 현재 제한을 보여줍니다(옵션의 속도
  입력칸은 새로 추가하는 다운로드에 적용되며, 실행 중인 프로세스를
  실시간으로 다시 제한하지는 않습니다). 토렌트 내용 이름은
  메타데이터가 와야 알 수 있어, 그전까지 작업 경로는 저장
  폴더입니다. 브라우저 확장, HLS/DASH 수집, 완료 후 종료는 없습니다.
- 확인: 하단 `omadownloadmanager-v10 · v0.10.0`, 파일 주소 2개 이상
  동시 실행과 연결 배지, `.torrent` 파일과 magnet 열기(피어/연결
  표시), 창에 `.torrent` 끌어다 놓기, 파일명 클릭 시 상세 창,
  테마 6종. **v9 이하는 배포용으로 빌드하지 마세요.**

---

# OMA-DownloadManager v9 (0.9.0)

> v9 (0.9.0): renamed from BuffloDownloadManager to OMA-DownloadManager (OMA- = public distribution, Bufflo = internal). No feature change. Do not build v8 or older for distribution.


## v8 (0.8.0) — common progress status (do not build v7 or older)

- Common progress status: an overall download status card (current file, real % from bytes, active count; indeterminate when a total size is unknown), completion/failure notices on download state changes, and progress for adding URLs, grabbing links, clearing completed, SHA-256 verify, delete file and queue restore. Per-job bars are indeterminate instead of 0% when the total is unknown. Queue/settings unchanged.
- 공통 진행 상태창: 전체 다운로드 상태창(현재 파일·실제 바이트 기준 %·진행 개수, 전체 크기를 모르면 indeterminate), 다운로드 완료/실패 알림, 주소 추가·링크 수집·완료 항목 지우기·SHA-256 검증·파일 삭제·대기열 복원 진행 표시. 항목 막대도 전체를 모르면 0% 대신 indeterminate입니다. 대기열·설정은 그대로입니다.
- Check: bottom version `bufflodownloadmanager-v8 · v0.8.0`; start a long task and watch the status card, then its completion notice; force a failure (bad path/URL) and check the error notice stays until closed.

## What's better in v7 (Korean first run, folder picker, downloads fixed)
- **First run is Korean**: with no saved language setting the app now
  starts in Korean (was English). A saved English/Korean choice is
  still respected; switch any time with the top-right button.
- **Save-folder picker**: a "📁 폴더 선택" (Browse) button next to the
  save-folder box opens the system folder dialog (kdialog on KDE,
  zenity otherwise), starting from the current folder. Typing a path
  by hand still works.
- **Downloads actually finish**: curl/aria2c stderr was piped but
  nobody read that pipe, so once its buffer filled (curl's progress
  meter alone does this) the downloader blocked forever and the
  download silently stalled. Output now goes to a per-job log file,
  curl runs with `-sS` (no progress meter), and a browser-like
  user-agent is sent (some CDNs 403 the default curl/aria2 one).
- Resume (`-C -`) is only requested when a partial file exists, and
  if the server cannot resume at all (curl exit 33) the partial file
  is dropped and the download restarts from the beginning once,
  instead of failing every resume.
- Failures now show the real reason from the log (e.g. "404") in the
  list, not just "curl exit code N". Starting a download also shows
  a confirmation in the status bar.
- Also fixed the clipboard-watch timer, which a v5/v6 edit had
  accidentally disconnected (it never ran).
- Screen spec unchanged: BuffloZip v25 icon/font sizes, fast hover
  tooltips, program name only in the title bar, menu first.
- **Do not build v6 or below.** Check: ① bottom
  `bufflodownloadmanager-v8 · v0.8.0`, first run in Korean
  ② 📁 폴더 선택 opens the folder dialog and fills the box
  ③ a real file URL downloads to completion (close old windows,
  build in a new folder)

## Earlier: v6 (0.6.0)

## What's better in v6 (back to BuffloZip v25 sizes, tooltips only)
- Per Bufflo's direction (2026-12-20), dropped the big common spec
  from v5 and went back to **BuffloZip v25 icon/font sizes**: 13px
  body (was 14.5px), 20px toolbar icons (was 29px) with 4px 12px
  buttons (was min 64x58px), menubar padding 2px 6px (was min
  48px tall), 168px category sidebar (was 224px), download cards
  back to 8px 12px padding (was 14px 16px), progress bar 12px
  (was 14px), empty-state icon 56px (was 72px), 10px version badge.
- Kept only the **fast hover tooltips** (about 0.3s, English/Korean
  switch). Search moved back to the right end of the toolbar
  (200px, like BuffloZip v25).
- **No program name before the menu** (removed the v5
  "🦬 OMA-DownloadManager" logo). **New icon**: navy-to-teal
  rounded square with a big white down arrow into a tray and a
  progress bar — no face/horns/ears-like shapes, nothing cow-like.
- No function changed: aria2c/curl/yt-dlp engines, queue,
  scheduler, magnet, link grabber, category sidebar, clipboard
  watch, SHA-256 and saved data are v5 as-is.
- Check: ① bottom `bufflodownloadmanager-v6 · v0.6.0`, no program
  name before the File menu ② icons/fonts back to BuffloZip v25
  size with fast tooltips (English/Korean) and the new download
  icon in the app menu/dock ③ a real download, pause/resume and
  magnet still work (close old windows, build in a new folder)

## What's better in v5 (Bufflo common screen spec v1)
- Reference implementation of the common screen spec (same as BuffloZip v27):
  top bar with 🦬 logo on the left, search in the middle, language + 🎨 theme
  on the right; big-icon toolbar below (buttons at least 54px, 29px icons,
  small labels underneath), only "+ Download" in the accent color, fast
  hover tooltips that follow the English/Korean switch.
- Wider category sidebar with taller rows, roomier download list cards
  (bold title, status on the right, hover highlight), 14.5px body text,
  big-icon empty state, status bar with `bufflodownloadmanager-v5 · v0.5.0`.
- Fixed: the Cafe Caramel / Light Gray / Slate Blue theme definitions were
  missing in v4, so the default theme had no colors. All 6 themes work now,
  and theme names follow the language switch.
- No function changed: aria2c/curl/yt-dlp engines, queue, scheduler,
  magnet, link grabber, category sidebar, clipboard watch, SHA-256,
  settings/queue data and the aria2c install hints are v4 as-is.
- Check: ① bottom `bufflodownloadmanager-v5 · v0.5.0` ② big toolbar icons,
  only Download accented, hover tooltips fast in English and Korean
  ③ all 6 themes (especially default Cafe Caramel) and a real download


Download manager for Linux. Rust + Tauri, powered by curl / aria2c / yt-dlp.
Korean on first run; switch with the top-right button (choice is remembered).
Note: a general file downloader, different from BuffloDownload (music).

## What's better in v4 (BuffloZip-style screen)
- Same screen structure as BuffloZip: menubar (File/Edit/Help), big-icon toolbar
  (Download/Paste/Grab/Pause all/Resume all/Clear/Open folder + search),
  save-folder bar, left category sidebar (click to filter), status bar,
  small version badge bottom-right, and the common 6 themes
  (Dark Green/Navy/Dark Gray/Cafe Caramel/Light Gray/Slate Blue,
  Cafe Caramel default, remembered) next to the Korean button.
- No function changed: queue, aria2c/curl/yt-dlp engines, scheduler,
  magnet, grabber, clipboard watch, SHA-256, settings/queue data are v3 as-is.

## What was better in v3 (Prism source checked — see PRISM-COMPARISON.md)
- **Up to 32 connections** (aria2c), like Prism; distinct teal download icon.
- **Server-file-changed check**: ETag/Last-Modified are stored; if the file
  changed since a partial download, resume is refused (force is your choice).
- **Scheduler**: optional start-at time per batch, remembered after restart;
  pause-all / resume-all, total speed, per-download speed sparkline.
- **Categories**: optional save-into-category-folder; Torrents filter.
- **Site grabber (lite)**: "Grab links from page" lists downloadable links
  for review — nothing starts automatically.
- **Clipboard watch (opt-in)**: copied URLs are put in the box, not started.
- **Magnet/.torrent** via aria2c (seeding stops when done); ftps:// allowed.
- Optional completion notification. Files are still never auto-opened/run.
- Not included: browser extension/native host, own segmented engine,
  shutdown-when-done, Hugging Face models, Prism Send, MCP/CLI.

## What was better in v2
- **Queue survives restart**: downloads are remembered; after restart they
  come back paused/done/error and nothing auto-starts (Prism-style resume).
- **Multi-connection** via aria2c when installed (1–16 connections, Auto
  engine picks it), single-connection curl otherwise, with install hints.
- **Video/Audio mode (yt-dlp, like Parabolic)**: Best/1080p/720p MP4 or
  MP3/M4A audio, optional en/ko subtitles, optional whole playlist.
- **Batch URLs** (one per line), paste button, save-path/filename preview
  before adding, custom filename for a single file, URL validation
  (http/https/ftp files; http/https pages for yt-dlp; no magnet/file:).
- **Speed limit, retries, max simultaneous downloads** (queue waits its turn).
- **Search + category filters**, clear completed, copy path, optional
  SHA-256 verification after download.
- Safety: downloaded files are **never opened or executed automatically**;
  "Open folder" only shows the folder. Deleting a file is a separate button
  with a name/size confirm; removing from the list keeps the file.
  Tool status (curl/aria2c/yt-dlp/ffmpeg) with install commands is shown.

## Build
```bash
./build-appimage.sh --install-deps --install
```
Optional tools: `sudo apt install aria2 yt-dlp ffmpeg`
(Arch: `sudo pacman -S aria2 yt-dlp ffmpeg`).

## Honest limits (updated in v12 — see top section)
- No HLS/DASH grabbing or shutdown-when-done. Browser extension is
  load-unpacked only (not in a web store; Firefox permanent install
  needs Mozilla signing).
  BitTorrent/magnet/local .torrent, scheduler and clipboard watch are
  supported (see v10/v3 notes).
- Multi-connection needs aria2c and a server that allows ranges/connections;
  resume needs server Range support, otherwise it may restart or fail.
- yt-dlp progress is percent-only until the file lands; merging video or
  making MP3 needs ffmpeg. Respect site terms and copyright when downloading.

---

# OMA-DownloadManager v7 (0.7.0) 한국어

## v7에서 좋아진 것 (처음 실행 한국어, 저장 폴더 선택, 다운로드 수정)
- **처음 실행하면 한국어**: 저장된 언어 설정이 없으면 한국어로
  시작합니다(전에는 영어). 저장된 영어/한국어 선택은 그대로
  존중하고, 오른쪽 위 버튼으로 언제든 바꿀 수 있습니다.
- **저장 폴더 선택 버튼**: 저장 폴더 입력칸 옆 "📁 폴더 선택"을
  누르면 시스템 폴더 선택 창(KDE는 kdialog, 그 외 zenity)이
  현재 폴더에서 열립니다. 경로 직접 입력도 그대로 됩니다.
- **다운로드가 실제로 끝납니다**: curl/aria2c의 오류 출력을
  파이프로 받아놓고 아무도 읽지 않아, 버퍼가 차면(curl 진행
  표시만으로도 찹니다) 다운로더가 영원히 멈춰 다운로드가
  조용히 멈춰 있었습니다. 이제 작업별 로그 파일로 보내고,
  curl은 `-sS`(진행 표시 없음)로 돌리며, 브라우저와 같은
  user-agent를 보냅니다(일부 CDN이 기본 curl/aria2를 403으로 막음).
- 이어받기(`-C -`)는 부분 파일이 있을 때만 요청하고, 서버가
  이어받기를 아예 지원하지 않으면(curl 종료 코드 33) 부분
  파일을 버리고 처음부터 한 번 다시 받습니다.
- 실패하면 목록에 로그의 실제 이유(예: 404)가 보입니다.
  전에는 "curl exit code N"만 보였습니다. 다운로드 시작 시
  상태바에 시작 확인 문구도 뜹니다.
- v5/v6 수정 때 끊겨 있던 클립보드 감시 타이머도 고쳤습니다.
- 화면 규격은 그대로: BuffloZip v25 아이콘·폰트 사이즈, 빠른
  마우스오버 툴팁, 프로그램 이름은 타이틀바에만, 메뉴가 맨 앞.
- **v6 이하는 빌드하지 마세요.** 확인할 것: ① 하단
  `bufflodownloadmanager-v8 · v0.8.0`, 처음 실행 한국어
  ② 📁 폴더 선택으로 폴더 창이 열리고 입력칸이 채워지는지
  ③ 실제 파일 주소가 끝까지 받아지는지 (옛 창 닫고 새 폴더에서 빌드)

## 이전: v6 (0.6.0)

## v6에서 좋아진 것 (BuffloZip v25 사이즈로 되돌리고 툴팁만 유지)
- Bufflo 지시(2026-12-20)대로 v5의 큰 공통 규격을 버리고
  **BuffloZip v25 아이콘·폰트 사이즈로 되돌렸습니다**: 본문
  13px(v5 14.5px), 도구모음 아이콘 20px(v5 29px)·버튼 여백
  4px 12px(v5 최소 64×58px), 메뉴바 여백 2px 6px(v5 최소
  높이 48px), 분류 사이드바 168px(v5 224px), 다운로드 카드
  여백 8px 12px(v5 14px 16px), 진행막대 12px(v5 14px),
  빈 화면 아이콘 56px(v5 72px), 하단 버전 10px.
- **빠른 마우스오버 툴팁(약 0.3초, 영어/한국어 연동)만
  유지**했고, 검색칸은 BuffloZip v25처럼 도구모음 오른쪽
  (200px)으로 옮겼습니다.
- **메뉴 앞에 프로그램 이름을 넣지 않았습니다**(v5 로고 제거).
  **아이콘 교체**: 남색→청록 둥근 사각형에 큰 흰 아래 화살표+
  트레이+진행막대. 얼굴·뿔·귀처럼 보이는 요소가 없어 소처럼
  보이지 않습니다.
- 기능 변경 없음: aria2c/curl/yt-dlp, 대기열, 예약, magnet,
  링크 수집, 분류 사이드바, 클립보드 감시, SHA-256 그대로.
- 확인할 것: ① 하단 `bufflodownloadmanager-v6 · v0.6.0`, 파일
  메뉴 앞에 프로그램 이름이 없는지 ② 아이콘·폰트가 BuffloZip
  v25 크기로 돌아오고 툴팁만 빠르게 뜨는지, 새 아이콘이 앱
  메뉴·독에서 다운로드로 보이는지 ③ 실제 다운로드·일시정지/
  이어받기·magnet이 되는지 (옛 창 닫고 새 폴더에서 빌드)

## v5에서 좋아진 것 (Bufflo 공통 화면 규격 v1)
- 전 프로그램 공통 화면 규격의 기준 구현입니다 (BuffloZip v27과 동일).
  상단 바 왼쪽 🦬 로고, 가운데 검색, 오른쪽 언어 + 🎨 테마. 그 아래
  큰 아이콘 도구모음(버튼 최소 54px·아이콘 29px·아래 이름표), 주요 동작인
  **+ 다운로드**만 강조색, 마우스오버 툴팁이 빠르게 뜨고 영어/한국어
  전환을 따라갑니다.
- 분류 사이드바를 넓히고 행을 키웠고, 다운로드 리스트 카드를 넉넉하게
  (제목 굵게, 오른쪽 상태, hover 표시), 본문 글자 14.5px, 빈 화면
  큰 아이콘+안내, 하단 `bufflodownloadmanager-v5 · v0.5.0`.
- 고친 것: v4에는 카페 카라멜·연한그레이·슬레이트 블루 테마 정의가
  빠져 있어 기본 테마 색상이 없었습니다. 이제 6종 전부 되고, 테마
  이름도 언어 전환을 따라갑니다.
- 기능은 안 바꿨습니다: aria2c/curl/yt-dlp 엔진, 대기열, 예약, magnet,
  링크 수집, 분류 사이드바, 클립보드 감시, SHA-256, 설정/대기열 데이터,
  aria2c 설치 안내 문구는 v4 그대로입니다.
- 확인할 것: ① 하단 `bufflodownloadmanager-v5 · v0.5.0` ② 도구모음
  아이콘이 크고 다운로드만 강조색인지, 툴팁이 영어/한국어에서 빠르게
  뜨는지 ③ 테마 6종(특히 기본 카페 카라멜)과 실제 다운로드 1건


리눅스 다운로드 관리자입니다. Rust + Tauri, curl / aria2c / yt-dlp 기반.
처음 실행은 한국어, 오른쪽 위 버튼으로 전환(선택 기억). 음악용 BuffloDownload와 다른 일반 다운로더입니다.

## v4에서 좋아진 것 (BuffloZip 방식 화면)
- BuffloZip과 같은 화면 구조: 메뉴바(파일/편집/도움말), 큰 아이콘 도구모음
  (다운로드/붙여넣기/링크 수집/전부 일시정지/전부 이어받기/완료 지우기/폴더 열기 + 검색),
  저장 폴더 바, 왼쪽 분류 사이드바(눌러서 필터), 상태바, 오른쪽 아래 작은 버전,
  한국어 버튼 옆 공통 테마 6종(다크그린/곤색/다크그레이/카페 카라멜/연한그레이/슬레이트 블루,
  카페 카라멜 기본, 선택 기억).
- 기능은 안 바꿨습니다: 대기열, aria2c/curl/yt-dlp 엔진, 예약, magnet,
  링크 수집, 클립보드 감시, SHA-256, 설정/대기열 데이터는 v3 그대로입니다.

## v3에서 좋아진 것 (Prism 소스 확인 — PRISM-COMPARISON.md 참고)
- **연결 최대 32개**(aria2c), 구별되는 청록 다운로드 아이콘.
- **서버 파일 변경 검사**: ETag/Last-Modified를 저장해, 부분 파일을 받은 뒤
  서버 파일이 바뀌었으면 이어받기를 막고 강제 여부는 직접 고릅니다.
- **예약 시작**: 시작 시각 지정(재시작 후에도 기억), 전부 일시정지/이어받기,
  합계 속도, 다운로드별 속도 그래프.
- **분류 폴더 저장**(선택), 토렌트 필터.
- **페이지 링크 수집**: 받을 수 있는 링크를 모아 보여주고, 자동 시작은 안 합니다.
- **클립보드 감시**(선택): 복사한 주소를 입력칸에 넣기만 합니다.
- **magnet/.torrent** aria2c로 받기(완료 후 시딩 중단), ftps:// 허용.
- 완료 알림(선택). 받은 파일은 여전히 자동으로 열거나 실행하지 않습니다.
- 없는 것: 브라우저 확장/네이티브 호스트, 자체 분할 엔진, 완료 후 종료,
  Hugging Face 모델, Prism Send, MCP/CLI.

## v2에서 좋아진 것
- **대기열이 재시작 후에도 남습니다**: 다시 켜면 일시정지/완료/오류 상태로 돌아오고
  자동으로 시작되지는 않습니다.
- aria2c가 있으면 **다중 연결**(1~16개, 자동 엔진이 선택), 없으면 curl 단일 연결. 설치 안내 표시.
- **영상/음성 방식 (yt-dlp, Parabolic 방식)**: 최고/1080p/720p MP4 또는 MP3/M4A,
  en/ko 자막 선택, 재생목록 전체 선택.
- **주소 여러 개 한 번에**(한 줄에 하나), 붙여넣기 버튼, 추가 전 저장 위치·파일명 미리보기,
  단일 파일 파일명 지정, 주소 검증(http/https/ftp 파일, yt-dlp는 http/https 페이지, magnet/file: 불가).
- **속도 제한·재시도·동시 다운로드 개수**(대기열이 차례를 기다림).
- **검색·분류 필터**, 완료 항목 지우기, 경로 복사, 선택적 SHA-256 검증.
- 안전: 받은 파일은 **자동으로 열거나 실행하지 않습니다**. "폴더 열기"는 폴더만 보여줍니다.
  파일 삭제는 이름·크기 확인이 있는 별도 버튼이고, 목록에서 제거하면 파일은 남습니다.
  도구 상태(curl/aria2c/yt-dlp/ffmpeg)와 설치 명령을 보여줍니다.

## 빌드
```bash
./build-appimage.sh --install-deps --install
```
선택 도구: `sudo apt install aria2 yt-dlp ffmpeg` (Arch: `sudo pacman -S aria2 yt-dlp ffmpeg`).

## 한계 (솔직히)
- 브라우저 확장/네이티브 호스트, 자체 분할 엔진, 완료 후 종료는 없습니다
  (Prism에는 있지만 일부러 뺐습니다 — PRISM-COMPARISON.md 참고).
- 예약·클립보드 감시는 앱이 켜져 있을 때만 동작하고, 링크 수집은
  한 페이지의 HTML 링크만 읽습니다(크롤링 없음).
- 다중 연결은 aria2c와 서버의 구간/연결 허용이 필요하고, 이어받기는 서버 Range 지원이 필요합니다.
- yt-dlp 진행률은 파일이 완성되기 전까지 퍼센트만 보입니다. 영상 합치기·MP3 변환은 ffmpeg가 필요합니다.
  다운로드할 때 사이트 약관과 저작권을 지키세요.
