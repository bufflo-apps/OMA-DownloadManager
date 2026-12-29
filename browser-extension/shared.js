// Shared by popup.js and options.js (loaded via a plain script tag copy in
// each page is avoided; both pages include this file first in practice by
// duplicating the tiny helpers below through window.OMAExt).
window.OMAExt = {
  defaults: { token: '', intercept: false, sendReferer: true, sendCookies: false },
  async load() {
    const got = await chrome.storage.local.get(window.OMAExt.defaults);
    return Object.assign({}, window.OMAExt.defaults, got);
  },
  async save(values) { await chrome.storage.local.set(values); },
  async ensureCookiePermission(want) {
    if (!want) return true;
    try {
      // chrome.cookies.getAll({url}) needs BOTH the cookies permission
      // and host permission for the target site; asking for cookies
      // alone silently returned no cookies.
      const want = { permissions: ['cookies'], origins: ['*://*/*'] };
      const has = await chrome.permissions.contains(want);
      if (has) return true;
      return await chrome.permissions.request(want);
    } catch (e) { return false; }
  },
  health() {
    return new Promise(resolve => {
      chrome.runtime.sendMessage({ type: 'health' }, r => {
        if (chrome.runtime.lastError) resolve({ ok: false, error: chrome.runtime.lastError.message });
        else resolve(r || { ok: false });
      });
    });
  }
};
