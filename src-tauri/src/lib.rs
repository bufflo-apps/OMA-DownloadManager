
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use tauri::{Emitter, Manager};
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

fn home() -> PathBuf { std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/")) }
fn expand(p: &str) -> PathBuf {
    let p = p.trim();
    if p.is_empty() { return home().join("Downloads"); }
    if p == "~" { return home(); }
    if let Some(r) = p.strip_prefix("~/") { return home().join(r); }
    PathBuf::from(p)
}
fn which(cmd: &str) -> bool {
    Command::new("sh").arg("-c").arg(format!("command -v {}", cmd))
        .output().map(|o| o.status.success()).unwrap_or(false)
}
/// aria2c lookup: a copy bundled next to the executable (Tauri sidecar /
/// AppImage usr/bin) wins over PATH, so multi-connection + torrent work
/// even when aria2 is not installed system-wide.
fn aria2c_path() -> Option<PathBuf> {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            for cand in [dir.join("aria2c"), dir.join("../bin/aria2c")] {
                if cand.is_file() { return Some(cand); }
            }
        }
    }
    if which("aria2c") { return Some(PathBuf::from("aria2c")); }
    None
}
fn aria2c_bundled() -> bool {
    aria2c_path().map(|p| p.components().count() > 1).unwrap_or(false)
}

/// Some CDNs refuse the default curl/aria2 user-agent (403); send a
/// browser-like one so ordinary file URLs actually download.
const UA: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0 Safari/537.36";
/// Open the job log for child stdout+stderr. NEVER Stdio::piped() here:
/// nobody drains that pipe, so once the 64KB pipe buffer fills (curl's
/// progress meter alone does this) the downloader blocks forever and
/// the download silently stalls. That was the v6 "download doesn't work".
fn open_log(job: &Job) -> Result<(std::fs::File, std::fs::File), String> {
    let log = std::fs::OpenOptions::new().create(true).append(true)
        .open(&job.log_path).map_err(|e| e.to_string())?;
    let log2 = log.try_clone().map_err(|e| e.to_string())?;
    Ok((log, log2))
}
/// Last meaningful log lines, shown in the UI when a download fails
/// (v6 only showed "curl exit code N", which says nothing).
fn log_tail(path: &str) -> String {
    let Ok(text) = std::fs::read_to_string(path) else { return String::new() };
    let lines: Vec<&str> = text.lines().map(|l| l.trim())
        .filter(|l| !l.is_empty() && !l.starts_with('%')).collect();
    let tail = lines.iter().rev().take(2).rev()
        .map(|l| if l.chars().count() > 220 { l.chars().take(220).collect::<String>() } else { l.to_string() })
        .collect::<Vec<_>>().join(" / ");
    tail
}

#[derive(Serialize)]
pub struct Tools { pub curl: bool, pub aria2c: bool, pub aria2c_bundled: bool,
                   pub ytdlp: bool, pub ffmpeg: bool,
                   pub clipboard: String, pub clipboard_available: bool }
#[tauri::command]
fn tool_status() -> Tools {
    let clipboard = clipboard_backend().unwrap_or_default();
    Tools { curl: which("curl"), aria2c: aria2c_path().is_some(),
            aria2c_bundled: aria2c_bundled(),
            ytdlp: which("yt-dlp"), ffmpeg: which("ffmpeg"),
            clipboard_available: !clipboard.is_empty(), clipboard }
}

#[derive(Clone, Serialize)]
pub struct Job {
    pub id: String, pub url: String, pub filename: String, pub path: String,
    pub status: String, // queued|downloading|paused|done|error
    pub total: u64, pub done_bytes: u64, pub speed_kbps: f64, pub error: String,
    pub mode: String,          // file|video
    pub engine: String,        // curl|aria2c|yt-dlp (resolved)
    pub dir: String,
    pub speed_limit_kbps: u64, pub connections: u32, pub retries: u32,
    pub format: String, pub subtitles: bool, pub playlist: bool,
    pub created_at: u64,
    pub category: String, pub scheduled_at: u64,
    pub torrent: bool, pub active_connections: u32, pub peers: u32,
    pub etag: String, pub last_modified: String,
    #[serde(skip)]
    pub log_path: String,
    #[serde(skip)]
    pub restarted: bool,
    // Browser-supplied headers live only in memory for this run: never
    // serialized to the frontend queue/localStorage, so cookies in
    // particular are not persisted anywhere by the app.
    #[serde(skip)]
    pub referer: String,
    #[serde(skip)]
    pub user_agent: String,
    #[serde(skip)]
    pub cookie: String,
}

/// One download request handed over from the browser extension, the
/// oma-download:// protocol inbox, or (url only) the clipboard watcher.
#[derive(Clone, Serialize, Deserialize, Default)]
pub struct BrowserRequest {
    pub url: String,
    #[serde(default)]
    pub filename: String,
    #[serde(default)]
    pub referer: String,
    #[serde(default, alias = "userAgent")]
    pub user_agent: String,
    #[serde(default)]
    pub cookie: String,
    #[serde(default)]
    pub source: String,
    /// v12: "show" = second launch asks the running instance to show its
    /// window (url empty). Empty = ordinary download request.
    #[serde(default)]
    pub action: String,
}
struct State { jobs: Vec<Job>, children: HashMap<String, Child>,
               last: HashMap<String, (u64, std::time::Instant)>, max_active: usize,
               pending_browser: Vec<BrowserRequest>,
               pending_clipboard: Vec<String> }
static STATE: Mutex<Option<State>> = Mutex::new(None);
fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> R {
    let mut g = STATE.lock().unwrap();
    if g.is_none() { *g = Some(State { jobs: Vec::new(), children: HashMap::new(),
                                       last: HashMap::new(), max_active: 3, pending_browser: Vec::new(), pending_clipboard: Vec::new() }); }
    f(g.as_mut().unwrap())
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes(); let mut out = Vec::new(); let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(n) = u8::from_str_radix(&s[i + 1..i + 3], 16) { out.push(n); i += 3; continue; }
        }
        out.push(b[i]); i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}
/// A filename is a plain basename: no folders, no "..", no control chars.
fn sanitize_filename(name: &str) -> String {
    let base = name.replace('\\', "/");
    let base = base.rsplit('/').next().unwrap_or("").trim();
    let cleaned: String = base.chars()
        .map(|c| if c.is_control() || "<>:\"|?*".contains(c) { '_' } else { c })
        .collect();
    let cleaned = cleaned.trim().trim_start_matches('.').trim().to_string();
    if cleaned.is_empty() || cleaned == ".." { "download.bin".into() } else { cleaned }
}
fn filename_for(url: &str) -> String {
    let clean = url.split(['?', '#']).next().unwrap_or(url);
    let last = clean.rsplit('/').next().unwrap_or("").trim();
    sanitize_filename(&percent_decode(last))
}
/// A local .torrent file path (absolute, ~/…, or file:// URI). Spaces are
/// allowed — real file names have them — unlike URLs.
fn local_torrent_path(url: &str) -> Option<PathBuf> {
    let raw = url.trim();
    let lower = raw.to_lowercase();
    if !lower.ends_with(".torrent") { return None; }
    if lower.starts_with("http://") || lower.starts_with("https://")
        || lower.starts_with("ftp://") || lower.starts_with("ftps://") { return None; }
    let path = if let Some(rest) = raw.strip_prefix("file://") {
        let rest = rest.strip_prefix("localhost").unwrap_or(rest);
        percent_decode(rest)
    } else if raw.starts_with('/') || raw.starts_with("~/") {
        raw.to_string()
    } else { return None; };
    Some(expand(&path))
}
fn is_local_torrent(url: &str) -> bool { local_torrent_path(url).is_some() }
fn validate_url(url: &str, mode: &str) -> Result<String, String> {
    validate_url_ex(url, mode, true)
}
fn validate_url_ex(url: &str, mode: &str, require_torrent_file: bool) -> Result<String, String> {
    let url = url.trim().to_string();
    if mode != "video" {
        if let Some(path) = local_torrent_path(&url) {
            if url.chars().any(|c| c.is_control()) {
                return Err("Torrent file path contains control characters.".into());
            }
            // Adding needs the file; restoring a remembered job does not —
            // it comes back paused and errors clearly if resumed missing.
            if require_torrent_file && !path.is_file() {
                return Err(format!("Torrent file not found: {}", path.display()));
            }
            return Ok(path.to_string_lossy().to_string());
        }
    }
    if url.is_empty() || url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("URL is empty or contains spaces. Paste one clean URL per line.".into());
    }
    let lower = url.to_lowercase();
    if mode != "video" && lower.starts_with("magnet:?") {
        if lower.contains("xt=urn:btih:") { return Ok(url); }
        return Err("Magnet link has no xt=urn:btih: info-hash.".into());
    }
    let ok = if mode == "video" {
        lower.starts_with("http://") || lower.starts_with("https://")
    } else {
        lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("ftp://")
            || lower.starts_with("ftps://")
    };
    if !ok {
        return Err(if mode == "video" {
            "Video/audio mode needs an http:// or https:// page URL (yt-dlp).".into()
        } else {
            "Only http://, https://, ftp(s):// file URLs, magnet: links and local .torrent files are supported.".into()
        });
    }
    // host part must exist (magnet returned above)
    let rest = url.split("://").nth(1).unwrap_or("");
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    if host.is_empty() || !host.contains('.') && host != "localhost" && !host.contains(':') {
        return Err(format!("URL host looks wrong: {}", host));
    }
    Ok(url)
}
/// HEAD probe: total size + validators (ETag / Last-Modified).
/// Prism checks these on resume so a changed server file is not spliced
/// onto an old partial file; v3 does the same check before resuming.
fn head_info(url: &str) -> (u64, String, String) { head_info_h(url, "", "", "") }
fn head_info_h(url: &str, referer: &str, user_agent: &str, cookie: &str) -> (u64, String, String) {
    let ua = if user_agent.is_empty() { UA } else { user_agent };
    let mut cmd = Command::new("curl");
    cmd.args(["-sI", "-L", "-A", ua, "--connect-timeout", "10", "--max-time", "15"]);
    if !referer.is_empty() { cmd.args(["-e", referer]); }
    if !cookie.is_empty() { cmd.args(["-b", cookie]); }
    let out = cmd.arg(url).output();
    let (mut total, mut etag, mut modified) = (0u64, String::new(), String::new());
    if let Ok(o) = out {
        let text = String::from_utf8_lossy(&o.stdout);
        for line in text.lines() {
            let l = line.to_lowercase();
            if l.starts_with("content-length:") {
                if let Ok(n) = l[15..].trim().parse::<u64>() { total = n; }
            } else if l.starts_with("etag:") {
                etag = line[5..].trim().trim_matches('"').to_string();
            } else if l.starts_with("last-modified:") {
                modified = line[14..].trim().to_string();
            }
        }
    }
    (total, etag, modified)
}
fn is_magnet(url: &str) -> bool { url.to_lowercase().starts_with("magnet:?") }
/// Magnet, local .torrent, or an http(s) URL whose path ends in .torrent
/// (aria2 --follow-torrent then downloads the contents, not the file).
fn is_torrent_source(url: &str, filename: &str) -> bool {
    is_magnet(url) || is_local_torrent(url)
        || filename.to_lowercase().ends_with(".torrent")
}
/// Display name for a torrent job: magnet dn=, else the .torrent stem.
/// The actual content name is only known once metadata arrives, so the
/// job path stays the download folder (never dir/<stem> as a fake file).
fn torrent_display_name(url: &str) -> String {
    if is_magnet(url) { return magnet_name(url); }
    let base = url.split(['?', '#']).next().unwrap_or(url)
        .rsplit('/').next().unwrap_or("");
    let stem = base.strip_suffix(".torrent")
        .or_else(|| base.strip_suffix(".TORRENT")).unwrap_or(base);
    let name = sanitize_filename(&percent_decode(stem));
    if name == "download.bin" { "torrent-download".into() } else { name }
}
/// Where torrent contents most likely landed (dir/<display name>), if it
/// exists. Used for size/delete; None while metadata is still unknown.
fn torrent_content_path(job: &Job) -> Option<PathBuf> {
    let cand = Path::new(&job.dir).join(&job.filename);
    if cand.exists() { Some(cand) } else { None }
}
fn recursive_size(path: &Path) -> u64 {
    let Ok(md) = std::fs::metadata(path) else { return 0 };
    if md.is_file() { return md.len(); }
    let mut total = 0u64;
    if let Ok(entries) = std::fs::read_dir(path) {
        for e in entries.flatten() { total += recursive_size(&e.path()); }
    }
    total
}
fn parse_size_token(tok: &str) -> Option<u64> {
    let tok = tok.trim();
    let split = tok.find(|c: char| c.is_alphabetic())?;
    let (num, unit) = tok.split_at(split);
    let value: f64 = num.parse().ok()?;
    let mult: f64 = match unit {
        "B" => 1.0, "KiB" | "KB" | "K" => 1024.0,
        "MiB" | "MB" | "M" => 1024.0 * 1024.0,
        "GiB" | "GB" | "G" => 1024.0 * 1024.0 * 1024.0,
        "TiB" | "TB" | "T" => 1024.0 * 1024.0 * 1024.0 * 1024.0,
        _ => return None,
    };
    Some((value * mult) as u64)
}
/// Parse the last aria2 progress/summary line, e.g.
/// `[#a1b2 10MiB/100MiB(10%) CN:16 DL:5.2MiB ETA:17s]` or a torrent line
/// with `CN:32 SD:5 DL:1.0MiB UL:10KiB`. Returns
/// (done, total, speed_kbps, connections, peers).
fn parse_aria2_progress(text: &str) -> Option<(u64, u64, f64, u32, u32)> {
    let mut found = None;
    for line in text.lines() {
        let Some(hash) = line.find("[#") else { continue };
        let rest = &line[hash..];
        let mut done = 0u64; let mut total = 0u64;
        let mut speed = 0.0f64; let mut cn = 0u32; let mut peers = 0u32;
        for tok in rest.split_whitespace() {
            let tok = tok.trim_end_matches(']');
            if let Some((a, b)) = tok.split_once('/') {
                let b = b.split('(').next().unwrap_or(b);
                if let (Some(d), Some(t)) = (parse_size_token(a), parse_size_token(b)) {
                    done = d; total = t;
                }
            } else if let Some(v) = tok.strip_prefix("CN:") {
                cn = v.parse().unwrap_or(0);
            } else if let Some(v) = tok.strip_prefix("SD:") {
                peers = v.parse().unwrap_or(0);
            } else if let Some(v) = tok.strip_prefix("DL:") {
                if let Some(bytes) = parse_size_token(v) { speed = bytes as f64 / 1024.0; }
            }
        }
        if total > 0 || cn > 0 { found = Some((done, total, speed, cn, peers)); }
    }
    found
}
fn read_log_tail(path: &str, max_bytes: u64) -> String {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut f) = std::fs::File::open(path) else { return String::new() };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    if len > max_bytes { let _ = f.seek(SeekFrom::Start(len - max_bytes)); }
    let mut buf = Vec::new();
    let _ = f.read_to_end(&mut buf);
    String::from_utf8_lossy(&buf).to_string()
}
fn magnet_name(url: &str) -> String {
    for part in url.split(['?', '&']) {
        if let Some(dn) = part.strip_prefix("dn=") {
            let name = sanitize_filename(&percent_decode(&dn.replace('+', " ")));
            if name != "download.bin" { return name; }
        }
    }
    "magnet-download".to_string()
}
fn category_for(mode: &str, url: &str, filename: &str) -> String {
    if is_torrent_source(url, filename) { return "torrent".into(); }
    if mode == "video" { return "video".into(); }
    let ext = filename.rsplit('.').next().unwrap_or("").to_lowercase();
    match ext.as_str() {
        "zip"|"tar"|"gz"|"xz"|"bz2"|"7z"|"rar"|"zst"|"iso"|"img"|"appimage"|"deb"|"rpm" => "archive",
        "pdf"|"doc"|"docx"|"xls"|"xlsx"|"ppt"|"pptx"|"txt"|"md"|"epub"|"csv" => "doc",
        "mp4"|"mkv"|"webm"|"mp3"|"flac"|"ogg"|"wav"|"m4a"|"jpg"|"jpeg"|"png"|"gif"|"webp" => "media",
        _ => "other",
    }.to_string()
}
fn category_folder(category: &str) -> &'static str {
    match category { "archive"=>"Archives", "doc"=>"Documents", "media"=>"Media",
                     "video"=>"Video", "torrent"=>"Torrents", _=>"Other" }
}
fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs()).unwrap_or(0)
}
fn new_id() -> String {
    format!("{:x}", std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0))
}

