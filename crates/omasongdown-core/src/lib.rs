//! OMA-SongDown core.
//!
//! Universal song downloader built on three external tools:
//! - yt-dlp: candidate search (YouTube / SoundCloud / any URL) + download
//! - deno: JavaScript runtime yt-dlp uses for YouTube extraction
//! - ffmpeg: audio conversion + tag/cover embedding
//!
//! Tags and cover art come from outside (iTunes, Deezer, MusicBrainz /
//! Cover Art Archive, Last.fm when a key is set), looked up in parallel
//! with a per-source log. Similar songs come from Deezer related artists
//! + top tracks (no key) and Last.fm track.getSimilar (key optional).
//! HTTP goes through the system curl, like the other OMA apps.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

pub const VERSION: &str = "3.0.0";

// ---------------------------------------------------------------- tools

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ToolInfo {
    pub name: String,
    pub path: String,
    pub version: String,
    pub found: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Tools {
    pub ffmpeg: ToolInfo,
    pub ytdlp: ToolInfo,
    pub deno: ToolInfo,
}

pub fn home_dir() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."))
}

/// Where app-downloaded yt-dlp / deno live.
pub fn tools_dir() -> PathBuf {
    home_dir().join(".local/share/oma-songdown/tools")
}

fn find_tool(name: &str) -> Option<PathBuf> {
    let mut dirs: Vec<PathBuf> = vec![tools_dir(), home_dir().join(".local/bin")];
    if let Some(p) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&p));
    }
    dirs.push(PathBuf::from("/usr/local/bin"));
    dirs.push(PathBuf::from("/usr/bin"));
    for d in dirs {
        let cand = d.join(name);
        if is_executable(&cand) {
            return Some(cand);
        }
    }
    None
}

fn is_executable(p: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(p).map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0).unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        p.is_file()
    }
}

fn tool_version(path: &Path, args: &[&str]) -> String {
    Command::new(path)
        .args(args)
        .output()
        .ok()
        .and_then(|o| {
            let text = if o.stdout.is_empty() { o.stderr } else { o.stdout };
            String::from_utf8_lossy(&text).lines().next().map(|l| l.trim().to_string())
        })
        .unwrap_or_default()
}

fn tool_info(name: &str, version_args: &[&str]) -> ToolInfo {
    match find_tool(name) {
        Some(p) => ToolInfo {
            name: name.into(),
            version: tool_version(&p, version_args),
            path: p.to_string_lossy().to_string(),
            found: true,
        },
        None => ToolInfo { name: name.into(), ..Default::default() },
    }
}

pub fn detect_tools() -> Tools {
    Tools {
        ffmpeg: tool_info("ffmpeg", &["-version"]),
        ytdlp: tool_info("yt-dlp", &["--version"]),
        deno: tool_info("deno", &["--version"]),
    }
}

/// Download yt-dlp and/or deno into the app tools dir (no sudo).
/// Returns a human log. ffmpeg is a system package and is not fetched.
pub fn install_tools(which: &[String]) -> Result<Vec<String>, String> {
    let dir = tools_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let mut log = vec![];
    for w in which {
        match w.as_str() {
            "yt-dlp" => {
                let dest = dir.join("yt-dlp");
                curl_download(
                    "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp",
                    &dest,
                )?;
                make_executable(&dest);
                log.push(format!("yt-dlp 설치: {} ({})", dest.display(), tool_version(&dest, &["--version"])));
            }
            "deno" => {
                let zip = dir.join("deno.zip");
                curl_download(
                    "https://github.com/denoland/deno/releases/latest/download/deno-x86_64-unknown-linux-gnu.zip",
                    &zip,
                )?;
                let ok = Command::new("python3")
                    .args(["-c", "import zipfile,sys; zipfile.ZipFile(sys.argv[1]).extractall(sys.argv[2])"])
                    .arg(&zip)
                    .arg(&dir)
                    .status()
                    .map(|s| s.success())
                    .unwrap_or(false);
                if !ok {
                    // unzip fallback
                    let ok2 = Command::new("unzip")
                        .args(["-o", "-q"])
                        .arg(&zip)
                        .arg("-d")
                        .arg(&dir)
                        .status()
                        .map(|s| s.success())
                        .unwrap_or(false);
                    if !ok2 {
                        return Err("deno.zip 압축을 풀 수 없습니다 (python3 또는 unzip 필요)".into());
                    }
                }
                let _ = std::fs::remove_file(&zip);
                let dest = dir.join("deno");
                make_executable(&dest);
                log.push(format!("deno 설치: {} ({})", dest.display(), tool_version(&dest, &["--version"])));
            }
            other => log.push(format!("모르는 도구: {other}")),
        }
    }
    Ok(log)
}

fn make_executable(p: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o755));
    }
}

/// Only http(s) URLs may reach yt-dlp/curl from the song tab. Anything
/// else — file:// local files, or a value starting with '-' that
/// yt-dlp would parse as an option such as --exec — is rejected.
pub fn validate_song_url(url: &str) -> Result<String, String> {
    let url = url.trim();
    if url.is_empty() || url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("주소가 비었거나 공백이 들어 있습니다".into());
    }
    let lower = url.to_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return Err("http:// 또는 https:// 주소만 받을 수 있습니다".into());
    }
    if oma_dm_core::host_of(url).is_empty() {
        return Err("주소에 호스트가 없습니다".into());
    }
    Ok(url.to_string())
}

/// Run curl with the URL (and any token in it) in a stdin config,
/// never in argv. Returns (http_status, headers, stdout).
fn run_curl_config(config: &str, args: &[&str])
    -> Result<(u32, String, Vec<u8>), String> {
    use std::io::Write as _;
    let mut child = Command::new("curl")
        .args(["-K", "-"]).args(args)
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("curl 실행 실패: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(config.as_bytes());
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    let header_text = String::from_utf8_lossy(&out.stdout).to_string();
    let last_block = header_text.rsplit("

")
        .find(|b| b.to_lowercase().starts_with("http/"))
        .unwrap_or("")
        .to_string();
    let status: u32 = last_block.split_whitespace().nth(1)
        .and_then(|c| c.parse().ok()).unwrap_or(0);
    if status == 0 {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if err.is_empty() {
            "네트워크 오류".into()
        } else {
            oma_dm_core::mask_secrets(&err).chars().take(200).collect()
        });
    }
    Ok((status, last_block, out.stdout))
}

fn header_value(headers: &str, name: &str) -> String {
    for line in headers.lines() {
        if let Some((k, v)) = line.split_once(':') {
            if k.trim().eq_ignore_ascii_case(name) {
                return v.trim().to_string();
            }
        }
    }
    String::new()
}

fn resolve_redirect(base: &str, location: &str) -> String {
    let location = location.trim();
    if location.starts_with("http://") || location.starts_with("https://") {
        return location.to_string();
    }
    let origin = base.split('/').take(3).collect::<Vec<_>>().join("/");
    if let Some(r) = location.strip_prefix("//") {
        return format!("{}://{}", base.split("://").next().unwrap_or("https"), r);
    }
    if location.starts_with('/') {
        return format!("{}{}", origin, location);
    }
    let clean = base.split(['?', '#']).next().unwrap_or(base);
    let dir = clean.rsplit_once('/').map(|(d, _)| d.to_string())
        .unwrap_or_else(|| origin.clone());
    format!("{}/{}", dir, location)
}

/// Download `url` to `dest`, following redirects manually (max 10).
/// `https_only` for tool downloads; covers may be http(s) but never
/// file:// and never a private/internal address (cover URLs come
/// from external APIs / history, not from the user's own typing, and
/// the result is embedded in or copied next to the song — a file://
/// or internal URL would leak local content into the music folder).
fn curl_download(url: &str, dest: &Path) -> Result<(), String> {
    curl_download_checked(url, dest, true, false)
}
fn curl_download_checked(url: &str, dest: &Path, https_only: bool,
                         block_private: bool) -> Result<(), String> {
    let mut current = validate_song_url(url)?;
    if https_only && !current.to_lowercase().starts_with("https://") {
        return Err("https 주소만 받을 수 있습니다".into());
    }
    for hop in 0..=10 {
        if block_private && oma_dm_core::url_is_private(&current) {
            return Err("내부망 주소의 커버는 받지 않습니다".into());
        }
        let mut config = oma_dm_core::curl_config_line("url", &current);
        config.push_str(&oma_dm_core::curl_config_line(
            "user-agent", "OMA-SongDown/3.0 (song downloader)"));
        let dest_s = dest.to_string_lossy().to_string();
        let protos = if https_only { "=https" } else { "=http,https" };
        let (status, headers, _) = run_curl_config(&config, &[
            "-sS", "-m", "300", "--proto", protos, "--proto-redir", protos,
            "--max-filesize", "209715200", "-D", "-", "-o", &dest_s,
        ])?;
        if (300..400).contains(&status) {
            let location = header_value(&headers, "location");
            if location.is_empty() || hop == 10 {
                return Err(format!("다운로드 실패 (HTTP {status})"));
            }
            current = validate_song_url(&resolve_redirect(&current, &location))?;
            if https_only && !current.to_lowercase().starts_with("https://") {
                return Err("https가 아닌 곳으로 리다이렉트됐습니다".into());
            }
            continue;
        }
        if (200..300).contains(&status) {
            return Ok(());
        }
        return Err(format!("다운로드 실패 (HTTP {status})"));
    }
    Err("리다이렉트가 너무 많습니다".into())
}

// ---------------------------------------------------------------- http

fn enc(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// MusicBrainz allows ~1 request/second; serialize those calls only.
fn mb_gate(url: &str) {
    if !url.contains("musicbrainz.org") {
        return;
    }
    static LAST: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);
    let mut last = LAST.lock().unwrap();
    if let Some(t) = *last {
        let wait = std::time::Duration::from_millis(1100).saturating_sub(t.elapsed());
        if !wait.is_zero() {
            std::thread::sleep(wait);
        }
    }
    *last = Some(std::time::Instant::now());
}

fn http_get(url: &str) -> Result<(u32, String), String> {
    mb_gate(url);
    // API keys ride in the query string (Last.fm): stdin config, not argv.
    let mut config = oma_dm_core::curl_config_line("url", url);
    config.push_str(&oma_dm_core::curl_config_line(
        "user-agent", "OMA-SongDown/3.0 (song downloader)"));
    config.push_str(&oma_dm_core::curl_config_line(
        "header", "Accept: application/json"));
    let body_path = std::env::temp_dir().join(format!(
        "oma-songdown-http-{}-{}", std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos()).unwrap_or(0)));
    let body_s = body_path.to_string_lossy().to_string();
    let result = run_curl_config(&config, &[
        "-sS", "-m", "20", "--proto", "=https", "--proto-redir", "=https",
        "--max-filesize", "10485760", "-D", "-", "-o", &body_s,
    ]);
    let body = std::fs::read_to_string(&body_path).unwrap_or_default();
    let _ = std::fs::remove_file(&body_path);
    let (code, _headers, _stdout) = result?;
    Ok((code, body))
}

