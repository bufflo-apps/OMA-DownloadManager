const $ = id => document.getElementById(id);
async function refreshStatus() {
  const h = await window.OMAExt.health();
  const el = $('status');
  if (h.ok) { el.textContent = '앱 연결됨 ✓ (브리지 응답 정상)'; el.className = 'ok'; }
  else if (!h.hasToken) { el.textContent = '토큰이 없습니다. 옵션에서 앱의 페어링 토큰을 붙여넣으세요.'; el.className = 'bad'; }
  else { el.textContent = '앱에 연결할 수 없습니다. 앱 실행과 토큰을 확인하세요.' + (h.error ? ' ' + h.error : ''); el.className = 'bad'; }
}
(async () => {
  const s = await window.OMAExt.load();
  $('intercept').checked = !!s.intercept;
  $('sendReferer').checked = s.sendReferer !== false;
  $('sendCookies').checked = !!s.sendCookies;
  await refreshStatus();
})();
for (const id of ['intercept', 'sendReferer', 'sendCookies']) {
  $(id).addEventListener('change', async () => {
    if (id === 'sendCookies' && $(id).checked) {
      const granted = await window.OMAExt.ensureCookiePermission(true);
      if (!granted) { $(id).checked = false; $('status').textContent = '쿠키 권한이 거부되어 켜지 않았습니다.'; $('status').className = 'bad'; return; }
    }
    await window.OMAExt.save({ [id]: $(id).checked });
  });
}
$('sendTab').onclick = () => {
  chrome.runtime.sendMessage({ type: 'send-tab' }, r => {
    const el = $('status');
    if (r && r.ok) { el.textContent = '현재 탭을 앱으로 보냈습니다 ✓'; el.className = 'ok'; }
    else { el.textContent = '전송 실패: ' + ((r && r.error) || '알 수 없는 오류'); el.className = 'bad'; }
  });
};
$('openOptions').onclick = () => chrome.runtime.openOptionsPage();
