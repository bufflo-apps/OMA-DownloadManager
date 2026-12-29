
mod song;
use oma_dm_core::{curl_config_line, extract_links, host_of,
                  read_json_file, write_atomic_mode, aria2_completed_ranges,
                  mask_secrets, netscape_cookie_file, sample_ranges, url_is_private,
                  version_cmp};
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
    if cmd.contains('/') { return Path::new(cmd).is_file(); }
    std::env::var_os("PATH").map(|paths| std::env::split_paths(&paths)
        .any(|d| d.join(cmd).is_file())).unwrap_or(false)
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
    // Copy fetched by the in-app "aria2 받기" button (distro package
    // extracted under the user data dir, no sudo). The wrapper sets
    // LD_LIBRARY_PATH for the extracted dependency libraries.
    let fetched = aria2_tools_dir().join("aria2c");
    if fetched.is_file() { return Some(fetched); }
    None
}
fn aria2_tools_dir() -> PathBuf { data_dir().join("tools") }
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
    let masked: Vec<String> = lines.iter().map(|l| mask_secrets(l)).collect();
    let lines: Vec<&str> = masked.iter().map(|x| x.as_str()).collect();
    let tail = lines.iter().rev().take(2).rev()
        .map(|l| if l.chars().count() > 220 { l.chars().take(220).collect::<String>() } else { l.to_string() })
        .collect::<Vec<_>>().join(" / ");
    tail
}


/* ===== v18: atomic/private file writes, secret handling, safe fetch ===== */

fn write_private_atomic(path: &Path, contents: &str) -> Result<(), String> {
    write_atomic_mode(path, contents.as_bytes(), true)
}

