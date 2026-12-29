use oma_dm_core::*;

#[test]
fn ssrf_literal_bypasses_blocked() {
    for url in [
        "http://localhost/admin",
        "http://localhost./admin",
        "http://LOCALHOST.:8080/admin",
        "http://foo.localhost/admin",
        "http://localhost.localdomain/admin",
        "http://127.0.0.1/admin",
        "http://127.1/admin",
        "http://127.0.1/admin",
        "http://2130706433/admin",
        "http://0x7f000001/admin",
        "http://0177.0.0.1/admin",
        "http://0.0.0.0/admin",
        "http://[::1]/admin",
        "http://[::1]:8080/admin",
        "http://[0:0:0:0:0:0:0:1]/admin",
        "http://[::ffff:127.0.0.1]/admin",
        "http://[::ffff:7f00:1]/admin",
        "http://[fe80::1]/admin",
        "http://[fd00::1]/admin",
        "http://[fc00::1]/admin",
        "http://10.0.0.5/admin",
        "http://172.16.1.1/admin",
        "http://192.168.0.1/admin",
        "http://169.254.169.254/latest/meta-data/",
        "http://[fd00:ec2::254]/latest/meta-data/",
        "http://100.64.0.1/admin",
        "http://nas.local/admin",
        "http://router.lan/admin",
        "http://user:pass@127.0.0.1/admin",
        "http://example.com@127.0.0.1/admin",
    ] {
        assert!(is_private_host(&host_of(url)), "not blocked: {url} host={}", host_of(url));
    }
    for url in [
        "https://example.com/file.zip",
        "https://cdn.example.co.kr/a.mp3",
        "http://8.8.8.8/file",
        "http://[2606:4700:4700::1111]/file",
        "https://localhost.example.com/file",
    ] {
        assert!(!is_private_host(&host_of(url)), "wrongly blocked: {url}");
    }
}

#[test]
fn host_and_port_parsing() {
    assert_eq!(host_of("http://[::1]:8080/x"), "::1");
    assert_eq!(port_of("http://[::1]:8080/x"), Some(8080));
    assert_eq!(host_of("https://user:pw@Example.COM.:8443/x"), "example.com");
    assert_eq!(port_of("https://example.com/x"), None);
}

#[test]
fn rss_enclosure_extracted() {
    let rss = r#"<?xml version="1.0"?><rss><channel>
      <item><title>ep1</title>
        <enclosure url="https://cdn.example.com/ep1.mp3" length="123" type="audio/mpeg"/>
      </item>
      <item><title>ep2</title>
        <enclosure url='https://cdn.example.com/download?id=42&amp;fmt=mp3' length="9" type="audio/mpeg"/>
      </item>
      <item><media:content url="https://cdn.example.com/ep3" type="audio/mpeg"/></item>
    </channel></rss>"#;
    let links = extract_links(rss, "https://example.com/feed.xml");
    assert_eq!(links.len(), 3, "{links:?}");
    assert_eq!(links[0], "https://cdn.example.com/ep1.mp3");
    assert_eq!(links[1], "https://cdn.example.com/download?id=42&fmt=mp3");
    assert_eq!(links[2], "https://cdn.example.com/ep3");
}

#[test]
fn atom_enclosure_and_html_links() {
    let atom = r#"<feed><entry>
      <link rel="enclosure" href="https://cdn.example.com/ep9" type="audio/mpeg"/>
      <link rel="alternate" href="https://example.com/post"/>
    </entry></feed>"#;
    let links = extract_links(atom, "https://example.com/feed");
    assert_eq!(links, vec!["https://cdn.example.com/ep9".to_string()]);

    let html = r#"<a href="/files/a.zip">a</a><a href=b.pdf>b</a><a href="/about">x</a>"#;
    let links = extract_links(html, "https://example.com/dir/page.html");
    assert_eq!(links.len(), 2, "{links:?}");
}