/// Spawn the downloader for a job. Downloaded files are NEVER executed or
/// opened automatically; this only writes bytes to the chosen folder.
fn spawn_job(job: &Job) -> Result<Child, String> {
    if job.mode == "video" {
        if !which("yt-dlp") {
            return Err("yt-dlp is not installed. Install it (Ubuntu: sudo apt install yt-dlp / Arch: sudo pacman -S yt-dlp), plus ffmpeg for merging/audio.".into());
        }
        let fmt = match job.format.as_str() {
            "1080" => "bv*[height<=1080]+ba/b[height<=1080]",
            "720" => "bv*[height<=720]+ba/b[height<=720]",
            "mp3" | "m4a" => "ba/b",
            _ => "bv*+ba/b",
        };
        let mut cmd = Command::new("yt-dlp");
        cmd.args(["-f", fmt, "--continue", "--no-overwrites", "--newline",
                  "--retries", &job.retries.to_string(),
                  if job.playlist { "--yes-playlist" } else { "--no-playlist" },
                  "-P", &job.dir, "-o", "%(title).180s [%(id)s].%(ext)s"]);
        match job.format.as_str() {
            "mp3" => { cmd.args(["-x", "--audio-format", "mp3"]); }
            "m4a" => { cmd.args(["-x", "--audio-format", "m4a"]); }
            _ => { cmd.args(["--merge-output-format", "mp4"]); }
        }
        if job.subtitles {
            cmd.args(["--write-subs", "--write-auto-subs", "--sub-langs", "en.*,ko.*"]);
        }
        if job.speed_limit_kbps > 0 {
            cmd.arg("--limit-rate").arg(format!("{}K", job.speed_limit_kbps));
        }
        if job.connections > 1 {
            cmd.arg("--concurrent-fragments").arg(job.connections.to_string());
        }
        if !job.referer.is_empty() { cmd.args(["--add-header", &format!("Referer: {}", job.referer)]); }
        if !job.user_agent.is_empty() { cmd.args(["--user-agent", &job.user_agent]); }
        if !job.cookie.is_empty() { cmd.args(["--add-header", &format!("Cookie: {}", job.cookie)]); }
        // Log to a file so progress/final name can be read without a pipe
        // filling up. The log sits next to the download, named after the job.
        let (log, log2) = open_log(job)?;
        return cmd.arg(&job.url).stdout(Stdio::from(log)).stderr(Stdio::from(log2))
            .spawn().map_err(|e| format!("yt-dlp failed to start: {}", e));
    }
    if job.engine == "aria2c" {
        let Some(aria2c) = aria2c_path() else {
            return Err("aria2c is not installed, so multi-connection and torrent/magnet downloads are unavailable. Install aria2 (Ubuntu: sudo apt install aria2 / Arch: sudo pacman -S aria2), or switch engine to curl for single-connection files.".into());
        };
        let mut cmd = Command::new(&aria2c);
        if job.torrent {
            // BitTorrent/magnet/local .torrent via aria2c; seeding stops
            // when done. DHT + peer exchange + local peer discovery find
            // peers; saved magnet metadata makes resume after pause fast.
            cmd.args(["--continue=true", "--seed-time=0", "--follow-torrent=true",
                      "--bt-save-metadata=true", "--bt-load-saved-metadata=true",
                      "--enable-dht=true", "--enable-peer-exchange=true",
                      "--bt-enable-lpd=true", "--bt-max-peers=100",
                      "--listen-port=6881-6999", "--dht-listen-port=6881-6999",
                      "--summary-interval=1", "--console-log-level=notice",
                      "--auto-file-renaming=false", "--allow-overwrite=true",
                      "--file-allocation=none",
                      &format!("--max-connection-per-server={}", job.connections.max(1)),
                      &format!("--max-tries={}", job.retries + 1), "--retry-wait=3",
                      "--dir", &job.dir]);
            if job.speed_limit_kbps > 0 {
                cmd.arg(format!("--max-download-limit={}K", job.speed_limit_kbps));
            }
            add_aria2_headers(&mut cmd, job);
            let (log, log2) = open_log(job)?;
            return cmd.arg(&job.url)
                .stdout(Stdio::from(log)).stderr(Stdio::from(log2))
                .spawn().map_err(|e| format!("aria2c failed to start: {}", e));
        }
        // Multi-connection HTTP/FTP: split into segments across up to 32
        // connections, geometric piece selection + adaptive URI choice
        // keep fast mirrors busy (all standard aria2 options).
        cmd.args(["--continue=true", "--auto-file-renaming=false", "--allow-overwrite=true",
                  "--file-allocation=none", "--summary-interval=1",
                  "--console-log-level=notice",
                  &format!("--max-connection-per-server={}", job.connections.max(1)),
                  &format!("--split={}", job.connections.max(1)),
                  "--min-split-size=1M", "--piece-length=1M",
                  "--stream-piece-selector=geom", "--uri-selector=adaptive",
                  "--enable-http-keep-alive=true", "--enable-http-pipelining=true",
                  "--connect-timeout=15", "--timeout=30",
                  &format!("--max-tries={}", job.retries + 1), "--retry-wait=3",
                  "--dir", &job.dir, "--out", &job.filename]);
        if job.speed_limit_kbps > 0 {
            cmd.arg(format!("--max-download-limit={}K", job.speed_limit_kbps));
        }
        add_aria2_headers(&mut cmd, job);
        let (log, log2) = open_log(job)?;
        return cmd.arg(&job.url)
            .stdout(Stdio::from(log)).stderr(Stdio::from(log2))
            .spawn().map_err(|e| format!("aria2c failed to start: {}", e));
    }
    if !which("curl") {
        return Err("curl is not installed. Install curl (Ubuntu: sudo apt install curl / Arch: sudo pacman -S curl).".into());
    }
    let mut cmd = Command::new("curl");
    // -sS: no progress meter (it flooded the old unread stderr pipe),
    // but real errors still land in the job log.
    let ua = if job.user_agent.is_empty() { UA.to_string() } else { job.user_agent.clone() };
    cmd.args(["-L", "--fail", "-sS", "-A", &ua, "--connect-timeout", "20",
              "--retry", &job.retries.to_string(), "--retry-delay", "2"]);
    if !job.referer.is_empty() { cmd.args(["-e", &job.referer]); }
    if !job.cookie.is_empty() { cmd.args(["-b", &job.cookie]); }
    // Resume only when a partial file really exists; asking a fresh
    // download to resume makes some servers refuse the request.
    let existing = Path::new(&job.path).metadata().map(|m| m.len()).unwrap_or(0);
    if existing > 0 { cmd.args(["-C", "-"]); }
    cmd.args(["-o", &job.path]);
    if job.speed_limit_kbps > 0 {
        cmd.arg("--limit-rate").arg(format!("{}K", job.speed_limit_kbps));
    }
    let (log, log2) = open_log(job)?;
    cmd.arg(&job.url).stdout(Stdio::from(log)).stderr(Stdio::from(log2))
        .spawn().map_err(|e| format!("curl failed to start: {}", e))
}

