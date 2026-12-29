//! Pure helpers for OMA-DownloadManager, split out so they can be unit
//! tested without the Tauri/WebKit stack: SSRF host classification,
//! RSS/HTML link extraction, secret masking for logs, curl config
//! escaping, Netscape cookie files and resume-verification sampling.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// Host part of a URL, normalized: userinfo and port stripped, IPv6
/// brackets removed, lowercased, trailing root dots removed
/// (`localhost.` == `localhost`), zone id dropped.
pub fn host_of(url: &str) -> String {
    let rest = url.split("://").nth(1).unwrap_or("");
    let hostport = rest.split(['/', '?', '#']).next().unwrap_or("");
    let hostport = hostport.rsplit('@').next().unwrap_or(hostport);
    let host = if let Some(end) = hostport.find(']') {
        // [::1]:8080 / [::ffff:127.0.0.1]
        hostport[..end].trim_start_matches('[')
    } else {
        hostport.split(':').next().unwrap_or("")
    };
    let host = host.split('%').next().unwrap_or(host); // zone id fe80::1%25eth0
    host.trim().trim_end_matches('.').to_lowercase()
}

/// Port explicitly written in the URL authority, if any.
pub fn port_of(url: &str) -> Option<u16> {
    let rest = url.split("://").nth(1).unwrap_or("");
    let hostport = rest.split(['/', '?', '#']).next().unwrap_or("");
    let hostport = hostport.rsplit('@').next().unwrap_or(hostport);
    let tail = if let Some(end) = hostport.find(']') {
        hostport[end + 1..].strip_prefix(':')?
    } else {
        hostport.rsplit_once(':')?.1
    };
    tail.parse().ok()
}

fn parse_ipv4_part(part: &str) -> Option<u64> {
    let p = part.trim();
    if p.is_empty() {
        return None;
    }
    if let Some(hex) = p.strip_prefix("0x").or_else(|| p.strip_prefix("0X")) {
        u64::from_str_radix(hex, 16).ok()
    } else if p.len() > 1 && p.starts_with('0') && p.chars().all(|c| c.is_ascii_digit()) {
        // inet_aton octal form: 0177.0.0.1 == 127.0.0.1
        u64::from_str_radix(p, 8).ok()
    } else if p.chars().all(|c| c.is_ascii_digit()) {
        p.parse().ok()
    } else {
        None
    }
}

/// Parse an IP literal the way inet_aton/curl accept it, not only the
/// canonical dotted form: `2130706433`, `0x7f000001`, `0177.0.0.1`,
/// `127.1` and `127.0.1` are all 127.0.0.1. IPv6 forms go through the
/// std parser (which also handles ::ffff:127.0.0.1).
pub fn parse_ip_loose(host: &str) -> Option<IpAddr> {
    let host = host.trim().trim_end_matches('.');
    if let Ok(ip) = host.parse::<IpAddr>() {
        return Some(ip);
    }
    let parts: Vec<&str> = host.split('.').collect();
    if parts.len() > 4 {
        return None;
    }
    let mut nums = Vec::new();
    for p in &parts {
        nums.push(parse_ipv4_part(p)?);
    }
    // inet_aton: the last part fills the remaining bytes.
    let n = nums.len();
    for (i, v) in nums.iter().enumerate() {
        let bits = if i + 1 == n { 8 * (5 - n) } else { 8 };
        if *v >= (1u64 << bits) {
            return None;
        }
    }
    let mut addr: u32 = 0;
    for (i, v) in nums.iter().enumerate() {
        if i + 1 == n {
            addr |= *v as u32;
        } else {
            addr |= (*v as u32) << (24 - 8 * i);
        }
    }
    Some(IpAddr::V4(Ipv4Addr::from(addr)))
}

fn ipv4_is_non_public(v: Ipv4Addr) -> bool {
    let o = v.octets();
    v.is_private()
        || v.is_loopback()
        || v.is_link_local()
        || v.is_unspecified()
        || v.is_multicast()
        || v.is_broadcast()
        || o[0] == 0 // 0.0.0.0/8 "this host"
        || (o[0] == 100 && (64..128).contains(&o[1])) // CGNAT 100.64/10
        || (o[0] == 192 && o[1] == 0 && o[2] == 0) // 192.0.0.0/24
        || (o[0] == 192 && o[1] == 0 && o[2] == 2) // TEST-NET-1
        || (o[0] == 198 && o[1] == 51 && o[2] == 100) // TEST-NET-2
        || (o[0] == 203 && o[1] == 0 && o[2] == 113) // TEST-NET-3
        || (o[0] == 198 && (o[1] == 18 || o[1] == 19)) // benchmarking
        || o[0] >= 240 // reserved
}