fn secrets_dir() -> PathBuf { config_dir().join("secrets") }
/// Per-job secret/config file (curl/aria2/yt-dlp config, cookie file,
/// URL list). Mode 0600 in a 0700 dir, named by job id so cleanup is
/// a prefix sweep. Secrets go here, never in process arguments.
fn write_secret_file(name: &str, contents: &str) -> Result<PathBuf, String> {
    let path = secrets_dir().join(name);
    write_private_atomic(&path, contents)?;
    Ok(path)
}
fn cleanup_job_secrets(id: &str) {
    if let Ok(entries) = std::fs::read_dir(secrets_dir()) {
        for e in entries.flatten() {
            if e.file_name().to_string_lossy().starts_with(&format!("{}-", id)) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
}
fn sweep_secret_files() {
    // Leftovers from a crashed run may hold cookies/tokens; drop them.
    if let Ok(entries) = std::fs::read_dir(secrets_dir()) {
        for e in entries.flatten() {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

#[allow(dead_code)]
struct CurlOutput {
    success: bool,
    code: i32,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
}
/// Run curl with its configuration (URL, proxy, headers, POST data)
/// fed on stdin via `-K -`, so tokens/cookies/passwords never appear
/// in the argument list. `args` must contain only non-secret options
/// (file paths are fine).
fn run_curl(config: &str, args: &[&str]) -> Result<CurlOutput, String> {
    let mut cmd = Command::new("curl");
    cmd.args(["-K", "-"]).args(args)
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| format!("curl failed to start: {}", e))?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(config.as_bytes());
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    Ok(CurlOutput {
        success: out.status.success(),
        code: out.status.code().unwrap_or(-1),
        stdout: out.stdout,
        stderr: out.stderr,
    })
}

/// Temporary domain-scoped cookie file for one fetch; caller deletes.
fn temp_cookie_file(tag: &str, url: &str, cookie: &str) -> Option<PathBuf> {
    if cookie.trim().is_empty() {
        return None;
    }
    let secure = url.to_lowercase().starts_with("https://");
    let content = netscape_cookie_file(&host_of(url), cookie, secure);
    write_secret_file(&format!("fetch-{}-{}.cookies", tag, new_id()), &content).ok()
}

struct FetchResult {
    status: u32,
    headers: String, // last header block, lowercased keys kept as-is
    body: Vec<u8>,
    final_url: String,
}
#[derive(Default)]
struct FetchOpts<'a> {
    head: bool,
    range: Option<(u64, u64)>, // inclusive-exclusive
    max_bytes: u64,
    timeout_secs: u64,
    referer: &'a str,
    user_agent: &'a str,
    cookie: &'a str,
    post_data: Option<&'a str>,
    follow: bool,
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
/// Fetch one http(s) URL following redirects MANUALLY (max 10 hops):
/// every hop is SSRF-checked when the guard is on, the cookie file is
/// domain-scoped so cookies never cross to another host, and the
/// referer is dropped when the host changes. All secrets travel via
/// the stdin curl config / cookie file, never argv.
fn curl_fetch(url: &str, adv: &Advanced, opts: &FetchOpts) -> Result<FetchResult, String> {
    let cookie_file = temp_cookie_file("fetch", url, opts.cookie);
    let result = curl_fetch_inner(url, adv, opts, cookie_file.as_deref());
    if let Some(p) = &cookie_file {
        let _ = std::fs::remove_file(p);
    }
    result
}
fn curl_fetch_inner(url: &str, adv: &Advanced, opts: &FetchOpts,
                    cookie_file: Option<&Path>) -> Result<FetchResult, String> {
    let mut current = url.to_string();
    let original_host = host_of(url);
    for hop in 0..=10 {
        if adv.block_private && url_is_private(&current) {
            return Err(format!(
                "SSRF: private/internal address blocked by SSRF option: {}",
                mask_secrets(&current)));
        }
        let mut config = String::new();
        config.push_str(&curl_config_line("url", &current));
        if !adv.proxy.is_empty() {
            config.push_str(&curl_config_line("proxy", &adv.proxy));
        }
        let ua = if opts.user_agent.is_empty() { UA } else { opts.user_agent };
        if ua != "-" {
            config.push_str(&curl_config_line("user-agent", ua));
        }
        if !opts.referer.is_empty() && host_of(&current) == original_host {
            config.push_str(&curl_config_line("referer", opts.referer));
        }
        if hop == 0 {
            if let Some(data) = opts.post_data {
                config.push_str(&curl_config_line("data", data));
                config.push_str(&curl_config_line("header", "Content-Type: application/json"));
                config.push_str("request = \"POST\"\n");
            }
        }
        let body_path = secrets_dir().join(format!("fetch-body-{}", new_id()));
        let body_s = body_path.to_string_lossy().to_string();
        let timeout = if opts.timeout_secs == 0 { 20 } else { opts.timeout_secs };
        let timeout_s = timeout.to_string();
        let mut args: Vec<&str> = vec!["-sS", "--connect-timeout", "10",
                                       "--max-time", &timeout_s,
                                       "--proto", "=http,https",
                                       "--proto-redir", "=http,https"];
        let range_s;
        if opts.head {
            args.push("--head");
        } else {
            args.extend(["-D", "-", "-o", &body_s]);
        }
        if let Some((start, end)) = opts.range {
            range_s = format!("{}-{}", start, end.saturating_sub(1));
            args.extend(["-r", &range_s]);
        }
        let max_s;
        if opts.max_bytes > 0 && !opts.head {
            max_s = opts.max_bytes.to_string();
            args.extend(["--max-filesize", &max_s]);
        }
        let cookie_s;
        if let Some(p) = cookie_file {
            cookie_s = p.to_string_lossy().to_string();
            args.extend(["-b", &cookie_s]);
        }
        let out = run_curl(&config, &args);
        let body = if opts.head {
            Vec::new()
        } else {
            let b = std::fs::read(&body_path).unwrap_or_default();
            let _ = std::fs::remove_file(&body_path);
            b
        };
        let out = out?;
        let header_text = String::from_utf8_lossy(&out.stdout).to_string();
        // Last header block wins (proxy CONNECT blocks come first).
        let last_block = header_text.rsplit("\r\n\r\n")
            .find(|b| b.to_lowercase().starts_with("http/"))
            .unwrap_or("")
            .to_string();
        let status: u32 = last_block.split_whitespace().nth(1)
            .and_then(|c| c.parse().ok()).unwrap_or(0);
        if status == 0 {
            let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
            return Err(if err.is_empty() {
                format!("curl exit {}", out.code)
            } else {
                mask_secrets(&err)
            });
        }
        if opts.follow && (300..400).contains(&status) {
            let location = header_value(&last_block, "location");
            if !location.is_empty() {
                if hop == 10 {
                    return Err("too many redirects".into());
                }
                current = resolve_redirect(&current, &location);
                if validate_url(&current, "video").is_err() {
                    return Err(format!("redirect to unsupported URL: {}",
                                       mask_secrets(&current)));
                }
                continue;
            }
        }
        return Ok(FetchResult { status, headers: last_block, body,
                                final_url: current });
    }
    Err("too many redirects".into())
}
/// SSRF guard for a download URL before any network traffic: literal/
/// resolved host check plus a redirect-chain probe (range request,
/// cookies domain-scoped) when the guard is on. Probe failures other
/// than an SSRF hit do not block the download itself.
fn ssrf_preflight(url: &str, adv: &Advanced, referer: &str,
                  user_agent: &str, cookie: &str) -> Result<(), String> {
    if !adv.block_private || is_magnet(url) || is_local_torrent(url) {
        return Ok(());
    }
    if url_is_private(url) {
        return Err("Private/internal address blocked by SSRF option.".into());
    }
    let lower = url.to_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        let opts = FetchOpts { range: Some((0, 1)), timeout_secs: 12,
                               referer, user_agent, cookie, follow: true,
                               ..Default::default() };
        if let Err(e) = curl_fetch(url, adv, &opts) {
            if e.starts_with("SSRF:") {
                return Err(e);
            }
        }
    }
    Ok(())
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

/// Fetch aria2 without sudo: download the distro package (apt verifies
/// the signed repository hashes) plus any missing dependency packages,
/// extract them under ~/.local/share/oma-downloadmanager/tools, and use
/// that copy. aria2 is GPL-2.0-or-later; the package copyright file is
/// kept next to the binary. On failure the caller keeps the curl
/// single-connection fallback for ordinary files.
#[tauri::command]
async fn install_aria2() -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(install_aria2_blocking)
        .await.map_err(|e| e.to_string())?
}
fn run_capture(cmd: &str, args: &[&str], dir: Option<&Path>) -> Result<String, String> {
    let mut c = Command::new(cmd);
    c.args(args);
    if let Some(d) = dir { c.current_dir(d); }
    let out = c.output().map_err(|e| format!("{} 실행 실패: {}", cmd, e))?;
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout),
                       String::from_utf8_lossy(&out.stderr));
    if out.status.success() { Ok(text) }
    else { Err(format!("{} 실패: {}", cmd,
        text.lines().rev().take(3).collect::<Vec<_>>().join(" / "))) }
}
fn install_aria2_blocking() -> Result<String, String> {
    if let Some(p) = aria2c_path() {
        let v = run_capture(&p.to_string_lossy(), &["--version"], None)
            .unwrap_or_default();
        return Ok(format!("aria2 이미 있음: {}",
            v.lines().next().unwrap_or("aria2c")));
    }
    let tools = aria2_tools_dir();
    let staging = tools.join("aria2-staging");
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(&staging).map_err(|e| e.to_string())?;
    let result = install_aria2_inner(&tools, &staging);
    let _ = std::fs::remove_dir_all(&staging);
    result
}
fn install_aria2_inner(tools: &Path, staging: &Path) -> Result<String, String> {
    let source: String;
    if which("apt-get") && which("dpkg-deb") {
        // Dependency closure, minus packages already installed.
        let deps = run_capture("apt-cache", &["depends", "--recurse",
            "--no-recommends", "--no-suggests", "--no-conflicts",
            "--no-breaks", "--no-replaces", "--no-enhances", "aria2"], None)?;
        let mut pkgs: Vec<String> = Vec::new();
        for line in deps.lines() {
            let name = line.trim();
            if name.is_empty() || name.contains(char::is_whitespace)
                || name.starts_with('<') { continue; }
            if Command::new("dpkg").args(["-s", name])
                .stdout(Stdio::null()).stderr(Stdio::null())
                .status().map(|st| st.success()).unwrap_or(false) { continue; }
            if !pkgs.iter().any(|p| p == name) { pkgs.push(name.to_string()); }
        }
        if !pkgs.iter().any(|p| p == "aria2") { pkgs.push("aria2".into()); }
        // apt-get download verifies package hashes against the signed
        // repository metadata; no sudo, nothing is installed system-wide.
        let mut args: Vec<&str> = vec!["download"];
        args.extend(pkgs.iter().map(|p| p.as_str()));
        run_capture("apt-get", &args, Some(staging))
            .map_err(|e| format!("{} (네트워크/저장소 확인, 기본 다운로드는 curl로 계속 가능)", e))?;
        source = format!("apt 저장소 패키지: {}", pkgs.join(", "));
        let root = staging.join("root");
        std::fs::create_dir_all(&root).map_err(|e| e.to_string())?;
        for entry in std::fs::read_dir(staging).map_err(|e| e.to_string())? {
            let path = entry.map_err(|e| e.to_string())?.path();
            if path.extension().map(|e| e == "deb").unwrap_or(false) {
                run_capture("dpkg-deb", &["-x", &path.to_string_lossy(),
                    &root.to_string_lossy()], None)?;
            }
        }
        finish_aria2_install(tools, &root, &source)
    } else if which("pacman") {
        run_capture("pacman", &["-Sddw", "--noconfirm", "--cachedir",
            &staging.to_string_lossy(), "aria2"], None)
            .map_err(|e| format!("{} (기본 다운로드는 curl로 계속 가능)", e))?;
        source = "pacman 저장소 패키지: aria2".into();
        let root = staging.join("root");
        std::fs::create_dir_all(&root).map_err(|e| e.to_string())?;
        for entry in std::fs::read_dir(staging).map_err(|e| e.to_string())? {
            let path = entry.map_err(|e| e.to_string())?.path();
            if path.to_string_lossy().contains(".pkg.tar") {
                run_capture("tar", &["-xf", &path.to_string_lossy(),
                    "-C", &root.to_string_lossy()], None)?;
            }
        }
        finish_aria2_install(tools, &root, &source)
    } else if which("dnf") && which("rpm2cpio") {
        run_capture("dnf", &["download", "--resolve", "--destdir",
            &staging.to_string_lossy(), "aria2"], None)
            .map_err(|e| format!("{} (기본 다운로드는 curl로 계속 가능)", e))?;
        source = "dnf 저장소 패키지: aria2".into();
        let root = staging.join("root");
        std::fs::create_dir_all(&root).map_err(|e| e.to_string())?;
        for entry in std::fs::read_dir(staging).map_err(|e| e.to_string())? {
            let path = entry.map_err(|e| e.to_string())?.path();
            if path.extension().map(|e| e == "rpm").unwrap_or(false) {
                let cpio = Command::new("rpm2cpio").arg(&path)
                    .stdout(Stdio::piped()).spawn()
                    .map_err(|e| e.to_string())?;
                let out = Command::new("cpio").args(["-idm", "--quiet"])
                    .current_dir(&root)
                    .stdin(cpio.stdout.ok_or("rpm2cpio 출력 없음")?)
                    .output().map_err(|e| e.to_string())?;
                if !out.status.success() {
                    return Err("rpm 풀기 실패 (기본 다운로드는 curl로 계속 가능)".into());
                }
            }
        }
        finish_aria2_install(tools, &root, &source)
    } else {
        Err("이 배포판에서는 자동 받기를 지원하지 않습니다. aria2를 설치하거나 (Ubuntu: sudo apt install aria2 / Arch: sudo pacman -S aria2) 기본 curl 다운로드를 쓰세요.".into())
    }
}
fn finish_aria2_install(tools: &Path, root: &Path, source: &str)
    -> Result<String, String> {
    // Locate aria2c and its library dir inside the extracted package tree.
    let mut bin: Option<PathBuf> = None;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        if let Ok(entries) = std::fs::read_dir(&dir) {
            for e in entries.flatten() {
                let path = e.path();
                if path.is_dir() { stack.push(path); }
                else if path.file_name().map(|n| n == "aria2c").unwrap_or(false) {
                    bin = Some(path);
                }
            }
        }
    }
    let bin = bin.ok_or("받은 패키지에서 aria2c를 찾지 못했습니다")?;
    let dest_root = tools.join("aria2-root");
    let _ = std::fs::remove_dir_all(&dest_root);
    std::fs::create_dir_all(tools).map_err(|e| e.to_string())?;
    // Move (same filesystem) the extracted tree into place.
    if std::fs::rename(root, &dest_root).is_err() {
        return Err("aria2 설치 폴더 이동 실패".into());
    }
    let rel = bin.strip_prefix(root).unwrap_or(&bin).to_path_buf();
    let real_bin = dest_root.join(&rel);
    // Library dirs: every lib* dir under usr/lib in the extracted tree.
    let mut lib_dirs: Vec<String> = Vec::new();
    let usr_lib = dest_root.join("usr/lib");
    if let Ok(entries) = std::fs::read_dir(&usr_lib) {
        for e in entries.flatten() {
            if e.path().is_dir() {
                lib_dirs.push(e.path().to_string_lossy().to_string());
            }
        }
    }
    lib_dirs.push(usr_lib.to_string_lossy().to_string());
    let wrapper = tools.join("aria2c");
    let script = format!("#!/bin/sh\n# aria2 (GPL-2.0-or-later) fetched from the distro repository by OMA-DownloadManager.\nexec env LD_LIBRARY_PATH=\"{}${{LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}}\" \"{}\" \"$@\"\n",
        lib_dirs.join(":"), real_bin.to_string_lossy());
    std::fs::write(&wrapper, script).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&wrapper,
            std::fs::Permissions::from_mode(0o755));
        let _ = std::fs::set_permissions(&real_bin,
            std::fs::Permissions::from_mode(0o755));
    }
    // Keep the GPL copyright notice from the package next to the binary.
    let copyright = dest_root.join("usr/share/doc/aria2/copyright");
    if copyright.is_file() {
        let _ = std::fs::copy(&copyright, tools.join("aria2-COPYRIGHT"));
    }
    let version = run_capture(&wrapper.to_string_lossy(), &["--version"], None)
        .map_err(|e| format!("aria2 실행 확인 실패: {} (기본 다운로드는 curl로 계속 가능)", e))?;
    let first = version.lines().next().unwrap_or("aria2c").to_string();
    let _ = std::fs::write(tools.join("aria2-source.txt"),
        format!("{}\n{}\n라이선스: GPL-2.0-or-later (aria2-COPYRIGHT 참고)\n",
            first, source));
    Ok(format!("aria2 받기 완료: {} ({})", first, source))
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
    #[serde(skip)]
    pub ua_retried: bool,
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
    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    if g.is_none() { *g = Some(State { jobs: Vec::new(), children: HashMap::new(),
                                       last: HashMap::new(), max_active: 3, pending_browser: Vec::new(), pending_clipboard: Vec::new() }); }
    f(g.as_mut().expect("state"))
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
/// HEAD probe: total size + validators (ETag / Last-Modified), following
/// redirects manually so cookies stay on their own host and every hop
/// is SSRF-checked. Falls back to a 1-byte range GET when HEAD is
/// refused (405) or carries no length.
fn head_info_h(url: &str, referer: &str, user_agent: &str, cookie: &str) -> (u64, String, String) {
    let adv = load_advanced();
    let lower = url.to_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return (0, String::new(), String::new());
    }
    let parse = |headers: &str| {
        let total = header_value(headers, "content-length").parse().unwrap_or(0);
        let etag = header_value(headers, "etag").trim_matches('"').to_string();
        let modified = header_value(headers, "last-modified");
        (total, etag, modified)
    };
    let head_opts = FetchOpts { head: true, timeout_secs: 15, referer,
                                user_agent, cookie, follow: true,
                                ..Default::default() };
    if let Ok(r) = curl_fetch(url, &adv, &head_opts) {
        let (total, etag, modified) = parse(&r.headers);
        if (200..300).contains(&r.status) && total > 0 {
            return (total, etag, modified);
        }
        if (200..300).contains(&r.status) && (!etag.is_empty() || !modified.is_empty()) {
            // Validators but no length: still useful for change checks.
            let range_opts = FetchOpts { range: Some((0, 1)), timeout_secs: 15,
                                         referer, user_agent, cookie,
                                         follow: true, ..Default::default() };
            if let Ok(rr) = curl_fetch(url, &adv, &range_opts) {
                let cr = header_value(&rr.headers, "content-range");
                if let Some(t) = cr.rsplit('/').next()
                    .and_then(|t| t.trim().parse::<u64>().ok()) {
                    return (t, etag, modified);
                }
            }
            return (0, etag, modified);
        }
    }
    let range_opts = FetchOpts { range: Some((0, 1)), timeout_secs: 15,
                                 referer, user_agent, cookie, follow: true,
                                 ..Default::default() };
    if let Ok(rr) = curl_fetch(url, &adv, &range_opts) {
        let (mut total, etag, modified) = parse(&rr.headers);
        let cr = header_value(&rr.headers, "content-range");
        if let Some(t) = cr.rsplit('/').next()
            .and_then(|t| t.trim().parse::<u64>().ok()) {
            total = t;
        } else if rr.status == 200 {
            // Range ignored: content-length is the whole file.
        } else {
            total = 0;
        }
        return (total, etag, modified);
    }
    (0, String::new(), String::new())
}

/* ---- resume / already-downloaded verification (v18) ----
   Same name + same size used to be called "done" and a small old file
   was spliced onto whatever the server has now. Before resuming or
   skipping, prove the bytes on disk belong to the current remote
   file: recorded provenance (our own completed download, hash
   checked), matching ETag/Last-Modified, or head/middle/tail range
   samples compared byte for byte. Anything else moves the old file
   aside (never deletes it) and downloads fresh. */