#[test]
fn mask_secrets_covers_tokens_and_userinfo() {
    assert_eq!(mask_secrets("Cookie: sid=abc"), "Cookie: ***");
    assert!(mask_secrets("GET https://x/f?token=abc123&ok=1")
        .contains("token=***&ok=1"));
    assert!(mask_secrets("https://user:hunter2@example.com/f")
        .contains("user:***@example.com"));
    assert!(mask_secrets("api_key=XYZ&artist=a").contains("api_key=***&"));
    assert_eq!(mask_secrets("plain log line"), "plain log line");
}

#[test]
fn cookie_file_scoped_to_host() {
    let text = netscape_cookie_file("example.com", "sid=abc; theme=dark; bad", true);
    assert!(text.contains("example.com\tFALSE\t/\tTRUE\t0\tsid\tabc"));
    assert!(text.contains("theme\tdark"));
    assert!(!text.contains("bad\t"));
}

#[test]
fn curl_config_escaping() {
    let line = curl_config_line("url", "https://x/f?a=\"b\"\\c");
    assert_eq!(line, "url = \"https://x/f?a=\\\"b\\\"\\\\c\"\n");
}

#[test]
fn sample_ranges_cover_head_mid_tail() {
    assert!(sample_ranges(0).is_empty());
    assert_eq!(sample_ranges(100), vec![(0, 100)]);
    let r = sample_ranges(10_000_000);
    assert_eq!(r.len(), 3);
    assert_eq!(r[0], (0, 65536));
    assert_eq!(r[2].1, 10_000_000);
}

#[test]
fn frontend_payload_allowlist_and_synthesis() {
    let payload = r#"{"bdm-settings":"{\"closeToTray\":true,\"startMinimized\":false,\"minimizeToTray\":true}",
      "bdm-advanced":"{\"proxy\":\"http://127.0.0.1:3128\",\"block_private\":true,\"siteRules\":\"x\"}",
      "bdm-queue":"[{\"url\":\"https://secret.example/f?token=abc\"}]",
      "evil":"x"}"#;
    let clean = sanitize_frontend_payload(payload).unwrap();
    assert!(clean.contains("bdm-settings"));
    assert!(!clean.contains("bdm-queue"), "queue must not enter settings backup: {clean}");
    assert!(!clean.contains("evil"));
    let adv = advanced_json_from_frontend(&clean).unwrap();
    assert!(adv.contains("block_private"));
    assert!(!adv.contains("siteRules"), "frontend-only field stays frontend: {adv}");
    let win = window_json_from_frontend(&clean).unwrap();
    assert!(win.contains("\"close_to_tray\":true"));
    assert!(sanitize_frontend_payload("not json").is_err());
    assert!(sanitize_frontend_payload("[1,2]").is_err());
}

#[test]
fn aria2_control_completed_pieces() {
    // version u16, ext u32, infohash len 0, piece 1MiB, total 3MiB,
    // upload 0, bitfield len 1, bits 10100000 = pieces 0 and 2 done.
    let mut data = Vec::new();
    data.extend_from_slice(&1u16.to_be_bytes());
    data.extend_from_slice(&0u32.to_be_bytes());
    data.extend_from_slice(&0u32.to_be_bytes());
    data.extend_from_slice(&(1024 * 1024u32).to_be_bytes());
    data.extend_from_slice(&(3 * 1024 * 1024u64).to_be_bytes());
    data.extend_from_slice(&0u64.to_be_bytes());
    data.extend_from_slice(&1u32.to_be_bytes());
    data.push(0b1010_0000);
    let path = std::env::temp_dir().join("oma-dm-test.aria2");
    std::fs::write(&path, &data).unwrap();
    let ranges = aria2_completed_ranges(&path).unwrap();
    assert_eq!(ranges, vec![(0, 1024 * 1024), (2 * 1024 * 1024, 3 * 1024 * 1024)]);
    let _ = std::fs::remove_file(&path);
    assert!(aria2_completed_ranges(std::path::Path::new("/nonexistent/x.aria2")).is_none());
}