fn ipv6_is_non_public(v: Ipv6Addr) -> bool {
    let seg = v.segments();
    if v.is_loopback() || v.is_unspecified() || v.is_multicast() {
        return true;
    }
    if (seg[0] & 0xfe00) == 0xfc00 {
        return true; // unique-local fc00::/7
    }
    if (seg[0] & 0xffc0) == 0xfe80 {
        return true; // link-local fe80::/10
    }
    if (seg[0] & 0xffc0) == 0xfec0 {
        return true; // site-local fec0::/10 (deprecated)
    }
    if seg[0] == 0x2001 && seg[1] == 0x0db8 {
        return true; // documentation
    }
    // IPv4-mapped ::ffff:a.b.c.d and IPv4-compatible ::a.b.c.d
    if seg[..5] == [0, 0, 0, 0, 0] && (seg[5] == 0xffff || seg[5] == 0) {
        let v4 = Ipv4Addr::new((seg[6] >> 8) as u8, seg[6] as u8,
                               (seg[7] >> 8) as u8, seg[7] as u8);
        return ipv4_is_non_public(v4);
    }
    // 6to4 2002:XXXX:XXXX:: embeds the IPv4 relay address.
    if seg[0] == 0x2002 {
        let v4 = Ipv4Addr::new((seg[1] >> 8) as u8, seg[1] as u8,
                               (seg[2] >> 8) as u8, seg[2] as u8);
        return ipv4_is_non_public(v4);
    }
    // Teredo 2001:0000:server... embeds the server IPv4.
    if seg[0] == 0x2001 && seg[1] == 0 {
        let v4 = Ipv4Addr::new((seg[2] >> 8) as u8, seg[2] as u8,
                               (seg[3] >> 8) as u8, seg[3] as u8);
        return ipv4_is_non_public(v4);
    }
    false
}

pub fn ip_is_non_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => ipv4_is_non_public(v),
        IpAddr::V6(v) => ipv6_is_non_public(v),
    }
}

/// True for hosts that must never be fetched when the SSRF guard
/// ("block private/internal addresses") is on: localhost in all its
/// spellings, mDNS/LAN suffixes, and every non-public IP literal form.
pub fn is_private_host(host: &str) -> bool {
    let host = host.trim().trim_end_matches('.').to_lowercase();
    if host.is_empty() {
        return true;
    }
    if host == "localhost"
        || host.ends_with(".localhost")
        || host == "localhost.localdomain"
        || host.ends_with(".local")
        || host.ends_with(".lan")
        || host.ends_with(".home")
        || host.ends_with(".internal")
        || host.ends_with(".intranet")
        || host.ends_with(".corp")
    {
        return true;
    }
    match parse_ip_loose(&host) {
        Some(ip) => ip_is_non_public(ip),
        None => false,
    }
}

/// Resolve a hostname and report whether ANY resulting address is
/// non-public (DNS names pointing inside, /etc/hosts entries).
/// Resolution failure is not treated as private: the downloader will
/// fail on its own, and literal forms are already caught above.
/// Callers must still expect a TOCTOU gap (the downloader re-resolves).
pub fn host_resolves_private(host: &str, port: u16) -> bool {
    use std::net::ToSocketAddrs;
    if parse_ip_loose(host).is_some() {
        return is_private_host(host);
    }
    match (host, port).to_socket_addrs() {
        Ok(addrs) => addrs.into_iter().any(|a| ip_is_non_public(a.ip())),
        Err(_) => false,
    }
}

/// Full SSRF check for one URL (literal + resolved).
pub fn url_is_private(url: &str) -> bool {
    let host = host_of(url);
    if is_private_host(&host) {
        return true;
    }
    let port = port_of(url).unwrap_or(if url.to_lowercase().starts_with("https:") {
        443
    } else {
        80
    });
    host_resolves_private(&host, port)
}

