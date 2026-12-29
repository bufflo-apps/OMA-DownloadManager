// OMA-DownloadManager Connector — sends URLs to the app's local bridge.
// Nothing is sent anywhere except http://127.0.0.1:17890, and only with
// the pairing token the user pasted into the options page.
const BRIDGE = 'http://127.0.0.1:17890';
const DEFAULTS = { token: '', intercept: false, sendReferer: true, sendCookies: false };
const bypassUntil = new Map(); // url -> timestamp (interception loop guard)

async function getSettings() {
  const got = await chrome.storage.local.get(DEFAULTS);
  return Object.assign({}, DEFAULTS, got);
}
function notify(title, message) {
  try {
    chrome.notifications.create({
      type: 'basic', iconUrl: 'icons/icon128.png', title, message: String(message).slice(0, 240)
    });
  } catch (e) { /* notifications are best-effort */ }
}
async function cookieHeaderFor(url) {
  // Only called when the user enabled cookies AND granted the optional
  // cookies permission. Scoped to the target URL only.
  try {
    if (!chrome.cookies || !chrome.cookies.getAll) return '';
    const cookies = await chrome.cookies.getAll({ url });
    return cookies.map(c => c.name + '=' + c.value).join('; ');
  } catch (e) { return ''; }
}
async function sendToApp(payload) {
  const s = await getSettings();
  if (!s.token) throw new Error('페어링 토큰이 없습니다. 확장 옵션에 앱의 토큰을 붙여넣으세요.');
  const body = {
    url: payload.url,
    filename: payload.filename || '',
    referer: s.sendReferer ? (payload.referer || '') : '',
    userAgent: navigator.userAgent,
    cookie: s.sendCookies ? await cookieHeaderFor(payload.url) : '',
    source: payload.source || 'browser'
  };
  const res = await fetch(BRIDGE + '/add', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json', 'X-OMA-Token': s.token },
    body: JSON.stringify(body)
  });
  if (!res.ok) {
    let detail = '';
    try { detail = (await res.json()).error || ''; } catch (e) {}
    throw new Error('앱 브리지 오류 HTTP ' + res.status + (detail ? ' · ' + detail : '')
      + ' (앱이 실행 중인지, 토큰이 맞는지 확인하세요)');
  }
  return res.json().catch(() => ({ ok: true }));
}
async function sendAndNotify(payload) {
  try {
    await sendToApp(payload);
    notify('OMA-DownloadManager', '다운로드를 앱으로 보냈습니다: ' + payload.url);
  } catch (e) {
    notify('OMA-DownloadManager 전송 실패', e.message || e);
  }
}

chrome.runtime.onInstalled.addListener(() => {
  const menus = [
    { id: 'oma-link', title: 'OMA-DownloadManager로 다운로드', contexts: ['link'] },
    { id: 'oma-media', title: 'OMA-DownloadManager로 다운로드', contexts: ['image', 'video', 'audio'] },
    { id: 'oma-page', title: '이 페이지를 OMA-DownloadManager로 다운로드', contexts: ['page'] }
  ];
  for (const m of menus) chrome.contextMenus.create(m);
});
chrome.contextMenus.onClicked.addListener((info, tab) => {
  const referer = (tab && tab.url) || info.pageUrl || '';
  if (info.menuItemId === 'oma-link' && info.linkUrl) {
    sendAndNotify({ url: info.linkUrl, referer, source: 'link' });
  } else if (info.menuItemId === 'oma-media' && info.srcUrl) {
    sendAndNotify({ url: info.srcUrl, referer, source: info.mediaType || 'media' });
  } else if (info.menuItemId === 'oma-page' && (info.pageUrl || (tab && tab.url))) {
    sendAndNotify({ url: info.pageUrl || tab.url, referer, source: 'page' });
  }
});

// Optional download interception (default OFF, toggled in popup/options).
function interceptable(url) {
  return /^https?:\/\//i.test(url || '');
}
chrome.downloads.onCreated.addListener(async (item) => {
  const s = await getSettings();
  if (!s.intercept) return;
  const url = item.finalUrl || item.url || '';
  if (!interceptable(url)) return; // blob:/data:/chrome: etc. stay in browser
  const until = bypassUntil.get(url) || 0;
  if (Date.now() < until) { bypassUntil.delete(url); return; }
  const filename = (item.filename || '').split(/[\\/]/).pop() || '';
  try { await chrome.downloads.cancel(item.id); } catch (e) {}
  try { await chrome.downloads.erase({ id: item.id }); } catch (e) {}
  try {
    await sendToApp({ url, filename, referer: item.referrer || '', source: 'download' });
    notify('OMA-DownloadManager', '브라우저 다운로드를 앱으로 보냈습니다: ' + (filename || url));
  } catch (e) {
    // Hand it back to the browser instead of losing the download.
    bypassUntil.set(url, Date.now() + 30000);
    try { await chrome.downloads.download({ url, filename: filename || undefined }); }
    catch (e2) { notify('OMA-DownloadManager 전송 실패', e.message || e); }
  }
});

// Popup/options talk to the background worker through runtime messages.
chrome.runtime.onMessage.addListener((msg, sender, sendResponse) => {
  (async () => {
    try {
      if (msg && msg.type === 'send-tab') {
        const [tab] = await chrome.tabs.query({ active: true, currentWindow: true });
        if (!tab || !tab.url) throw new Error('현재 탭 주소를 읽을 수 없습니다.');
        await sendToApp({ url: tab.url, referer: tab.url, source: 'tab' });
        sendResponse({ ok: true });
      } else if (msg && msg.type === 'health') {
        const s = await getSettings();
        const res = await fetch(BRIDGE + '/health', {
          headers: { 'X-OMA-Token': s.token || '' }
        });
        sendResponse({ ok: res.ok, status: res.status, hasToken: !!s.token });
      } else {
        sendResponse({ ok: false, error: 'unknown message' });
      }
    } catch (e) {
      sendResponse({ ok: false, error: String(e && e.message || e) });
    }
  })();
  return true; // async response
});