/// Start queued jobs while a slot is free. Called with the state locked.
fn promote(s: &mut State) {
    let now = now_secs();
    for job in s.jobs.iter_mut() {
        if job.status == "scheduled" && job.scheduled_at <= now {
            job.status = "queued".into();
        }
    }
    loop {
        let active = s.jobs.iter().filter(|j| j.status == "downloading").count();
        if active >= s.max_active.max(1) { return; }
        let Some(pos) = s.jobs.iter().position(|j| j.status == "queued") else { return };
        let job = s.jobs[pos].clone();
        match spawn_job(&job) {
            Ok(child) => {
                s.children.insert(job.id.clone(), child);
                s.jobs[pos].status = "downloading".into();
                if !s.jobs[pos].error.starts_with("Server cannot resume") {
                    s.jobs[pos].error = String::new();
                }
            }
            Err(e) => {
                s.jobs[pos].status = "error".into();
                s.jobs[pos].error = e;
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn build_job(url: String, dir: String, filename: String, mode: String, engine: String,
             speed_limit_kbps: u64, connections: u32, retries: u32,
             format: String, subtitles: bool, playlist: bool,
             category_folder_flag: bool, scheduled_at: u64,
             restoring: bool) -> Result<Job, String> {
    let mode = if mode == "video" { "video" } else { "file" }.to_string();
    let url = validate_url_ex(&url, &mode, !restoring)?;
    let base_dir = expand(&dir);
    let id = new_id();
    let raw_name = filename_for(&url);
    let torrent = mode == "file" && is_torrent_source(&url, &raw_name);
    let filename = if mode == "video" { "(yt-dlp title)".to_string() }
        else if torrent { torrent_display_name(&url) }
        else if !filename.trim().is_empty() { sanitize_filename(&filename) }
        else { raw_name };
    let category = category_for(&mode, &url, &filename);
    let out_dir = if category_folder_flag {
        base_dir.join(category_folder(&category))
    } else { base_dir };
    std::fs::create_dir_all(&out_dir).map_err(|e| e.to_string())?;
    // Torrent content name is unknown until metadata arrives, so the job
    // path is the download folder itself — never a guessed content file.
    let path = if mode == "video" || torrent { out_dir.to_string_lossy().to_string() }
        else { out_dir.join(&filename).to_string_lossy().to_string() };
    let engine = if mode == "video" { "yt-dlp".to_string() }
        else if torrent { "aria2c".to_string() }
        else if engine == "aria2c" || (engine == "auto" && aria2c_path().is_some()) { "aria2c".to_string() }
        else { "curl".to_string() };
    let log_path = out_dir.join(format!(".bufflodm-{}.log", id)).to_string_lossy().to_string();
    Ok(Job { id, url, filename, path, status: "queued".into(), total: 0, done_bytes: 0,
             speed_kbps: 0.0, error: String::new(), mode, engine,
             dir: out_dir.to_string_lossy().to_string(),
             speed_limit_kbps, connections: connections.clamp(1, 32),
             retries: retries.min(10), format, subtitles, playlist,
             created_at: now_secs(), category, scheduled_at,
             torrent, active_connections: 0, peers: 0,
             etag: String::new(), last_modified: String::new(), log_path, restarted: false,
             referer: String::new(), user_agent: String::new(), cookie: String::new() })
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
fn add_download(url: String, dir: String, filename: String, mode: String, engine: String,
                speed_limit_kbps: u64, connections: u32, retries: u32,
                format: String, subtitles: bool, playlist: bool,
                max_active: u32, category_folder: bool, scheduled_at: u64,
                referer: Option<String>, user_agent: Option<String>,
                cookie: Option<String>) -> Result<Job, String> {
    let mut job = build_job(url, dir, filename, mode, engine, speed_limit_kbps,
                            connections, retries, format, subtitles, playlist,
                            category_folder, scheduled_at, false)?;
    job.referer = sanitize_header(&referer.unwrap_or_default(), 2048);
    job.user_agent = sanitize_header(&user_agent.unwrap_or_default(), 2048);
    job.cookie = sanitize_header(&cookie.unwrap_or_default(), 8192);
    if job.scheduled_at > now_secs() { job.status = "scheduled".into(); }
    // Refuse two active jobs writing the same file.
    let dup = with_state(|s| s.jobs.iter().any(|j| j.mode == "file" && job.mode == "file"
        && (j.status == "downloading" || j.status == "queued")
        && (j.url == job.url || (!job.torrent && !j.torrent && j.path == job.path))));
    if dup { return Err(format!("Already downloading to {}", job.path)); }
    if job.mode == "file" && !job.torrent {
        let (total, etag, modified) =
            head_info_h(&job.url, &job.referer, &job.user_agent, &job.cookie);
        job.total = total; job.etag = etag; job.last_modified = modified;
        let existing = Path::new(&job.path).metadata().map(|m| m.len()).unwrap_or(0);
        if job.total > 0 && existing >= job.total {
            job.status = "done".into(); job.done_bytes = job.total;
            with_state(|s| { s.max_active = (max_active as usize).clamp(1, 10); s.jobs.push(job.clone()); });
            return Ok(job);
        }
        job.done_bytes = existing;
    }
    let id = job.id.clone();
    let out = with_state(|s| {
        s.max_active = (max_active as usize).clamp(1, 10);
        s.jobs.push(job);
        promote(s);
        s.jobs.iter().find(|j| j.id == id).cloned()
    });
    out.ok_or_else(|| "Job vanished".to_string())
}

/// Re-register a remembered job after restart. Never auto-starts it:
/// downloading becomes paused, the user resumes explicitly.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
fn restore_job(url: String, dir: String, filename: String, mode: String, engine: String,
               speed_limit_kbps: u64, connections: u32, retries: u32,
               format: String, subtitles: bool, playlist: bool,
               status: String, total: u64, created_at: u64,
               scheduled_at: u64, etag: String, last_modified: String) -> Result<Job, String> {
    // dir already includes any category folder from when it was added.
    let mut job = build_job(url, dir, filename, mode, engine, speed_limit_kbps,
                            connections, retries, format, subtitles, playlist,
                            false, scheduled_at, true)?;
    job.status = match status.as_str() {
        "done" => "done", "error" => "error",
        "scheduled" if scheduled_at > now_secs() => "scheduled",
        _ => "paused",
    }.to_string();
    job.total = total; job.etag = etag; job.last_modified = last_modified;
    if created_at > 0 { job.created_at = created_at; }
    if job.mode == "file" {
        job.done_bytes = if job.torrent {
            torrent_content_path(&job).map(|p| recursive_size(&p)).unwrap_or(0)
        } else {
            Path::new(&job.path).metadata().map(|m| m.len()).unwrap_or(0)
        };
        if job.status == "done" && job.total == 0 { job.total = job.done_bytes; }
    }
    let exists = with_state(|s| s.jobs.iter().any(|j| j.url == job.url && j.path == job.path
        && j.mode == job.mode));
    if exists { return Err("already restored".into()); }
    with_state(|s| s.jobs.push(job.clone()));
    Ok(job)
}

fn parse_ytdlp_log(job: &mut Job) {
    let Ok(text) = std::fs::read_to_string(&job.log_path) else { return };
    let tail: Vec<&str> = text.lines().rev().take(60).collect();
    for line in &tail {
        let l = line.trim();
        if job.total != 100 || job.status == "downloading" {
            if let Some(pct) = l.split('%').next()
                .and_then(|x| x.rsplit(|c: char| c.is_whitespace() || c == '[').next())
                .and_then(|x| x.trim().parse::<f64>().ok()) {
                if l.contains("[download]") && (0.0..=100.0).contains(&pct) {
                    job.total = 100; job.done_bytes = pct as u64;
                }
            }
        }
        for prefix in ["[download] Destination: ", "[Merger] Merging formats into \"",
                       "[ExtractAudio] Destination: "] {
            if let Some(rest) = l.strip_prefix(prefix) {
                let p = rest.trim_end_matches('"').trim();
                if !p.is_empty() {
                    job.path = p.to_string();
                    if let Some(name) = Path::new(p).file_name() {
                        job.filename = name.to_string_lossy().to_string();
                    }
                }
            }
        }
        if l.contains("has already been downloaded") {
            if let Some(rest) = l.strip_prefix("[download] ") {
                let p = rest.split(" has already").next().unwrap_or("").trim();
                if !p.is_empty() { job.path = p.to_string(); }
            }
        }
    }
}

/// Reap finished children, refresh progress/speed, promote queued jobs.
/// Called with the state locked. Extracted in v12 so a backend thread can
/// keep the queue advancing while the window is hidden in the tray
/// (webview timers may be throttled when hidden).
fn reap_and_promote(s: &mut State) {
        let now = std::time::Instant::now();
        let mut finished: Vec<String> = Vec::new();
        for job in s.jobs.iter_mut() {
            if job.mode == "video" && job.status == "downloading" { parse_ytdlp_log(job); }
            if job.engine == "aria2c" && job.status == "downloading" {
                if let Some((done, total, speed, cn, peers)) =
                    parse_aria2_progress(&read_log_tail(&job.log_path, 65536)) {
                    if total > 0 { job.total = total; }
                    if done > 0 { job.done_bytes = done; }
                    if speed > 0.0 { job.speed_kbps = speed; }
                    job.active_connections = cn;
                    job.peers = peers;
                }
            }
            let size = if job.torrent {
                torrent_content_path(job).map(|p| recursive_size(&p))
                    .unwrap_or(job.done_bytes).max(job.done_bytes)
            } else if job.mode == "file" {
                std::fs::metadata(&job.path).map(|m| m.len()).unwrap_or(0)
            } else { job.done_bytes };
            if job.status == "downloading" {
                if job.mode == "file" {
                    if let Some((prev_bytes, prev_at)) = s.last.get(&job.id) {
                        let dt = now.duration_since(*prev_at).as_secs_f64();
                        if dt > 0.2 {
                            job.speed_kbps = size.saturating_sub(*prev_bytes) as f64 / dt / 1024.0;
                        }
                    }
                    s.last.insert(job.id.clone(), (size, now));
                    job.done_bytes = size.max(job.done_bytes);
                }
                if let Some(child) = s.children.get_mut(&job.id) {
                    match child.try_wait() {
                        Ok(Some(status)) => {
                            finished.push(job.id.clone());
                            job.speed_kbps = 0.0;
                            if status.success() {
                                job.status = "done".into();
                                if job.mode == "video" {
                                    parse_ytdlp_log(job);
                                    let real = std::fs::metadata(&job.path)
                                        .map(|m| m.len()).unwrap_or(0);
                                    if real > 0 { job.total = real; job.done_bytes = real; }
                                    else { job.total = 100; job.done_bytes = 100; }
                                } else {
                                    job.done_bytes = size.max(job.done_bytes);
                                    if job.total == 0 { job.total = job.done_bytes; }
                                    job.active_connections = 0; job.peers = 0;
                                }
                            } else if job.engine == "curl" && status.code() == Some(33)
                                && job.mode == "file" && !job.restarted {
                                // Server does not support byte ranges, so the
                                // partial file can never be resumed (curl 33).
                                // Drop it and restart from the beginning once,
                                // instead of failing every resume forever.
                                let _ = std::fs::remove_file(&job.path);
                                job.restarted = true;
                                job.done_bytes = 0;
                                job.status = "queued".into();
                                job.error = "Server cannot resume; restarting from the beginning.".into();
                            } else {
                                job.status = "error".into();
                                let tail = log_tail(&job.log_path);
                                job.error = if tail.is_empty() {
                                    format!("{} exit code {}", job.engine,
                                            status.code().unwrap_or(-1))
                                } else {
                                    format!("{} exit code {}: {}", job.engine,
                                            status.code().unwrap_or(-1), tail)
                                };
                            }
                        }
                        Ok(None) => {}
                        Err(e) => { job.status = "error".into(); job.error = e.to_string(); }
                    }
                }
            } else if (job.status == "paused" || job.status == "error") && job.mode == "file" {
                job.done_bytes = size.max(job.done_bytes); job.speed_kbps = 0.0;
                job.active_connections = 0; job.peers = 0;
            }
        }
        for id in finished { s.children.remove(&id); }
        promote(s);
}

#[tauri::command]
fn list_downloads() -> Vec<Job> {
    with_state(|s| { reap_and_promote(s); s.jobs.clone() })
}

#[tauri::command]
fn pause_download(id: String) -> Result<(), String> {
    with_state(|s| {
        if let Some(mut child) = s.children.remove(&id) { let _ = child.kill(); let _ = child.wait(); }
        if let Some(job) = s.jobs.iter_mut().find(|j| j.id == id) {
            if ["downloading", "queued", "scheduled"].contains(&job.status.as_str()) {
                job.status = "paused".into(); job.speed_kbps = 0.0;
            }
        }
        promote(s);
        Ok(())
    })
}
#[tauri::command]
fn resume_download(id: String, force: bool) -> Result<(), String> {
    // Validator check outside the lock (network HEAD): if the server file
    // changed since the partial download, refuse to splice onto it.
    let snapshot = with_state(|s| s.jobs.iter().find(|j| j.id == id).cloned());
    let Some(job) = snapshot else { return Err("Job not found".to_string()) };
    if !force && job.mode == "file" && !job.torrent
        && (!job.etag.is_empty() || !job.last_modified.is_empty()) {
        let partial = Path::new(&job.path).metadata().map(|m| m.len()).unwrap_or(0);
        if partial > 0 && (job.total == 0 || partial < job.total) {
            let (_total, etag, modified) = head_info(&job.url);
            let changed = (!job.etag.is_empty() && !etag.is_empty() && etag != job.etag)
                || (!job.last_modified.is_empty() && !modified.is_empty()
                    && modified != job.last_modified);
            if changed {
                return Err("CHANGED: the file on the server changed since the partial download (ETag/Last-Modified differ). Delete the partial file, or resume again to force it.".into());
            }
        }
    }
    with_state(|s| {
        if let Some(job) = s.jobs.iter_mut().find(|j| j.id == id) {
            if job.status != "done" {
                job.status = "queued".into(); job.error = String::new();
                job.scheduled_at = 0;
            }
        } else { return Err("Job not found".to_string()); }
        promote(s);
        Ok(())
    })
}
fn pause_all_internal() {
    with_state(|s| {
        let ids: Vec<String> = s.children.keys().cloned().collect();
        for id in ids {
            if let Some(mut child) = s.children.remove(&id) { let _ = child.kill(); let _ = child.wait(); }
        }
        for job in s.jobs.iter_mut() {
            if ["downloading", "queued", "scheduled"].contains(&job.status.as_str()) {
                job.status = "paused".into(); job.speed_kbps = 0.0;
            }
        }
    })
}
#[tauri::command]
fn pause_all() -> Result<(), String> { pause_all_internal(); Ok(()) }
fn resume_all_internal() {
    with_state(|s| {
        for job in s.jobs.iter_mut() {
            if job.status == "paused" || job.status == "error" {
                job.status = "queued".into(); job.error = String::new(); job.scheduled_at = 0;
            }
        }
        promote(s);
    })
}
#[tauri::command]
fn resume_all() -> Result<(), String> { resume_all_internal(); Ok(()) }
/// Site grabber (lite): fetch one page and return downloadable links on it.
fn extract_links(html: &str, base: &str) -> Vec<String> {
    const EXTS: [&str; 24] = ["zip","tar","gz","xz","bz2","7z","rar","zst","iso","img",
        "appimage","deb","rpm","pdf","epub","mp4","mkv","webm","mp3","flac","ogg","wav","m4a","torrent"];
    let origin = base.split('/').take(3).collect::<Vec<_>>().join("/");
    let base_dir = base.rsplit_once('/').map(|(d, _)| d.to_string()).unwrap_or_else(|| origin.clone());
    let mut out: Vec<String> = Vec::new();
    let lower = html.to_ascii_lowercase(); // same byte length, safe slicing
    for attr in ["href=", "src="] {
        let mut pos = 0usize;
        while let Some(found) = lower[pos..].find(attr) {
            let start = pos + found + attr.len();
            let rest = &html[start..];
            let (quote, rest) = if let Some(r) = rest.strip_prefix('"') { ('"', r) }
                else if let Some(r) = rest.strip_prefix('\'') { ('\'', r) }
                else { pos = start; continue };
            let Some(end) = rest.find(quote) else { break };
            let raw = rest[..end].trim().replace("&amp;", "&");
            pos = start + end + 1;
            if raw.is_empty() || raw.starts_with('#') || raw.starts_with("javascript:")
                || raw.starts_with("mailto:") || raw.starts_with("data:") { continue; }
            let abs = if raw.to_lowercase().starts_with("magnet:?") { raw.clone() }
                else if raw.starts_with("http://") || raw.starts_with("https://")
                    || raw.starts_with("ftp://") { raw.clone() }
                else if let Some(r) = raw.strip_prefix("//") {
                    format!("{}://{}", base.split("://").next().unwrap_or("https"), r)
                } else if raw.starts_with('/') { format!("{}{}", origin, raw) }
                else { format!("{}/{}", base_dir, raw) };
            let clean = abs.split(['?', '#']).next().unwrap_or("").to_lowercase();
            let ext = clean.rsplit('.').next().unwrap_or("");
            if (EXTS.contains(&ext) || abs.to_lowercase().starts_with("magnet:?"))
                && !out.contains(&abs) {
                out.push(abs);
                if out.len() >= 200 { return out; }
            }
        }
    }
    out
}
#[tauri::command]
fn grab_links(url: String) -> Result<Vec<String>, String> {
    let url = validate_url(&url, "video")?;
    let out = Command::new("curl")
        .args(["-sL", "--max-time", "20", "--max-filesize", "5242880", &url])
        .output().map_err(|e| format!("curl failed: {}", e))?;
    if !out.status.success() {
        return Err(format!("Could not fetch page (curl exit {}).", out.status.code().unwrap_or(-1)));
    }
    let html = String::from_utf8_lossy(&out.stdout);
    Ok(extract_links(&html, &url))
}
#[tauri::command]
fn notify_done(title: String) -> Result<(), String> {
    if which("notify-send") {
        let _ = Command::new("notify-send")
            .args(["OMA-DownloadManager", &format!("Done: {}", title)]).spawn();
    }
    Ok(())
}
#[tauri::command]
fn set_max_active(max_active: u32) -> Result<(), String> {
    with_state(|s| { s.max_active = (max_active as usize).clamp(1, 10); promote(s); Ok(()) })
}
#[tauri::command]
fn remove_download(id: String, delete_file: bool) -> Result<(), String> {
    // Torrent contents can be a whole folder tree. Never recursively
    // delete that blindly: refuse (keeping the job listed) and let the
    // user remove the folder themselves in their file manager.
    if delete_file {
        let snapshot = with_state(|s| s.jobs.iter().find(|j| j.id == id).cloned());
        if let Some(job) = snapshot {
            if job.torrent {
                if let Some(content) = torrent_content_path(&job) {
                    if content.is_dir() {
                        return Err(format!(
                            "Torrent contents are a folder ({}), so it was not deleted automatically. Remove the job from the list, then delete the folder yourself if you want it gone.",
                            content.display()));
                    }
                }
            }
        }
    }
    with_state(|s| {
        if let Some(mut child) = s.children.remove(&id) { let _ = child.kill(); let _ = child.wait(); }
        if let Some(pos) = s.jobs.iter().position(|j| j.id == id) {
            let job = s.jobs.remove(pos);
            if delete_file && job.mode == "file" && job.torrent {
                // Only a single content file (checked above); the source
                // .torrent / magnet metadata is never deleted here.
                if let Some(content) = torrent_content_path(&job) {
                    if content.is_file() {
                        let _ = std::fs::remove_file(format!("{}.aria2", content.display()));
                        let _ = std::fs::remove_file(&content);
                    }
                }
            } else if delete_file && job.mode == "file" {
                let _ = std::fs::remove_file(&job.path);
                let _ = std::fs::remove_file(format!("{}.aria2", job.path));
            }
            if delete_file && job.mode == "video" && Path::new(&job.path).is_file() {
                let _ = std::fs::remove_file(&job.path);
            }
        }
        promote(s);
        Ok(())
    })
}
#[tauri::command]
fn sha256_file(path: String) -> Result<String, String> {
    let p = expand(&path);
    if !p.is_file() { return Err(format!("Not a file: {}", p.display())); }
    for (cmd, args) in [("sha256sum", vec![]), ("shasum", vec!["-a", "256"])] {
        if which(cmd) {
            let out = Command::new(cmd).args(&args).arg(&p).output()
                .map_err(|e| e.to_string())?;
            if out.status.success() {
                let text = String::from_utf8_lossy(&out.stdout);
                if let Some(hash) = text.split_whitespace().next() {
                    return Ok(hash.to_lowercase());
                }
            }
        }
    }
    Err("sha256sum not found (install coreutils).".into())
}
/// Open a FOLDER only. If given a file, open its parent folder — a downloaded
/// file is never executed/launched by this app.
#[tauri::command]
fn open_path(path: String) -> Result<(), String> {
    let p = expand(&path);
    let target = if p.is_file() { p.parent().map(|x| x.to_path_buf()).unwrap_or(p) } else { p };
    Command::new("xdg-open").arg(target).spawn().map_err(|e| e.to_string())?; Ok(())
}
/// Folder picker dialog for the save-folder bar. KDE -> kdialog first,
/// otherwise zenity first (same approach as BuffloAIModel). Returns ""
/// on cancel; errors only when neither dialog tool is installed.
#[tauri::command]
fn pick_folder(current: String) -> Result<String, String> {
    let start = expand(&current);
    let start = if start.is_dir() { start } else { home().join("Downloads") };
    let start_s = start.to_string_lossy().to_string();
    let kde = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default()
        .to_lowercase().contains("kde");
    let zenity = ("zenity", vec!["--file-selection".to_string(), "--directory".to_string(),
                                 format!("--filename={}/", start_s),
                                 "--title=저장 폴더 선택".to_string()]);
    let kdialog = ("kdialog", vec!["--getexistingdirectory".to_string(), start_s.clone(),
                                   "--title".to_string(), "저장 폴더 선택".to_string()]);
    let candidates = if kde { [kdialog, zenity] } else { [zenity, kdialog] };
    for (cmd, args) in candidates {
        match Command::new(cmd).args(&args).output() {
            Ok(out) if out.status.success() => {
                return Ok(String::from_utf8_lossy(&out.stdout).trim().to_string());
            }
            Ok(_) => return Ok(String::new()), // user cancelled
            Err(_) => continue,                // tool missing -> try next
        }
    }
    Err("폴더 선택 창을 열 수 없습니다 (zenity 또는 kdialog 필요). 경로를 직접 입력하세요.".into())
}
/// .torrent file picker (multiple selection). KDE -> kdialog first,
/// otherwise zenity. Returns [] on cancel.
#[tauri::command]
fn pick_torrent_files(current: String) -> Result<Vec<String>, String> {
    let start = expand(&current);
    let start = if start.is_dir() { start } else { home().join("Downloads") };
    let start_s = start.to_string_lossy().to_string();
    let kde = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default()
        .to_lowercase().contains("kde");
    let zenity = ("zenity", vec!["--file-selection".to_string(), "--multiple".to_string(),
                                 "--separator=\n".to_string(),
                                 format!("--filename={}/", start_s),
                                 "--file-filter=Torrent (*.torrent) | *.torrent".to_string(),
                                 "--title=토렌트 파일 선택".to_string()]);
    let kdialog = ("kdialog", vec!["--getopenfilename".to_string(), start_s.clone(),
                                   "*.torrent".to_string(), "--multiple".to_string(),
                                   "--separate-output".to_string(),
                                   "--title".to_string(), "토렌트 파일 선택".to_string()]);
    let candidates = if kde { [kdialog, zenity] } else { [zenity, kdialog] };
    for (cmd, args) in candidates {
        match Command::new(cmd).args(&args).output() {
            Ok(out) if out.status.success() => {
                return Ok(String::from_utf8_lossy(&out.stdout).lines()
                    .map(|l| l.trim().to_string())
                    .filter(|l| l.to_lowercase().ends_with(".torrent")).collect());
            }
            Ok(_) => return Ok(Vec::new()), // user cancelled
            Err(_) => continue,
        }
    }
    Err("토렌트 파일 선택 창을 열 수 없습니다 (zenity 또는 kdialog 필요). .torrent 파일을 창에 끌어다 놓거나 경로를 붙여넣으세요.".into())
}
#[tauri::command]
fn default_dir() -> String { expand("").to_string_lossy().to_string() }

/* ================= v11: clipboard watch, browser bridge, protocol =================
   Clipboard: native watcher thread (wl-paste / xclip / xsel), opt-in only,
   contents are never written to disk or logged.
   Bridge: std-only HTTP on 127.0.0.1:17890 for the browser extension,
   pairing-token required, extension origins only.
   Protocol: oma-download://add?url=… via a data-dir inbox + instance lock. */

static APP_HANDLE: OnceLock<tauri::AppHandle> = OnceLock::new();
static CLIPBOARD_WATCH: AtomicBool = AtomicBool::new(false);
static CLIPBOARD_THREAD: AtomicBool = AtomicBool::new(false);
static LAST_CLIP: Mutex<Option<String>> = Mutex::new(None);
static BRIDGE_ENABLED: AtomicBool = AtomicBool::new(true);
static BRIDGE_RUNNING: AtomicBool = AtomicBool::new(false);
static BRIDGE_THREAD: AtomicBool = AtomicBool::new(false);
static BRIDGE_TOKEN: Mutex<Option<String>> = Mutex::new(None);
const BRIDGE_PORT: u16 = 17890;

/// Header values from the browser: strip CR/LF/control chars (header
/// injection), trim, cap length. Empty stays empty.
fn sanitize_header(value: &str, max_len: usize) -> String {
    value.chars()
        .filter(|c| !c.is_control())
        .take(max_len)
        .collect::<String>()
        .trim()
        .to_string()
}
fn add_aria2_headers(cmd: &mut Command, job: &Job) {
    let ua = if job.user_agent.is_empty() { UA } else { &job.user_agent };
    cmd.arg(format!("--user-agent={}", ua));
    if !job.referer.is_empty() {
        cmd.arg(format!("--referer={}", job.referer));
    }
    if !job.cookie.is_empty() {
        cmd.arg(format!("--header=Cookie: {}", job.cookie));
    }
}

fn config_dir() -> PathBuf {
    if let Ok(x) = std::env::var("XDG_CONFIG_HOME") {
        if !x.trim().is_empty() { return PathBuf::from(x).join("oma-downloadmanager"); }
    }
    home().join(".config").join("oma-downloadmanager")
}
fn data_dir() -> PathBuf {
    if let Ok(x) = std::env::var("XDG_DATA_HOME") {
        if !x.trim().is_empty() { return PathBuf::from(x).join("oma-downloadmanager"); }
    }
    home().join(".local").join("share").join("oma-downloadmanager")
}
fn inbox_dir() -> PathBuf { data_dir().join("inbox") }

/* ---- clipboard ---- */
fn clipboard_backend() -> Option<String> {
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
    let x11 = std::env::var_os("DISPLAY").is_some();
    if wayland && which("wl-paste") { return Some("wl-paste".into()); }
    if x11 && which("xclip") { return Some("xclip".into()); }
    if x11 && which("xsel") { return Some("xsel".into()); }
    // Session vars may be missing in some launch contexts; still try tools.
    if which("wl-paste") { return Some("wl-paste".into()); }
    if which("xclip") { return Some("xclip".into()); }
    if which("xsel") { return Some("xsel".into()); }
    None
}
fn read_clipboard() -> Option<String> {
    let backend = clipboard_backend()?;
    let out = match backend.as_str() {
        "wl-paste" => Command::new("wl-paste").args(["--no-newline", "--type", "text"]).output(),
        "xclip" => Command::new("xclip").args(["-selection", "clipboard", "-o"]).output(),
        _ => Command::new("xsel").args(["--clipboard", "--output"]).output(),
    };
    let out = out.ok()?;
    if !out.status.success() { return None; }
    let mut text = String::from_utf8_lossy(&out.stdout).to_string();
    if text.len() > 65536 {
        let cut = text.char_indices().take_while(|(i, _)| *i <= 65536)
            .last().map(|(i, _)| i).unwrap_or(0);
        text.truncate(cut);
    }
    Some(text)
}
/// Extract downloadable URLs/magnets from copied text (may be a sentence
/// containing a link). Deduped, capped, non-download text ignored.
fn extract_download_urls(text: &str) -> Vec<String> {
    let text = if text.len() > 65536 {
        let cut = text.char_indices().take_while(|(i, _)| *i <= 65536)
            .last().map(|(i, _)| i).unwrap_or(0);
        &text[..cut]
    } else { text };
    let lower = text.to_lowercase();
    let mut out: Vec<String> = Vec::new();
    for scheme in ["https://", "http://", "ftps://", "ftp://", "magnet:?"] {
        let mut pos = 0usize;
        while let Some(found) = lower[pos..].find(scheme) {
            let start = pos + found;
            let rest = &text[start..];
            let end = rest.find(|c: char| c.is_whitespace()
                || matches!(c, '"' | '\'' | '<' | '>' | ')' | ']' | '}' | '|'))
                .unwrap_or(rest.len());
            let mut cand = rest[..end].trim_end_matches(['.', ',', ';', ':', '!', '?']).to_string();
            // A trailing '?' trimmed above would break a bare magnet:?xt=…
            // only if it ended the token; re-check validity below anyway.
            if scheme == "magnet:?" && !cand.to_lowercase().contains("xt=urn:btih:") {
                cand = rest[..end].to_string();
            }
            if validate_url(&cand, "file").is_ok() && !out.contains(&cand) {
                out.push(cand);
                if out.len() >= 20 { return out; }
            }
            pos = start + scheme.len();
        }
    }
    out
}
fn start_clipboard_thread() {
    if CLIPBOARD_THREAD.swap(true, Ordering::SeqCst) { return; }
    std::thread::spawn(|| loop {
        if !CLIPBOARD_WATCH.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(500));
            continue;
        }
        if let Some(text) = read_clipboard() {
            let changed = {
                let mut last = LAST_CLIP.lock().unwrap();
                if last.as_deref() == Some(text.as_str()) { false }
                else { *last = Some(text.clone()); true }
            };
            if changed {
                let urls = extract_download_urls(&text);
                if !urls.is_empty() {
                    with_state(|s| {
                        for u in &urls {
                            if !s.pending_clipboard.contains(u) {
                                s.pending_clipboard.push(u.clone());
                            }
                        }
                        if s.pending_clipboard.len() > 50 {
                            let excess = s.pending_clipboard.len() - 50;
                            s.pending_clipboard.drain(..excess);
                        }
                    });
                    if let Some(app) = APP_HANDLE.get() {
                        let _ = app.emit("clipboard-url", urls);
                    }
                }
            }
        }
        std::thread::sleep(Duration::from_millis(800));
    });
}
#[tauri::command]
fn set_clipboard_watch(enabled: bool) -> Result<String, String> {
    if enabled {
        // Seed with the current clipboard so enabling the watch does not
        // immediately fire on whatever was copied earlier.
        if let Some(text) = read_clipboard() {
            *LAST_CLIP.lock().unwrap() = Some(text);
        }
        start_clipboard_thread();
    }
    CLIPBOARD_WATCH.store(enabled, Ordering::SeqCst);
    Ok(clipboard_backend().unwrap_or_default())
}
#[tauri::command]
fn take_clipboard_urls() -> Vec<String> {
    with_state(|s| std::mem::take(&mut s.pending_clipboard))
}

/* ---- bridge token ---- */
fn generate_token() -> String {
    let mut buf = [0u8; 24];
    if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
        let _ = f.read_exact(&mut buf);
    } else {
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        for (i, b) in buf.iter_mut().enumerate() {
            *b = ((seed >> ((i % 16) * 8)) & 0xff) as u8 ^ (i as u8).wrapping_mul(37);
        }
    }
    buf.iter().map(|b| format!("{:02x}", b)).collect()
}
fn write_token_file(token: &str) -> Result<(), String> {
    let dir = config_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join("bridge-token");
    std::fs::write(&path, token).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
        let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
    }
    Ok(())
}
fn bridge_token() -> String {
    let mut guard = BRIDGE_TOKEN.lock().unwrap();
    if let Some(t) = guard.as_ref() { return t.clone(); }
    let path = config_dir().join("bridge-token");
    let existing = std::fs::read_to_string(&path).unwrap_or_default();
    let existing = existing.trim().to_string();
    let token = if existing.len() >= 32 && existing.chars().all(|c| c.is_ascii_alphanumeric()) {
        existing
    } else {
        let t = generate_token();
        let _ = write_token_file(&t);
        t
    };
    *guard = Some(token.clone());
    token
}
fn token_matches(given: &str, expected: &str) -> bool {
    // Constant-ish compare: always scan the full expected length.
    let g = given.as_bytes();
    let e = expected.as_bytes();
    let mut diff = (g.len() ^ e.len()) as u32;
    for i in 0..e.len() {
        let gv = if i < g.len() { g[i] } else { 0 };
        diff |= (gv ^ e[i]) as u32;
    }
    diff == 0
}
#[derive(Serialize)]
pub struct BridgeInfo { pub port: u16, pub token: String,
                        pub running: bool, pub enabled: bool }
fn bridge_info_now() -> BridgeInfo {
    BridgeInfo { port: BRIDGE_PORT, token: bridge_token(),
                 running: BRIDGE_RUNNING.load(Ordering::SeqCst),
                 enabled: BRIDGE_ENABLED.load(Ordering::SeqCst) }
}
#[tauri::command]
fn bridge_info() -> BridgeInfo { bridge_info_now() }
#[tauri::command]
fn set_bridge_enabled(enabled: bool) -> BridgeInfo {
    BRIDGE_ENABLED.store(enabled, Ordering::SeqCst);
    if enabled { start_bridge(); }
    bridge_info_now()
}
#[tauri::command]
fn bridge_regenerate_token() -> Result<BridgeInfo, String> {
    let token = generate_token();
    write_token_file(&token)?;
    *BRIDGE_TOKEN.lock().unwrap() = Some(token);
    Ok(bridge_info_now())
}

/* ---- bridge HTTP (std only) ---- */
fn origin_allowed(origin: Option<&str>) -> bool {
    match origin {
        None => true,
        Some(o) => {
            let o = o.trim();
            o.is_empty()
                || o.starts_with("chrome-extension://")
                || o.starts_with("moz-extension://")
                || o.starts_with("safari-web-extension://")
        }
    }
}
struct HttpRequest {
    method: String,
    path: String,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}
fn read_http_request(stream: &mut TcpStream) -> Option<HttpRequest> {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut buf: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 4096];
    let header_end;
    loop {
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            header_end = pos + 4;
            break;
        }
        if buf.len() > 16384 { return None; }
        match stream.read(&mut chunk) {
            Ok(0) => return None,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
            Err(_) => return None,
        }
    }
    let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
    let mut lines = head.lines();
    let first = lines.next()?;
    let mut parts = first.split_whitespace();
    let method = parts.next()?.to_string();
    let path = parts.next()?.to_string();
    let mut headers: HashMap<String, String> = HashMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_lowercase(), v.trim().to_string());
        }
    }
    let content_length: usize = headers.get("content-length")
        .and_then(|v| v.parse().ok()).unwrap_or(0);
    if content_length > 65536 { return None; }
    let mut body = buf[header_end..].to_vec();
    while body.len() < content_length {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => body.extend_from_slice(&chunk[..n]),
            Err(_) => break,
        }
    }
    body.truncate(content_length);
    Some(HttpRequest { method, path, headers, body })
}
fn send_json(stream: &mut TcpStream, status: u16, reason: &str,
             origin: Option<&str>, json: &str) {
    let mut resp = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n",
        status, reason, json.len());
    if let Some(o) = origin {
        if origin_allowed(Some(o)) && !o.trim().is_empty() {
            resp += &format!("Access-Control-Allow-Origin: {}\r\n", o.trim());
            resp += "Access-Control-Allow-Headers: Content-Type, X-OMA-Token\r\n";
            resp += "Access-Control-Allow-Methods: GET, POST, OPTIONS\r\n";
            resp += "Vary: Origin\r\n";
        }
    }
    resp += "\r\n";
    resp += json;
    let _ = stream.write_all(resp.as_bytes());
    let _ = stream.flush();
}
fn queue_browser_request(req: BrowserRequest) {
    with_state(|s| {
        s.pending_browser.push(req);
        if s.pending_browser.len() > 100 {
            let excess = s.pending_browser.len() - 100;
            s.pending_browser.drain(..excess);
        }
    });
    if let Some(app) = APP_HANDLE.get() {
        let _ = app.emit("browser-request", ());
    }
}
fn handle_bridge_conn(mut stream: TcpStream) {
    let Some(req) = read_http_request(&mut stream) else { return };
    let origin = req.headers.get("origin").map(|s| s.as_str());
    if !origin_allowed(origin) {
        send_json(&mut stream, 403, "Forbidden", None,
                  "{\"ok\":false,\"error\":\"origin not allowed\"}");
        return;
    }
    if req.method == "OPTIONS" {
        send_json(&mut stream, 204, "No Content", origin, "");
        return;
    }
    let path = req.path.split('?').next().unwrap_or("").to_string();
    let given = req.headers.get("x-oma-token").cloned().unwrap_or_default();
    if !token_matches(&given, &bridge_token()) {
        send_json(&mut stream, 401, "Unauthorized", origin,
                  "{\"ok\":false,\"error\":\"bad or missing X-OMA-Token\"}");
        return;
    }
    if !BRIDGE_ENABLED.load(Ordering::SeqCst) {
        send_json(&mut stream, 503, "Service Unavailable", origin,
                  "{\"ok\":false,\"enabled\":false,\"error\":\"bridge disabled in app\"}");
        return;
    }
    match (req.method.as_str(), path.as_str()) {
        ("GET", "/health") => {
            send_json(&mut stream, 200, "OK", origin,
                "{\"ok\":true,\"app\":\"OMA-DownloadManager\",\"version\":\"0.11.0\",\"enabled\":true}");
        }
        ("POST", "/add") => {
            let parsed: Result<BrowserRequest, _> = serde_json::from_slice(&req.body);
            match parsed {
                Ok(mut br) => {
                    br.url = br.url.trim().to_string();
                    // Browser may only hand over web/magnet URLs — never a
                    // local file path.
                    if is_local_torrent(&br.url)
                        || validate_url(&br.url, "file").is_err() {
                        send_json(&mut stream, 400, "Bad Request", origin,
                            "{\"ok\":false,\"error\":\"unsupported URL\"}");
                        return;
                    }
                    br.filename = sanitize_header(&br.filename, 255);
                    br.referer = sanitize_header(&br.referer, 2048);
                    br.user_agent = sanitize_header(&br.user_agent, 2048);
                    br.cookie = sanitize_header(&br.cookie, 8192);
                    br.source = sanitize_header(&br.source, 64);
                    if br.source.is_empty() { br.source = "browser".into(); }
                    queue_browser_request(br);
                    send_json(&mut stream, 202, "Accepted", origin,
                              "{\"ok\":true,\"queued\":true}");
                }
                Err(e) => {
                    let msg = serde_json::json!({"ok": false, "error": e.to_string()});
                    send_json(&mut stream, 400, "Bad Request", origin, &msg.to_string());
                }
            }
        }
        _ => send_json(&mut stream, 404, "Not Found", origin,
                       "{\"ok\":false,\"error\":\"not found\"}"),
    }
}
fn start_bridge() {
    if BRIDGE_THREAD.swap(true, Ordering::SeqCst) { return; }
    std::thread::spawn(|| {
        let listener = match TcpListener::bind(("127.0.0.1", BRIDGE_PORT)) {
            Ok(l) => l,
            Err(e) => {
                eprintln!("OMA bridge: cannot bind 127.0.0.1:{} ({})", BRIDGE_PORT, e);
                BRIDGE_THREAD.store(false, Ordering::SeqCst);
                return;
            }
        };
        BRIDGE_RUNNING.store(true, Ordering::SeqCst);
        for stream in listener.incoming() {
            if let Ok(s) = stream {
                std::thread::spawn(move || handle_bridge_conn(s));
            }
        }
        BRIDGE_RUNNING.store(false, Ordering::SeqCst);
        BRIDGE_THREAD.store(false, Ordering::SeqCst);
    });
}