/// Mask credentials in a log line before it is shown or exported:
/// Cookie/Authorization headers, token-like key=value pairs, URL
/// userinfo passwords and sensitive query parameters.
pub fn mask_secrets(line: &str) -> String {
    let mut out = line.to_string();
    // Header-style: "Cookie: ..." / "Authorization: ..." mask to end.
    for key in ["cookie:", "authorization:", "x-oma-token:", "proxy-authorization:"] {
        let lower = out.to_lowercase();
        if let Some(pos) = lower.find(key) {
            out = format!("{} ***", out[..pos + key.len()].trim_end());
        }
    }
    // key=value pairs (query strings, form data, config echoes).
    for key in ["cookie=", "token=", "api_key=", "apikey=", "api-key=",
                "password=", "passwd=", "secret=", "access_token=",
                "auth=", "signature=", "sig=", "key="] {
        loop {
            let lower = out.to_lowercase();
            let mut search_from = 0usize;
            let mut replaced = false;
            while let Some(rel) = lower[search_from..].find(key) {
                let pos = search_from + rel;
                let val_start = pos + key.len();
                if out[val_start..].starts_with("***") {
                    search_from = val_start + 3;
                    continue;
                }
                let val_end = out[val_start..]
                    .find(|c: char| c == '&' || c == ' ' || c == '"' || c == '\'' || c == ';')
                    .map(|i| val_start + i)
                    .unwrap_or(out.len());
                out = format!("{}***{}", &out[..val_start], &out[val_end..]);
                replaced = true;
                break;
            }
            if !replaced {
                break;
            }
        }
    }
    // URL userinfo: scheme://user:pass@host -> scheme://user:***@host
    if let Some(scheme_end) = out.find("://") {
        let rest = &out[scheme_end + 3..];
        if let Some(at) = rest.find('@') {
            let authority = &rest[..at];
            if let Some(colon) = authority.find(':') {
                let abs = scheme_end + 3 + colon + 1;
                let abs_at = scheme_end + 3 + at;
                out = format!("{}***{}", &out[..abs], &out[abs_at..]);
            }
        }
    }
    out
}

/// Escape a value for a curl config file (`-K`): double-quoted, with
/// backslash/quote escaped and control characters removed. Passing
/// secrets this way (file mode 0600, or stdin) keeps them out of the
/// process argument list visible in `ps` / /proc.
pub fn curl_config_line(key: &str, value: &str) -> String {
    let mut esc = String::new();
    for c in value.chars() {
        match c {
            '\\' => esc.push_str("\\\\"),
            '"' => esc.push_str("\\\""),
            c if c.is_control() => {}
            c => esc.push(c),
        }
    }
    format!("{} = \"{}\"\n", key, esc)
}

/// Netscape cookie-file content for a `Cookie:` header value, scoped
/// to exactly `host` (host-only, no subdomains). curl/aria2/yt-dlp
/// only send these cookies to that host, so a redirect to another
/// host does not leak them — unlike a raw Cookie header, which curl
/// resends to every redirect target.
pub fn netscape_cookie_file(host: &str, cookie_header: &str, secure: bool) -> String {
    let host = host.trim().trim_end_matches('.').to_lowercase();
    let mut out = String::from("# Netscape HTTP Cookie File\n");
    for pair in cookie_header.split(';') {
        let pair = pair.trim();
        let Some((name, value)) = pair.split_once('=') else { continue };
        let name = name.trim();
        if name.is_empty()
            || name.chars().any(|c| c.is_control() || c == '\t' || c == ' ')
        {
            continue;
        }
        let value: String = value.trim().chars()
            .filter(|c| !c.is_control() && *c != '\t')
            .collect();
        out.push_str(&format!(
            "{}\tFALSE\t/\t{}\t0\t{}\t{}\n",
            host,
            if secure { "TRUE" } else { "FALSE" },
            name,
            value
        ));
    }
    out
}

/// Byte windows used to verify that an existing (partial or complete)
/// file really is the start/content of the remote file before we
/// resume onto it or call it done: head, middle and tail samples of
/// up to 64 KiB inside the bytes already on disk.
pub fn sample_ranges(existing_len: u64) -> Vec<(u64, u64)> {
    const WINDOW: u64 = 65536;
    if existing_len == 0 {
        return Vec::new();
    }
    let mut ranges = Vec::new();
    let mut push = |start: u64| {
        let end = (start + WINDOW).min(existing_len);
        if start < end && !ranges.contains(&(start, end)) {
            ranges.push((start, end));
        }
    };
    push(0);
    if existing_len > WINDOW {
        push(existing_len / 2 - WINDOW / 2);
        push(existing_len - WINDOW);
    }
    ranges
}

