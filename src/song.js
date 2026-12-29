/* OMA-SongDown 통합 (노래 탭) */
(function(){
"use strict";
const $ = (id) => document.getElementById(id);
const demo = new URLSearchParams(location.search).has("demo");
const invoke = demo
  ? async () => { throw new Error("demo"); }
  : (c, a) => window.__TAURI_INTERNALS__.invoke(c, a || {});

const THEMES = [["black","Black"],["dark-green","Dark Green"],["navy","Navy"],
  ["dark-gray","Dark Gray"],["caramel","Cafe Caramel"],["light-gray","Light Gray"],
  ["slate","Slate Blue"],["beige-pink","Beige Pink"],["lavender","Lavender"],
  ["clean-white","Clean White"]];
function applyTheme(name) {
  const ok = THEMES.some(([v]) => v === name) ? name : "caramel";
  document.documentElement.dataset.theme = ok;
  $("themeSel").value = ok;
  return ok;
}
$("themeSel").innerHTML = THEMES.map(([v,label]) =>
  `<option value="${v}">${label}</option>`).join("");
$("themeSel").onchange = async () => {
  applyTheme($("themeSel").value);
  if (!demo) { try { await invoke("song_save_settings", { settings: readSettingsForm() }); } catch (e) { log("테마 저장 오류: " + e); } }
};

let settings = null;
let candidates = [];
let selected = null; // candidate
let similarSongs = [];
let metaDuration = 0;
const queue = []; // {id,label,status,percent,speed,eta,started,elapsedTimer,run}
let running = 0;
let queueSeq = 0;

function log(lines) {
  const el = $("log");
  const arr = Array.isArray(lines) ? lines : [lines];
  el.textContent += arr.join("\n") + "\n";
  el.scrollTop = el.scrollHeight;
}
function fmtDur(sec) {
  if (!sec) return "";
  const m = Math.floor(sec / 60), s = Math.round(sec % 60);
  return m + ":" + String(s).padStart(2, "0");
}
function esc(t) {
  return String(t ?? "").replace(/[&<>"]/g, (c) => ({"&":"&amp;","<":"&lt;",">":"&gt;",'"':"&quot;"}[c]));
}

async function refreshTools() {
  if (demo) {
    $("tools").innerHTML =
      '<span class="badge">ffmpeg 9.1</span><span class="badge">yt-dlp 2026.12.12</span><span class="badge">deno 2.9.10</span>';
    return;
  }
  const t = await invoke("song_detect_tools");
  const badge = (info) =>
    `<span class="badge${info.found ? "" : " bad"}">${esc(info.name)} ${info.found ? esc(info.version.split(" ").slice(0, 3).join(" ")) : "없음"}</span>`;
  $("tools").innerHTML = badge(t.ffmpeg) + badge(t.ytdlp) + badge(t.deno);
  if (!t.ffmpeg.found) log("ffmpeg가 없습니다. 시스템 패키지 ffmpeg를 설치하세요.");
  if (!t.ytdlp.found || !t.deno.found) log("yt-dlp/deno가 없습니다. [yt-dlp·deno 설치/업데이트]를 누르세요.");
}

function readSettingsForm() {
  return {
    output_dir: $("s-output").value,
    format: $("s-format").value,
    quality: $("s-quality").value,
    concurrency: parseInt($("s-concurrency").value, 10) || 2,
    filename_pattern: $("s-pattern").value,
    lastfm_key: $("s-lastfm").value,
    sources: sources(),
    theme: $("themeSel").value || "caramel",
  };
}
function sources() {
  const s = [];
  if ($("src-youtube").checked) s.push("youtube");
  if ($("src-soundcloud").checked) s.push("soundcloud");
  return s.length ? s : ["youtube"];
}
window.__omaSongReloadSettings=()=>loadSettings().catch(()=>{});
async function loadSettings() {
  settings = demo
    ? { output_dir: "/home/user/Music/OMA-SongDown", format: "mp3", quality: "best",
        concurrency: 2, filename_pattern: "{artist} - {title}", lastfm_key: "", sources: ["youtube", "soundcloud"], theme: "caramel" }
    : await invoke("song_load_settings");
  $("s-output").value = settings.output_dir;
  $("s-format").value = settings.format;
  $("s-quality").value = settings.quality;
  $("s-concurrency").value = String(settings.concurrency);
  $("s-pattern").value = settings.filename_pattern;
  $("s-lastfm").value = settings.lastfm_key || "";
  applyTheme(settings.theme || "caramel");
  $("src-youtube").checked = settings.sources.includes("youtube");
  $("src-soundcloud").checked = settings.sources.includes("soundcloud");
}

function showTab(which) {
  $("candidates").classList.toggle("hidden", which !== "candidates");
  $("similar").classList.toggle("hidden", which !== "similar");
  $("similar-actions").classList.toggle("hidden", which !== "similar");
  $("history").classList.toggle("hidden", which !== "history");
  $("tab-candidates").classList.toggle("active", which === "candidates");
  $("tab-similar").classList.toggle("active", which === "similar");
  $("tab-history").classList.toggle("active", which === "history");
  if (which === "history") loadHistory().catch((e) => log("기록 오류: " + e));
}
$("tab-candidates").onclick = () => showTab("candidates");
$("tab-similar").onclick = () => showTab("similar");
$("tab-history").onclick = () => showTab("history");

function fillMeta(m) {
  $("m-title").value = m.title || "";
  $("m-artist").value = m.artist || "";
  $("m-album").value = m.album || "";
  $("m-album-artist").value = m.album_artist || "";
  $("m-year").value = m.year || "";
  $("m-genre").value = m.genre || "";
  $("m-track").value = m.track || "";
  $("m-cover").value = m.cover_url || "";
  $("meta-cover").src = m.cover_url || "";
  metaDuration = m.duration || 0;
}
function readMeta() {
  return {
    title: $("m-title").value, artist: $("m-artist").value, album: $("m-album").value,
    album_artist: $("m-album-artist").value, year: $("m-year").value, genre: $("m-genre").value,
    track: $("m-track").value, cover_url: $("m-cover").value, duration: metaDuration, source: "",
  };
}
$("m-cover").oninput = () => { $("meta-cover").src = $("m-cover").value; };

async function lookupMeta() {
  const title = $("title").value.trim(), artist = $("artist").value.trim();
  if (!title && !artist) return;
  log(`태그 조회: ${artist} - ${title} (iTunes·Deezer·MusicBrainz·Last.fm 병렬)`);
  const r = await invoke("song_lookup_meta", { title, artist, lastfmKey: $("s-lastfm").value });
  log(r.log);
  fillMeta(r.meta);
  return r.meta;
}
$("meta-btn").onclick = () => lookupMeta().catch((e) => log("태그 오류: " + e));

function renderCandidates() {
  const el = $("candidates");
  el.innerHTML = candidates.map((c, i) => `
    <div class="item${selected === c ? " selected" : ""}" data-i="${i}">
      <img src="${esc(c.thumbnail)}" alt="">
      <div><div class="t">${esc(c.title)}</div>
      <div class="m">${esc(c.uploader)} · ${fmtDur(c.duration)}${c.view_count ? " · 조회 " + c.view_count.toLocaleString() : ""}</div></div>
      <div class="score"><span class="src ${esc(c.source)}">${esc(c.source)}</span><br><b>${c.score}점</b></div>
    </div>`).join("") || '<div style="color:#5b6579">후보가 없습니다.</div>';
  el.querySelectorAll(".item").forEach((node) => {
    node.onclick = () => selectCandidate(candidates[Number(node.dataset.i)]);
  });
  $("list-info").textContent = candidates.length ? `후보 ${candidates.length}개` : "";
}
function selectCandidate(c) {
  selected = c;
  renderCandidates();
  $("download-btn").disabled = !c;
  $("selected-info").textContent = c ? `선택: ${c.title} (${c.source}, ${fmtDur(c.duration)})` : "후보곡을 선택하세요.";
}

$("search-btn").onclick = async () => {
  const title = $("title").value.trim(), artist = $("artist").value.trim(), extra = $("extra").value.trim();
  if (!title && !artist) { log("제목이나 가수를 입력하세요."); return; }
  $("search-btn").disabled = true;
  try {
    // Tag lookup first so candidate scoring can use the real duration.
    if (!title.startsWith("http")) await lookupMeta();
    log(`후보 검색: ${artist} ${title} ${extra}`);
    const r = await invoke("song_search_candidates", {
      title, artist, extra, sources: sources(), limit: 12, wantDuration: metaDuration,
    });
    log(r.log);
    candidates = r.candidates;
    selected = null;
    showTab("candidates");
    renderCandidates();
    if (candidates.length) selectCandidate(candidates[0]);
  } catch (e) {
    log("검색 오류: " + e);
  } finally {
    $("search-btn").disabled = false;
  }
};

function renderSimilar() {
  const el = $("similar");
  el.innerHTML = similarSongs.map((s, i) => `
    <div class="item" data-i="${i}">
      <input type="checkbox" class="sim-check" data-i="${i}">
      <img src="${esc(s.cover_url)}" alt="">
      <div><div class="t">${esc(s.artist)} - ${esc(s.title)}</div>
      <div class="m">${s.depth > 1 ? `<span class="src">${s.depth}단계</span> ← ${esc(s.parent)} · ` : ""}${esc(s.album)} ${fmtDur(s.duration)} · ${esc(s.reason)}</div></div>
      <div class="score"><button class="sim-find" data-i="${i}">후보 찾기</button>
      <button class="sim-chain" data-i="${i}">이어서 유사곡</button></div>
    </div>`).join("") || '<div style="color:#5b6579">유사곡이 없습니다.</div>';
  el.querySelectorAll(".sim-find").forEach((b) => {
    b.onclick = (ev) => {
      ev.stopPropagation();
      const s = similarSongs[Number(b.dataset.i)];
      $("title").value = s.title;
      $("artist").value = s.artist;
      $("search-btn").click();
    };
  });
  el.querySelectorAll(".sim-chain").forEach((b) => {
    b.onclick = (ev) => {
      ev.stopPropagation();
      const s = similarSongs[Number(b.dataset.i)];
      $("title").value = s.title;
      $("artist").value = s.artist;
      $("similar-btn").click();
    };
  });
  $("list-info").textContent = similarSongs.length ? `유사곡 ${similarSongs.length}개` : "";
}

$("similar-btn").onclick = async () => {
  const title = $("title").value.trim(), artist = $("artist").value.trim();
  if (!title || !artist) { log("유사곡은 제목과 가수가 둘 다 필요합니다."); return; }
  $("similar-btn").disabled = true;
  try {
    const depth = parseInt($("similar-depth").value, 10) || 1;
    log(`유사곡 찾기: ${artist} - ${title} (${depth}단계${depth > 1 ? ", 유사곡에서 또 유사곡" : ""})`);
    const r = depth > 1
      ? await invoke("song_similar_chain", { title, artist, lastfmKey: $("s-lastfm").value, depth, limit: 120 })
      : await invoke("song_similar_songs", { title, artist, lastfmKey: $("s-lastfm").value, limit: 40 });
    if (r.history_id) log(`기록 DB 저장: #${r.history_id}`);
    log(r.log);
    similarSongs = r.songs;
    showTab("similar");
    renderSimilar();
  } catch (e) {
    log("유사곡 오류: " + e);
  } finally {
    $("similar-btn").disabled = false;
  }
};
$("similar-all").onclick = () => document.querySelectorAll(".sim-check").forEach((c) => (c.checked = true));
$("similar-none").onclick = () => document.querySelectorAll(".sim-check").forEach((c) => (c.checked = false));
$("similar-download").onclick = () => {
  const picked = [...document.querySelectorAll(".sim-check:checked")]
    .map((c) => similarSongs[Number(c.dataset.i)]);
  if (!picked.length) { log("유사곡을 선택하세요."); return; }
  for (const s of picked) enqueueSimilar(s);
};

// ------------------------------------------------------------ download queue
function renderQueue() {
  const run = queue.filter((q) => q.running).length;
  const wait = queue.filter((q) => q.status === "대기").length;
  const done = queue.filter((q) => q.status === "완료").length;
  const fail = queue.filter((q) => q.error).length;
  $("queue-summary").textContent = queue.length
    ? `전체 ${queue.length}개 · 다운로드 중 ${run}개 · 대기 ${wait}개 · 완료 ${done}개${fail ? " · 실패 " + fail + "개" : ""}`
    : "비어 있음";
  $("queue").innerHTML = queue.map((q) => `
    <div class="queue-item" id="q-${q.id}">
      <div class="row"><b>${esc(q.label)}</b>
        <span style="margin-left:auto"></span>
        ${q.status === "대기" || q.running ? `<button data-cancel="${q.id}">취소</button>` : ""}
        ${q.status === "완료" && q.path ? `<button data-play="${q.id}">▶ 재생</button>` : ""}
      </div>
      <div class="bar"><div style="width:${q.percent}%"></div></div>
      <div class="qmeta"><span>${q.percent.toFixed(1)}%</span><span>${esc(q.status)}</span>
        <span>${esc(q.speed || "")}</span><span>${q.eta ? "남은 " + esc(q.eta) : ""}</span>
        <span>${q.elapsed ? "걸린 " + q.elapsed + "초" : ""}</span>
        <span>${esc(q.path || q.error || "")}</span></div>
    </div>`).join("") || '<div class="hint" style="padding:4px 2px">큐가 비어 있습니다. 후보곡이나 유사곡을 골라 다운로드를 누르면 여기에 쌓입니다.</div>';
  document.querySelectorAll("[data-play]").forEach((b) => {
    b.onclick = () => {
      const q = queue.find((x) => x.id === b.dataset.play);
      if (q && q.path) playFile(q.path, q.label);
    };
  });
  document.querySelectorAll("[data-cancel]").forEach((b) => {
    b.onclick = () => {
      const q = queue.find((x) => x.id === b.dataset.cancel);
      if (q && !q.running) { q.status = "취소됨"; q.cancelled = true; renderQueue(); }
      else invoke("song_cancel_download", { id: b.dataset.cancel });
    };
  });
}

function enqueue(label, run) {
  const q = { id: "dl" + (++queueSeq), label, status: "대기", percent: 0, speed: "", eta: "",
              elapsed: 0, running: false, cancelled: false, path: "", error: "", run };
  queue.push(q);
  renderQueue();
  pump();
  return q;
}
async function pump() {
  const limit = Math.max(1, parseInt($("s-concurrency").value, 10) || 2);
  while (running < limit) {
    const q = queue.find((x) => x.status === "대기" && !x.cancelled);
    if (!q) return;
    q.running = true;
    q.status = "시작 중";
    running++;
    renderQueue();
    const t0 = Date.now();
    const timer = setInterval(() => {
      q.elapsed = Math.round((Date.now() - t0) / 1000);
      renderQueue();
    }, 1000);
    q.run(q)
      .then((path) => { q.status = "완료"; q.percent = 100; q.path = path; })
      .catch((e) => { q.status = "실패"; q.error = String(e); log(`실패: ${q.label} — ${e}`); })
      .finally(() => {
        clearInterval(timer);
        q.elapsed = Math.round((Date.now() - t0) / 1000);
        q.running = false;
        running--;
        renderQueue();
        if (!$("history").classList.contains("hidden")) loadHistory().catch(() => {});
        pump();
      });
  }
}

async function downloadCandidate(candidate, meta) {
  const s = readSettingsForm();
  return enqueue(`${meta.artist} - ${meta.title}`, async (q) => {
    const r = await invoke("song_download_song", {
      id: q.id,
      request: {
        url: candidate.url, meta, output_dir: s.output_dir, format: s.format,
        quality: s.quality, filename_pattern: s.filename_pattern, source: candidate.source || "",
      },
    });
    log(r.log);
    return r.path;
  });
}

$("download-btn").onclick = () => {
  if (!selected) return;
  downloadCandidate(selected, readMeta());
};

function enqueueSimilar(song) {
  enqueue(`${song.artist} - ${song.title} (유사곡)`, async (q) => {
    q.status = "태그 조회 중"; renderQueue();
    const metaR = await invoke("song_lookup_meta", {
      title: song.title, artist: song.artist, lastfmKey: $("s-lastfm").value,
    });
    log(metaR.log.map((l) => `[${song.title}] ${l}`));
    q.status = "후보 검색 중"; renderQueue();
    const searchR = await invoke("song_search_candidates", {
      title: song.title, artist: song.artist, extra: "", sources: sources(),
      limit: 8, wantDuration: metaR.meta.duration || song.duration,
    });
    log(searchR.log.map((l) => `[${song.title}] ${l}`));
    if (!searchR.candidates.length) throw new Error("후보곡 없음");
    const best = searchR.candidates[0];
    log(`[${song.title}] 후보 선택: ${best.title} (${best.score}점)`);
    const s = readSettingsForm();
    const r = await invoke("song_download_song", {
      id: q.id,
      request: {
        url: best.url, meta: metaR.meta, output_dir: s.output_dir, format: s.format,
        quality: s.quality, filename_pattern: s.filename_pattern, source: best.source || "",
      },
    });
    log(r.log);
    return r.path;
  });
}

if (!demo && window.__TAURI_INTERNALS__) {
  window.__TAURI_INTERNALS__.invoke("plugin:event|listen", {
    event: "dl-progress", target: { kind: "Any" },
    handler: window.__TAURI_INTERNALS__.transformCallback((ev) => {
    const q = queue.find((x) => x.id === ev.payload.id);
    if (!q) return;
    q.percent = ev.payload.percent;
    q.speed = ev.payload.speed;
    q.eta = ev.payload.eta;
    q.status = ev.payload.status;
    renderQueue();
    }),
  }).catch(() => {});
}

$("save-settings").onclick = async () => {
  settings = readSettingsForm();
  if (!demo) await invoke("song_save_settings", { settings });
  log("설정 저장됨");
};
$("open-folder").onclick = () => { if (!demo) invoke("song_open_folder", { path: $("s-output").value }); };
$("install-tools").onclick = async () => {
  log("yt-dlp·deno 설치/업데이트 중...");
  try {
    const lines = await invoke("song_install_tools", { which: ["yt-dlp", "deno"] });
    log(lines);
    await refreshTools();
  } catch (e) {
    log("설치 오류: " + e);
  }
};
for (const id of ["title", "artist", "extra"]) {
  $(id).addEventListener("keydown", (e) => { if (e.key === "Enter") $("search-btn").click(); });
}


// ------------------------------------------------------------ playback check
async function playFile(path, label) {
  const audio = $("player");
  $("player-label").textContent = label || path;
  if (demo) {
    $("player-info").innerHTML = `<span>${esc(path)}</span><span>데모 화면</span>`;
    return;
  }
  try {
    const probe = await invoke("song_probe_file", { path });
    if (!probe.exists) {
      $("player-info").innerHTML = `<span style="color:#dc2626">파일이 없습니다: ${esc(path)}</span>`;
      log("재생 확인 실패: 파일 없음 " + path);
      return;
    }
    const mb = (probe.size_bytes / 1048576).toFixed(2);
    $("player-info").innerHTML =
      `<span>${mb}MB</span><span>${fmtDur(probe.duration)}</span>` +
      `<span>${esc(probe.codec)} ${probe.bitrate ? Math.round(probe.bitrate / 1000) + "kbps" : ""}</span>` +
      `<span>태그: ${esc(probe.artist)} - ${esc(probe.title)}${probe.album ? " · " + esc(probe.album) : ""}${probe.year ? " · " + esc(probe.year) : ""}${probe.genre ? " · " + esc(probe.genre) : ""}</span>` +
      `<span>커버 ${probe.has_cover ? "있음" : "없음"}</span><span>${esc(path)}</span>`;
    audio.src = window.__TAURI_INTERNALS__.convertFileSrc ? window.__TAURI_INTERNALS__.convertFileSrc(path) : path;
    await audio.play();
    log(`재생 확인: ${label || path} (${mb}MB, ${fmtDur(probe.duration)}, 커버 ${probe.has_cover ? "있음" : "없음"})`);
  } catch (e) {
    $("player-info").innerHTML = `<span style="color:#dc2626">재생 오류: ${esc(String(e))}</span>`;
    log("재생 오류: " + e);
  }
}

// ------------------------------------------------------------ history (DB)
const KIND_LABEL = {
  candidates: "후보 검색", meta: "태그 조회", similar: "유사곡",
  similar_chain: "유사곡 이어찾기", download: "다운로드",
};
let historyEntries = [];
let historyDetailData = null;

function fmtTime(unix) {
  if (!unix) return "";
  const d = new Date(unix * 1000);
  const pad = (n) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

async function loadHistory() {
  if (demo) { renderHistory(); return; }
  const kind = $("history-kind").value;
  const query = $("history-query").value.trim();
  historyEntries = await invoke("song_history_list", { kind, query, limit: 200 });
  const stats = await invoke("song_history_stats");
  $("history-stats").textContent =
    `DB ${stats.db_path} · 검색 ${stats.searches}건 · 후보 ${stats.candidates}개 · ` +
    `태그 결과 ${stats.meta_results}개 · 유사곡 ${stats.similar_results}개 · ` +
    `다운로드 ${stats.downloads}건 (완료 ${stats.downloads_ok})`;
  renderHistory();
}

function renderHistory() {
  const el = $("history-list");
  el.innerHTML = historyEntries.map((e, i) => `
    <div class="item" data-i="${i}">
      <span class="src">${esc(KIND_LABEL[e.kind] || e.kind)}${e.depth > 1 ? " " + e.depth + "단계" : ""}</span>
      <div><div class="t">${esc(e.artist)}${e.artist && e.title ? " - " : ""}${esc(e.title)}${e.extra ? " · " + esc(e.extra) : ""}</div>
      <div class="m">${fmtTime(e.created_at)} · #${e.id}${e.kind === "download"
        ? ` · ${esc(e.status)}${e.output_path ? " · " + esc(e.output_path) : ""}`
        : ` · 결과 ${e.result_count}개${e.sources ? " · " + esc(e.sources) : ""}`}</div></div>
      <div class="score">
        ${e.kind === "download" && e.status === "완료" && e.output_path
          ? `<button data-hplay="${i}">▶ 재생</button>` : ""}
        <button data-hdel="${i}">삭제</button>
      </div>
    </div>`).join("") || '<div style="color:#5b6579">기록이 없습니다. 검색하면 전부 여기에 저장됩니다.</div>';
  el.querySelectorAll(".item").forEach((node) => {
    node.onclick = () => showHistoryDetail(historyEntries[Number(node.dataset.i)]);
  });
  el.querySelectorAll("[data-hplay]").forEach((b) => {
    b.onclick = (ev) => {
      ev.stopPropagation();
      const e = historyEntries[Number(b.dataset.hplay)];
      playFile(e.output_path, `${e.artist} - ${e.title}`);
    };
  });
  el.querySelectorAll("[data-hdel]").forEach((b) => {
    b.onclick = async (ev) => {
      ev.stopPropagation();
      const e = historyEntries[Number(b.dataset.hdel)];
      if (!demo) await invoke("song_history_delete", { kind: e.kind, id: e.id });
      historyEntries = historyEntries.filter((x) => x !== e);
      $("history-detail").innerHTML = "";
      renderHistory();
    };
  });
  $("list-info").textContent = historyEntries.length ? `기록 ${historyEntries.length}건` : "";
}

async function showHistoryDetail(entry) {
  if (!entry) return;
  let d;
  if (demo) {
    d = demoHistoryDetail(entry);
  } else {
    d = await invoke("song_history_detail", { kind: entry.kind, id: entry.id });
  }
  historyDetailData = d;
  const e = d.entry;
  let html = `<div style="font-weight:600;margin-bottom:6px">${esc(KIND_LABEL[e.kind] || e.kind)} #${e.id} · ${esc(e.artist)} - ${esc(e.title)}${e.extra ? " · " + esc(e.extra) : ""} <span style="color:#5b6579;font-weight:400">${fmtTime(e.created_at)}</span></div>`;
  html += `<div class="row" style="margin-bottom:8px">
    <button id="hd-search">이 곡 후보 다시 찾기</button>
    <button id="hd-similar">이 곡 유사곡 이어찾기</button>
    ${e.kind === "download" && e.output_path ? `<button id="hd-play">▶ 재생 확인</button>` : ""}
  </div>`;
  if (d.candidates && d.candidates.length) {
    html += `<div class="list" style="max-height:260px">` + d.candidates.map((c, i) => `
      <div class="item"><img src="${esc(c.thumbnail)}" alt="">
        <div><div class="t">${esc(c.title)}</div>
        <div class="m">${esc(c.uploader)} · ${fmtDur(c.duration)} · ${esc(c.url)}</div></div>
        <div class="score"><span class="src ${esc(c.source)}">${esc(c.source)}</span><br><b>${c.score}점</b><br>
        <button data-hcand="${i}">선택</button></div></div>`).join("") + `</div>`;
  }
  if (d.merged) {
    const m = d.merged;
    html += `<div class="m" style="margin-bottom:6px">병합 태그: ${esc(m.artist)} - ${esc(m.title)} · ${esc(m.album)} · ${esc(m.year)} · ${esc(m.genre)} · 트랙 ${esc(m.track)}</div>`;
  }
  if (d.metas && d.metas.length) {
    html += `<div class="list" style="max-height:220px">` + d.metas.map((m) => `
      <div class="item"><img src="${esc(m.cover_url)}" alt="">
        <div><div class="t">${esc(m.artist)} - ${esc(m.title)}</div>
        <div class="m">${esc(m.album)} · ${esc(m.year)} · ${esc(m.genre)}</div></div>
        <div class="score"><span class="src">${esc(m.source)}</span></div></div>`).join("") + `</div>`;
  }
  if (d.similars && d.similars.length) {
    html += `<div class="list" style="max-height:300px">` + d.similars.map((s, i) => `
      <div class="item"><input type="checkbox" class="hd-sim-check" data-i="${i}">
        <img src="${esc(s.cover_url)}" alt="">
        <div><div class="t">${esc(s.artist)} - ${esc(s.title)}</div>
        <div class="m">${s.depth > 1 ? `<span class="src">${s.depth}단계</span> ← ${esc(s.parent)} · ` : ""}${esc(s.album)} ${fmtDur(s.duration)} · ${esc(s.reason)}</div></div>
        <div class="score"><button data-hsim-chain="${i}">이어서 유사곡</button></div></div>`).join("") + `</div>
      <div class="row" style="margin-top:8px"><button class="primary" id="hd-sim-download">선택한 유사곡 다운로드</button></div>`;
  }
  if (e.kind === "download") {
    html += `<div class="m">상태: ${esc(e.status)}${d.download_error ? " · 오류: " + esc(d.download_error) : ""}<br>
      주소: ${esc(d.download_url)}<br>파일: ${esc(e.output_path)}</div>`;
  }
  if (d.log && d.log.length) {
    html += `<div class="log" style="margin-top:8px;max-height:140px">${esc(d.log.join("\n"))}</div>`;
  }
  $("history-detail").innerHTML = html;
  $("hd-search").onclick = () => {
    $("title").value = e.title; $("artist").value = e.artist;
    if (e.kind === "candidates") $("extra").value = e.extra || "";
    showTab("candidates");
    $("search-btn").click();
  };
  $("hd-similar").onclick = () => {
    $("title").value = e.title; $("artist").value = e.artist;
    $("similar-btn").click();
  };
  const playBtn = $("hd-play");
  if (playBtn) playBtn.onclick = () => playFile(e.output_path, `${e.artist} - ${e.title}`);
  document.querySelectorAll("[data-hcand]").forEach((b) => {
    b.onclick = async () => {
      const c = d.candidates[Number(b.dataset.hcand)];
      $("title").value = e.title; $("artist").value = e.artist;
      candidates = d.candidates;
      showTab("candidates");
      renderCandidates();
      selectCandidate(c);
      await lookupMeta().catch((err) => log("태그 오류: " + err));
    };
  });
  document.querySelectorAll("[data-hsim-chain]").forEach((b) => {
    b.onclick = () => {
      const s = d.similars[Number(b.dataset.hsimChain)];
      $("title").value = s.title; $("artist").value = s.artist;
      $("similar-btn").click();
    };
  });
  const simDl = $("hd-sim-download");
  if (simDl) simDl.onclick = () => {
    const picked = [...document.querySelectorAll(".hd-sim-check:checked")]
      .map((c) => d.similars[Number(c.dataset.i)]);
    if (!picked.length) { log("유사곡을 선택하세요."); return; }
    for (const s of picked) enqueueSimilar(s);
  };
}

$("history-refresh").onclick = () => loadHistory().catch((e) => log("기록 오류: " + e));
$("history-kind").onchange = () => loadHistory().catch((e) => log("기록 오류: " + e));
$("history-query").addEventListener("keydown", (e) => {
  if (e.key === "Enter") loadHistory().catch((err) => log("기록 오류: " + err));
});
$("history-clear").onclick = async () => {
  if (!confirm("검색·다운로드 기록을 전부 삭제할까요? (받은 파일은 지워지지 않습니다)")) return;
  if (!demo) await invoke("song_history_clear");
  historyEntries = [];
  $("history-detail").innerHTML = "";
  renderHistory();
  log("기록 전부 삭제됨");
};

function demoData() {
  $("title").value = "Paranoid Android";
  $("artist").value = "Radiohead";
  candidates = [
    { source: "youtube", title: "Radiohead - Paranoid Android (Official Audio)", uploader: "Radiohead",
      duration: 387, view_count: 12345678, score: 118, thumbnail: "", url: "https://youtube.com/watch?v=x" },
    { source: "soundcloud", title: "Paranoid Android", uploader: "Radiohead",
      duration: 387, view_count: 483657, score: 86, thumbnail: "", url: "https://soundcloud.com/radiohead/paranoid-android" },
    { source: "youtube", title: "Paranoid Android (Live at Glastonbury)", uploader: "BBC Music",
      duration: 402, view_count: 987654, score: 41, thumbnail: "", url: "https://youtube.com/watch?v=y" },
  ];
  fillMeta({ title: "Paranoid Android", artist: "Radiohead", album: "OK Computer",
    album_artist: "Radiohead", year: "1997", genre: "Alternative", track: "2",
    cover_url: "", duration: 387 });
  renderCandidates();
  selectCandidate(candidates[0]);
  similarSongs = [
    { title: "Creep", artist: "Radiohead", album: "Pablo Honey", cover_url: "", duration: 238, reason: "같은 가수 인기곡", depth: 1, parent: "Radiohead - Paranoid Android" },
    { title: "Hallelujah", artist: "Jeff Buckley", album: "Grace", cover_url: "", duration: 414, reason: "관련 가수 인기곡", depth: 1, parent: "Radiohead - Paranoid Android" },
    { title: "Song 2", artist: "Blur", album: "Blur", cover_url: "", duration: 122, reason: "관련 가수 인기곡", depth: 1, parent: "Radiohead - Paranoid Android" },
    { title: "Karma Police", artist: "Radiohead", album: "OK Computer", cover_url: "", duration: 264, reason: "같은 가수 인기곡", depth: 2, parent: "Radiohead - Creep" },
    { title: "Last Goodbye", artist: "Jeff Buckley", album: "Grace", cover_url: "", duration: 275, reason: "같은 가수 인기곡", depth: 2, parent: "Jeff Buckley - Hallelujah" },
    { title: "Coffee & TV", artist: "Blur", album: "13", cover_url: "", duration: 341, reason: "같은 가수 인기곡", depth: 2, parent: "Blur - Song 2" },
  ];
  queue.push(
    { id: "dl1", label: "Radiohead - Karma Police (유사곡)", status: "다운로드 중", percent: 62.5,
      speed: "2.15MiB/s", eta: "00:04", elapsed: 7, running: true, path: "", error: "" },
    { id: "dl2", label: "Jeff Buckley - Hallelujah (유사곡)", status: "다운로드 중", percent: 31.2,
      speed: "1.40MiB/s", eta: "00:11", elapsed: 5, running: true, path: "", error: "" },
    { id: "dl3", label: "Blur - Song 2 (유사곡)", status: "대기", percent: 0,
      speed: "", eta: "", elapsed: 0, running: false, path: "", error: "" },
    { id: "dl0", label: "Radiohead - Paranoid Android", status: "완료", percent: 100,
      speed: "", eta: "", elapsed: 12, running: false,
      path: "/home/user/Music/OMA-SongDown/Radiohead - Paranoid Android.mp3", error: "" },
  );
  const now = Math.floor(Date.now() / 1000);
  historyEntries = [
    { id: 5, created_at: now, kind: "download", title: "Paranoid Android", artist: "Radiohead", extra: "", sources: "youtube", depth: 0, result_count: 0, status: "완료", output_path: "/home/user/Music/OMA-SongDown/Radiohead - Paranoid Android.mp3" },
    { id: 4, created_at: now - 60, kind: "similar_chain", title: "Paranoid Android", artist: "Radiohead", extra: "", sources: "", depth: 2, result_count: 6, status: "", output_path: "" },
    { id: 3, created_at: now - 120, kind: "candidates", title: "Paranoid Android", artist: "Radiohead", extra: "official audio", sources: "youtube,soundcloud", depth: 0, result_count: 3, status: "", output_path: "" },
    { id: 2, created_at: now - 180, kind: "meta", title: "Paranoid Android", artist: "Radiohead", extra: "", sources: "", depth: 0, result_count: 24, status: "", output_path: "" },
    { id: 1, created_at: now - 3600, kind: "candidates", title: "밤편지", artist: "아이유", extra: "", sources: "youtube,soundcloud", depth: 0, result_count: 12, status: "", output_path: "" },
  ];
  $("history-stats").textContent = "DB ~/.local/share/oma-songdown/history.db · 검색 4건 · 후보 15개 · 태그 결과 25개 · 유사곡 6개 · 다운로드 1건 (완료 1)";
  $("player-label").textContent = "Radiohead - Paranoid Android";
  $("player-info").innerHTML = "<span>9.84MB</span><span>6:27</span><span>mp3 320kbps</span><span>태그: Radiohead - Paranoid Android · OK Computer · 1997 · Alternative</span><span>커버 있음</span>";
  renderQueue();
  log(["iTunes: 8개 찾음", "Deezer: 8개 찾음", "MusicBrainz: 8개 찾음", "Last.fm: 키 없음",
       "youtube: 후보 12개", "soundcloud: 후보 8개", "[1단계] 3개", "[2단계] 합계 3개", "기록 DB 저장: #4"]);
}

function demoHistoryDetail(entry) {
  return {
    entry,
    log: ["youtube: 후보 12개", "soundcloud: 후보 8개", "[1단계] 3개", "[2단계] 합계 3개"],
    candidates: entry.kind === "candidates" ? candidates : [],
    metas: entry.kind === "meta" ? [
      { source: "iTunes", title: "Paranoid Android", artist: "Radiohead", album: "OK Computer", year: "1997", genre: "Alternative", track: "2", cover_url: "", duration: 387 },
      { source: "Deezer", title: "Paranoid Android", artist: "Radiohead", album: "OK Computer", year: "", genre: "", track: "", cover_url: "", duration: 387 },
    ] : [],
    merged: entry.kind === "meta" ? { source: "병합", title: "Paranoid Android", artist: "Radiohead", album: "OK Computer", year: "1997", genre: "Alternative", track: "2", cover_url: "", duration: 387 } : null,
    similars: entry.kind.startsWith("similar") ? similarSongs : [],
    download_url: entry.kind === "download" ? "https://youtube.com/watch?v=x" : "",
    download_meta: null,
    download_error: "",
  };
}


// 아래 고정 다운로드 큐: 접기/펴기 + 경계 끌어서 높이 조절 (높이는 기억)
(function initQueueDock() {
  const dock = $("queueDock"), grip = $("queueGrip"), toggle = $("queue-toggle");
  const saved = parseInt(localStorage.getItem("omasongdown-queue-height") || "", 10);
  if (saved >= 110 && saved <= 560) dock.style.height = saved + "px";
  if (localStorage.getItem("omasongdown-queue-collapsed") === "1") {
    dock.classList.add("collapsed"); toggle.textContent = "큐 펴기";
  }
  toggle.onclick = () => {
    const collapsed = dock.classList.toggle("collapsed");
    toggle.textContent = collapsed ? "큐 펴기" : "큐 접기";
    localStorage.setItem("omasongdown-queue-collapsed", collapsed ? "1" : "0");
  };
  grip.addEventListener("pointerdown", (e) => {
    e.preventDefault();
    dock.classList.remove("collapsed"); toggle.textContent = "큐 접기";
    const startY = e.clientY, startH = dock.getBoundingClientRect().height;
    const move = (ev) => {
      const h = Math.min(560, Math.max(110, startH + (startY - ev.clientY)));
      dock.style.height = h + "px";
    };
    const up = () => {
      removeEventListener("pointermove", move);
      removeEventListener("pointerup", up);
      localStorage.setItem("omasongdown-queue-height",
        String(Math.round(dock.getBoundingClientRect().height)));
      localStorage.setItem("omasongdown-queue-collapsed", "0");
    };
    addEventListener("pointermove", move);
    addEventListener("pointerup", up);
  });
})();

(async () => {
  await loadSettings();
  await refreshTools();
  renderQueue();
  if (demo) {
    demoData();
    if (new URLSearchParams(location.search).get("tab") === "history") { showTab("history"); showHistoryDetail(historyEntries[1]); }
    else if (new URLSearchParams(location.search).get("tab") === "similar") { showTab("similar"); renderSimilar(); }
  } else {
    const v = await invoke("song_version").catch(() => "3.0.0");
    $("version").textContent = `omasongdown-v3 · v${v}`;
  }
})();

})();
