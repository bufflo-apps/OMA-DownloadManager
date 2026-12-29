# OMA-DownloadManager Connector (브라우저 확장)

웹브라우저에서 바로 OMA-DownloadManager로 다운로드를 보내는 확장입니다.
로컬 브리지 `http://127.0.0.1:17890`와 페어링 토큰으로만 통신합니다.

## 설치 (Chrome / Brave / Edge 등 Chromium 계열)

1. OMA-DownloadManager를 실행하고 “브라우저 연동” 영역에서 **토큰 복사**를 누릅니다.
2. 주소창에 `chrome://extensions` 입력 → 오른쪽 위 **개발자 모드** 켜기.
3. **압축해제된 확장 프로그램을 로드** → 이 `browser-extension/` 폴더 선택.
4. 확장 아이콘 → **옵션** → 토큰 붙여넣기 → **저장** → **연결 테스트**.
5. 사용: 링크/이미지/영상 우클릭 → **OMA-DownloadManager로 다운로드**,
   또는 확장 팝업에서 **현재 탭을 앱으로 보내기**.

## Firefox

Firefox는 서명되지 않은 확장을 영구 설치할 수 없습니다.

- 임시 설치: `about:debugging#/runtime/this-firefox` → **임시 부가 기능 로드** →
  이 폴더의 `manifest.firefox.json`을 `manifest.json`으로 복사한 뒤 그 파일 선택
  (브라우저를 닫으면 사라집니다).
- 영구 설치는 Mozilla 서명(AMO 제출)이 필요합니다. 이 소스는 아직 스토어에 없습니다.

## 옵션

- **브라우저 다운로드 가로채기** (기본 꺼짐): 켜면 브라우저가 시작하는
  http(s) 다운로드를 취소하고 앱으로 보냅니다. 전송에 실패하면 브라우저
  다운로드로 되돌립니다. blob:/data: 다운로드는 가로채지 않습니다.
- **Referer 보내기** (기본 켜짐).
- **쿠키 보내기** (기본 꺼짐): 켜면 쿠키 권한을 요청합니다. 대상 주소의
  쿠키만 앱으로 보내며, 앱은 쿠키를 디스크/대기열에 저장하지 않습니다.
  로그인 세션이 필요한 다운로드에만 켜세요.

---

# OMA-DownloadManager Connector (browser extension)

Send downloads from the browser straight to OMA-DownloadManager over the
local bridge `http://127.0.0.1:17890` with a pairing token.

## Install (Chrome / Brave / Edge and other Chromium browsers)

1. Run OMA-DownloadManager and press **Copy token** in the
   “Browser integration” area.
2. Open `chrome://extensions`, enable **Developer mode**.
3. **Load unpacked** → choose this `browser-extension/` folder.
4. Extension icon → **Options** → paste the token → **Save** → **Test connection**.
5. Use: right-click a link/image/video → **Download with OMA-DownloadManager**,
   or the popup's **Send current tab to app**.

## Firefox

Unsigned extensions cannot be installed permanently in release Firefox.

- Temporary: `about:debugging#/runtime/this-firefox` → **Load Temporary
  Add-on** → copy `manifest.firefox.json` over `manifest.json` first and
  select it (gone when the browser closes).
- Permanent installs need Mozilla signing (AMO submission); this source is
  not in any web store yet.

## Options

- **Intercept browser downloads** (default off): http(s) downloads are
  cancelled in the browser and sent to the app; on failure the download is
  handed back to the browser. blob:/data: downloads are never intercepted.
- **Send Referer** (default on).
- **Send cookies** (default off): asks for the optional cookies permission
  plus host permission (the cookies API needs both; without the host
  permission it silently returns nothing), sends only the target URL's
  cookies, and the app never persists them.
  Enable only for downloads that need a login session.