/// Resolve "." / ".." segments in an absolute http(s) URL path.
pub fn normalize_url_path(url: &str) -> String {
    let Some((scheme_host, path)) = url.split_once("://")
        .and_then(|(s, rest)| rest.split_once('/').map(|(h, p)| (format!("{s}://{h}"), p)))
    else { return url.to_string() };
    let (path, suffix) = match path.find(['?', '#']) {
        Some(i) => (&path[..i], &path[i..]),
        None => (path, ""),
    };
    let mut segs: Vec<&str> = Vec::new();
    for seg in path.split('/') {
        match seg {
            "" | "." => {}
            ".." => { segs.pop(); }
            s => segs.push(s),
        }
    }
    format!("{}/{}{}", scheme_host, segs.join("/"), suffix)
}

fn decode_entities(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&#38;", "&")
        .replace("&#x26;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
}

/// Extract downloadable links from HTML or an RSS/Atom feed: ordinary
/// href/src links with a downloadable extension, plus RSS
/// `<enclosure url=...>`, Atom `<link rel="enclosure" href=...>` and
/// Media RSS `<media:content url=...>` entries (podcast files often
/// have no file extension in the URL, so enclosures are kept as-is).
pub fn extract_links(html: &str, base: &str) -> Vec<String> {
    const EXTS: [&str; 28] = ["zip","tar","gz","xz","bz2","7z","rar","zst","iso","img",
        "appimage","deb","rpm","pdf","epub","mp4","mkv","webm","mp3","flac","ogg","wav","m4a","torrent",
        "opus","avi","mov","ts"];
    let origin = base.split('/').take(3).collect::<Vec<_>>().join("/");
    let clean_base = base.split(['?', '#']).next().unwrap_or(base);
    let base_dir = if clean_base.ends_with('/') {
        clean_base.trim_end_matches('/').to_string()
    } else if clean_base.len() <= origin.len() {
        origin.clone()
    } else {
        clean_base.rsplit_once('/').map(|(d, _)| d.to_string()).unwrap_or_else(|| origin.clone())
    };
    let resolve = |raw: &str| -> String {
        let raw = decode_entities(raw.trim());
        if raw.to_lowercase().starts_with("magnet:?") {
            raw
        } else if raw.starts_with("http://") || raw.starts_with("https://")
            || raw.starts_with("ftp://") || raw.starts_with("ftps://") {
            raw
        } else if let Some(r) = raw.strip_prefix("//") {
            format!("{}://{}", base.split("://").next().unwrap_or("https"), r)
        } else if raw.starts_with('/') {
            normalize_url_path(&format!("{}{}", origin, raw))
        } else {
            normalize_url_path(&format!("{}/{}", base_dir, raw))
        }
    };
    let mut out: Vec<String> = Vec::new();
    let push = |abs: String, out: &mut Vec<String>| {
        if !abs.is_empty() && !out.contains(&abs) && out.len() < 200 {
            out.push(abs);
        }
    };
    let lower = html.to_ascii_lowercase(); // same byte length, safe slicing

    // Attribute value after `name=` at byte offset `start` in the
    // lowercased copy; returns (value, next scan offset). Handles
    // double-quoted, single-quoted and unquoted values.
    let attr_value = |html: &str, start: usize| -> Option<(String, usize)> {
        let rest = &html[start..];
        let rest = rest.trim_start();
        let skipped = html[start..].len() - rest.len();
        if let Some(r) = rest.strip_prefix('"') {
            let end = r.find('"')?;
            Some((r[..end].to_string(), start + skipped + 1 + end + 1))
        } else if let Some(r) = rest.strip_prefix('\'') {
            let end = r.find('\'')?;
            Some((r[..end].to_string(), start + skipped + 1 + end + 1))
        } else {
            let end = rest.find(|c: char| c.is_whitespace() || c == '>' || c == '/')
                .unwrap_or(rest.len());
            if end == 0 {
                None
            } else {
                Some((rest[..end].to_string(), start + skipped + end))
            }
        }
    };

    // RSS enclosures / Media RSS: keep regardless of extension.
    for tag in ["<enclosure", "<media:content", "<media:group"] {
        let mut pos = 0usize;
        while let Some(found) = lower[pos..].find(tag) {
            let tag_start = pos + found;
            let tag_end = lower[tag_start..].find('>')
                .map(|i| tag_start + i).unwrap_or(lower.len());
            if let Some(u) = lower[tag_start..tag_end].find("url=") {
                if let Some((raw, _)) = attr_value(html, tag_start + u + 4) {
                    let abs = resolve(&raw);
                    if abs.starts_with("http://") || abs.starts_with("https://") {
                        push(abs, &mut out);
                    }
                }
            }
            pos = tag_end + 1;
            if pos >= lower.len() {
                break;
            }
        }
    }

    // Ordinary href/src links (also covers Atom enclosure links,
    // whose href usually ends in a media extension).
    for attr in ["href=", "src="] {
        let mut pos = 0usize;
        while let Some(found) = lower[pos..].find(attr) {
            let start = pos + found + attr.len();
            let Some((raw, next)) = attr_value(html, start) else {
                pos = start;
                continue;
            };
            pos = next;
            let raw_t = raw.trim();
            if raw_t.is_empty() || raw_t.starts_with('#')
                || raw_t.to_lowercase().starts_with("javascript:")
                || raw_t.to_lowercase().starts_with("mailto:")
                || raw_t.to_lowercase().starts_with("data:") {
                continue;
            }
            // Atom <link rel="enclosure" ...>: keep even without ext.
            let tag_start = lower[..pos].rfind('<').unwrap_or(0);
            let is_enclosure_link = lower[tag_start..pos].contains("rel=\"enclosure\"")
                || lower[tag_start..pos].contains("rel='enclosure'");
            let abs = resolve(raw_t);
            let clean = abs.split(['?', '#']).next().unwrap_or("").to_lowercase();
            let ext = clean.rsplit('.').next().unwrap_or("");
            if EXTS.contains(&ext)
                || abs.to_lowercase().starts_with("magnet:?")
                || (is_enclosure_link
                    && (abs.starts_with("http://") || abs.starts_with("https://")))
            {
                push(abs, &mut out);
                if out.len() >= 200 {
                    return out;
                }
            }
        }
    }
    out
}

/// Compare dotted numeric versions ("v0.15.0" vs "0.14.0").
pub fn version_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let parse = |s: &str| s.trim().trim_start_matches('v')
        .split('.').map(|p| p.trim().parse::<u64>().unwrap_or(0)).collect::<Vec<_>>();
    let (pa, pb) = (parse(a), parse(b));
    for i in 0..pa.len().max(pb.len()) {
        match pa.get(i).unwrap_or(&0).cmp(pb.get(i).unwrap_or(&0)) {
            std::cmp::Ordering::Equal => continue,
            other => return other,
        }
    }
    std::cmp::Ordering::Equal
}