/* ---- oma-download:// protocol + inbox + instance lock ---- */
fn query_param(query: &str, key: &str) -> Option<String> {
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            if percent_decode(k) == key {
                return Some(percent_decode(&v.replace('+', " ")));
            }
        }
    }
    None
}
fn parse_protocol_url(arg: &str) -> Option<BrowserRequest> {
    let rest = arg.strip_prefix("oma-download://")
        .or_else(|| arg.strip_prefix("oma-download:"))?;
    let rest = rest.strip_prefix("add").unwrap_or(rest);
    let query = rest.strip_prefix('?').unwrap_or(rest);
    let url = query_param(query, "url")?;
    let url = url.trim().to_string();
    if is_local_torrent(&url) || validate_url(&url, "file").is_err() { return None; }
    Some(BrowserRequest {
        url,
        filename: sanitize_header(&query_param(query, "filename").unwrap_or_default(), 255),
        referer: sanitize_header(&query_param(query, "referer").unwrap_or_default(), 2048),
        user_agent: String::new(),
        cookie: String::new(),
        source: "protocol".into(),
        action: String::new(),
    })
}
fn write_inbox_request(req: &BrowserRequest) -> Result<(), String> {
    let dir = inbox_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let name = format!("{}-{}-{}.json", now_secs(), std::process::id(), new_id());
    let tmp = dir.join(format!(".{}.tmp", name));
    let body = serde_json::to_string(req).map_err(|e| e.to_string())?;
    std::fs::write(&tmp, body).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, dir.join(&name)).map_err(|e| e.to_string())
}
static INBOX_LOCK: Mutex<()> = Mutex::new(());
fn drain_inbox() -> Vec<BrowserRequest> {
    // Backend watcher thread and the frontend poll both drain; serialize
    // so the same request file is never taken twice.
    let _guard = INBOX_LOCK.lock().unwrap();
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(inbox_dir()) else { return out };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path())
        .filter(|p| p.extension().map(|e| e == "json").unwrap_or(false))
        .collect();
    paths.sort();
    for path in paths {
        if let Ok(text) = std::fs::read_to_string(&path) {
            if let Ok(req) = serde_json::from_str::<BrowserRequest>(&text) {
                if req.action == "show" {
                    // Second launch with no protocol URL: surface the
                    // running (possibly tray-hidden) window.
                    if let Some(app) = APP_HANDLE.get() { show_main(app); }
                } else if !is_local_torrent(&req.url) && validate_url(&req.url, "file").is_ok() {
                    out.push(req);
                }
            }
        }
        // Delete after taking (valid or not) so a bad file cannot loop.
        let _ = std::fs::remove_file(&path);
    }
    out
}
#[tauri::command]
fn take_browser_requests() -> Vec<BrowserRequest> {
    let mut out = with_state(|s| std::mem::take(&mut s.pending_browser));
    out.extend(drain_inbox());
    out
}
fn live_other_instance() -> bool {
    let lock = data_dir().join("instance.lock");
    let Ok(text) = std::fs::read_to_string(&lock) else { return false };
    let Ok(pid) = text.trim().parse::<u32>() else { return false };
    if pid == std::process::id() { return false; }
    // /proc check + cmdline sanity so a reused PID is not mistaken for us.
    let cmdline = std::fs::read_to_string(format!("/proc/{}/cmdline", pid))
        .unwrap_or_default().to_lowercase();
    cmdline.contains("oma") || cmdline.contains("bufflo")
}
fn claim_instance_lock() {
    let dir = data_dir();
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(dir.join("instance.lock"),
                           std::process::id().to_string());
}