#[derive(PartialEq, Debug)]
enum VerifyOutcome {
    Verified,
    Mismatch(String),
    Inconclusive(String),
}
fn provenance_path() -> PathBuf { config_dir().join("provenance.json") }
static PROVENANCE_LOCK: Mutex<()> = Mutex::new(());
fn provenance_load() -> serde_json::Map<String, serde_json::Value> {
    read_json_file(&provenance_path())
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default()
}
/// Record that WE downloaded this exact file (called after a job
/// completes; hashing runs on a side thread so the queue never stalls).
fn provenance_record(path: String, url: String, total: u64,
                     etag: String, modified: String) {
    std::thread::spawn(move || {
        let Ok(hash) = sha256_file(path.clone()) else { return };
        let meta = std::fs::metadata(&path).ok();
        let size = meta.as_ref().map(|m| m.len()).unwrap_or(0);
        let mtime = meta.and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_nanos() as u64).unwrap_or(0);
        let _guard = PROVENANCE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut map = provenance_load();
        map.insert(path, serde_json::json!({
            "url": url, "total": total, "etag": etag,
            "last_modified": modified, "sha256": hash,
            "size": size, "mtime_nanos": mtime, "at": now_secs(),
        }));
        // Keep the store bounded: drop the oldest entries past 500.
        if map.len() > 500 {
            let mut entries: Vec<(String, u64)> = map.iter()
                .map(|(k, v)| (k.clone(), v.get("at").and_then(|a| a.as_u64()).unwrap_or(0)))
                .collect();
            entries.sort_by_key(|(_, at)| *at);
            for (k, _) in entries.into_iter().take(map.len() - 500) {
                map.remove(&k);
            }
        }
        let _ = write_private_atomic(&provenance_path(),
            &serde_json::Value::Object(map).to_string());
    });
}
fn provenance_matches(path: &str, url: &str, existing: u64,
                      etag: &str, modified: &str) -> bool {
    let map = provenance_load();
    let Some(rec) = map.get(path) else { return false };
    if rec.get("url").and_then(|v| v.as_str()) != Some(url) {
        return false;
    }
    if rec.get("size").and_then(|v| v.as_u64()) != Some(existing) {
        return false;
    }
    // Validators we recorded must still match the server's current ones
    // when both sides have them.
    let rec_etag = rec.get("etag").and_then(|v| v.as_str()).unwrap_or("");
    if !rec_etag.is_empty() && !etag.is_empty() && rec_etag != etag {
        return false;
    }
    let rec_mod = rec.get("last_modified").and_then(|v| v.as_str()).unwrap_or("");
    if !rec_mod.is_empty() && !modified.is_empty() && rec_mod != modified {
        return false;
    }
    // Unchanged mtime + size: the file is the one we hashed.
    let meta = std::fs::metadata(path).ok();
    let mtime = meta.as_ref().and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_nanos() as u64).unwrap_or(0);
    if mtime != 0
        && rec.get("mtime_nanos").and_then(|v| v.as_u64()) == Some(mtime) {
        return true;
    }
    // Otherwise prove it by hash.
    match (rec.get("sha256").and_then(|v| v.as_str()), sha256_file(path.to_string())) {
        (Some(expected), Ok(actual)) => expected == actual,
        _ => false,
    }
}
fn verify_existing(url: &str, path: &str, total: u64,
                   job_etag: &str, job_modified: &str,
                   head_etag: &str, head_modified: &str,
                   referer: &str, user_agent: &str, cookie: &str)
    -> VerifyOutcome {
    let existing = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    if existing == 0 {
        return VerifyOutcome::Verified;
    }
    if total > 0 && existing > total {
        return VerifyOutcome::Mismatch(format!(
            "기존 파일({}바이트)이 서버 파일({}바이트)보다 큽니다", existing, total));
    }
    if provenance_matches(path, url, existing, head_etag, head_modified) {
        return VerifyOutcome::Verified;
    }
    // Validator change = server file changed since the partial.
    if (!job_etag.is_empty() && !head_etag.is_empty() && job_etag != head_etag)
        || (!job_modified.is_empty() && !head_modified.is_empty()
            && job_modified != head_modified) {
        return VerifyOutcome::Mismatch(
            "서버 파일이 바뀌었습니다 (ETag/Last-Modified 다름)".into());
    }
    let lower = url.to_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return VerifyOutcome::Inconclusive(
            "http(s)가 아니어서 기존 파일을 검증할 수 없습니다".into());
    }
    let control = PathBuf::from(format!("{}.aria2", path));
    let ranges = if control.exists() {
        match aria2_completed_ranges(&control) {
            Some(r) if !r.is_empty() => r.into_iter()
                .map(|(s, e)| (s, e.min(s + 65536))).collect::<Vec<_>>(),
            _ => {
                // No completed piece recorded: nothing to splice onto,
                // aria2 restarts the pieces itself.
                return VerifyOutcome::Verified;
            }
        }
    } else {
        sample_ranges(existing)
    };
    let adv = load_advanced();
    let Ok(mut file) = std::fs::File::open(path) else {
        return VerifyOutcome::Inconclusive("기존 파일을 열 수 없습니다".into());
    };
    use std::io::{Read as _, Seek, SeekFrom};
    for (start, end) in ranges {
        let want = (end - start) as usize;
        let mut local = vec![0u8; want];
        if file.seek(SeekFrom::Start(start)).is_err()
            || file.read_exact(&mut local).is_err() {
            return VerifyOutcome::Inconclusive("기존 파일을 읽을 수 없습니다".into());
        }
        let opts = FetchOpts { range: Some((start, end)), timeout_secs: 20,
                               referer, user_agent, cookie, follow: true,
                               max_bytes: (want as u64) + 1024,
                               ..Default::default() };
        match curl_fetch(url, &adv, &opts) {
            Ok(r) if r.status == 206 => {
                if r.body.len() < want {
                    return VerifyOutcome::Inconclusive(
                        "서버가 요청한 구간을 다 주지 않았습니다".into());
                }
                if r.body[..want] != local[..] {
                    return VerifyOutcome::Mismatch(
                        "기존 파일 내용이 서버 파일과 다릅니다".into());
                }
            }
            Ok(r) if r.status == 200 => {
                // Range ignored. Only a small whole-file body can prove
                // the sample; anything else is unverifiable.
                if total > 0 && total <= 8 * 1024 * 1024
                    && (r.body.len() as u64) >= end {
                    if r.body[start as usize..end as usize] != local[..] {
                        return VerifyOutcome::Mismatch(
                            "기존 파일 내용이 서버 파일과 다릅니다".into());
                    }
                } else {
                    return VerifyOutcome::Inconclusive(
                        "서버가 구간 요청(Range)을 지원하지 않아 검증할 수 없습니다".into());
                }
            }
            Ok(r) => {
                return VerifyOutcome::Inconclusive(format!(
                    "검증 요청이 HTTP {} 로 실패했습니다", r.status));
            }
            Err(e) => {
                if e.starts_with("SSRF:") {
                    return VerifyOutcome::Mismatch(e);
                }
                return VerifyOutcome::Inconclusive(format!("검증 요청 실패: {}", e));
            }
        }
    }
    VerifyOutcome::Verified
}
/// Move an unverifiable/mismatched existing file aside (never delete)
/// and return where it went.
fn move_aside(path: &str) -> Result<PathBuf, String> {
    let p = Path::new(path);
    let mut dest = PathBuf::from(format!("{}.old-{}", path, now_secs()));
    let mut n = 1;
    while dest.exists() {
        dest = PathBuf::from(format!("{}.old-{}-{}", path, now_secs(), n));
        n += 1;
    }
    std::fs::rename(p, &dest).map_err(|e| e.to_string())?;
    let control = format!("{}.aria2", path);
    if Path::new(&control).exists() {
        let _ = std::fs::rename(&control, format!("{}.aria2", dest.display()));
    }
    Ok(dest)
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
    // Only a real ".ext" suffix counts: a file literally named "zip"
    // (no dot) is not an archive.
    let ext = filename.rsplit_once('.')
        .filter(|(stem, _)| !stem.is_empty())
        .map(|(_, e)| e.to_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "zip"|"tar"|"gz"|"xz"|"bz2"|"7z"|"rar"|"zst"|"iso"|"img"|"appimage"|"deb"|"rpm" => "archive",
        "pdf"|"doc"|"docx"|"xls"|"xlsx"|"ppt"|"pptx"|"txt"|"md"|"epub"|"csv"|"hwp" => "doc",
        "mp4"|"mkv"|"webm"|"avi"|"mov"|"ts"|"mp3"|"flac"|"ogg"|"opus"|"wav"|"m4a"|"jpg"|"jpeg"|"png"|"gif"|"webp"|"svg"|"avif" => "media",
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


/* ===== v13 advanced settings (proxy/site automation/security) ===== */
#[derive(Clone, Serialize, Deserialize)]
pub struct Advanced {
    #[serde(default)] pub proxy: String,
    #[serde(default)] pub iface: String,
    #[serde(default = "def_true")] pub auto_tune: bool,
    #[serde(default)] pub http3: bool,
    #[serde(default)] pub block_private: bool,
    #[serde(default)] pub seed_ratio: f64,
    #[serde(default)] pub bt_select_files: String,
    #[serde(default)] pub bt_priority: String,
    #[serde(default)] pub sequential: bool,
    #[serde(default)] pub cookie_profile: String,
    #[serde(default)] pub yt_external_aria2: bool,
    #[serde(default)] pub allowed_header_hosts: String,
    #[serde(default)] pub post_extract: bool,
    #[serde(default)] pub post_move_dir: String,
    #[serde(default)] pub post_name_rule: String,
    #[serde(default)] pub post_script: String,
    #[serde(default)] pub webhook: String,
    #[serde(default)] pub classify_enabled: bool,
    #[serde(default)] pub classify_preset: String,
    #[serde(default)] pub update_url: String,
}
fn def_true() -> bool { true }
impl Default for Advanced {
    fn default() -> Self {
        Advanced { proxy: String::new(), iface: String::new(), auto_tune: true,
            http3: false, block_private: false, seed_ratio: 0.0,
            bt_select_files: String::new(), bt_priority: String::new(),
            sequential: false, cookie_profile: String::new(),
            yt_external_aria2: false, allowed_header_hosts: String::new(),
            post_extract: false, post_move_dir: String::new(),
            post_name_rule: String::new(), post_script: String::new(),
            webhook: String::new(), classify_enabled: false,
            classify_preset: "category".into(), update_url: String::new() }
    }
}
fn advanced_path() -> PathBuf { config_dir().join("advanced.json") }
fn load_advanced() -> Advanced {
    read_json_file(&advanced_path())
        .and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}
#[tauri::command]
fn get_advanced() -> Advanced { load_advanced() }
#[tauri::command]
fn set_advanced(settings: Advanced) -> Result<Advanced, String> {
    let dir = config_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    #[cfg(unix)] { use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)); }
    let mut s = settings;
    s.proxy = sanitize_header(&s.proxy, 512);
    s.iface = sanitize_header(&s.iface, 64);
    s.cookie_profile = sanitize_header(&s.cookie_profile, 128);
    s.bt_select_files = s.bt_select_files.chars()
        .filter(|c| c.is_ascii_digit() || *c == ',' || *c == '-').collect();
    // Atomic + 0600: proxy credentials / webhook tokens live here, and
    // a crash mid-write must not corrupt the settings.
    write_private_atomic(&advanced_path(),
        &serde_json::to_string_pretty(&s).map_err(|e| e.to_string())?)?;
    Ok(s)
}
fn header_host_allowed(url: &str, adv: &Advanced) -> bool {
    let allow = adv.allowed_header_hosts.trim();
    if allow.is_empty() { return true; }
    let host = host_of(url);
    allow.split([',', '\n', ' ']).map(|x| x.trim().to_lowercase())
        .any(|h| !h.is_empty() && (host == h || host.ends_with(&format!(".{}", h))))
}
/// aria2 tuning by file size: piece/min-split/disk-cache + preallocation.
fn aria2_tuning(total: u64, connections: u32) -> Vec<String> {
    let (piece, cache) = if total >= 4_294_967_296 { ("4M", "64M") }
        else if total >= 536_870_912 { ("2M", "32M") }
        else if total >= 67_108_864 { ("1M", "16M") }
        else { ("1M", "8M") }; // aria2 piece-length minimum is 1M; 256K made every <64MiB aria2 download fail (exit 28)
    let _ = connections;
    vec![format!("--piece-length={}", piece), format!("--min-split-size={}", piece),
         format!("--disk-cache={}", cache),
         if total >= 67_108_864 { "--file-allocation=falloc".into() } else { "--file-allocation=none".into() },
         "--max-overall-upload-limit=0".into()]
}
#[derive(Serialize)]
pub struct LinkCheck { pub url: String, pub ok: bool, pub status: String,
                       pub total: u64, pub expires: String }
/// Parse `curl -sI -L` output. Redirects print one header block per hop;
/// only the LAST block describes the file. (Reading the first status line
/// reported a redirect-to-404 link as OK.)
#[cfg(test)]
fn parse_head_response(text: &str) -> (bool, String, u64, String) {
    let mut status = String::new();
    let mut total = 0u64;
    let mut expires = String::new();
    for line in text.lines() {
        let l = line.to_lowercase();
        if l.starts_with("http/") {
            status = line.trim().to_string(); total = 0; expires.clear();
        } else if l.starts_with("content-length:") {
            total = l[15..].trim().parse().unwrap_or(0);
        } else if l.starts_with("expires:") {
            expires = line[8..].trim().to_string();
        }
    }
    let code: u32 = status.split_whitespace().nth(1)
        .and_then(|c| c.parse().ok()).unwrap_or(0);
    ((200..400).contains(&code), status, total, expires)
}
#[tauri::command]
fn check_links(urls: Vec<String>) -> Vec<LinkCheck> {
    // Parallel HEAD checks, at most 16 workers (common speed rule).
    // Redirects are followed manually: SSRF guard applies to every
    // hop and the URL (which may carry a token) never enters argv.
    let urls: Vec<String> = urls.into_iter().take(200).collect();
    let adv = load_advanced();
    let mut handles = Vec::new();
    let workers = urls.len().min(16).max(1);
    for w in 0..workers {
        let chunk: Vec<String> = urls.iter().skip(w).step_by(workers).cloned().collect();
        let adv = adv.clone();
        handles.push(std::thread::spawn(move || {
            chunk.iter().map(|u| {
                if validate_url(u, "file").is_err() || is_magnet(u) || is_local_torrent(u) {
                    return LinkCheck { url: u.clone(), ok: false,
                        status: "bad url".into(), total: 0, expires: String::new() };
                }
                let opts = FetchOpts { head: true, timeout_secs: 12,
                                       follow: true, ..Default::default() };
                match curl_fetch(u, &adv, &opts) {
                    Ok(r) => {
                        let total = header_value(&r.headers, "content-length")
                            .parse().unwrap_or(0);
                        let expires = header_value(&r.headers, "expires");
                        LinkCheck { url: u.clone(),
                            ok: (200..400).contains(&r.status),
                            status: format!("HTTP {}", r.status),
                            total, expires }
                    }
                    Err(e) => LinkCheck { url: u.clone(), ok: false,
                        status: e, total: 0, expires: String::new() },
                }
            }).collect::<Vec<_>>()
        }));
    }
    let mut out = Vec::new();
    for h in handles { if let Ok(v) = h.join() { out.extend(v); } }
    out
}
#[tauri::command]
fn fetch_feed_links(url: String) -> Result<Vec<String>, String> {
    // RSS / web-page watch: fetch and return downloadable links only
    // (enclosure/media:content included). Manual redirects keep the
    // SSRF guard effective on every hop.
    let url = validate_url(&url, "video")?;
    let adv = load_advanced();
    let opts = FetchOpts { timeout_secs: 20, max_bytes: 5242880,
                           follow: true, ..Default::default() };
    let r = curl_fetch(&url, &adv, &opts)
        .map_err(|e| format!("feed fetch failed: {}", e))?;
    if !(200..300).contains(&r.status) {
        return Err(format!("feed fetch failed (HTTP {})", r.status));
    }
    let text = String::from_utf8_lossy(&r.body);
    Ok(extract_links(&text, &r.final_url))
}
#[tauri::command]
fn torrent_files(path: String) -> Result<Vec<String>, String> {
    let p = expand(&path);
    if !p.is_file() { return Err(format!("Not a file: {}", p.display())); }
    let Some(aria2c) = aria2c_path() else { return Err("aria2c not installed".into()) };
    let out = Command::new(&aria2c).args(["--show-files=true", "--"]).arg(&p)
        .output().map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&out.stdout);
    let files: Vec<String> = text.lines().map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty()).collect();
    if files.is_empty() { Err("No file list (magnet needs metadata first).".into()) } else { Ok(files) }
}
/// Local UTC offset in seconds (`date +%z`, e.g. +0900 for KST); 0 if the
/// lookup fails. Used so date folders follow the user's calendar day.
fn local_offset_secs() -> i64 {
    let out = Command::new("date").arg("+%z").output();
    if let Ok(o) = out {
        let s = String::from_utf8_lossy(&o.stdout);
        let s = s.trim();
        if s.len() == 5 {
            let sign: i64 = if s.starts_with('-') { -1 } else { 1 };
            let hh: i64 = s[1..3].parse().unwrap_or(0);
            let mm: i64 = s[3..5].parse().unwrap_or(0);
            return sign * (hh * 3600 + mm * 60);
        }
    }
    0
}
/// YYYY-MM-DD for a Unix timestamp at a fixed UTC offset
/// (civil-from-days algorithm; no chrono dependency).
fn date_string(secs: u64, offset_secs: i64) -> String {
    let days = ((secs as i64 + offset_secs).div_euclid(86400)) as i64;
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{:04}-{:02}-{:02}", y, m, d)
}
/// Completion auto-classify preset folder name:
/// category(종류별) / extension(확장자별) / date(날짜별 YYYY-MM-DD).
fn classify_folder(preset: &str, ext: &str, secs: u64, offset_secs: i64) -> String {
    match preset {
        "extension" => if ext.is_empty() { "기타".to_string() } else { ext.to_string() },
        "date" => date_string(secs, offset_secs),
        _ => match ext {
            "mp4"|"mkv"|"avi"|"mov"|"webm"|"ts" => "영상".into(),
            "mp3"|"flac"|"m4a"|"ogg"|"opus"|"wav" => "음악".into(),
            "jpg"|"jpeg"|"png"|"gif"|"webp"|"avif"|"svg" => "이미지".into(),
            "pdf"|"doc"|"docx"|"xls"|"xlsx"|"ppt"|"pptx"|"txt"|"md"|"hwp" => "문서".into(),
            "zip"|"7z"|"rar"|"tar"|"gz"|"xz"|"zst"|"bz2" => "압축".into(),
            "deb"|"rpm"|"appimage"|"exe"|"msi"|"dmg"|"iso" => "프로그램".into(),
            _ => "기타".into(),
        },
    }
}
#[tauri::command]
fn post_action(path: String, filename: String, url: String) -> Result<String, String> {
    // Completion actions the USER configured. Downloaded files are never
    // executed; only the user's own script/webhook (if set) runs.
    let adv = load_advanced();
    let mut notes: Vec<String> = Vec::new();
    let mut current = expand(&path);
    if adv.post_extract && current.is_file() {
        let name = current.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
        let dest = current.parent().map(|p| p.join(format!("{}-extracted",
            current.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default())))
            .unwrap_or_else(|| home().join("Downloads"));
        let _ = std::fs::create_dir_all(&dest);
        let dest_s = dest.to_string_lossy().to_string();
        let cur_s = current.to_string_lossy().to_string();
        let res = if name.ends_with(".zip") && which("unzip") {
            Command::new("unzip").args(["-o", "-q", &cur_s, "-d", &dest_s]).output()
        } else if (name.ends_with(".tar") || name.contains(".tar.")) && which("tar") {
            Command::new("tar").args(["-xf", &cur_s, "-C", &dest_s]).output()
        } else if which("7z") {
            Command::new("7z").args(["x", "-y", &format!("-o{}", dest_s), &cur_s]).output()
        } else if which("bsdtar") {
            Command::new("bsdtar").args(["-xf", &cur_s, "-C", &dest_s]).output()
        } else { Err(std::io::Error::new(std::io::ErrorKind::NotFound, "no extractor")) };
        match res {
            Ok(o) if o.status.success() => notes.push(format!("extracted -> {}", dest_s)),
            Ok(o) => notes.push(format!("extract failed ({})", o.status.code().unwrap_or(-1))),
            Err(e) => notes.push(format!("extract skipped: {}", e)),
        }
    }
    if !adv.post_name_rule.trim().is_empty() && current.is_file() {
        let stem = current.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        let ext = current.extension().map(|s| format!(".{}", s.to_string_lossy())).unwrap_or_default();
        let date = date_string(now_secs(), local_offset_secs());
        let new_name = sanitize_filename(&adv.post_name_rule
            .replace("{name}", &stem).replace("{date}", &date).replace("{ext}", &ext));
        if let Some(parent) = current.parent() {
            let mut target = parent.join(&new_name);
            let mut n = 1;
            while target.exists() && target != current {
                target = parent.join(format!("{} ({}){}", stem, n, ext)); n += 1;
            }
            if target != current && std::fs::rename(&current, &target).is_ok() {
                notes.push(format!("renamed -> {}", target.display()));
                current = target;
            }
        }
    }

    let mut classified = false;
    if adv.classify_enabled && current.is_file() {
        // 완료 후 자동 분류 프리셋: category(종류별) / extension(확장자별) / date(날짜별).
        // 이동 폴더가 함께 설정돼 있으면 그 폴더 안의 분류 폴더로 넣는다
        // (예전에는 분류가 조용히 무시됐다).
        let ext = current.extension().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
        let folder = classify_folder(&adv.classify_preset, &ext, now_secs(), local_offset_secs());
        let base = if adv.post_move_dir.trim().is_empty() {
            current.parent().map(|p| p.to_path_buf())
        } else { Some(expand(&adv.post_move_dir)) };
        if let (Some(base), Some(name)) = (base, current.file_name()) {
            let already = current.parent()
                .and_then(|p| p.file_name()).map(|n| n.to_string_lossy() == folder)
                .unwrap_or(false)
                && adv.post_move_dir.trim().is_empty();
            if !already {
                let dest_dir = base.join(&folder);
                let _ = std::fs::create_dir_all(&dest_dir);
                let mut target = dest_dir.join(name);
                let stem = current.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                let ext_d = current.extension()
                    .map(|s| format!(".{}", s.to_string_lossy())).unwrap_or_default();
                let mut n = 1;
                while target.exists() { target = dest_dir.join(format!("{} ({}){}", stem, n, ext_d)); n += 1; }
                if std::fs::rename(&current, &target).is_ok() {
                    notes.push(format!("classified -> {}", target.display()));
                    current = target;
                    classified = true;
                }
            } else { classified = true; }
        }
    }
    if !classified && !adv.post_move_dir.trim().is_empty() && current.is_file() {
        let dest_dir = expand(&adv.post_move_dir);
        let _ = std::fs::create_dir_all(&dest_dir);
        if let Some(name) = current.file_name() {
            let mut target = dest_dir.join(name);
            let stem = current.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            let ext = current.extension().map(|s| format!(".{}", s.to_string_lossy())).unwrap_or_default();
            let mut n = 1;
            while target.exists() {
                target = dest_dir.join(format!("{} ({}){}", stem, n, ext)); n += 1;
            }
            if std::fs::rename(&current, &target).is_ok() {
                notes.push(format!("moved -> {}", target.display()));
                current = target;
            }
        }
    }
    if !adv.webhook.trim().is_empty() {
        if validate_url(&adv.webhook, "video").is_ok() {
            // Webhook URL may carry a token: config on stdin, no argv,
            // and no redirect following (body must not leak elsewhere).
            let body = serde_json::json!({"file": filename, "path": current.to_string_lossy(),
                                          "url": url}).to_string();
            let opts = FetchOpts { timeout_secs: 10, post_data: Some(&body),
                                   follow: false, ..Default::default() };
            match curl_fetch(&adv.webhook, &adv, &opts) {
                Ok(r) if (200..400).contains(&r.status) =>
                    notes.push("webhook sent".into()),
                Ok(r) => notes.push(format!("webhook failed (HTTP {})", r.status)),
                Err(e) => notes.push(format!("webhook failed: {}", e)),
            }
        }
    }
    if !adv.post_script.trim().is_empty() {
        // User's own configured script only; file path via env, not shell interpolation.
        let _ = Command::new("sh").arg("-c").arg(&adv.post_script)
            .env("OMA_FILE", current.to_string_lossy().to_string())
            .env("OMA_FILENAME", &filename).env("OMA_URL", &url).spawn();
        notes.push("script started".into());
    }
    Ok(if notes.is_empty() { "no post action configured".into() } else { notes.join(" · ") })
}