/// localStorage keys that hold user settings (not queue/history).
/// Settings backup/restore must include these: the backend files alone
/// do not describe the UI state, and on startup the frontend pushes
/// its localStorage values back over the backend files — restoring
/// only the backend files was therefore undone by the next launch.
pub const FRONTEND_SETTING_KEYS: [&str; 7] = [
    "bdm-settings", "bdm-dir", "bdm-advanced", "bdm-theme", "bdm-lang",
    "omasongdown-queue-height", "omasongdown-queue-collapsed",
];

/// Validate a frontend settings payload (JSON object of
/// allowlisted key -> string) and return it re-serialized with only
/// the allowlisted keys. Size-capped.
pub fn sanitize_frontend_payload(text: &str) -> Result<String, String> {
    if text.len() > 1_048_576 {
        return Err("frontend settings payload too large".into());
    }
    let v: serde_json::Value = serde_json::from_str(text)
        .map_err(|e| format!("frontend settings not JSON: {e}"))?;
    let obj = v.as_object().ok_or("frontend settings not an object")?;
    let mut out = serde_json::Map::new();
    for key in FRONTEND_SETTING_KEYS {
        if let Some(val) = obj.get(key).and_then(|x| x.as_str()) {
            if val.len() > 262_144 {
                return Err(format!("frontend setting {key} too large"));
            }
            out.insert(key.into(), serde_json::Value::String(val.to_string()));
        }
    }
    Ok(serde_json::Value::Object(out).to_string())
}

/// Backend advanced.json content synthesized from the frontend's
/// bdm-advanced value, so a backup taken from the UI is self-consistent
/// even if the last set_advanced call had not landed yet.
pub fn advanced_json_from_frontend(frontend_text: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(frontend_text).ok()?;
    let adv_text = v.get("bdm-advanced")?.as_str()?;
    let adv: serde_json::Value = serde_json::from_str(adv_text).ok()?;
    let obj = adv.as_object()?;
    const KEYS: [&str; 20] = [
        "proxy", "iface", "auto_tune", "http3", "block_private",
        "seed_ratio", "bt_select_files", "bt_priority", "sequential",
        "cookie_profile", "yt_external_aria2", "allowed_header_hosts",
        "post_extract", "post_move_dir", "post_name_rule", "post_script",
        "webhook", "classify_enabled", "classify_preset", "update_url",
    ];
    let mut out = serde_json::Map::new();
    for key in KEYS {
        if let Some(val) = obj.get(key) {
            out.insert(key.into(), val.clone());
        }
    }
    Some(serde_json::Value::Object(out).to_string())
}