/* ================= v12: autostart, start minimized, system tray =================
   Autostart: XDG ~/.config/autostart/oma-downloadmanager.desktop.
   Start minimized: --minimized/--tray/--hidden flag, or the persisted
   "start minimized" setting (settings.json in the config dir); the
   window starts hidden (visible:false in tauri.conf) and setup() only
   shows it when not minimized, so there is no window flash.
   Tray: Tauri tray-icon; left-click toggles, right-click menu.
   Close/minimize-to-tray are opt-in (default off). */

#[derive(Clone, Serialize, Deserialize, Default, PartialEq, Debug)]
pub struct WindowSettings {
    #[serde(default)] pub start_minimized: bool,
    #[serde(default)] pub close_to_tray: bool,
    #[serde(default)] pub minimize_to_tray: bool,
}
static WINDOW_SETTINGS: Mutex<Option<WindowSettings>> = Mutex::new(None);
static CLOSE_TO_TRAY: AtomicBool = AtomicBool::new(false);
static MINIMIZE_TO_TRAY: AtomicBool = AtomicBool::new(false);
static TRAY_AVAILABLE: AtomicBool = AtomicBool::new(false);
static TRAY_ERROR: Mutex<String> = Mutex::new(String::new());
static TRAY_ICON: Mutex<Option<tauri::tray::TrayIcon>> = Mutex::new(None);
static UI_LANG: Mutex<Option<String>> = Mutex::new(None);
static QUEUE_THREAD: AtomicBool = AtomicBool::new(false);
static WINDOW_WATCH_THREAD: AtomicBool = AtomicBool::new(false);