/* ===== v14: update check / error log export / settings backup =====
   v18: the 4 buttons actually work (frontend msg scope bug), backup
   includes the frontend localStorage settings, and restore returns
   them so the UI applies them immediately instead of overwriting the
   restored backend files on the next launch. */
const APP_VERSION: &str = "0.18.0";
#[tauri::command]
fn check_update() -> Result<String, String> {
    let adv = load_advanced();
    let url = adv.update_url.trim().to_string();
    if url.is_empty() {
        return Ok(format!("현재 버전 v{} · 업데이트 주소가 설정되지 않았습니다 (고급 설정에서 업데이트 확인 주소를 넣으세요)", APP_VERSION));
    }
    validate_url(&url, "video")?;
    let opts = FetchOpts { timeout_secs: 15, max_bytes: 1048576,
                           follow: true, ..Default::default() };
    let r = curl_fetch(&url, &adv, &opts)
        .map_err(|e| format!("업데이트 확인 실패: {}", e))?;
    if !(200..300).contains(&r.status) {
        return Err(format!("업데이트 확인 실패 (HTTP {})", r.status));
    }
    let text = String::from_utf8_lossy(&r.body);
    let v: serde_json::Value = serde_json::from_str(&text)
        .map_err(|e| format!("업데이트 정보를 읽을 수 없습니다: {}", e))?;
    let latest = v.get("version").and_then(|x| x.as_str()).unwrap_or("");
    let link = v.get("url").and_then(|x| x.as_str()).unwrap_or("");
    if latest.is_empty() { return Err("업데이트 정보에 version이 없습니다".into()); }
    // Numeric compare: an older "latest" must not be announced as new.
    match version_cmp(latest, APP_VERSION) {
        std::cmp::Ordering::Greater =>
            Ok(format!("새 버전 v{} 있음 (현재 v{}) {}", latest.trim_start_matches('v'), APP_VERSION, link)),
        std::cmp::Ordering::Equal =>
            Ok(format!("최신 버전입니다 (v{})", APP_VERSION)),
        std::cmp::Ordering::Less =>
            Ok(format!("현재 버전 v{}이(가) 확인 주소의 v{}보다 최신입니다", APP_VERSION, latest.trim_start_matches('v'))),
    }
}
#[tauri::command]
fn export_error_log() -> Result<String, String> {
    // 동의 후에만 UI에서 호출. 토큰·쿠키는 mask_secrets로 가린다.
    let mut body = format!("OMA-DownloadManager v{} 오류 로그
", APP_VERSION);
    let mut found = 0usize;
    // Job logs live next to downloads; the config dir may hold app logs.
    let dir = config_dir();
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if name.ends_with(".log") {
                if let Ok(text) = std::fs::read_to_string(e.path()) {
                    found += 1;
                    body.push_str(&format!("
== {} ==
", name));
                    for line in text.lines().rev().take(300).collect::<Vec<_>>().into_iter().rev() {
                        body.push_str(&mask_secrets(line)); body.push('\n');
                    }
                }
            }
        }
    }
    // Recent job errors from memory (masked), so the export is useful
    // even when no log file sits in the config dir.
    let jobs = with_state(|s| s.jobs.clone());
    let errors: Vec<&Job> = jobs.iter().filter(|j| j.status == "error").collect();
    if !errors.is_empty() {
        body.push_str("
== 최근 오류 작업 ==
");
        for j in errors.iter().rev().take(100) {
            body.push_str(&mask_secrets(&format!(
                "{} {} {}
", j.filename, j.url, j.error)));
        }
    }
    if found == 0 && errors.is_empty() {
        body.push_str("
(기록된 오류 로그가 없습니다)
");
    }
    let dest = home().join("Downloads").join(format!("oma-dm-error-log-{}.txt", now_secs()));
    write_atomic_mode(&dest, body.as_bytes(), false)?;
    Ok(dest.to_string_lossy().to_string())
}
#[tauri::command]
fn backup_settings(frontend: Option<String>) -> Result<String, String> {
    let mut files = serde_json::Map::new();
    for name in ["settings.json", "advanced.json"] {
        if let Some(text) = read_json_file(&config_dir().join(name)) {
            files.insert(name.into(), serde_json::Value::String(text));
        }
    }
    // SongDown 설정도 함께 (이력 DB는 제외)
    let song_cfg = home().join(".config/oma-songdown/settings.json");
    if let Some(text) = read_json_file(&song_cfg) {
        files.insert("songdown-settings.json".into(), serde_json::Value::String(text));
    }
    // Frontend localStorage settings: without these the restore was
    // undone on next launch (frontend pushes its values back over the
    // backend files). Synthesize the backend files from the same
    // payload so the bundle is self-consistent.
    if let Some(frontend) = frontend {
        let clean = oma_dm_core::sanitize_frontend_payload(&frontend)?;
        if let Some(adv) = oma_dm_core::advanced_json_from_frontend(&clean) {
            files.insert("advanced.json".into(), serde_json::Value::String(adv));
        }
        if let Some(win) = oma_dm_core::window_json_from_frontend(&clean) {
            files.insert("settings.json".into(), serde_json::Value::String(win));
        }
        files.insert("frontend.json".into(), serde_json::Value::String(clean));
    }
    if files.is_empty() {
        return Err("백업할 설정이 없습니다".into());
    }
    let bundle = serde_json::json!({"app":"OMA-DownloadManager","version":APP_VERSION,"files":files});
    let dest = home().join("Downloads").join(format!("oma-dm-settings-backup-{}.json", now_secs()));
    // 0600: the bundle can contain proxy passwords / webhook tokens /
    // the Last.fm key.
    write_private_atomic(&dest,
        &serde_json::to_string_pretty(&bundle).map_err(|e| e.to_string())?)?;
    Ok(dest.to_string_lossy().to_string())
}
#[derive(Serialize)]
pub struct RestoreResult {
    pub message: String,
    /// Sanitized frontend.json content for the UI to apply to
    /// localStorage immediately (None for pre-v18 backups).
    pub frontend: Option<String>,
    /// Restored advanced.json, so the UI can merge it into its
    /// localStorage copy even for pre-v18 backups.
    pub advanced: Option<String>,
}
#[tauri::command]
fn restore_settings(path: String) -> Result<RestoreResult, String> {
    let text = std::fs::read_to_string(expand(&path))
        .map_err(|e| format!("백업 파일을 읽을 수 없습니다: {}", e))?;
    if text.len() > 4_194_304 {
        return Err("백업 파일이 너무 큽니다".into());
    }
    let v: serde_json::Value = serde_json::from_str(&text)
        .map_err(|e| format!("백업 형식이 아닙니다: {}", e))?;
    if let Some(app) = v.get("app").and_then(|a| a.as_str()) {
        if app != "OMA-DownloadManager" {
            return Err(format!("다른 앱의 백업입니다: {}", app));
        }
    }
    let files = v.get("files").and_then(|f| f.as_object())
        .ok_or("백업 형식이 아닙니다 (files 없음)")?;
    // Validate everything before writing anything, so a bad bundle
    // cannot leave half-restored settings behind.
    let mut planned: Vec<(String, PathBuf, String)> = Vec::new();
    let mut frontend: Option<String> = None;
    let mut advanced: Option<String> = None;
    for (name, content) in files {
        let Some(content) = content.as_str() else {
            return Err(format!("백업 항목 {} 형식이 잘못됐습니다", name));
        };
        if content.len() > 1_048_576
            || serde_json::from_str::<serde_json::Value>(content).is_err() {
            return Err(format!("백업 항목 {} 가 깨져 있습니다", name));
        }
        match name.as_str() {
            "settings.json" | "advanced.json" => {
                if name == "advanced.json" {
                    advanced = Some(content.to_string());
                }
                planned.push((name.clone(), config_dir().join(name),
                              content.to_string()));
            }
            "songdown-settings.json" => {
                planned.push((name.clone(),
                              home().join(".config/oma-songdown/settings.json"),
                              content.to_string()));
            }
            "frontend.json" => {
                frontend = Some(oma_dm_core::sanitize_frontend_payload(content)?);
            }
            _ => return Err(format!("모르는 백업 항목입니다: {}", name)),
        }
    }
    if planned.is_empty() && frontend.is_none() {
        return Err("복원할 설정이 없습니다".into());
    }
    let mut restored = Vec::new();
    for (name, dest, content) in &planned {
        write_private_atomic(dest, content)
            .map_err(|e| format!("{} 복원 실패: {}", name, e))?;
        restored.push(name.clone());
    }
    // Refresh the in-memory window-settings cache + tray atomics, or
    // the running app would push the old values back over the restore.
    if restored.iter().any(|n| n == "settings.json") {
        if let Some(text) = read_json_file(&settings_path()) {
            if let Ok(s) = serde_json::from_str::<WindowSettings>(&text) {
                sync_window_atomics(&s);
                *WINDOW_SETTINGS.lock().unwrap_or_else(|e| e.into_inner()) = Some(s);
            }
        }
    }
    if frontend.is_some() {
        restored.push("frontend.json".into());
    }
    Ok(RestoreResult {
        message: format!("복원 완료: {} (바로 적용됩니다)", restored.join(", ")),
        frontend,
        advanced,
    })
}

/// Domain-scoped cookie file for a job (0600 secret file), so cookies
/// are only sent to the host they belong to, even across redirects.
fn job_cookie_file(job: &Job, send_headers: bool) -> Option<PathBuf> {
    if !send_headers || job.cookie.trim().is_empty() {
        return None;
    }
    let secure = job.url.to_lowercase().starts_with("https://");
    let content = netscape_cookie_file(&host_of(&job.url), &job.cookie, secure);
    write_secret_file(&format!("{}-cookies.txt", job.id), &content).ok()
}
fn conf_value(v: &str) -> String {
    // aria2/yt-dlp config values: one line, no control characters.
    v.chars().filter(|c| !c.is_control()).collect()
}
fn shlex_quote(v: &str) -> String {
    format!("'{}'", conf_value(v).replace('\'', "'\''"))
}
/// True when the download URL redirects to a different host, in which
/// case the referer must be dropped (curl/aria2 would resend it to
/// the redirect target). Probed outside the state lock at add/resume.
fn referer_crosses_host(url: &str, referer: &str, user_agent: &str,
                        cookie: &str) -> bool {
    if referer.is_empty() {
        return false;
    }
    let lower = url.to_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return false;
    }
    let adv = load_advanced();
    let opts = FetchOpts { range: Some((0, 1)), timeout_secs: 12,
                           referer, user_agent, cookie, follow: true,
                           ..Default::default() };
    match curl_fetch(url, &adv, &opts) {
        Ok(r) => host_of(&r.final_url) != host_of(url),
        Err(_) => false,
    }
}

/// Spawn the downloader for a job. Downloaded files are NEVER executed or
/// opened automatically; this only writes bytes to the chosen folder.
/// Cookies, proxy credentials and token-bearing URLs are passed via
/// 0600 config/cookie/input files, never process arguments.
fn spawn_job(job: &Job) -> Result<Child, String> {
    let adv = load_advanced();
    if adv.block_private && !job.torrent && url_is_private(&job.url) {
        return Err("Private/internal address blocked by SSRF option.".into());
    }
    let send_headers = header_host_allowed(&job.url, &adv);
    if job.mode == "video" {
        if !which("yt-dlp") {
            return Err("yt-dlp is not installed. Install it (Ubuntu: sudo apt install yt-dlp / Arch: sudo pacman -S yt-dlp), plus ffmpeg for merging/audio.".into());
        }
        let fmt = match job.format.as_str() {
            "1080" => "bv*[height<=1080]+ba/b[height<=1080]/b",
            "720" => "bv*[height<=720]+ba/b[height<=720]/b",
            "mp3" | "m4a" => "ba/b",
            _ => "bv*+ba/b",
        };
        // yt-dlp config file (0600): headers/proxy/cookies out of argv.
        let mut conf = String::new();
        if send_headers && !job.referer.is_empty() {
            conf.push_str(&format!("--add-header {}
",
                shlex_quote(&format!("Referer: {}", job.referer))));
        }
        if !job.user_agent.is_empty() {
            conf.push_str(&format!("--user-agent {}
", shlex_quote(&job.user_agent)));
        }
        if let Some(cookies) = job_cookie_file(job, send_headers) {
            conf.push_str(&format!("--cookies {}
",
                shlex_quote(&cookies.to_string_lossy())));
        }
        if !adv.proxy.is_empty() {
            conf.push_str(&format!("--proxy {}
", shlex_quote(&adv.proxy)));
        }
        if !adv.cookie_profile.is_empty() {
            conf.push_str(&format!("--cookies-from-browser {}
",
                shlex_quote(&adv.cookie_profile)));
        }
        let conf_path = write_secret_file(&format!("{}-ytdlp.conf", job.id), &conf)?;
        // URL via batch file: a token in the query stays out of argv,
        // and a URL starting with '-' can never become an option.
        let batch_path = write_secret_file(&format!("{}-urls.txt", job.id),
                                           &format!("{}
", job.url))?;
        let mut cmd = Command::new("yt-dlp");
        cmd.args(["--config-location", &conf_path.to_string_lossy(),
                  "-f", fmt, "--continue", "--no-overwrites", "--newline",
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
        if adv.yt_external_aria2 && aria2c_path().is_some() {
            cmd.args(["--external-downloader", "aria2c",
                      "--external-downloader-args", "aria2c:-x 16 -s 16 -k 1M"]);
        }
        let (log, log2) = open_log(job)?;
        return cmd.args(["--batch-file", &batch_path.to_string_lossy()])
            .stdout(Stdio::from(log)).stderr(Stdio::from(log2))
            .spawn().map_err(|e| format!("yt-dlp failed to start: {}", e));
    }
    if job.engine == "aria2c" {
        let Some(aria2c) = aria2c_path() else {
            if job.torrent {
                return Err("aria2c is not installed, so torrent/magnet downloads are unavailable. Use the in-app aria2 download button, or install aria2 (Ubuntu: sudo apt install aria2 / Arch: sudo pacman -S aria2).".into());
            }
            // Ordinary file: fall through to the curl single-connection
            // download below instead of failing.
            return spawn_curl(job, &adv, send_headers);
        };
        // aria2 config file (0600): proxy/referer/UA/cookies out of
        // argv; the URL/magnet goes through an input file for the
        // same reason (tracker passkeys, signed URLs).
        let mut conf = String::new();
        let ua = if job.user_agent.is_empty() { UA } else { &job.user_agent };
        conf.push_str(&format!("user-agent={}
", conf_value(ua)));
        if send_headers && !job.referer.is_empty() {
            conf.push_str(&format!("referer={}
", conf_value(&job.referer)));
        }
        if let Some(cookies) = job_cookie_file(job, send_headers) {
            conf.push_str(&format!("load-cookies={}
", cookies.to_string_lossy()));
        }
        if !adv.proxy.is_empty() {
            conf.push_str(&format!("all-proxy={}
", conf_value(&adv.proxy)));
        }
        if !adv.iface.is_empty() {
            conf.push_str(&format!("interface={}
", conf_value(&adv.iface)));
        }
        let conf_path = write_secret_file(&format!("{}-aria2.conf", job.id), &conf)?;
        let input_path = write_secret_file(&format!("{}-input.txt", job.id),
                                           &format!("{}
", job.url))?;
        let mut cmd = Command::new(&aria2c);
        cmd.arg(format!("--conf-path={}", conf_path.to_string_lossy()));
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
                      "--file-allocation=falloc", "--check-integrity=true",
                      "--bt-max-peers=200", "--bt-request-peer-speed-limit=100K",
                      "--dht-entry-point=dht.transmissionbt.com:6881",
                      &format!("--max-connection-per-server={}", job.connections.max(1)),
                      &format!("--max-tries={}", job.retries + 1), "--retry-wait=3",
                      "--dir", &job.dir]);
            if job.speed_limit_kbps > 0 {
                cmd.arg(format!("--max-download-limit={}K", job.speed_limit_kbps));
            }
            if adv.seed_ratio > 0.0 { cmd.arg(format!("--seed-ratio={}", adv.seed_ratio)); }
            if !adv.bt_select_files.is_empty() {
                cmd.arg(format!("--select-file={}", adv.bt_select_files));
            }
            if adv.sequential || adv.bt_priority == "head" {
                cmd.arg("--bt-prioritize-piece=head=32M,tail=32M");
            }
            let (log, log2) = open_log(job)?;
            return cmd.arg(format!("--input-file={}", input_path.to_string_lossy()))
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
                  "--uri-selector=adaptive",
                  "--stream-piece-selector=geom",
                  "--enable-http-keep-alive=true", "--enable-http-pipelining=true",
                  "--connect-timeout=15", "--timeout=30",
                  &format!("--max-tries={}", job.retries + 1), "--retry-wait=3",
                  "--dir", &job.dir, "--out", &job.filename]);
        if job.speed_limit_kbps > 0 {
            cmd.arg(format!("--max-download-limit={}K", job.speed_limit_kbps));
        }
        if adv.auto_tune { for a in aria2_tuning(job.total, job.connections) { cmd.arg(a); } }
        let (log, log2) = open_log(job)?;
        return cmd.arg(format!("--input-file={}", input_path.to_string_lossy()))
            .stdout(Stdio::from(log)).stderr(Stdio::from(log2))
            .spawn().map_err(|e| format!("aria2c failed to start: {}", e));
    }
    spawn_curl(job, &adv, send_headers)
}
fn spawn_curl(job: &Job, adv: &Advanced, send_headers: bool) -> Result<Child, String> {
    if !which("curl") {
        return Err("curl is not installed. Install curl (Ubuntu: sudo apt install curl / Arch: sudo pacman -S curl).".into());
    }
    // Config file (0600): URL/proxy/UA/referer/interface out of argv.
    // Cookies go through a domain-scoped cookie file so a redirect to
    // another host cannot leak them.
    let ua = if job.user_agent.is_empty() { UA.to_string() } else { job.user_agent.clone() };
    let mut conf = String::new();
    conf.push_str(&curl_config_line("url", &job.url));
    if ua != "-" {
        conf.push_str(&curl_config_line("user-agent", &ua));
    }
    if !adv.proxy.is_empty() {
        conf.push_str(&curl_config_line("proxy", &adv.proxy));
    }
    if !adv.iface.is_empty() {
        conf.push_str(&curl_config_line("interface", &adv.iface));
    }
    if send_headers && !job.referer.is_empty() {
        conf.push_str(&curl_config_line("referer", &job.referer));
    }
    let conf_path = write_secret_file(&format!("{}-curl.conf", job.id), &conf)?;
    let mut cmd = Command::new("curl");
    cmd.args(["-K", &conf_path.to_string_lossy(),
              "-L", "--fail", "-sS", "--connect-timeout", "20",
              "--proto", "=http,https,ftp,ftps",
              "--proto-redir", "=http,https,ftp,ftps",
              "--retry", &job.retries.to_string(), "--retry-delay", "2"]);
    if let Some(cookies) = job_cookie_file(job, send_headers) {
        cmd.args(["-b", &cookies.to_string_lossy()]);
    }
    // HTTP/2/3 negotiation only makes sense over TLS; forcing it on a
    // plain-http local server can break the download.
    if job.url.starts_with("https://") {
        cmd.arg(if adv.http3 { "--http3" } else { "--http2" });
    }
    // Resume only when a partial file really exists; asking a fresh
    // download to resume makes some servers refuse the request.
    let existing = Path::new(&job.path).metadata().map(|m| m.len()).unwrap_or(0);
    if existing > 0 { cmd.args(["-C", "-"]); }
    cmd.args(["-o", &job.path]);
    if job.speed_limit_kbps > 0 {
        cmd.arg("--limit-rate").arg(format!("{}K", job.speed_limit_kbps));
    }
    let (log, log2) = open_log(job)?;
    cmd.stdout(Stdio::from(log)).stderr(Stdio::from(log2))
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
                if !s.jobs[pos].error.starts_with("Server cannot resume")
                    && !s.jobs[pos].error.starts_with("기존 파일") {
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
        else if (engine == "aria2c" || engine == "auto") && aria2c_path().is_some() { "aria2c".to_string() }
        else { "curl".to_string() };
    let log_path = out_dir.join(format!(".bufflodm-{}.log", id)).to_string_lossy().to_string();
    Ok(Job { id, url, filename, path, status: "queued".into(), total: 0, done_bytes: 0,
             speed_kbps: 0.0, error: String::new(), mode, engine,
             dir: out_dir.to_string_lossy().to_string(),
             speed_limit_kbps, connections: connections.clamp(1, 32),
             retries: retries.min(10), format, subtitles, playlist,
             created_at: now_secs(), category, scheduled_at,
             torrent, active_connections: 0, peers: 0,
             etag: String::new(), last_modified: String::new(), log_path, restarted: false, ua_retried: false,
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
    // SSRF guard before ANY network traffic (HEAD included), and drop
    // the referer if the URL redirects to another host.
    let adv = load_advanced();
    if !job.torrent {
        ssrf_preflight(&job.url, &adv, &job.referer, &job.user_agent, &job.cookie)?;
        if referer_crosses_host(&job.url, &job.referer, &job.user_agent, &job.cookie) {
            job.referer = String::new();
        }
    }
    if job.mode == "file" && !job.torrent {
        let (total, etag, modified) =
            head_info_h(&job.url, &job.referer, &job.user_agent, &job.cookie);
        job.total = total; job.etag = etag.clone(); job.last_modified = modified.clone();
        let existing = Path::new(&job.path).metadata().map(|m| m.len()).unwrap_or(0);
        if existing > 0 {
            // Prove the existing bytes belong to the current remote
            // file before calling it done or resuming onto it. Same
            // name + same size is NOT proof (different content), and
            // splicing onto a small old file corrupts the result.
            match verify_existing(&job.url, &job.path, job.total,
                                  "", "", &etag, &modified,
                                  &job.referer, &job.user_agent, &job.cookie) {
                VerifyOutcome::Verified => {
                    let aria2_partial =
                        Path::new(&format!("{}.aria2", job.path)).exists();
                    if job.total > 0 && existing == job.total && !aria2_partial {
                        job.status = "done".into(); job.done_bytes = job.total;
                        with_state(|s| { s.max_active = (max_active as usize).clamp(1, 10); s.jobs.push(job.clone()); });
                        return Ok(job);
                    }
                    job.done_bytes = existing;
                }
                VerifyOutcome::Mismatch(reason)
                | VerifyOutcome::Inconclusive(reason) => {
                    // Preserve the old file, download fresh.
                    match move_aside(&job.path) {
                        Ok(dest) => {
                            job.error = format!(
                                "기존 파일을 검증할 수 없어 {} 로 옮기고 새로 받습니다 ({})",
                                dest.display(), reason);
                            job.done_bytes = 0;
                        }
                        Err(e) => return Err(format!(
                            "기존 파일이 서버 파일과 다르거나 검증할 수 없는데 옮기지도 못했습니다: {} ({})",
                            e, reason)),
                    }
                }
            }
        }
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
        // A remembered "done" whose file is gone or the wrong size is
        // not done anymore; say so instead of faking completion.
        if job.status == "done" && !job.torrent && job.total > 0
            && job.done_bytes != job.total {
            job.status = "error".into();
            job.error = format!(
                "완료로 기록됐지만 파일 크기가 다릅니다 ({} / {}바이트). 이어받기를 누르면 검증 후 다시 받습니다.",
                job.done_bytes, job.total);
        }
    }
    let exists = with_state(|s| s.jobs.iter().any(|j| j.url == job.url && j.path == job.path
        && j.mode == job.mode));
    if exists { return Err("already restored".into()); }
    with_state(|s| s.jobs.push(job.clone()));
    Ok(job)
}

fn parse_ytdlp_log(job: &mut Job) {
    let Ok(text) = std::fs::read_to_string(&job.log_path) else { return };
    let mut tail: Vec<&str> = text.lines().rev().take(60).collect();
    tail.reverse(); // chronological: the LAST Destination (post-merge/extract) must win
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
            } else if job.mode == "file" && job.engine == "aria2c" {
                // Segmented writes make the file sparse/full-size early;
                // aria2's own progress line (parsed above) is the truth
                // for done/speed, not the file length.
                job.done_bytes
            } else if job.mode == "file" {
                std::fs::metadata(&job.path).map(|m| m.len()).unwrap_or(0)
            } else { job.done_bytes };
            if job.status == "downloading" {
                if job.mode == "file" && job.engine != "aria2c" {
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
                                    let real = if job.torrent { size } else {
                                        std::fs::metadata(&job.path).map(|m| m.len()).unwrap_or(size)
                                    };
                                    job.done_bytes = real.max(job.done_bytes);
                                    // Success means the file on disk is the
                                    // whole file; a HEAD total from an error
                                    // page (403 body length) must not stick.
                                    if job.done_bytes > 0 { job.total = job.done_bytes; }
                                    job.active_connections = 0; job.peers = 0;
                                }
                            } else if job.engine == "curl" && status.code() == Some(22)
                                && job.mode == "file" && !job.ua_retried
                                && job.user_agent.is_empty() {
                                // HTTP error (e.g. 403) with the browser UA:
                                // some sites refuse it while plain curl is
                                // fine (seen on w3.org). Retry once with
                                // curl's own UA instead of failing.
                                job.ua_retried = true;
                                job.user_agent = "-".into();
                                job.status = "queued".into();
                                job.error = "HTTP error with browser UA; retrying with curl UA.".into();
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
        for id in &finished {
            s.children.remove(id);
            cleanup_job_secrets(id);
            if let Some(job) = s.jobs.iter().find(|j| &j.id == id) {
                if job.status == "done" && job.mode == "file" && !job.torrent {
                    provenance_record(job.path.clone(), job.url.clone(),
                                      job.total, job.etag.clone(),
                                      job.last_modified.clone());
                }
            }
        }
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
        cleanup_job_secrets(&id);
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
    // Verification outside the lock (network): prove the partial file
    // belongs to the current remote file before splicing onto it.
    // `force` is the user's explicit "splice anyway" from the UI.
    let snapshot = with_state(|s| s.jobs.iter().find(|j| j.id == id).cloned());
    let Some(job) = snapshot else { return Err("Job not found".to_string()) };
    if job.status == "downloading" || job.status == "queued" {
        return Ok(());
    }
    let mut note = String::new();
    let mut verified_complete = false;
    if !job.torrent {
        let adv = load_advanced();
        ssrf_preflight(&job.url, &adv, &job.referer, &job.user_agent, &job.cookie)?;
    }
    if !force && job.mode == "file" && !job.torrent {
        let partial = Path::new(&job.path).metadata().map(|m| m.len()).unwrap_or(0);
        if partial > 0 {
            let (total, etag, modified) =
                head_info_h(&job.url, &job.referer, &job.user_agent, &job.cookie);
            let total = if total > 0 { total } else { job.total };
            match verify_existing(&job.url, &job.path, total,
                                  &job.etag, &job.last_modified,
                                  &etag, &modified,
                                  &job.referer, &job.user_agent, &job.cookie) {
                VerifyOutcome::Verified => {
                    verified_complete = total > 0 && partial == total
                        && !Path::new(&format!("{}.aria2", job.path)).exists();
                }
                VerifyOutcome::Mismatch(reason)
                | VerifyOutcome::Inconclusive(reason) => {
                    // Never splice onto unverified bytes: preserve the
                    // old file and start fresh.
                    match move_aside(&job.path) {
                        Ok(dest) => {
                            note = format!(
                                "기존 파일을 검증할 수 없어 {} 로 옮기고 새로 받습니다 ({})",
                                dest.display(), reason);
                        }
                        Err(e) => return Err(format!(
                            "CHANGED: 기존 파일이 서버 파일과 다르거나 검증할 수 없는데 옮기지도 못했습니다: {} ({})",
                            e, reason)),
                    }
                }
            }
        }
    }
    with_state(|s| {
        if let Some(job) = s.jobs.iter_mut().find(|j| j.id == id) {
            if job.status == "downloading" || job.status == "queued" {
                return Ok(());
            }
            if verified_complete {
                job.status = "done".into(); job.done_bytes = job.total;
                job.error = String::new(); job.speed_kbps = 0.0;
                return Ok(());
            }
            if job.status != "done" || !note.is_empty() {
                job.status = "queued".into();
                job.error = note.clone();
                if !note.is_empty() {
                    job.done_bytes = 0;
                }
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
            cleanup_job_secrets(&id);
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
    // Each paused/error job goes through the same verification as a
    // single resume (no splicing onto unverified bytes, SSRF guard).
    // Network checks run on a side thread so the tray/UI never freeze.
    static RESUMING: AtomicBool = AtomicBool::new(false);
    if RESUMING.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(|| {
        let ids: Vec<String> = with_state(|s| s.jobs.iter()
            .filter(|j| j.status == "paused" || j.status == "error")
            .map(|j| j.id.clone()).collect());
        for id in ids {
            if let Err(e) = resume_download(id.clone(), false) {
                with_state(|s| {
                    if let Some(job) = s.jobs.iter_mut().find(|j| j.id == id) {
                        if job.status == "paused" || job.status == "error" {
                            job.error = e.clone();
                        }
                    }
                });
            }
        }
        RESUMING.store(false, Ordering::SeqCst);
    });
}
#[tauri::command]
fn resume_all() -> Result<(), String> { resume_all_internal(); Ok(()) }
#[tauri::command]
fn grab_links(url: String) -> Result<Vec<String>, String> {
    let url = validate_url(&url, "video")?;
    let adv = load_advanced();
    let opts = FetchOpts { timeout_secs: 20, max_bytes: 5242880,
                           follow: true, ..Default::default() };
    let r = curl_fetch(&url, &adv, &opts)
        .map_err(|e| format!("Could not fetch page: {}", e))?;
    if !(200..300).contains(&r.status) {
        return Err(format!("Could not fetch page (HTTP {}).", r.status));
    }
    let html = String::from_utf8_lossy(&r.body);
    Ok(extract_links(&html, &r.final_url))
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
        cleanup_job_secrets(&id);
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
            let out = Command::new(cmd).args(&args).arg("--").arg(&p).output()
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
                let mut last = LAST_CLIP.lock().unwrap_or_else(|e| e.into_inner());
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
            *LAST_CLIP.lock().unwrap_or_else(|e| e.into_inner()) = Some(text);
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
    // Atomic + 0600 from the first byte (no world-readable window).
    write_private_atomic(&config_dir().join("bridge-token"), token)
}
fn bridge_token() -> String {
    let mut guard = BRIDGE_TOKEN.lock().unwrap_or_else(|e| e.into_inner());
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
                        pub running: bool, pub enabled: bool, pub token_age_days: u64 }
fn bridge_info_now() -> BridgeInfo {
    let age = std::fs::metadata(config_dir().join("bridge-token"))
        .and_then(|m| m.modified()).ok()
        .and_then(|t| t.elapsed().ok()).map(|d| d.as_secs() / 86400).unwrap_or(0);
    BridgeInfo { port: BRIDGE_PORT, token: bridge_token(),
                 running: BRIDGE_RUNNING.load(Ordering::SeqCst),
                 enabled: BRIDGE_ENABLED.load(Ordering::SeqCst), token_age_days: age }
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
    *BRIDGE_TOKEN.lock().unwrap_or_else(|e| e.into_inner()) = Some(token);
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
                &format!("{{\"ok\":true,\"app\":\"OMA-DownloadManager\",\"version\":\"{}\",\"enabled\":true}}", APP_VERSION));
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
    // May contain browser cookies: 0600 file in a 0700 dir, atomic.
    let name = format!("{}-{}-{}.json", now_secs(), std::process::id(), new_id());
    let body = serde_json::to_string(req).map_err(|e| e.to_string())?;
    write_private_atomic(&inbox_dir().join(name), &body)
}
static INBOX_LOCK: Mutex<()> = Mutex::new(());
fn drain_inbox() -> Vec<BrowserRequest> {
    // Backend watcher thread and the frontend poll both drain; serialize
    // so the same request file is never taken twice.
    let _guard = INBOX_LOCK.lock().unwrap_or_else(|e| e.into_inner());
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
    let mut guard = WINDOW_SETTINGS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(s) = guard.as_ref() { return s.clone(); }
    let s: WindowSettings = read_json_file(&settings_path())
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    sync_window_atomics(&s);
    *guard = Some(s.clone());
    s
}
fn write_atomic(path: &Path, contents: &str) -> Result<(), String> {
    write_atomic_mode(path, contents.as_bytes(), false)
}
fn save_window_settings(s: &WindowSettings) -> Result<(), String> {
    let body = serde_json::to_string_pretty(s).map_err(|e| e.to_string())?;
    write_atomic(&settings_path(), &body)?;
    sync_window_atomics(s);
    *WINDOW_SETTINGS.lock().unwrap_or_else(|e| e.into_inner()) = Some(s.clone());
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
    UI_LANG.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_else(|| "ko".to_string())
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
    *TRAY_ICON.lock().unwrap_or_else(|e| e.into_inner()) = Some(tray);
    TRAY_AVAILABLE.store(true, Ordering::SeqCst);
    Ok(())
}
#[derive(Serialize)]
pub struct TrayStatus { pub available: bool, pub error: String }
#[tauri::command]
fn tray_status() -> TrayStatus {
    TrayStatus { available: TRAY_AVAILABLE.load(Ordering::SeqCst),
                 error: TRAY_ERROR.lock().unwrap_or_else(|e| e.into_inner()).clone() }
}
#[tauri::command]
fn set_ui_language(app: tauri::AppHandle, lang: String) -> Result<(), String> {
    let lang = if lang == "en" { "en" } else { "ko" }.to_string();
    *UI_LANG.lock().unwrap_or_else(|e| e.into_inner()) = Some(lang.clone());
    if let Some(tray) = TRAY_ICON.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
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
    sweep_secret_files();
    for req in &launch.protocol { let _ = write_inbox_request(req); }
    // Start minimized: explicit flag, or the persisted setting. A
    // protocol launch (browser click) shows the window unless the
    // flag was given, so the user sees what they just sent.
    let settings = load_window_settings();
    let start_minimized = launch.minimized
        || (settings.start_minimized && launch.protocol.is_empty());
    tauri::Builder::default()
        .manage(song::SongDownloads::default())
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
                    *TRAY_ERROR.lock().unwrap_or_else(|e| e.into_inner()) = e;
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
        .invoke_handler(tauri::generate_handler![tool_status, install_aria2, add_download, restore_job,
            list_downloads, pause_download, resume_download, pause_all, resume_all,
            set_max_active, grab_links, notify_done,
            remove_download, sha256_file, open_path, default_dir, pick_folder,
            pick_torrent_files, set_clipboard_watch, take_clipboard_urls,
            bridge_info, set_bridge_enabled, bridge_regenerate_token,
            take_browser_requests,
            autostart_status, set_autostart, get_window_behavior,
            set_window_behavior, tray_status, set_ui_language,
            get_advanced, set_advanced, check_links, fetch_feed_links,
            torrent_files, post_action, check_update, export_error_log,
            backup_settings, restore_settings,
            song::song_version, song::song_detect_tools, song::song_install_tools,
            song::song_search_candidates, song::song_lookup_meta, song::song_similar_songs,
            song::song_similar_chain, song::song_history_list, song::song_history_detail,
            song::song_history_delete, song::song_history_clear, song::song_history_stats,
            song::song_probe_file, song::song_download_song, song::song_cancel_download,
            song::song_load_settings, song::song_save_settings, song::song_open_folder])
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

    #[test]
    fn classify_presets_and_date() {
        // 2026-12-28 04:19 UTC = 13:19 KST
        let secs = 1798430340u64; // 2026-12-28T04:19:00Z approx (checked below via offset math)
        assert_eq!(classify_folder("category", "mp4", secs, 0), "영상");
        assert_eq!(classify_folder("category", "opus", secs, 0), "음악");
        assert_eq!(classify_folder("category", "svg", secs, 0), "이미지");
        assert_eq!(classify_folder("category", "hwp", secs, 0), "문서");
        assert_eq!(classify_folder("category", "exe", secs, 0), "프로그램");
        assert_eq!(classify_folder("category", "xyz", secs, 0), "기타");
        assert_eq!(classify_folder("extension", "zip", secs, 0), "zip");
        assert_eq!(classify_folder("extension", "", secs, 0), "기타");
        // Date preset is a real calendar date, not "day-<epoch days>".
        assert_eq!(date_string(0, 0), "1970-01-01");
        assert_eq!(date_string(0, 9 * 3600), "1970-01-01");
        assert_eq!(date_string(86400 * 20815, 0), "2026-12-28");
        assert_eq!(classify_folder("date", "zip", 86400 * 20815, 0), "2026-12-28");
        // KST evening rolls to the next local day.
        assert_eq!(date_string(86400 * 20815 + 16 * 3600, 9 * 3600), "2026-12-29");
    }
    #[test]
    fn version_compare_numeric() {
        use std::cmp::Ordering::*;
        assert_eq!(version_cmp("0.15.0", "0.14.0"), Greater);
        assert_eq!(version_cmp("v0.14.0", "0.14.0"), Equal);
        assert_eq!(version_cmp("0.13.9", "0.14.0"), Less);
        assert_eq!(version_cmp("0.14", "0.14.0"), Equal);
        assert_eq!(version_cmp("1.0.0", "0.99.99"), Greater);
    }
    #[test]
    fn head_response_uses_last_block() {
        let redirect_404 = "HTTP/1.1 301 Moved\r\nContent-Length: 0\r\nLocation: /gone.zip\r\n\r\nHTTP/1.1 404 Not Found\r\nContent-Length: 123\r\n\r\n";
        let (ok, status, total, _) = parse_head_response(redirect_404);
        assert!(!ok, "redirect to 404 must not be OK: {status}");
        assert!(status.contains("404"));
        assert_eq!(total, 123);
        let redirect_ok = "HTTP/2 302\r\ncontent-length: 0\r\n\r\nHTTP/2 200\r\ncontent-length: 10485760\nexpires: Wed, 01 Jan 2031 00:00:00 GMT\r\n\r\n";
        let (ok, _, total, expires) = parse_head_response(redirect_ok);
        assert!(ok); assert_eq!(total, 10485760); assert!(expires.contains("2031"));
    }
    #[test]
    fn extract_links_root_base_and_dotdot() {
        // Bare-origin page: relative link resolves on the same host.
        let links = extract_links(r#"<a href="a.zip">a</a>"#, "https://example.com");
        assert_eq!(links, vec!["https://example.com/a.zip".to_string()]);
        let links = extract_links(r#"<a href="../b.zip">b</a><a href="./c.zip">c</a>"#,
            "https://example.com/dir/page.html");
        assert_eq!(links[0], "https://example.com/b.zip");
        assert_eq!(links[1], "https://example.com/dir/c.zip");
    }
    #[test]
    fn categories_more_types() {
        assert_eq!(category_for("file", "https://x/a.opus", "a.opus"), "media");
        assert_eq!(category_for("file", "https://x/a.avi", "a.avi"), "media");
        assert_eq!(category_for("file", "https://x/a.hwp", "a.hwp"), "doc");
        assert_eq!(category_for("file", "https://x/zip", "zip"), "other");
    }
    #[test]
    fn aria2_tuning_piece_at_least_1m() {
        // aria2 rejects --piece-length below 1M (exit 28); small files
        // used to get 256K and every aria2 download under 64MiB failed.
        for total in [0, 1_048_576, 10_485_760, 67_108_863] {
            let args = aria2_tuning(total, 8);
            assert!(args.iter().any(|a| a == "--piece-length=1M"), "{args:?}");
        }
    }
    #[test]
    fn ytdlp_log_last_destination_wins() {
        let dir = std::env::temp_dir().join("oma-ytdlp-log-test");
        std::fs::create_dir_all(&dir).unwrap();
        let mut job = build_job("https://example.com/v".into(), dir.to_string_lossy().into(),
            String::new(), "video".into(), "auto".into(), 0, 4, 2,
            "m4a".into(), false, false, false, 0, false).unwrap();
        std::fs::write(&job.log_path,
            "[download] Destination: /tmp/x/song.webm\n[download] 100% of 4MiB\n[ExtractAudio] Destination: /tmp/x/song.m4a\n").unwrap();
        job.status = "downloading".into();
        parse_ytdlp_log(&mut job);
        assert_eq!(job.filename, "song.m4a");
        assert_eq!(job.path, "/tmp/x/song.m4a");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