/// Backend window settings.json synthesized from bdm-settings.
pub fn window_json_from_frontend(frontend_text: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(frontend_text).ok()?;
    let settings_text = v.get("bdm-settings")?.as_str()?;
    let settings: serde_json::Value = serde_json::from_str(settings_text).ok()?;
    let get = |k: &str| settings.get(k).and_then(|x| x.as_bool()).unwrap_or(false);
    Some(serde_json::json!({
        "start_minimized": get("startMinimized"),
        "close_to_tray": get("closeToTray"),
        "minimize_to_tray": get("minimizeToTray"),
    }).to_string())
}

/// Write a file atomically (tmp + fsync + rename + dir fsync) so a
/// crash mid-write cannot leave half-written settings behind.
/// `private` forces mode 0600 from the first byte.
pub fn write_atomic_mode(path: &std::path::Path, contents: &[u8],
                         private: bool) -> Result<(), String> {
    use std::io::Write as _;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        #[cfg(unix)]
        if private {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(parent,
                std::fs::Permissions::from_mode(0o700));
        }
    }
    let uniq = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos()).unwrap_or(0);
    let tmp = path.with_extension(format!("tmp-{}-{}", std::process::id(), uniq));
    {
        let mut f = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
        #[cfg(unix)]
        if private {
            use std::os::unix::fs::PermissionsExt;
            let _ = f.set_permissions(std::fs::Permissions::from_mode(0o600));
        }
        f.write_all(contents).map_err(|e| e.to_string())?;
        f.sync_all().map_err(|e| e.to_string())?;
    }
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        e.to_string()
    })?;
    #[cfg(unix)]
    if let Some(parent) = path.parent() {
        if let Ok(dir) = std::fs::File::open(parent) {
            let _ = dir.sync_all();
        }
    }
    Ok(())
}

/// Read a JSON settings file; a corrupt file is moved aside to
/// `<name>.corrupt-<ts>` instead of being silently treated as empty
/// and overwritten by the next save.
pub fn read_json_file(path: &std::path::Path) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    if serde_json::from_str::<serde_json::Value>(&text).is_ok() {
        return Some(text);
    }
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs()).unwrap_or(0);
    let backup = path.with_extension(format!("corrupt-{ts}"));
    let _ = std::fs::rename(path, &backup);
    None
}

/// Completed piece ranges from an aria2 control file, so sampling an
/// aria2 partial only reads pieces aria2 actually finished (the rest
/// of the file is holes). Control format: version u16, ext u32,
/// infohash len u32 + bytes, piece length u32, total u64, upload u64,
/// bitfield len u32 + bitfield (MSB first), ...
pub fn aria2_completed_ranges(control: &std::path::Path) -> Option<Vec<(u64, u64)>> {
    let data = std::fs::read(control).ok()?;
    let u32_at = |off: usize| -> Option<u32> {
        data.get(off..off + 4)
            .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    };
    let u64_at = |off: usize| -> Option<u64> {
        data.get(off..off + 8)
            .map(|b| u64::from_be_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]))
    };
    let mut off = 6usize; // version + ext
    let ih_len = u32_at(off)? as usize;
    off += 4 + ih_len;
    let piece_len = u32_at(off)? as u64;
    off += 4;
    let total = u64_at(off)?;
    off += 16; // total + upload length
    let bf_len = u32_at(off)? as usize;
    off += 4;
    let bitfield = data.get(off..off + bf_len)?;
    if piece_len == 0 || total == 0 {
        return None;
    }
    let pieces = total.div_ceil(piece_len);
    let mut ranges = Vec::new();
    for i in 0..pieces {
        let byte = bitfield.get((i / 8) as usize).copied().unwrap_or(0);
        if byte & (0x80 >> (i % 8)) != 0 {
            let start = i * piece_len;
            let end = ((i + 1) * piece_len).min(total);
            ranges.push((start, end));
            if ranges.len() >= 3 {
                break; // head pieces are enough proof
            }
        }
    }
    Some(ranges)
}