fn settings_path() -> PathBuf { config_dir().join("settings.json") }
fn sync_window_atomics(s: &WindowSettings) {
    CLOSE_TO_TRAY.store(s.close_to_tray, Ordering::SeqCst);
    MINIMIZE_TO_TRAY.store(s.minimize_to_tray, Ordering::SeqCst);
}
fn load_window_settings() -> WindowSettings {
    let mut guard = WINDOW_SETTINGS.lock().unwrap();
    if let Some(s) = guard.as_ref() { return s.clone(); }
    let s: WindowSettings = std::fs::read_to_string(settings_path())
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    sync_window_atomics(&s);
    *guard = Some(s.clone());
    s
}
fn write_atomic(path: &Path, contents: &str) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension(format!("tmp-{}", std::process::id()));
    std::fs::write(&tmp, contents).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        e.to_string()
    })
}
fn save_window_settings(s: &WindowSettings) -> Result<(), String> {
    let body = serde_json::to_string_pretty(s).map_err(|e| e.to_string())?;
    write_atomic(&settings_path(), &body)?;
    sync_window_atomics(s);
    *WINDOW_SETTINGS.lock().unwrap() = Some(s.clone());
    Ok(())
}
#[tauri::command]
fn get_window_behavior() -> WindowSettings { load_window_settings() }
#[tauri::command]
fn set_window_behavior(close_to_tray: bool, minimize_to_tray: bool,
                       start_minimized: bool) -> Result<WindowSettings, String> {
    let s = WindowSettings { start_minimized, close_to_tray, minimize_to_tray };
    save_window_settings(&s)?;
    // Keep an existing autostart entry's --minimized flag in sync.
    if autostart_path().is_file() {
        write_autostart_file(start_minimized)?;
    }
    Ok(s)
}

