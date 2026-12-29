const $ = id => document.getElementById(id);
(async () => {
  const s = await window.OMAExt.load();
  $('token').value = s.token || '';
  $('intercept').checked = !!s.intercept;
  $('sendReferer').checked = s.sendReferer !== false;
  $('sendCookies').checked = !!s.sendCookies;
})();
$('save').onclick = async () => {
  if ($('sendCookies').checked) {
    const granted = await window.OMAExt.ensureCookiePermission(true);
    if (!granted) {
      $('sendCookies').checked = false;
      $('status').textContent = '쿠키 권한이 거부되어 쿠키 전송은 끈 상태로 저장합니다.';
      $('status').className = 'bad';
    }
  }
  await window.OMAExt.save({
    token: $('token').value.trim(),
    intercept: $('intercept').checked,
    sendReferer: $('sendReferer').checked,
    sendCookies: $('sendCookies').checked
  });
  if (!$('status').textContent) { $('status').textContent = '저장했습니다.'; $('status').className = 'ok'; }
};
$('test').onclick = async () => {
  await window.OMAExt.save({ token: $('token').value.trim() });
  const h = await window.OMAExt.health();
  const el = $('status');
  if (h.ok) { el.textContent = '연결 성공 ✓ 앱 브리지가 응답했습니다.'; el.className = 'ok'; }
  else { el.textContent = '연결 실패. 앱이 실행 중인지, 브리지가 켜져 있는지, 토큰이 맞는지 확인하세요.'; el.className = 'bad'; }
};