fn get_json(url: &str) -> Result<Value, String> {
    let (mut code, mut body) = http_get(url)?;
    for _ in 0..3 {
        if code != 503 && code != 429 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(1500));
        let again = http_get(url)?;
        code = again.0;
        body = again.1;
    }
    if code == 429 {
        return Err("요청 제한(429) — 잠시 뒤 다시".into());
    }
    if code >= 400 {
        return Err(format!("HTTP {code}"));
    }
    serde_json::from_str(&body).map_err(|_| "응답을 읽을 수 없음".to_string())
}

fn s(v: &Value, key: &str) -> String {
    match v.get(key) {
        Some(Value::String(x)) => x.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

// ---------------------------------------------------------------- candidates

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Candidate {
    /// youtube | soundcloud | url
    pub source: String,
    pub id: String,
    pub title: String,
    pub uploader: String,
    pub duration: f64,
    pub url: String,
    pub thumbnail: String,
    pub view_count: i64,
    pub score: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SearchResult {
    pub candidates: Vec<Candidate>,
    pub log: Vec<String>,
    /// Row id in the history DB once recorded (0 = not recorded).
    #[serde(default)]
    pub history_id: i64,
}

fn ytdlp_path() -> Result<PathBuf, String> {
    find_tool("yt-dlp").ok_or_else(|| "yt-dlp가 없습니다. 도구 상태 칸에서 [yt-dlp·deno 설치]를 누르세요.".to_string())
}

fn ytdlp_base_args() -> Vec<String> {
    let mut args = vec!["--no-warnings".to_string(), "--socket-timeout".into(), "20".into()];
    if let Some(deno) = find_tool("deno") {
        args.push("--js-runtimes".into());
        args.push(format!("deno:{}", deno.display()));
    }
    if let Some(ffmpeg) = find_tool("ffmpeg") {
        if let Some(dir) = ffmpeg.parent() {
            args.push("--ffmpeg-location".into());
            args.push(dir.to_string_lossy().to_string());
        }
    }
    args
}

/// Parse `yt-dlp -J` output (flat playlist or single video) into candidates.
pub fn parse_candidates(json_text: &str, source: &str) -> Vec<Candidate> {
    let v: Value = match serde_json::from_str(json_text) {
        Ok(v) => v,
        Err(_) => return vec![],
    };
    let entries: Vec<Value> = match v.get("entries").and_then(|e| e.as_array()) {
        Some(a) => a.clone(),
        None => vec![v],
    };
    entries
        .iter()
        .filter_map(|e| {
            let title = s(e, "title");
            if title.is_empty() {
                return None;
            }
            let url = {
                let u = s(e, "webpage_url");
                if !u.is_empty() {
                    u
                } else {
                    let u2 = s(e, "url");
                    if u2.starts_with("http") {
                        u2
                    } else if source == "youtube" && !s(e, "id").is_empty() {
                        format!("https://www.youtube.com/watch?v={}", s(e, "id"))
                    } else {
                        u2
                    }
                }
            };
            if url.is_empty() {
                return None;
            }
            let thumbnail = e
                .get("thumbnails")
                .and_then(|t| t.as_array())
                .and_then(|a| a.last())
                .map(|t| s(t, "url"))
                .filter(|u| !u.is_empty())
                .unwrap_or_else(|| s(e, "thumbnail"));
            Some(Candidate {
                source: source.into(),
                id: s(e, "id"),
                title,
                uploader: {
                    let u = s(e, "uploader");
                    if u.is_empty() { s(e, "channel") } else { u }
                },
                duration: e.get("duration").and_then(|d| d.as_f64()).unwrap_or(0.0),
                url,
                thumbnail,
                view_count: e.get("view_count").and_then(|d| d.as_i64()).unwrap_or(0),
                score: 0,
            })
        })
        .collect()
}

fn norm(t: &str) -> String {
    t.to_lowercase().chars().filter(|c| c.is_alphanumeric() || c.is_whitespace()).collect()
}

/// Rank candidates: exact title/artist words, official audio/topic boost,
/// live/cover/remix penalty unless the user asked for them, duration
/// closeness to the known track length when available.
pub fn score_candidate(c: &Candidate, title: &str, artist: &str, extra: &str, want_duration: f64) -> i64 {
    let ct = norm(&c.title);
    let cu = norm(&c.uploader);
    let mut score: i64 = 0;
    for w in norm(title).split_whitespace() {
        if w.chars().count() >= 2 && ct.contains(w) {
            score += 10;
        }
    }
    for w in norm(artist).split_whitespace() {
        if w.chars().count() >= 2 && (ct.contains(w) || cu.contains(w)) {
            score += 8;
        }
    }
    let asked = norm(extra);
    for (word, delta) in [
        ("official audio", 25),
        ("official", 12),
        ("topic", 20),
        ("lyrics", 4),
        ("live", -25),
        ("cover", -25),
        ("remix", -20),
        ("sped up", -20),
        ("slowed", -20),
        ("karaoke", -30),
        ("instrumental", -15),
        ("reaction", -40),
        ("tutorial", -40),
    ] {
        if (ct.contains(word) || cu.contains(word)) && !asked.contains(word) {
            score += delta;
        }
    }
    if want_duration > 0.0 && c.duration > 0.0 {
        let diff = (c.duration - want_duration).abs();
        if diff <= 3.0 {
            score += 30;
        } else if diff <= 10.0 {
            score += 15;
        } else if diff > 60.0 {
            score -= 20;
        }
    }
    if c.duration > 0.0 && c.duration < 45.0 {
        score -= 15; // preview / short clip
    }
    score
}

/// yt-dlp search argument: `ytsearch8:query` for a search, but a pasted
/// URL must go bare — `1:https://…` is rejected by yt-dlp as not a URL.
pub fn ytdlp_search_arg(prefix: &str, limit: usize, query: &str) -> String {
    if prefix.is_empty() { query.to_string() } else { format!("{prefix}{limit}:{query}") }
}

fn run_ytdlp_search(prefix: &str, query: &str, limit: usize, source: &str) -> Result<Vec<Candidate>, String> {
    let ytdlp = ytdlp_path()?;
    let mut args = ytdlp_base_args();
    args.extend([
        "--no-playlist".into(),
        "--flat-playlist".into(),
        "--retries".into(),
        "1".into(),
        "-J".into(),
        // "--" so a query/URL starting with '-' can never be parsed
        // as a yt-dlp option (e.g. --exec).
        "--".into(),
        ytdlp_search_arg(prefix, limit, query),
    ]);
    let out = Command::new(&ytdlp)
        .args(&args)
        .output()
        .map_err(|e| format!("yt-dlp 실행 실패: {e}"))?;
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    let cands = parse_candidates(&text, source);
    if cands.is_empty() {
        let err = String::from_utf8_lossy(&out.stderr);
        let last = err.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("결과 없음");
        return Err(last.chars().take(200).collect());
    }
    Ok(cands)
}

/// Search download candidates. Sources run in parallel; each source keeps
/// its own log line. A pasted URL is resolved as a single candidate.
pub fn search_candidates(
    title: &str,
    artist: &str,
    extra: &str,
    sources: &[String],
    limit: usize,
    want_duration: f64,
) -> SearchResult {
    let query = [artist, title, extra]
        .iter()
        .map(|x| x.trim())
        .filter(|x| !x.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let mut log = vec![format!("검색어: {query}")];
    if query.starts_with("http://") || query.starts_with("https://") {
        return match run_ytdlp_search("", &query, 1, "url") {
            Ok(mut c) => {
                for x in &mut c {
                    x.score = score_candidate(x, title, artist, extra, want_duration);
                }
                log.push(format!("URL 후보 {}개", c.len()));
                SearchResult { candidates: c, log, history_id: 0 }
            }
            Err(e) => {
                log.push(format!("URL 오류: {e}"));
                SearchResult { candidates: vec![], log, history_id: 0 }
            }
        };
    }
    let limit = limit.clamp(1, 30);
    let mut handles = vec![];
    for src in sources {
        let (prefix, label) = match src.as_str() {
            "youtube" => ("ytsearch", "youtube"),
            "soundcloud" => ("scsearch", "soundcloud"),
            _ => continue,
        };
        let q = query.clone();
        handles.push(std::thread::spawn(move || {
            (label.to_string(), run_ytdlp_search(prefix, &q, limit, label))
        }));
    }
    let mut all: Vec<Candidate> = vec![];
    for h in handles {
        if let Ok((label, res)) = h.join() {
            match res {
                Ok(mut c) => {
                    log.push(format!("{label}: 후보 {}개", c.len()));
                    all.append(&mut c);
                }
                Err(e) => log.push(format!("{label} 오류: {e}")),
            }
        }
    }
    for c in &mut all {
        c.score = score_candidate(c, title, artist, extra, want_duration);
    }
    all.sort_by(|a, b| b.score.cmp(&a.score).then(b.view_count.cmp(&a.view_count)));
    // Drop exact URL duplicates, keep best-ranked.
    let mut seen = std::collections::HashSet::new();
    all.retain(|c| seen.insert(c.url.clone()));
    SearchResult { candidates: all, log, history_id: 0 }
}

// ---------------------------------------------------------------- metadata

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Meta {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_artist: String,
    pub year: String,
    pub genre: String,
    pub track: String,
    pub cover_url: String,
    pub duration: f64,
    pub source: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MetaResult {
    /// Merged best metadata (editable in the UI before download).
    pub meta: Meta,
    /// Every source's own candidates, in lookup order.
    pub per_source: Vec<(String, Vec<Meta>)>,
    pub log: Vec<String>,
    #[serde(default)]
    pub history_id: i64,
}

fn year_of(d: &str) -> String {
    d.chars().take(4).filter(|c| c.is_ascii_digit()).collect()
}

fn meta_itunes(title: &str, artist: &str) -> Result<Vec<Meta>, String> {
    let term = format!("{artist} {title}");
    let url = format!(
        "https://itunes.apple.com/search?term={}&media=music&entity=song&limit=8",
        enc(term.trim())
    );
    let v = get_json(&url)?;
    Ok(v["results"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .map(|r| Meta {
            title: s(r, "trackName"),
            artist: s(r, "artistName"),
            album: s(r, "collectionName"),
            album_artist: s(r, "artistName"),
            year: year_of(&s(r, "releaseDate")),
            genre: s(r, "primaryGenreName"),
            track: s(r, "trackNumber"),
            cover_url: s(r, "artworkUrl100").replace("100x100", "600x600"),
            duration: r.get("trackTimeMillis").and_then(|d| d.as_f64()).unwrap_or(0.0) / 1000.0,
            source: "iTunes".into(),
        })
        .collect())
}

fn meta_deezer(title: &str, artist: &str) -> Result<Vec<Meta>, String> {
    let term = format!("{artist} {title}");
    let url = format!("https://api.deezer.com/search?q={}&limit=8", enc(term.trim()));
    let v = get_json(&url)?;
    Ok(v["data"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .map(|r| Meta {
            title: s(r, "title"),
            artist: s(&r["artist"], "name"),
            album: s(&r["album"], "title"),
            album_artist: s(&r["artist"], "name"),
            year: String::new(),
            genre: String::new(),
            track: String::new(),
            cover_url: s(&r["album"], "cover_big"),
            duration: r.get("duration").and_then(|d| d.as_f64()).unwrap_or(0.0),
            source: "Deezer".into(),
        })
        .collect())
}

fn meta_musicbrainz(title: &str, artist: &str) -> Result<Vec<Meta>, String> {
    let mut query = String::new();
    if !title.is_empty() {
        query.push_str(&format!("recording:\"{}\"", title.replace('"', "")));
    }
    if !artist.is_empty() {
        if !query.is_empty() {
            query.push_str(" AND ");
        }
        query.push_str(&format!("artist:\"{}\"", artist.replace('"', "")));
    }
    if query.is_empty() {
        return Ok(vec![]);
    }
    let url = format!(
        "https://musicbrainz.org/ws/2/recording/?query={}&fmt=json&limit=8",
        enc(&query)
    );
    let v = get_json(&url)?;
    let mut recs = v["recordings"].as_array().cloned().unwrap_or_default();
    recs.sort_by_key(|r| std::cmp::Reverse(r["score"].as_i64().unwrap_or(0)));
    Ok(recs
        .iter()
        .map(|r| {
            let rels = r["releases"].as_array().cloned().unwrap_or_default();
            let rel = rels
                .iter()
                .find(|x| {
                    x["status"].as_str() == Some("Official")
                        && x["release-group"]["primary-type"].as_str() == Some("Album")
                })
                .or_else(|| rels.first())
                .cloned()
                .unwrap_or(Value::Null);
            let mbid = s(&rel, "id");
            Meta {
                title: s(r, "title"),
                artist: r["artist-credit"][0]["name"].as_str().unwrap_or("").into(),
                album: s(&rel, "title"),
                album_artist: r["artist-credit"][0]["name"].as_str().unwrap_or("").into(),
                year: year_of(&s(&rel, "date")),
                genre: r["tags"][0]["name"].as_str().unwrap_or("").into(),
                track: rel["media"][0]["track"][0]["number"].as_str().unwrap_or("").into(),
                cover_url: if mbid.is_empty() {
                    String::new()
                } else {
                    format!("https://coverartarchive.org/release/{mbid}/front-500")
                },
                duration: r.get("length").and_then(|d| d.as_f64()).unwrap_or(0.0) / 1000.0,
                source: "MusicBrainz".into(),
            }
        })
        .collect())
}

fn meta_lastfm(title: &str, artist: &str, key: &str) -> Result<Vec<Meta>, String> {
    if key.trim().is_empty() {
        return Err("키 없음".into());
    }
    let url = format!(
        "https://ws.audioscrobbler.com/2.0/?method=track.getInfo&api_key={}&artist={}&track={}&format=json",
        enc(key.trim()),
        enc(artist),
        enc(title)
    );
    let v = get_json(&url)?;
    let t = &v["track"];
    if t.is_null() {
        return Ok(vec![]);
    }
    let cover = t["album"]["image"]
        .as_array()
        .and_then(|a| a.last())
        .map(|i| s(i, "#text"))
        .unwrap_or_default();
    Ok(vec![Meta {
        title: s(t, "name"),
        artist: s(&t["artist"], "name"),
        album: s(&t["album"], "title"),
        album_artist: s(&t["artist"], "name"),
        year: String::new(),
        genre: t["toptags"]["tag"][0]["name"].as_str().unwrap_or("").into(),
        track: String::new(),
        cover_url: cover,
        duration: s(t, "duration").parse::<f64>().unwrap_or(0.0) / 1000.0,
        source: "Last.fm".into(),
    }])
}

/// Pick the candidate whose title/artist best match the request.
pub fn best_meta(cands: &[Meta], title: &str, artist: &str) -> Option<Meta> {
    let nt = norm(title);
    let na = norm(artist);
    cands
        .iter()
        .fold(None::<(&Meta, i64)>, |best, m| {
            let score = {
            let mut score = 0i64;
            if norm(&m.title) == nt {
                score += 50;
            } else if norm(&m.title).contains(&nt) || nt.contains(&norm(&m.title)) {
                score += 20;
            }
            if !na.is_empty() && norm(&m.artist).contains(&na) {
                score += 30;
            }
            if !m.cover_url.is_empty() {
                score += 5;
            }
            if !m.album.is_empty() {
                score += 5;
            }
            // Prefer the studio album over an EP/single named after the song.
            let album_l = m.album.to_lowercase();
            if album_l.ends_with(" - ep") || album_l.ends_with(" - single") {
                score -= 15;
            }
            if norm(&m.album) == nt {
                score -= 10;
            }
            // A cover version by someone else must not beat the original.
            if album_l.contains("cover version") || album_l.contains("tribute") {
                score -= 25;
            }
            if !na.is_empty() && !m.artist.is_empty() && !norm(&m.artist).contains(&na)
                && !na.contains(&norm(&m.artist)) {
                score -= 10;
            }
            score
            };
            match best {
                Some((_, bs)) if bs >= score => best,
                _ => Some((m, score)),
            }
        })
        .map(|(m, _)| m.clone())
}

/// Merge per-source bests: iTunes first for cover/genre/year/track,
/// then Deezer, MusicBrainz, Last.fm fill the gaps.
pub fn merge_meta(per_source: &[(String, Vec<Meta>)], title: &str, artist: &str) -> Meta {
    let mut out = Meta {
        title: title.into(),
        artist: artist.into(),
        source: "병합".into(),
        ..Default::default()
    };
    for (_, cands) in per_source {
        if let Some(m) = best_meta(cands, title, artist) {
            if out.title.is_empty() || out.title == title && !m.title.is_empty() {
                // keep the user's title unless it was empty
                if title.is_empty() {
                    out.title = m.title.clone();
                }
            }
            if artist.is_empty() && !m.artist.is_empty() {
                out.artist = m.artist.clone();
            }
            macro_rules! fill {
                ($f:ident) => {
                    if out.$f.is_empty() && !m.$f.is_empty() {
                        out.$f = m.$f.clone();
                    }
                };
            }
            fill!(album);
            fill!(album_artist);
            fill!(year);
            fill!(genre);
            fill!(track);
            fill!(cover_url);
            if out.duration == 0.0 && m.duration > 0.0 {
                out.duration = m.duration;
            }
        }
    }
    if out.album_artist.is_empty() {
        out.album_artist = out.artist.clone();
    }
    out
}

/// External tag/cover lookup: all sources in parallel, per-source log.
pub fn lookup_meta(title: &str, artist: &str, lastfm_key: &str) -> MetaResult {
    let jobs: Vec<(&str, Box<dyn FnOnce() -> Result<Vec<Meta>, String> + Send>)> = vec![
        ("iTunes", Box::new({ let (t, a) = (title.to_string(), artist.to_string()); move || meta_itunes(&t, &a) })),
        ("Deezer", Box::new({ let (t, a) = (title.to_string(), artist.to_string()); move || meta_deezer(&t, &a) })),
        ("MusicBrainz", Box::new({ let (t, a) = (title.to_string(), artist.to_string()); move || meta_musicbrainz(&t, &a) })),
        ("Last.fm", Box::new({ let (t, a, k) = (title.to_string(), artist.to_string(), lastfm_key.to_string()); move || meta_lastfm(&t, &a, &k) })),
    ];
    let handles: Vec<_> = jobs
        .into_iter()
        .map(|(label, f)| (label.to_string(), std::thread::spawn(f)))
        .collect();
    let mut per_source = vec![];
    let mut log = vec![];
    for (label, h) in handles {
        match h.join() {
            Ok(Ok(cands)) => {
                log.push(format!("{label}: {}개 찾음", cands.len()));
                per_source.push((label, cands));
            }
            Ok(Err(e)) => {
                log.push(format!("{label}: {e}"));
                per_source.push((label, vec![]));
            }
            Err(_) => log.push(format!("{label}: 내부 오류")),
        }
    }
    let meta = merge_meta(&per_source, title, artist);
    MetaResult { meta, per_source, log, history_id: 0 }
}

// ---------------------------------------------------------------- similar

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SimilarSong {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub cover_url: String,
    pub duration: f64,
    /// Deezer 관련 아티스트 인기곡 | Deezer 같은 가수 인기곡 | Last.fm 유사곡
    pub reason: String,
    pub match_score: f64,
    /// Chain depth: 1 = similar to the seed, 2 = similar to a similar
    /// song, and so on. 0 in old data means 1.
    #[serde(default)]
    pub depth: usize,
    /// "Artist - Title" of the song this one was found from (chain mode).
    #[serde(default)]
    pub parent: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SimilarResult {
    pub songs: Vec<SimilarSong>,
    pub log: Vec<String>,
    #[serde(default)]
    pub history_id: i64,
}

fn deezer_artist_id(artist: &str, title: &str) -> Result<i64, String> {
    // Prefer the track search (exact artist), fall back to artist search.
    let term = format!("{artist} {title}");
    let v = get_json(&format!("https://api.deezer.com/search?q={}&limit=5", enc(term.trim())))?;
    if let Some(first) = v["data"].as_array().and_then(|a| a.first()) {
        let id = first["artist"]["id"].as_i64().unwrap_or(0);
        if id > 0 && norm(&s(&first["artist"], "name")).contains(&norm(artist)) {
            return Ok(id);
        }
    }
    let v = get_json(&format!("https://api.deezer.com/search/artist?q={}&limit=5", enc(artist)))?;
    v["data"]
        .as_array()
        .and_then(|a| a.first())
        .and_then(|a| a["id"].as_i64())
        .ok_or_else(|| "Deezer에서 가수를 못 찾음".to_string())
}

fn deezer_top(artist_id: i64, limit: usize) -> Result<Vec<Value>, String> {
    let v = get_json(&format!("https://api.deezer.com/artist/{artist_id}/top?limit={limit}"))?;
    Ok(v["data"].as_array().cloned().unwrap_or_default())
}

fn similar_deezer(title: &str, artist: &str, limit: usize) -> Result<Vec<SimilarSong>, String> {
    let artist_id = deezer_artist_id(artist, title)?;
    let mut out: Vec<SimilarSong> = vec![];
    // Same artist's other top tracks.
    for t in deezer_top(artist_id, 10)? {
        out.push(SimilarSong {
            title: s(&t, "title"),
            artist: s(&t["artist"], "name"),
            album: s(&t["album"], "title"),
            cover_url: s(&t["album"], "cover_big"),
            duration: t.get("duration").and_then(|d| d.as_f64()).unwrap_or(0.0),
            reason: "같은 가수 인기곡".into(),
            match_score: 0.9,
            ..Default::default()
        });
    }
    // Related artists' top tracks, fetched in parallel.
    let v = get_json(&format!("https://api.deezer.com/artist/{artist_id}/related?limit=12"))?;
    let related: Vec<i64> = v["data"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .filter_map(|a| a["id"].as_i64())
        .collect();
    let handles: Vec<_> = related
        .into_iter()
        .map(|id| std::thread::spawn(move || deezer_top(id, 3)))
        .collect();
    for h in handles {
        if let Ok(Ok(tracks)) = h.join() {
            for t in tracks {
                out.push(SimilarSong {
                    title: s(&t, "title"),
                    artist: s(&t["artist"], "name"),
                    album: s(&t["album"], "title"),
                    cover_url: s(&t["album"], "cover_big"),
                    duration: t.get("duration").and_then(|d| d.as_f64()).unwrap_or(0.0),
                    reason: "관련 가수 인기곡".into(),
                    match_score: 0.7,
                    ..Default::default()
                });
            }
        }
    }
    let _ = limit;
    Ok(out)
}

fn similar_lastfm(title: &str, artist: &str, key: &str, limit: usize) -> Result<Vec<SimilarSong>, String> {
    if key.trim().is_empty() {
        return Err("키 없음".into());
    }
    let url = format!(
        "https://ws.audioscrobbler.com/2.0/?method=track.getSimilar&api_key={}&artist={}&track={}&limit={}&format=json",
        enc(key.trim()),
        enc(artist),
        enc(title),
        limit
    );
    let v = get_json(&url)?;
    Ok(v["similartracks"]["track"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .map(|t| SimilarSong {
            title: s(t, "name"),
            artist: s(&t["artist"], "name"),
            album: String::new(),
            cover_url: t["image"]
                .as_array()
                .and_then(|a| a.last())
                .map(|i| s(i, "#text"))
                .unwrap_or_default(),
            duration: 0.0,
            reason: "Last.fm 유사곡".into(),
            match_score: s(t, "match").parse().unwrap_or(0.0),
            ..Default::default()
        })
        .collect())
}

/// Similar songs: Deezer (no key) + Last.fm (key) in parallel, deduped,
/// the seed song itself removed.
pub fn similar_songs(title: &str, artist: &str, lastfm_key: &str, limit: usize) -> SimilarResult {
    let limit = limit.clamp(1, 100);
    let (t1, a1) = (title.to_string(), artist.to_string());
    let h1 = std::thread::spawn(move || similar_deezer(&t1, &a1, limit));
    let (t2, a2, k2) = (title.to_string(), artist.to_string(), lastfm_key.to_string());
    let h2 = std::thread::spawn(move || similar_lastfm(&t2, &a2, &k2, limit));
    let mut songs: Vec<SimilarSong> = vec![];
    let mut log = vec![];
    match h1.join() {
        Ok(Ok(mut v)) => {
            log.push(format!("Deezer: 유사곡 {}개", v.len()));
            songs.append(&mut v);
        }
        Ok(Err(e)) => log.push(format!("Deezer 오류: {e}")),
        Err(_) => log.push("Deezer 내부 오류".into()),
    }
    match h2.join() {
        Ok(Ok(mut v)) => {
            log.push(format!("Last.fm: 유사곡 {}개", v.len()));
            songs.append(&mut v);
        }
        Ok(Err(e)) => log.push(format!("Last.fm: {e}")),
        Err(_) => log.push("Last.fm 내부 오류".into()),
    }
    let seed = format!("{}|{}", norm(artist), norm(title));
    let mut seen = std::collections::HashSet::new();
    songs.retain(|x| {
        let key = format!("{}|{}", norm(&x.artist), norm(&x.title));
        key != seed && !x.title.is_empty() && seen.insert(key)
    });
    songs.sort_by(|a, b| b.match_score.partial_cmp(&a.match_score).unwrap_or(std::cmp::Ordering::Equal));
    songs.truncate(limit);
    SimilarResult { songs, log, history_id: 0 }
}

// ---------------------------------------------------------------- download

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DownloadRequest {
    pub url: String,
    pub meta: Meta,
    pub output_dir: String,
    /// mp3 | flac | m4a | opus | ogg | wav
    pub format: String,
    /// best | 320 | 256 | 192 | 128 (kbps, lossy only)
    pub quality: String,
    /// "{artist} - {title}" style pattern
    pub filename_pattern: String,
    /// Candidate source (youtube/soundcloud/url), for the history DB.
    #[serde(default)]
    pub source: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Progress {
    pub percent: f64,
    pub speed: String,
    pub eta: String,
    pub status: String,
    pub log: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DownloadResult {
    pub path: String,
    pub log: Vec<String>,
}

pub fn sanitize_filename(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '\0' => ' ',
            c if (c as u32) < 32 => ' ',
            c => c,
        })
        .collect();
    let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = collapsed.trim_matches(|c| c == '.' || c == ' ').to_string();
    if trimmed.is_empty() {
        "song".into()
    } else {
        trimmed.chars().take(180).collect()
    }
}

pub fn render_filename(pattern: &str, meta: &Meta) -> String {
    let pat = if pattern.trim().is_empty() { "{artist} - {title}" } else { pattern };
    sanitize_filename(
        &pat.replace("{artist}", &meta.artist)
            .replace("{title}", &meta.title)
            .replace("{album}", &meta.album)
            .replace("{year}", &meta.year)
            .replace("{track}", &meta.track),
    )
}

fn unique_path(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    let first = dir.join(format!("{stem}.{ext}"));
    if !first.exists() {
        return first;
    }
    for n in 2..1000 {
        let p = dir.join(format!("{stem} ({n}).{ext}"));
        if !p.exists() {
            return p;
        }
    }
    first
}

/// Parse one yt-dlp progress line (custom --progress-template).
/// Format: DL|<percent>|<speed>|<eta>
pub fn parse_progress_line(line: &str) -> Option<Progress> {
    let rest = line.trim().strip_prefix("DL|")?;
    let parts: Vec<&str> = rest.split('|').collect();
    if parts.len() < 3 {
        return None;
    }
    let percent: f64 = parts[0].trim().trim_end_matches('%').parse().ok()?;
    Some(Progress {
        percent: percent.clamp(0.0, 100.0),
        speed: parts[1].trim().to_string(),
        eta: parts[2].trim().to_string(),
        status: "다운로드 중".into(),
        log: String::new(),
    })
}

fn kill_child(child: &mut Child) {
    #[cfg(unix)]
    {
        // Kill the whole process group (yt-dlp spawns ffmpeg).
        let pid = child.id() as i32;
        unsafe {
            libc_kill(-pid, 9);
        }
    }
    let _ = child.kill();
    let _ = child.wait();
}

#[cfg(unix)]
unsafe fn libc_kill(pid: i32, sig: i32) {
    extern "C" {
        fn kill(pid: i32, sig: i32) -> i32;
    }
    kill(pid, sig);
}

/// ffmpeg arguments that embed tags (+ cover when the container allows).
pub fn tag_args(input: &Path, cover: Option<&Path>, meta: &Meta, format: &str, output: &Path) -> Vec<String> {
    let mut args: Vec<String> = vec!["-y".into(), "-i".into(), input.to_string_lossy().into()];
    let embed_cover = cover.is_some() && matches!(format, "mp3" | "flac" | "m4a");
    if embed_cover {
        args.push("-i".into());
        args.push(cover.unwrap().to_string_lossy().into());
    }
    args.extend(["-map".into(), "0:a".into()]);
    if embed_cover {
        args.extend(["-map".into(), "1:v".into(), "-c".into(), "copy".into()]);
        if format == "mp3" {
            args.extend([
                "-id3v2_version".into(),
                "3".into(),
                "-metadata:s:v".into(),
                "title=Album cover".into(),
                "-metadata:s:v".into(),
                "comment=Cover (front)".into(),
            ]);
        }
        if format == "flac" || format == "m4a" {
            args.extend(["-disposition:v".into(), "attached_pic".into()]);
        }
    } else {
        args.extend(["-c".into(), "copy".into()]);
    }
    for (key, value) in [
        ("title", &meta.title),
        ("artist", &meta.artist),
        ("album", &meta.album),
        ("album_artist", &meta.album_artist),
        ("date", &meta.year),
        ("genre", &meta.genre),
        ("track", &meta.track),
    ] {
        if !value.trim().is_empty() {
            args.push("-metadata".into());
            args.push(format!("{key}={value}"));
        }
    }
    args.push(output.to_string_lossy().into());
    args
}

fn download_cover(url: &str, dest: &Path) -> Result<(), String> {
    if url.trim().is_empty() {
        return Err("커버 주소 없음".into());
    }
    // http(s) only, never file:// or an internal address, redirects
    // re-checked per hop. The result is embedded in / copied next to
    // the song, so local-file content must never land there.
    curl_download_checked(url, dest, false, true)?;
    let size = std::fs::metadata(dest).map(|m| m.len()).unwrap_or(0);
    if size < 1024 {
        return Err(format!("커버가 너무 작음 ({size}바이트)"));
    }
    if size > 20 * 1024 * 1024 {
        return Err(format!("커버가 너무 큼 ({size}바이트)"));
    }
    // Must actually be an image (JPEG/PNG/WebP/GIF magic), not an
    // error page or some other file the server handed back.
    let head = std::fs::read(dest).unwrap_or_default();
    let is_image = head.starts_with(&[0xFF, 0xD8, 0xFF])
        || head.starts_with(b"\x89PNG\r\n\x1a\n")
        || head.starts_with(b"GIF8")
        || (head.len() > 12 && &head[0..4] == b"RIFF" && &head[8..12] == b"WEBP");
    if !is_image {
        return Err("커버가 이미지 파일이 아닙니다".into());
    }
    Ok(())
}

/// Download one song: yt-dlp (deno JS runtime) -> ffmpeg convert ->
/// external cover + tags embedded with ffmpeg. Progress is reported
/// through the callback; `cancel` kills yt-dlp/ffmpeg process group.
pub fn download_song(
    req: &DownloadRequest,
    cancel: Arc<AtomicBool>,
    mut on_progress: impl FnMut(Progress),
) -> Result<DownloadResult, String> {
    // Some videos only expose formats yt-dlp's default pick rejects
    // ("Requested format is not available"); retry with explicit
    // audio-first selectors before giving up.
    let mut last_err = String::new();
    for selector in [None, Some("bestaudio/best"), Some("best")] {
        match download_song_once(req, cancel.clone(), selector, &mut on_progress) {
            Ok(mut r) => {
                if let Some(sel) = selector {
                    r.log.insert(0, format!("포맷 재시도 성공: -f {sel}"));
                }
                return Ok(r);
            }
            Err(e) => {
                let retryable = e.contains("format is not available")
                    || e.contains("Requested format");
                last_err = e;
                if !retryable || cancel.load(Ordering::SeqCst) {
                    break;
                }
                on_progress(Progress {
                    status: "다른 포맷으로 재시도 중".into(),
                    ..Default::default()
                });
            }
        }
    }
    Err(last_err)
}

fn download_song_once(
    req: &DownloadRequest,
    cancel: Arc<AtomicBool>,
    format_selector: Option<&str>,
    on_progress: &mut dyn FnMut(Progress),
) -> Result<DownloadResult, String> {
    let ytdlp = ytdlp_path()?;
    let ffmpeg = find_tool("ffmpeg")
        .ok_or_else(|| "ffmpeg가 없습니다. 시스템 패키지 ffmpeg를 설치하세요.".to_string())?;
    let song_url = validate_song_url(&req.url)?;
    let format = if req.format.is_empty() { "mp3".to_string() } else { req.format.to_lowercase() };
    if !matches!(format.as_str(), "mp3" | "m4a" | "flac" | "opus" | "ogg" | "wav") {
        return Err(format!("지원하지 않는 형식입니다: {format}"));
    }
    let out_dir = if req.output_dir.trim().is_empty() {
        home_dir().join("Music/OMA-SongDown")
    } else {
        PathBuf::from(&req.output_dir)
    };
    std::fs::create_dir_all(&out_dir).map_err(|e| format!("출력 폴더 생성 실패: {e}"))?;
    let stem = render_filename(&req.filename_pattern, &req.meta);
    let final_path = unique_path(&out_dir, &stem, &format);

    let tmp_dir = std::env::temp_dir().join(format!(
        "oma-songdown-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::create_dir_all(&tmp_dir).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp_dir,
            std::fs::Permissions::from_mode(0o700));
    }
    let cleanup = |dir: &Path| {
        let _ = std::fs::remove_dir_all(dir);
    };

    let mut log: Vec<String> = vec![];
    on_progress(Progress { status: "다운로드 시작".into(), ..Default::default() });

    // 1) yt-dlp download + extract audio (ffmpeg does the conversion).
    let mut args = ytdlp_base_args();
    if let Some(sel) = format_selector {
        args.extend(["-f".into(), sel.to_string()]);
    }
    args.extend([
        "--no-playlist".into(),
        "--newline".into(),
        "--progress-template".into(),
        "download:DL|%(progress._percent_str)s|%(progress._speed_str)s|%(progress._eta_str)s".into(),
        "-x".into(),
        "--audio-format".into(),
        format.clone(),
    ]);
    if matches!(format.as_str(), "mp3" | "m4a" | "opus" | "ogg") {
        let q = match req.quality.as_str() {
            "320" | "256" | "192" | "128" => format!("{}K", req.quality),
            _ => "0".to_string(), // best VBR
        };
        args.extend(["--audio-quality".into(), q]);
    }
    // URL via a 0600 batch file: never an argv option, never visible
    // in the process list with any token it carries.
    let batch_path = tmp_dir.join("urls.txt");
    oma_dm_core::write_atomic_mode(&batch_path,
        format!("{song_url}\n").as_bytes(), true)?;
    args.extend([
        "-o".into(),
        tmp_dir.join("song.%(ext)s").to_string_lossy().into(),
        "--batch-file".into(),
        batch_path.to_string_lossy().into(),
    ]);

    let mut cmd = Command::new(&ytdlp);
    cmd.args(&args).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let mut child = cmd.spawn().map_err(|e| format!("yt-dlp 실행 실패: {e}"))?;
    let stdout = child.stdout.take().ok_or("yt-dlp 출력 없음")?;
    let stderr = child.stderr.take().ok_or("yt-dlp 오류 출력 없음")?;
    let err_handle = std::thread::spawn(move || {
        BufReader::new(stderr)
            .lines()
            .map_while(Result::ok)
            .collect::<Vec<_>>()
    });
    for line in BufReader::new(stdout).lines().map_while(Result::ok) {
        if cancel.load(Ordering::SeqCst) {
            kill_child(&mut child);
            cleanup(&tmp_dir);
            return Err("취소됨".into());
        }
        if let Some(p) = parse_progress_line(&line) {
            on_progress(p);
        } else if !line.trim().is_empty() {
            log.push(line.trim().chars().take(200).collect());
        }
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    let err_lines = err_handle.join().unwrap_or_default();
    if cancel.load(Ordering::SeqCst) {
        cleanup(&tmp_dir);
        return Err("취소됨".into());
    }
    if !status.success() {
        cleanup(&tmp_dir);
        let tail = err_lines
            .iter()
            .rev()
            .find(|l| l.contains("ERROR"))
            .or_else(|| err_lines.last())
            .cloned()
            .unwrap_or_else(|| format!("yt-dlp 종료 코드 {:?}", status.code()));
        return Err(tail.chars().take(300).collect());
    }
    let downloaded = std::fs::read_dir(&tmp_dir)
        .map_err(|e| e.to_string())?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .find(|p| p.extension().map(|x| x.to_string_lossy().to_lowercase() == format).unwrap_or(false))
        .ok_or_else(|| "다운로드된 오디오 파일을 못 찾음".to_string())?;
    log.push(format!("다운로드 완료: {}", downloaded.file_name().unwrap_or_default().to_string_lossy()));

    // 2) External cover.
    on_progress(Progress { percent: 100.0, status: "태그·커버 붙이는 중".into(), ..Default::default() });
    let cover_path = tmp_dir.join("cover.jpg");
    let cover = match download_cover(&req.meta.cover_url, &cover_path) {
        Ok(()) => {
            log.push("커버 받음".into());
            Some(cover_path.as_path())
        }
        Err(e) => {
            log.push(format!("커버 없음: {e}"));
            None
        }
    };
    if cover.is_some() && !matches!(format.as_str(), "mp3" | "flac" | "m4a") {
        // opus/ogg/wav: keep the cover next to the song instead.
        let side = out_dir.join(format!("{stem}.jpg"));
        if std::fs::copy(&cover_path, &side).is_ok() {
            log.push(format!("커버는 파일 옆에 저장: {}", side.display()));
        }
    }

    // 3) ffmpeg tag/cover embed (stream copy, no re-encode).
    let tagged = tmp_dir.join(format!("tagged.{format}"));
    let args = tag_args(&downloaded, cover, &req.meta, &format, &tagged);
    let out = Command::new(&ffmpeg)
        .args(&args)
        .output()
        .map_err(|e| format!("ffmpeg 실행 실패: {e}"))?;
    let produced = if out.status.success() && tagged.exists() {
        log.push("태그·커버 임베드 완료".into());
        tagged
    } else {
        let err = String::from_utf8_lossy(&out.stderr);
        let last = err.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("");
        log.push(format!("태그 임베드 실패, 원본 유지: {}", last.chars().take(160).collect::<String>()));
        downloaded
    };

    // 4) Move into place (copy+remove across filesystems).
    if std::fs::rename(&produced, &final_path).is_err() {
        std::fs::copy(&produced, &final_path).map_err(|e| format!("파일 이동 실패: {e}"))?;
    }
    cleanup(&tmp_dir);
    on_progress(Progress { percent: 100.0, status: "완료".into(), ..Default::default() });
    log.push(format!("저장: {}", final_path.display()));
    Ok(DownloadResult { path: final_path.to_string_lossy().into(), log })
}

// ---------------------------------------------------------------- settings

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Settings {
    pub output_dir: String,
    pub format: String,
    pub quality: String,
    pub concurrency: usize,
    pub filename_pattern: String,
    pub lastfm_key: String,
    pub sources: Vec<String>,
    /// 기존 OMA 앱들과 같은 테마 이름 (themes.css). 기본 카페 카라멜.
    #[serde(default = "default_theme")]
    pub theme: String,
}

fn default_theme() -> String {
    "caramel".into()
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            output_dir: home_dir().join("Music/OMA-SongDown").to_string_lossy().into(),
            format: "mp3".into(),
            quality: "best".into(),
            concurrency: 2,
            filename_pattern: "{artist} - {title}".into(),
            lastfm_key: String::new(),
            sources: vec!["youtube".into(), "soundcloud".into()],
            theme: default_theme(),
        }
    }
}

pub fn settings_path() -> PathBuf {
    home_dir().join(".config/oma-songdown/settings.json")
}

pub fn load_settings() -> Settings {
    oma_dm_core::read_json_file(&settings_path())
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

pub fn save_settings(settings: &Settings) -> Result<(), String> {
    let path = settings_path();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let text = serde_json::to_string_pretty(settings).map_err(|e| e.to_string())?;
    // Atomic + 0600 (the Last.fm key lives here); a crash mid-write
    // must not corrupt the settings.
    oma_dm_core::write_atomic_mode(&path, text.as_bytes(), true)
}

// ---------------------------------------------------------------- similar chain

fn song_key(artist: &str, title: &str) -> String {
    format!("{}|{}", norm(artist), norm(title))
}

/// Merge one chain level into the accumulated list: stamps depth/parent,
/// drops anything already seen (seed included) and duplicates inside the
/// level. Returns how many were added. Pure, so it is unit-testable.
pub fn chain_merge(
    acc: &mut Vec<SimilarSong>,
    seen: &mut std::collections::HashSet<String>,
    level: Vec<SimilarSong>,
    depth: usize,
    parent: &str,
) -> usize {
    let mut added = 0;
    for mut s in level {
        if s.title.trim().is_empty() {
            continue;
        }
        if !seen.insert(song_key(&s.artist, &s.title)) {
            continue;
        }
        s.depth = depth;
        s.parent = parent.to_string();
        acc.push(s);
        added += 1;
    }
    added
}

/// Pick the songs to expand next: highest match first, at most two songs
/// per artist so one artist cannot flood the next level.
pub fn chain_seeds(level: &[SimilarSong], max: usize) -> Vec<SimilarSong> {
    let mut sorted: Vec<SimilarSong> = level.to_vec();
    sorted.sort_by(|a, b| {
        b.match_score
            .partial_cmp(&a.match_score)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut per_artist: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    let mut out = vec![];
    for s in sorted {
        let n = per_artist.entry(norm(&s.artist)).or_insert(0);
        if *n >= 2 {
            continue;
        }
        *n += 1;
        out.push(s);
        if out.len() >= max {
            break;
        }
    }
    out
}

/// Similar songs, then similar to those, up to `depth` levels
/// (1 = plain similar, 2 = similar of similar, 3 = one more hop).
/// Each level expands the top songs of the previous level in parallel,
/// everything is deduped against all earlier levels and the seed, and
/// every song keeps its depth and the parent it was found from.
pub fn similar_chain(
    title: &str,
    artist: &str,
    lastfm_key: &str,
    depth: usize,
    limit: usize,
) -> SimilarResult {
    let depth = depth.clamp(1, 3);
    let limit = limit.clamp(1, 200);
    let mut log: Vec<String> = vec![format!("유사곡 이어찾기: {artist} - {title} ({depth}단계)")];
    let mut seen = std::collections::HashSet::new();
    seen.insert(song_key(artist, title));
    let mut all: Vec<SimilarSong> = vec![];

    let first = similar_songs(title, artist, lastfm_key, 40);
    log.extend(first.log.iter().map(|l| format!("[1단계] {l}")));
    let parent = format!("{artist} - {title}");
    let start = all.len();
    chain_merge(&mut all, &mut seen, first.songs, 1, &parent);
    log.push(format!("[1단계] {}개", all.len() - start));
    let mut level: Vec<SimilarSong> = all.clone();

    for d in 2..=depth {
        if all.len() >= limit {
            break;
        }
        let seeds = chain_seeds(&level, 6);
        if seeds.is_empty() {
            log.push(format!("[{d}단계] 이어갈 곡이 없음"));
            break;
        }
        log.push(format!(
            "[{d}단계] {}곡에서 이어서 찾기: {}",
            seeds.len(),
            seeds
                .iter()
                .map(|s| format!("{} - {}", s.artist, s.title))
                .collect::<Vec<_>>()
                .join(", ")
        ));
        let handles: Vec<_> = seeds
            .into_iter()
            .map(|seed| {
                let key = lastfm_key.to_string();
                std::thread::spawn(move || {
                    let r = similar_songs(&seed.title, &seed.artist, &key, 25);
                    (seed, r)
                })
            })
            .collect();
        let mut next_level: Vec<SimilarSong> = vec![];
        for h in handles {
            if let Ok((seed, r)) = h.join() {
                let parent = format!("{} - {}", seed.artist, seed.title);
                let before = next_level.len();
                // Merge into a scratch list first so the level can be
                // ranked before it joins the accumulated result.
                let mut scratch: Vec<SimilarSong> = vec![];
                chain_merge(&mut scratch, &mut seen, r.songs, d, &parent);
                next_level.append(&mut scratch);
                log.push(format!(
                    "[{d}단계] {parent} → {}개",
                    next_level.len() - before
                ));
            }
        }
        next_level.sort_by(|a, b| {
            b.match_score
                .partial_cmp(&a.match_score)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        log.push(format!("[{d}단계] 합계 {}개", next_level.len()));
        level = next_level.clone();
        all.append(&mut next_level);
    }
    all.truncate(limit);
    SimilarResult { songs: all, log, history_id: 0 }
}

// ---------------------------------------------------------------- history DB
//
// Every search and its result is stored in SQLite:
//   searches          one row per lookup (candidates / meta / similar /
//                     similar_chain) with the exact inputs and the log
//   candidates        every candidate row of a candidate search
//   meta_results      every external source's tag candidates + the merge
//   similar_results   every similar song, with chain depth and parent
//   downloads         every download attempt and how it ended
// Default location ~/.local/share/oma-songdown/history.db
// (OMA_SONGDOWN_DB overrides it, used by tests).

pub fn history_path() -> PathBuf {
    if let Ok(p) = std::env::var("OMA_SONGDOWN_DB") {
        if !p.trim().is_empty() {
            return PathBuf::from(p);
        }
    }
    home_dir().join(".local/share/oma-songdown/history.db")
}

fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub fn open_history_at(path: &Path) -> Result<rusqlite::Connection, String> {
    if let Some(dir) = path.parent() {
        if !dir.as_os_str().is_empty() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
    }
    let conn = rusqlite::Connection::open(path).map_err(|e| e.to_string())?;
    conn.execute_batch(
        "PRAGMA journal_mode=WAL;
         PRAGMA foreign_keys=ON;
         CREATE TABLE IF NOT EXISTS searches(
           id INTEGER PRIMARY KEY,
           created_at INTEGER NOT NULL,
           kind TEXT NOT NULL,
           title TEXT NOT NULL DEFAULT '',
           artist TEXT NOT NULL DEFAULT '',
           extra TEXT NOT NULL DEFAULT '',
           sources TEXT NOT NULL DEFAULT '',
           depth INTEGER NOT NULL DEFAULT 0,
           result_count INTEGER NOT NULL DEFAULT 0,
           log_json TEXT NOT NULL DEFAULT '[]'
         );
         CREATE INDEX IF NOT EXISTS idx_searches_created ON searches(created_at DESC);
         CREATE INDEX IF NOT EXISTS idx_searches_kind ON searches(kind);
         CREATE TABLE IF NOT EXISTS candidates(
           id INTEGER PRIMARY KEY,
           search_id INTEGER NOT NULL REFERENCES searches(id) ON DELETE CASCADE,
           rank INTEGER NOT NULL,
           source TEXT NOT NULL DEFAULT '',
           cand_id TEXT NOT NULL DEFAULT '',
           title TEXT NOT NULL DEFAULT '',
           uploader TEXT NOT NULL DEFAULT '',
           duration REAL NOT NULL DEFAULT 0,
           url TEXT NOT NULL DEFAULT '',
           thumbnail TEXT NOT NULL DEFAULT '',
           view_count INTEGER NOT NULL DEFAULT 0,
           score INTEGER NOT NULL DEFAULT 0
         );
         CREATE INDEX IF NOT EXISTS idx_candidates_search ON candidates(search_id);
         CREATE TABLE IF NOT EXISTS meta_results(
           id INTEGER PRIMARY KEY,
           search_id INTEGER NOT NULL REFERENCES searches(id) ON DELETE CASCADE,
           source TEXT NOT NULL DEFAULT '',
           is_merged INTEGER NOT NULL DEFAULT 0,
           title TEXT NOT NULL DEFAULT '',
           artist TEXT NOT NULL DEFAULT '',
           album TEXT NOT NULL DEFAULT '',
           album_artist TEXT NOT NULL DEFAULT '',
           year TEXT NOT NULL DEFAULT '',
           genre TEXT NOT NULL DEFAULT '',
           track TEXT NOT NULL DEFAULT '',
           cover_url TEXT NOT NULL DEFAULT '',
           duration REAL NOT NULL DEFAULT 0
         );
         CREATE INDEX IF NOT EXISTS idx_meta_search ON meta_results(search_id);
         CREATE TABLE IF NOT EXISTS similar_results(
           id INTEGER PRIMARY KEY,
           search_id INTEGER NOT NULL REFERENCES searches(id) ON DELETE CASCADE,
           rank INTEGER NOT NULL,
           title TEXT NOT NULL DEFAULT '',
           artist TEXT NOT NULL DEFAULT '',
           album TEXT NOT NULL DEFAULT '',
           cover_url TEXT NOT NULL DEFAULT '',
           duration REAL NOT NULL DEFAULT 0,
           reason TEXT NOT NULL DEFAULT '',
           match_score REAL NOT NULL DEFAULT 0,
           depth INTEGER NOT NULL DEFAULT 1,
           parent TEXT NOT NULL DEFAULT ''
         );
         CREATE INDEX IF NOT EXISTS idx_similar_search ON similar_results(search_id);
         CREATE TABLE IF NOT EXISTS downloads(
           id INTEGER PRIMARY KEY,
           created_at INTEGER NOT NULL,
           finished_at INTEGER NOT NULL DEFAULT 0,
           title TEXT NOT NULL DEFAULT '',
           artist TEXT NOT NULL DEFAULT '',
           album TEXT NOT NULL DEFAULT '',
           url TEXT NOT NULL DEFAULT '',
           source TEXT NOT NULL DEFAULT '',
           format TEXT NOT NULL DEFAULT '',
           quality TEXT NOT NULL DEFAULT '',
           output_path TEXT NOT NULL DEFAULT '',
           status TEXT NOT NULL DEFAULT '진행 중',
           error TEXT NOT NULL DEFAULT '',
           meta_json TEXT NOT NULL DEFAULT '{}',
           log_json TEXT NOT NULL DEFAULT '[]'
         );
         CREATE INDEX IF NOT EXISTS idx_downloads_created ON downloads(created_at DESC);",
    )
    .map_err(|e| e.to_string())?;
    Ok(conn)
}

pub fn open_history() -> Result<rusqlite::Connection, String> {
    open_history_at(&history_path())
}

fn insert_search(
    conn: &rusqlite::Connection,
    kind: &str,
    title: &str,
    artist: &str,
    extra: &str,
    sources: &str,
    depth: usize,
    result_count: usize,
    log: &[String],
) -> Result<i64, String> {
    conn.execute(
        "INSERT INTO searches(created_at,kind,title,artist,extra,sources,depth,result_count,log_json)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)",
        rusqlite::params![
            now_unix(),
            kind,
            title,
            artist,
            extra,
            sources,
            depth as i64,
            result_count as i64,
            serde_json::to_string(log).unwrap_or_else(|_| "[]".into())
        ],
    )
    .map_err(|e| e.to_string())?;
    Ok(conn.last_insert_rowid())
}

/// Store a candidate search: inputs, log and every candidate row.
pub fn record_search_candidates(
    conn: &mut rusqlite::Connection,
    title: &str,
    artist: &str,
    extra: &str,
    sources: &[String],
    result: &SearchResult,
) -> Result<i64, String> {
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    let id = insert_search(
        &tx,
        "candidates",
        title,
        artist,
        extra,
        &sources.join(","),
        0,
        result.candidates.len(),
        &result.log,
    )?;
    {
        let mut stmt = tx
            .prepare(
                "INSERT INTO candidates(search_id,rank,source,cand_id,title,uploader,duration,url,thumbnail,view_count,score)
                 VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
            )
            .map_err(|e| e.to_string())?;
        for (i, c) in result.candidates.iter().enumerate() {
            stmt.execute(rusqlite::params![
                id,
                i as i64,
                c.source,
                c.id,
                c.title,
                c.uploader,
                c.duration,
                c.url,
                c.thumbnail,
                c.view_count,
                c.score
            ])
            .map_err(|e| e.to_string())?;
        }
    }
    tx.commit().map_err(|e| e.to_string())?;
    Ok(id)
}

/// Store a tag/cover lookup: inputs, log, every source's candidates and
/// the merged result (is_merged=1).
pub fn record_meta(
    conn: &mut rusqlite::Connection,
    title: &str,
    artist: &str,
    result: &MetaResult,
) -> Result<i64, String> {
    let total: usize = result.per_source.iter().map(|(_, v)| v.len()).sum();
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    let id = insert_search(&tx, "meta", title, artist, "", "", 0, total, &result.log)?;
    {
        let mut stmt = tx
            .prepare(
                "INSERT INTO meta_results(search_id,source,is_merged,title,artist,album,album_artist,year,genre,track,cover_url,duration)
                 VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
            )
            .map_err(|e| e.to_string())?;
        for (source, cands) in &result.per_source {
            for m in cands {
                stmt.execute(rusqlite::params![
                    id, source, 0, m.title, m.artist, m.album, m.album_artist, m.year,
                    m.genre, m.track, m.cover_url, m.duration
                ])
                .map_err(|e| e.to_string())?;
            }
        }
        let m = &result.meta;
        stmt.execute(rusqlite::params![
            id, m.source, 1, m.title, m.artist, m.album, m.album_artist, m.year, m.genre,
            m.track, m.cover_url, m.duration
        ])
        .map_err(|e| e.to_string())?;
    }
    tx.commit().map_err(|e| e.to_string())?;
    Ok(id)
}

/// Store a similar-song lookup (depth 1) or chain (depth 2-3): inputs,
/// log and every song with its depth and parent.
pub fn record_similar(
    conn: &mut rusqlite::Connection,
    title: &str,
    artist: &str,
    depth: usize,
    result: &SimilarResult,
) -> Result<i64, String> {
    let kind = if depth > 1 { "similar_chain" } else { "similar" };
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    let id = insert_search(
        &tx,
        kind,
        title,
        artist,
        "",
        "",
        depth,
        result.songs.len(),
        &result.log,
    )?;
    {
        let mut stmt = tx
            .prepare(
                "INSERT INTO similar_results(search_id,rank,title,artist,album,cover_url,duration,reason,match_score,depth,parent)
                 VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
            )
            .map_err(|e| e.to_string())?;
        for (i, s) in result.songs.iter().enumerate() {
            stmt.execute(rusqlite::params![
                id,
                i as i64,
                s.title,
                s.artist,
                s.album,
                s.cover_url,
                s.duration,
                s.reason,
                s.match_score,
                if s.depth == 0 { 1 } else { s.depth } as i64,
                s.parent
            ])
            .map_err(|e| e.to_string())?;
        }
    }
    tx.commit().map_err(|e| e.to_string())?;
    Ok(id)
}

/// Insert a download row when it starts; finish it with the outcome.
pub fn record_download_start(
    conn: &rusqlite::Connection,
    req: &DownloadRequest,
) -> Result<i64, String> {
    conn.execute(
        "INSERT INTO downloads(created_at,title,artist,album,url,source,format,quality,status,meta_json)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,'진행 중',?9)",
        rusqlite::params![
            now_unix(),
            req.meta.title,
            req.meta.artist,
            req.meta.album,
            req.url,
            req.source,
            req.format,
            req.quality,
            serde_json::to_string(&req.meta).unwrap_or_else(|_| "{}".into())
        ],
    )
    .map_err(|e| e.to_string())?;
    Ok(conn.last_insert_rowid())
}

pub fn record_download_finish(
    conn: &rusqlite::Connection,
    id: i64,
    status: &str,
    output_path: &str,
    error: &str,
    log: &[String],
) -> Result<(), String> {
    conn.execute(
        "UPDATE downloads SET finished_at=?1,status=?2,output_path=?3,error=?4,log_json=?5 WHERE id=?6",
        rusqlite::params![
            now_unix(),
            status,
            output_path,
            error,
            serde_json::to_string(log).unwrap_or_else(|_| "[]".into()),
            id
        ],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub id: i64,
    pub created_at: i64,
    /// candidates | meta | similar | similar_chain | download
    pub kind: String,
    pub title: String,
    pub artist: String,
    pub extra: String,
    pub sources: String,
    pub depth: i64,
    pub result_count: i64,
    /// Download status / output path summary (download rows only).
    pub status: String,
    pub output_path: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HistoryDetail {
    pub entry: HistoryEntry,
    pub log: Vec<String>,
    pub candidates: Vec<Candidate>,
    pub metas: Vec<Meta>,
    pub merged: Option<Meta>,
    pub similars: Vec<SimilarSong>,
    pub download_url: String,
    pub download_meta: Option<Meta>,
    pub download_error: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HistoryStats {
    pub searches: i64,
    pub candidates: i64,
    pub meta_results: i64,
    pub similar_results: i64,
    pub downloads: i64,
    pub downloads_ok: i64,
    pub db_path: String,
}

/// Unified history list: searches and downloads together, newest first.
/// `kind` empty = all; `query` matches title/artist/extra.
pub fn history_list(
    conn: &rusqlite::Connection,
    kind: &str,
    query: &str,
    limit: usize,
) -> Result<Vec<HistoryEntry>, String> {
    let limit = limit.clamp(1, 1000) as i64;
    let like = format!("%{}%", query.trim());
    let mut out: Vec<HistoryEntry> = vec![];
    if kind.is_empty() || kind != "download" {
        let mut stmt = conn
            .prepare(
                "SELECT id,created_at,kind,title,artist,extra,sources,depth,result_count
                 FROM searches
                 WHERE (?1='' OR kind=?1)
                   AND (?2='%%' OR title LIKE ?2 OR artist LIKE ?2 OR extra LIKE ?2)
                 ORDER BY id DESC LIMIT ?3",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(rusqlite::params![kind, like, limit], |r| {
                Ok(HistoryEntry {
                    id: r.get(0)?,
                    created_at: r.get(1)?,
                    kind: r.get(2)?,
                    title: r.get(3)?,
                    artist: r.get(4)?,
                    extra: r.get(5)?,
                    sources: r.get(6)?,
                    depth: r.get(7)?,
                    result_count: r.get(8)?,
                    status: String::new(),
                    output_path: String::new(),
                })
            })
            .map_err(|e| e.to_string())?;
        for row in rows {
            out.push(row.map_err(|e| e.to_string())?);
        }
    }
    if kind.is_empty() || kind == "download" {
        let mut stmt = conn
            .prepare(
                "SELECT id,created_at,title,artist,status,output_path,source
                 FROM downloads
                 WHERE (?1='%%' OR title LIKE ?1 OR artist LIKE ?1 OR album LIKE ?1)
                 ORDER BY id DESC LIMIT ?2",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(rusqlite::params![like, limit], |r| {
                Ok(HistoryEntry {
                    id: r.get(0)?,
                    created_at: r.get(1)?,
                    kind: "download".into(),
                    title: r.get(2)?,
                    artist: r.get(3)?,
                    extra: String::new(),
                    sources: r.get(6)?,
                    depth: 0,
                    result_count: 0,
                    status: r.get(4)?,
                    output_path: r.get(5)?,
                })
            })
            .map_err(|e| e.to_string())?;
        for row in rows {
            out.push(row.map_err(|e| e.to_string())?);
        }
    }
    out.sort_by(|a, b| b.created_at.cmp(&a.created_at).then(b.id.cmp(&a.id)));
    out.truncate(limit as usize);
    Ok(out)
}

pub fn history_detail(
    conn: &rusqlite::Connection,
    kind: &str,
    id: i64,
) -> Result<HistoryDetail, String> {
    if kind == "download" {
        let mut stmt = conn
            .prepare(
                "SELECT id,created_at,title,artist,album,url,source,format,status,output_path,error,meta_json,log_json
                 FROM downloads WHERE id=?1",
            )
            .map_err(|e| e.to_string())?;
        let detail = stmt
            .query_row(rusqlite::params![id], |r| {
                let meta_json: String = r.get(11)?;
                let log_json: String = r.get(12)?;
                Ok(HistoryDetail {
                    entry: HistoryEntry {
                        id: r.get(0)?,
                        created_at: r.get(1)?,
                        kind: "download".into(),
                        title: r.get(2)?,
                        artist: r.get(3)?,
                        extra: r.get(4)?,
                        sources: r.get(6)?,
                        depth: 0,
                        result_count: 0,
                        status: r.get(8)?,
                        output_path: r.get(9)?,
                    },
                    log: serde_json::from_str(&log_json).unwrap_or_default(),
                    download_url: r.get(5)?,
                    download_meta: serde_json::from_str(&meta_json).ok(),
                    download_error: r.get(10)?,
                    ..Default::default()
                })
            })
            .map_err(|e| format!("기록 없음: {e}"))?;
        return Ok(detail);
    }
    let mut stmt = conn
        .prepare(
            "SELECT id,created_at,kind,title,artist,extra,sources,depth,result_count,log_json
             FROM searches WHERE id=?1",
        )
        .map_err(|e| e.to_string())?;
    let (entry, log) = stmt
        .query_row(rusqlite::params![id], |r| {
            let log_json: String = r.get(9)?;
            Ok((
                HistoryEntry {
                    id: r.get(0)?,
                    created_at: r.get(1)?,
                    kind: r.get(2)?,
                    title: r.get(3)?,
                    artist: r.get(4)?,
                    extra: r.get(5)?,
                    sources: r.get(6)?,
                    depth: r.get(7)?,
                    result_count: r.get(8)?,
                    status: String::new(),
                    output_path: String::new(),
                },
                serde_json::from_str::<Vec<String>>(&log_json).unwrap_or_default(),
            ))
        })
        .map_err(|e| format!("기록 없음: {e}"))?;

    let mut candidates = vec![];
    {
        let mut stmt = conn
            .prepare(
                "SELECT source,cand_id,title,uploader,duration,url,thumbnail,view_count,score
                 FROM candidates WHERE search_id=?1 ORDER BY rank",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(rusqlite::params![id], |r| {
                Ok(Candidate {
                    source: r.get(0)?,
                    id: r.get(1)?,
                    title: r.get(2)?,
                    uploader: r.get(3)?,
                    duration: r.get(4)?,
                    url: r.get(5)?,
                    thumbnail: r.get(6)?,
                    view_count: r.get(7)?,
                    score: r.get(8)?,
                })
            })
            .map_err(|e| e.to_string())?;
        for row in rows {
            candidates.push(row.map_err(|e| e.to_string())?);
        }
    }
    let mut metas = vec![];
    let mut merged = None;
    {
        let mut stmt = conn
            .prepare(
                "SELECT source,is_merged,title,artist,album,album_artist,year,genre,track,cover_url,duration
                 FROM meta_results WHERE search_id=?1 ORDER BY is_merged, id",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(rusqlite::params![id], |r| {
                let is_merged: i64 = r.get(1)?;
                Ok((
                    is_merged,
                    Meta {
                        source: r.get(0)?,
                        title: r.get(2)?,
                        artist: r.get(3)?,
                        album: r.get(4)?,
                        album_artist: r.get(5)?,
                        year: r.get(6)?,
                        genre: r.get(7)?,
                        track: r.get(8)?,
                        cover_url: r.get(9)?,
                        duration: r.get(10)?,
                    },
                ))
            })
            .map_err(|e| e.to_string())?;
        for row in rows {
            let (is_merged, m) = row.map_err(|e| e.to_string())?;
            if is_merged != 0 {
                merged = Some(m);
            } else {
                metas.push(m);
            }
        }
    }
    let mut similars = vec![];
    {
        let mut stmt = conn
            .prepare(
                "SELECT title,artist,album,cover_url,duration,reason,match_score,depth,parent
                 FROM similar_results WHERE search_id=?1 ORDER BY rank",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(rusqlite::params![id], |r| {
                Ok(SimilarSong {
                    title: r.get(0)?,
                    artist: r.get(1)?,
                    album: r.get(2)?,
                    cover_url: r.get(3)?,
                    duration: r.get(4)?,
                    reason: r.get(5)?,
                    match_score: r.get(6)?,
                    depth: r.get::<_, i64>(7)? as usize,
                    parent: r.get(8)?,
                })
            })
            .map_err(|e| e.to_string())?;
        for row in rows {
            similars.push(row.map_err(|e| e.to_string())?);
        }
    }
    Ok(HistoryDetail {
        entry,
        log,
        candidates,
        metas,
        merged,
        similars,
        download_url: String::new(),
        download_meta: None,
        download_error: String::new(),
    })
}

pub fn history_delete(conn: &rusqlite::Connection, kind: &str, id: i64) -> Result<(), String> {
    let table = if kind == "download" { "downloads" } else { "searches" };
    conn.execute(&format!("DELETE FROM {table} WHERE id=?1"), rusqlite::params![id])
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn history_clear(conn: &rusqlite::Connection) -> Result<(), String> {
    conn.execute_batch("DELETE FROM searches; DELETE FROM downloads;")
        .map_err(|e| e.to_string())
}

pub fn history_stats(conn: &rusqlite::Connection) -> Result<HistoryStats, String> {
    let count = |sql: &str| -> Result<i64, String> {
        conn.query_row(sql, [], |r| r.get(0)).map_err(|e| e.to_string())
    };
    Ok(HistoryStats {
        searches: count("SELECT COUNT(*) FROM searches")?,
        candidates: count("SELECT COUNT(*) FROM candidates")?,
        meta_results: count("SELECT COUNT(*) FROM meta_results")?,
        similar_results: count("SELECT COUNT(*) FROM similar_results")?,
        downloads: count("SELECT COUNT(*) FROM downloads")?,
        downloads_ok: count("SELECT COUNT(*) FROM downloads WHERE status='완료'")?,
        db_path: history_path().to_string_lossy().into(),
    })
}

// ---------------------------------------------------------------- playback check

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FileProbe {
    pub path: String,
    pub exists: bool,
    pub size_bytes: u64,
    pub duration: f64,
    pub format: String,
    pub codec: String,
    pub bitrate: i64,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub genre: String,
    pub year: String,
    pub has_cover: bool,
}

/// Inspect a downloaded file with ffprobe so the UI can show, next to the
/// in-app player, whether the download really landed: size, duration,
/// codec, embedded tags and cover.
pub fn probe_file(path: &str) -> FileProbe {
    let p = Path::new(path);
    let mut out = FileProbe {
        path: path.to_string(),
        exists: p.is_file(),
        size_bytes: std::fs::metadata(p).map(|m| m.len()).unwrap_or(0),
        ..Default::default()
    };
    if !out.exists {
        return out;
    }
    let ffprobe = find_tool("ffprobe").unwrap_or_else(|| PathBuf::from("ffprobe"));
    let p = std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let output = Command::new(&ffprobe)
        .args([
            "-v", "quiet",
            "-print_format", "json",
            "-show_format",
            "-show_streams",
        ])
        .arg(&p)
        .output();
    if let Ok(o) = output {
        if let Ok(v) = serde_json::from_str::<Value>(&String::from_utf8_lossy(&o.stdout)) {
            let fmt = &v["format"];
            out.duration = s(fmt, "duration").parse().unwrap_or(0.0);
            out.format = s(fmt, "format_name");
            out.bitrate = s(fmt, "bit_rate").parse().unwrap_or(0);
            let tags = &fmt["tags"];
            let tag = |keys: &[&str]| -> String {
                for k in keys {
                    let val = s(tags, k);
                    if !val.is_empty() {
                        return val;
                    }
                }
                String::new()
            };
            out.title = tag(&["title", "TITLE"]);
            out.artist = tag(&["artist", "ARTIST"]);
            out.album = tag(&["album", "ALBUM"]);
            out.genre = tag(&["genre", "GENRE"]);
            out.year = tag(&["date", "DATE", "year"]);
            if let Some(streams) = v["streams"].as_array() {
                for st in streams {
                    match s(st, "codec_type").as_str() {
                        "audio" if out.codec.is_empty() => out.codec = s(st, "codec_name"),
                        "video" => {
                            if st["disposition"]["attached_pic"].as_i64() == Some(1)
                                || matches!(s(st, "codec_name").as_str(), "mjpeg" | "png")
                            {
                                out.has_cover = true;
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
    }
    out
}