/* ---- autostart (XDG) ---- */
fn autostart_dir() -> PathBuf {
    if let Ok(x) = std::env::var("XDG_CONFIG_HOME") {
        if !x.trim().is_empty() { return PathBuf::from(x).join("autostart"); }
    }
    home().join(".config").join("autostart")
}
fn autostart_path() -> PathBuf { autostart_dir().join("oma-downloadmanager.desktop") }
fn app_exec_path() -> PathBuf {
    // AppImage: $APPIMAGE is the stable path; current_exe points inside
    // the temporary mount and would break at next login.
    if let Ok(appimage) = std::env::var("APPIMAGE") {
        if !appimage.trim().is_empty() { return PathBuf::from(appimage); }
    }
    std::env::current_exe().unwrap_or_else(|_| PathBuf::from("oma-downloadmanager"))
}
/// Quote a path for a desktop-entry Exec line: always double-quoted,
/// escaping backslash, quote, dollar and backtick; % doubled so it is
/// not read as a field code.
fn desktop_exec_quote(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let mut out = String::from("\"");
    for c in raw.chars() {
        match c {
            '\\' | '"' | '$' | '`' => { out.push('\\'); out.push(c); }
            '%' => out.push_str("%%"),
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}
fn autostart_exec_line(start_minimized: bool) -> String {
    let mut exec = desktop_exec_quote(&app_exec_path());
    if start_minimized { exec.push_str(" --minimized"); }
    exec
}
fn autostart_desktop_content(start_minimized: bool) -> String {
    format!("[Desktop Entry]\n\
Type=Application\n\
Name=OMA-DownloadManager\n\
Comment=Download manager with multi-connection, torrent, clipboard and browser integration\n\
Exec={}\n\
Icon=oma-downloadmanager\n\
Terminal=false\n\
Categories=Network;FileTransfer;\n\
X-GNOME-Autostart-enabled=true\n\
StartupNotify=false\n", autostart_exec_line(start_minimized))
}
fn write_autostart_file(start_minimized: bool) -> Result<(), String> {
    write_atomic(&autostart_path(), &autostart_desktop_content(start_minimized))
}
#[derive(Serialize)]
pub struct AutostartStatus {
    pub enabled: bool, pub path: String, pub exec: String,
    pub start_minimized: bool,
}
fn autostart_status_now() -> AutostartStatus {
    let path = autostart_path();
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    let mut exec = String::new();
    let mut disabled = false;
    for line in text.lines() {
        if let Some(v) = line.strip_prefix("Exec=") { exec = v.trim().to_string(); }
        if line.trim() == "Hidden=true"
            || line.trim() == "X-GNOME-Autostart-enabled=false" { disabled = true; }
    }
    let enabled = path.is_file() && !exec.is_empty() && !disabled;
    let start_minimized = exec.contains("--minimized")
        || load_window_settings().start_minimized;
    if exec.is_empty() { exec = autostart_exec_line(start_minimized); }
    AutostartStatus { enabled, path: path.to_string_lossy().to_string(),
                      exec, start_minimized }
}
#[tauri::command]
fn autostart_status() -> AutostartStatus { autostart_status_now() }
#[tauri::command]
fn set_autostart(enabled: bool, start_minimized: bool)
    -> Result<AutostartStatus, String> {
    // Keep the persisted start-minimized setting in sync with the
    // autostart entry so manual and login launches behave the same.
    let mut s = load_window_settings();
    if s.start_minimized != start_minimized {
        s.start_minimized = start_minimized;
        save_window_settings(&s)?;
    }
    if enabled {
        write_autostart_file(start_minimized)?;
    } else {
        let path = autostart_path();
        if path.exists() {
            std::fs::remove_file(&path).map_err(|e| e.to_string())?;
        }
    }
    Ok(autostart_status_now())
}

/* ---- launch args ---- */
#[derive(Default)]
struct LaunchArgs { minimized: bool, protocol: Vec<BrowserRequest> }
fn parse_launch_args<I: Iterator<Item = String>>(args: I) -> LaunchArgs {
    let mut out = LaunchArgs::default();
    for arg in args {
        match arg.as_str() {
            "--minimized" | "--tray" | "--hidden" => out.minimized = true,
            _ => {
                if let Some(req) = parse_protocol_url(&arg) {
                    out.protocol.push(req);
                }
            }
        }
    }
    out
}

/* ---- window show/hide + tray ---- */
fn show_main(app: &tauri::AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}
fn hide_main(app: &tauri::AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.hide();
    }
}
fn toggle_main(app: &tauri::AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let visible = w.is_visible().unwrap_or(false)
            && !w.is_minimized().unwrap_or(false);
        if visible { hide_main(app); } else { show_main(app); }
    }
}
fn ui_lang() -> String {
    UI_LANG.lock().unwrap().clone().unwrap_or_else(|| "ko".to_string())
}
fn build_tray_menu(app: &tauri::AppHandle, lang: &str)
    -> tauri::Result<Menu<tauri::Wry>> {
    let (show, hide, pause, resume, quit) = if lang == "en" {
        ("Show", "Hide", "Pause all", "Resume all", "Quit")
    } else {
        ("열기/보이기", "숨기기", "전부 일시정지", "전부 이어받기", "종료")
    };
    let show_i = MenuItem::with_id(app, "show", show, true, None::<&str>)?;
    let hide_i = MenuItem::with_id(app, "hide", hide, true, None::<&str>)?;
    let pause_i = MenuItem::with_id(app, "pause_all", pause, true, None::<&str>)?;
    let resume_i = MenuItem::with_id(app, "resume_all", resume, true, None::<&str>)?;
    let sep = PredefinedMenuItem::separator(app)?;
    let quit_i = MenuItem::with_id(app, "quit", quit, true, None::<&str>)?;
    Menu::with_items(app, &[&show_i, &hide_i, &pause_i, &resume_i, &sep, &quit_i])
}
fn create_tray(app: &tauri::AppHandle, icon: tauri::image::Image<'_>)
    -> Result<(), String> {
    let menu = build_tray_menu(app, &ui_lang()).map_err(|e| e.to_string())?;
    let tray = TrayIconBuilder::new()
        .icon(icon)
        .tooltip("OMA-DownloadManager")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "show" => show_main(app),
            "hide" => hide_main(app),
            "pause_all" => pause_all_internal(),
            "resume_all" => resume_all_internal(),
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up, ..
            } = event {
                toggle_main(tray.app_handle());
            }
        })
        .build(app)
        .map_err(|e| e.to_string())?;
    *TRAY_ICON.lock().unwrap() = Some(tray);
    TRAY_AVAILABLE.store(true, Ordering::SeqCst);
    Ok(())
}
#[derive(Serialize)]
pub struct TrayStatus { pub available: bool, pub error: String }
#[tauri::command]
fn tray_status() -> TrayStatus {
    TrayStatus { available: TRAY_AVAILABLE.load(Ordering::SeqCst),
                 error: TRAY_ERROR.lock().unwrap().clone() }
}
#[tauri::command]
fn set_ui_language(app: tauri::AppHandle, lang: String) -> Result<(), String> {
    let lang = if lang == "en" { "en" } else { "ko" }.to_string();
    *UI_LANG.lock().unwrap() = Some(lang.clone());
    if let Some(tray) = TRAY_ICON.lock().unwrap().as_ref() {
        let menu = build_tray_menu(&app, &lang).map_err(|e| e.to_string())?;
        tray.set_menu(Some(menu)).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/* ---- background threads: queue advance + minimize-to-tray watch ---- */
fn start_queue_thread() {
    if QUEUE_THREAD.swap(true, Ordering::SeqCst) { return; }
    std::thread::spawn(|| loop {
        std::thread::sleep(Duration::from_secs(1));
        // Drain protocol/show inbox even while hidden; downloads are
        // queued for the frontend to add with its current settings.
        for req in drain_inbox() { queue_browser_request(req); }
        with_state(|s| reap_and_promote(s));
    });
}
fn start_window_watch_thread(app: tauri::AppHandle) {
    if WINDOW_WATCH_THREAD.swap(true, Ordering::SeqCst) { return; }
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_millis(500));
        if !MINIMIZE_TO_TRAY.load(Ordering::SeqCst) { continue; }
        if let Some(w) = app.get_webview_window("main") {
            // Only a visible window the user just minimized goes to the
            // tray; a start-minimized (hidden) window is left alone.
            if w.is_visible().unwrap_or(false)
                && w.is_minimized().unwrap_or(false) {
                let _ = w.hide();
            }
        }
    });
}


pub fn run() {
    let launch = parse_launch_args(std::env::args().skip(1));
    if live_other_instance() {
        // Forward to the running instance via the inbox and exit quietly
        // instead of opening a second window. A plain relaunch (no
        // protocol URL, no --minimized) asks it to show its window,
        // which is how a tray-hidden instance is brought back.
        if !launch.protocol.is_empty() {
            for req in &launch.protocol { let _ = write_inbox_request(req); }
        } else if !launch.minimized {
            let show = BrowserRequest { action: "show".into(),
                                        source: "second-launch".into(),
                                        ..Default::default() };
            let _ = write_inbox_request(&show);
        }
        return;
    }
    claim_instance_lock();
    for req in &launch.protocol { let _ = write_inbox_request(req); }
    // Start minimized: explicit flag, or the persisted setting. A
    // protocol launch (browser click) shows the window unless the
    // flag was given, so the user sees what they just sent.
    let settings = load_window_settings();
    let start_minimized = launch.minimized
        || (settings.start_minimized && launch.protocol.is_empty());
    tauri::Builder::default()
        .setup(move |app| {
            let handle = app.handle().clone();
            let _ = APP_HANDLE.set(handle.clone());
            start_bridge();
            start_clipboard_thread();
            start_queue_thread();
            start_window_watch_thread(handle.clone());
            // Tray failure (no StatusNotifier/appindicator, e.g. stock
            // GNOME) must not crash or strand a hidden window: fall
            // back to showing the window normally.
            let tray_icon = app.default_window_icon().cloned();
            let tray_ok = match tray_icon
                .ok_or_else(|| "no default window icon".to_string())
                .and_then(|icon| create_tray(&handle, icon)) {
                Ok(()) => true,
                Err(e) => {
                    eprintln!("OMA tray unavailable: {}", e);
                    *TRAY_ERROR.lock().unwrap() = e;
                    false
                }
            };
            if start_minimized && tray_ok {
                hide_main(&handle);
            } else {
                show_main(&handle);
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if CLOSE_TO_TRAY.load(Ordering::SeqCst) {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![tool_status, add_download, restore_job,
            list_downloads, pause_download, resume_download, pause_all, resume_all,
            set_max_active, grab_links, notify_done,
            remove_download, sha256_file, open_path, default_dir, pick_folder,
            pick_torrent_files, set_clipboard_watch, take_clipboard_urls,
            bridge_info, set_bridge_enabled, bridge_regenerate_token,
            take_browser_requests,
            autostart_status, set_autostart, get_window_behavior,
            set_window_behavior, tray_status, set_ui_language])
        .run(tauri::generate_context!())
        .expect("error while running OMA-DownloadManager");
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn magnet_dn_name() {
        assert_eq!(magnet_name("magnet:?xt=urn:btih:abc&dn=My+File.iso"), "My File.iso");
        assert_eq!(magnet_name("magnet:?xt=urn:btih:abc"), "magnet-download");
    }
    #[test]
    fn log_tail_skips_progress() {
        let p = std::env::temp_dir().join("bdm-log-tail-test.log");
        std::fs::write(&p, "% Total\n  0  100\ncurl: (22) The requested URL returned error: 404\n").unwrap();
        let tail = log_tail(&p.to_string_lossy());
        assert!(tail.contains("404"), "{}", tail);
        let _ = std::fs::remove_file(&p);
    }
    #[test]
    fn categories() {
        assert_eq!(category_for("file", "https://x/a.zip", "a.zip"), "archive");
        assert_eq!(category_for("file", "magnet:?xt=urn:btih:a", "x"), "torrent");
        assert_eq!(category_for("video", "https://x/v", "t"), "video");
    }
    #[test]
    fn local_torrent_validation() {
        let dir = std::env::temp_dir().join("oma-v10-torrent-test");
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("My Linux ISO.torrent");
        std::fs::write(&file, b"d8:announce").unwrap();
        let path = file.to_string_lossy().to_string();
        assert_eq!(validate_url(&path, "file").unwrap(), path);
        assert!(is_local_torrent(&path));
        assert_eq!(torrent_display_name(&path), "My Linux ISO");
        // Missing file: adding fails, restoring (paused) is allowed.
        let missing = dir.join("gone.torrent").to_string_lossy().to_string();
        assert!(validate_url(&missing, "file").is_err());
        assert!(validate_url_ex(&missing, "file", false).is_ok());
        // Non-.torrent local paths and file: URLs stay rejected.
        assert!(validate_url("/tmp/movie.mp4", "file").is_err());
        assert!(validate_url("file:///tmp/movie.mp4", "file").is_err());
        assert!(is_torrent_source("https://x.example/a.torrent?y=1", "a.torrent"));
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn aria2_progress_parsing() {
        let http = "[#a1b2c3 10MiB/100MiB(10%) CN:16 DL:5.2MiB ETA:17s]";
        let (done, total, speed, cn, peers) = parse_aria2_progress(http).unwrap();
        assert_eq!(done, 10 * 1024 * 1024);
        assert_eq!(total, 100 * 1024 * 1024);
        assert!((speed - 5.2 * 1024.0).abs() < 1.0);
        assert_eq!(cn, 16); assert_eq!(peers, 0);
        let bt = " *** Download Progress Summary ***\n[#d4e5 1.5GiB/4.0GiB(37%) CN:32 SD:7 DL:2.0MiB UL:10KiB ETA:20m]";
        let (done, total, _speed, cn, peers) = parse_aria2_progress(bt).unwrap();
        assert_eq!(done, (1.5 * 1073741824.0) as u64);
        assert_eq!(total, 4 * 1073741824);
        assert_eq!(cn, 32); assert_eq!(peers, 7);
        assert_eq!(parse_size_token("512KiB"), Some(512 * 1024));
        assert_eq!(parse_size_token("3B"), Some(3));
        assert_eq!(parse_size_token("bogus"), None);
    }
    #[test]
    fn recursive_size_counts_tree() {
        let dir = std::env::temp_dir().join("oma-v10-size-test");
        let sub = dir.join("sub");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(dir.join("a.bin"), vec![0u8; 100]).unwrap();
        std::fs::write(sub.join("b.bin"), vec![0u8; 50]).unwrap();
        assert_eq!(recursive_size(&dir), 150);
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn grab_extracts_downloadable_links() {
        let html = r#"<a href="/files/a.zip">a</a><a href="b.pdf">b</a>
                      <a href="/about">skip</a><a href="https://cdn.example.com/c.mp4?x=1">c</a>"#;
        let links = extract_links(html, "https://example.com/dir/page.html");
        assert_eq!(links.len(), 3);
        assert!(links[0].ends_with("/files/a.zip"));
        assert!(links[1].ends_with("/dir/b.pdf"));
    }
    #[test]
    fn clipboard_url_extraction() {
        let text = "look at this https://example.com/a.zip, and magnet:?xt=urn:btih:abc123&dn=File.iso please";
        let urls = extract_download_urls(text);
        assert_eq!(urls.len(), 2);
        assert_eq!(urls[0], "https://example.com/a.zip");
        assert!(urls[1].starts_with("magnet:?xt=urn:btih:"));
        assert!(extract_download_urls("just some copied text").is_empty());
        assert!(extract_download_urls("https://example.com/a.zip https://example.com/a.zip").len() == 1);
    }
    #[test]
    fn protocol_url_parsing() {
        let req = parse_protocol_url(
            "oma-download://add?url=https%3A%2F%2Fexample.com%2Ffile.zip&filename=my+file.zip").unwrap();
        assert_eq!(req.url, "https://example.com/file.zip");
        assert_eq!(req.filename, "my file.zip");
        assert_eq!(req.source, "protocol");
        assert!(parse_protocol_url("oma-download://add?url=file%3A%2F%2F%2Fetc%2Fpasswd").is_none());
        assert!(parse_protocol_url("https://example.com/file.zip").is_none());
    }
    #[test]
    fn header_sanitization_and_token() {
        assert_eq!(sanitize_header("abc\r\nInjected: x", 100), "abcInjected: x");
        assert_eq!(sanitize_header("  ok  ", 100), "ok");
        assert_eq!(sanitize_header("abcdef", 3), "abc");
        assert!(token_matches("secret-token", "secret-token"));
        assert!(!token_matches("secret-tokem", "secret-token"));
        assert!(!token_matches("", "secret-token"));
        assert!(origin_allowed(None));
        assert!(origin_allowed(Some("chrome-extension://abc")));
        assert!(origin_allowed(Some("moz-extension://abc")));
        assert!(!origin_allowed(Some("https://evil.example")));
    }
    #[test]
    fn browser_request_json_roundtrip() {
        let body = br#"{"url":"https://example.com/a.zip","filename":"a.zip","referer":"https://example.com/","userAgent":"UA/1.0","cookie":"sid=1","source":"link"}"#;
        let req: BrowserRequest = serde_json::from_slice(body).unwrap();
        assert_eq!(req.user_agent, "UA/1.0");
        assert_eq!(req.cookie, "sid=1");
        let inbox = serde_json::to_string(&req).unwrap();
        let back: BrowserRequest = serde_json::from_str(&inbox).unwrap();
        assert_eq!(back.url, req.url);
        assert_eq!(back.source, "link");
    }
    #[test]
    fn desktop_exec_quoting() {
        assert_eq!(desktop_exec_quote(Path::new("/usr/bin/oma")),
                   "\"/usr/bin/oma\"");
        assert_eq!(desktop_exec_quote(Path::new("/home/a b/App %u \"x\".AppImage")),
                   "\"/home/a b/App %%u \\\"x\\\".AppImage\"");
        assert_eq!(desktop_exec_quote(Path::new("/tmp/$HOME/`id`")),
                   "\"/tmp/\\$HOME/\\`id\\`\"");
        let content = autostart_desktop_content(true);
        assert!(content.contains("Type=Application"));
        assert!(content.contains(" --minimized"));
        assert!(content.contains("X-GNOME-Autostart-enabled=true"));
        assert!(content.contains("Categories=Network;FileTransfer;"));
        assert!(!autostart_desktop_content(false).contains("--minimized"));
    }
    #[test]
    fn launch_arg_parsing() {
        let a = parse_launch_args(
            ["--minimized".to_string()].into_iter());
        assert!(a.minimized && a.protocol.is_empty());
        for flag in ["--tray", "--hidden"] {
            assert!(parse_launch_args([flag.to_string()].into_iter()).minimized);
        }
        let b = parse_launch_args([
            "oma-download://add?url=https%3A%2F%2Fexample.com%2Fa.zip".to_string(),
            "--unknown".to_string(),
        ].into_iter());
        assert!(!b.minimized);
        assert_eq!(b.protocol.len(), 1);
        assert_eq!(b.protocol[0].url, "https://example.com/a.zip");
        assert!(parse_launch_args(std::iter::empty()).protocol.is_empty());
    }
    #[test]
    fn window_settings_json_roundtrip() {
        let s = WindowSettings { start_minimized: true,
                                 close_to_tray: true,
                                 minimize_to_tray: false };
        let text = serde_json::to_string(&s).unwrap();
        let back: WindowSettings = serde_json::from_str(&text).unwrap();
        assert_eq!(back, s);
        // Missing fields (older/partial file) default to off.
        let partial: WindowSettings =
            serde_json::from_str("{\"close_to_tray\":true}").unwrap();
        assert!(partial.close_to_tray);
        assert!(!partial.start_minimized && !partial.minimize_to_tray);
        assert_eq!(WindowSettings::default(),
                   WindowSettings { start_minimized: false,
                                    close_to_tray: false,
                                    minimize_to_tray: false });
    }
    #[test]
    fn show_action_request_json() {
        let req = BrowserRequest { action: "show".into(),
                                   ..Default::default() };
        let text = serde_json::to_string(&req).unwrap();
        let back: BrowserRequest = serde_json::from_str(&text).unwrap();
        assert_eq!(back.action, "show");
        assert!(back.url.is_empty());
    }

}
