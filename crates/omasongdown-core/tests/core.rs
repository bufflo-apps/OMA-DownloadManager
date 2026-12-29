use omasongdown_core::*;

#[test]
fn parse_ytdlp_flat_json() {
    let json = r#"{"entries":[
      {"id":"abc","title":"Paranoid Android","uploader":"Radiohead - Topic","duration":387,"webpage_url":"https://www.youtube.com/watch?v=abc","view_count":100,"thumbnails":[{"url":"https://i/t.jpg"}]},
      {"id":"def","title":"Paranoid Android (Live)","channel":"Someone","duration":500,"url":"https://soundcloud.com/x/y"}
    ]}"#;
    let c = parse_candidates(json, "youtube");
    assert_eq!(c.len(), 2);
    assert_eq!(c[0].thumbnail, "https://i/t.jpg");
    assert_eq!(c[1].uploader, "Someone");
    assert_eq!(c[1].url, "https://soundcloud.com/x/y");
}

#[test]
fn scoring_prefers_official_audio_and_duration() {
    let official = Candidate {
        title: "Radiohead - Paranoid Android (Official Audio)".into(),
        uploader: "Radiohead".into(),
        duration: 387.0,
        ..Default::default()
    };
    let live = Candidate {
        title: "Paranoid Android live cover".into(),
        uploader: "Fan".into(),
        duration: 500.0,
        ..Default::default()
    };
    let so = score_candidate(&official, "Paranoid Android", "Radiohead", "", 387.0);
    let sl = score_candidate(&live, "Paranoid Android", "Radiohead", "", 387.0);
    assert!(so > sl + 40, "{so} vs {sl}");
    // Asking for live removes the penalty.
    let sl2 = score_candidate(&live, "Paranoid Android", "Radiohead", "live", 0.0);
    assert!(sl2 > sl);
}

#[test]
fn filename_sanitize_and_pattern() {
    assert_eq!(sanitize_filename("a/b:c*d?e"), "a b c d e");
    let meta = Meta { title: "밤편지".into(), artist: "아이유".into(), album: "Palette".into(), ..Default::default() };
    assert_eq!(render_filename("{artist} - {title}", &meta), "아이유 - 밤편지");
    assert_eq!(render_filename("", &meta), "아이유 - 밤편지");
}

#[test]
fn progress_line_parse() {
    let p = parse_progress_line("DL| 42.5%|1.23MiB/s|00:07").unwrap();
    assert_eq!(p.percent, 42.5);
    assert_eq!(p.speed, "1.23MiB/s");
    assert!(parse_progress_line("[download] something").is_none());
}

#[test]
fn merge_meta_fills_gaps() {
    let per = vec![
        ("iTunes".to_string(), vec![Meta {
            title: "Paranoid Android".into(), artist: "Radiohead".into(),
            album: "OK Computer".into(), year: "1997".into(), genre: "Alternative".into(),
            track: "2".into(), cover_url: "https://i/600.jpg".into(), duration: 387.0,
            ..Default::default()
        }]),
        ("Deezer".to_string(), vec![Meta {
            title: "Paranoid Android".into(), artist: "Radiohead".into(),
            album: "OK Computer".into(), cover_url: "https://d/big.jpg".into(),
            ..Default::default()
        }]),
    ];
    let m = merge_meta(&per, "Paranoid Android", "Radiohead");
    assert_eq!(m.album, "OK Computer");
    assert_eq!(m.year, "1997");
    assert_eq!(m.genre, "Alternative");
    assert_eq!(m.cover_url, "https://i/600.jpg");
    assert_eq!(m.duration, 387.0);
}

#[test]
fn tag_args_embed_cover_for_mp3_not_opus() {
    let meta = Meta { title: "T".into(), artist: "A".into(), ..Default::default() };
    let args = tag_args(
        std::path::Path::new("/tmp/song.mp3"),
        Some(std::path::Path::new("/tmp/cover.jpg")),
        &meta,
        "mp3",
        std::path::Path::new("/tmp/out.mp3"),
    );
    let joined = args.join(" ");
    assert!(joined.contains("-map 1:v"), "{joined}");
    assert!(joined.contains("title=T"));
    assert!(joined.contains("id3v2_version 3"));
    let args = tag_args(
        std::path::Path::new("/tmp/song.opus"),
        Some(std::path::Path::new("/tmp/cover.jpg")),
        &meta,
        "opus",
        std::path::Path::new("/tmp/out.opus"),
    );
    assert!(!args.join(" ").contains("1:v"));
}

#[test]
fn settings_default() {
    let s = Settings::default();
    assert_eq!(s.format, "mp3");
    assert_eq!(s.concurrency, 2);
    assert!(s.sources.contains(&"youtube".to_string()));
    assert_eq!(s.theme, "caramel");
    // v2 설정 파일(theme 없음)도 그대로 읽힌다
    let old: Settings = serde_json::from_str(
        r#"{"output_dir":"/tmp","format":"mp3","quality":"best","concurrency":2,
            "filename_pattern":"{artist} - {title}","lastfm_key":"",
            "sources":["youtube"]}"#,
    )
    .unwrap();
    assert_eq!(old.theme, "caramel");
}

#[test]
fn chain_merge_stamps_depth_parent_and_dedupes() {
    let song = |artist: &str, title: &str, score: f64| SimilarSong {
        artist: artist.into(),
        title: title.into(),
        match_score: score,
        ..Default::default()
    };
    let mut seen = std::collections::HashSet::new();
    seen.insert("radiohead|paranoid android".to_string());
    let mut acc = vec![];
    let added = chain_merge(
        &mut acc,
        &mut seen,
        vec![
            song("Radiohead", "Creep", 0.9),
            song("Radiohead", "Paranoid Android", 0.95), // the seed
            song("Blur", "Song 2", 0.7),
            song("Blur", "Song 2", 0.7), // duplicate inside the level
        ],
        1,
        "Radiohead - Paranoid Android",
    );
    assert_eq!(added, 2);
    assert_eq!(acc[0].depth, 1);
    assert_eq!(acc[0].parent, "Radiohead - Paranoid Android");
    // Second level: Creep leads back to Song 2 (already seen) and onward.
    let added = chain_merge(
        &mut acc,
        &mut seen,
        vec![song("Blur", "Song 2", 0.8), song("Jeff Buckley", "Hallelujah", 0.85)],
        2,
        "Radiohead - Creep",
    );
    assert_eq!(added, 1);
    assert_eq!(acc[2].depth, 2);
    assert_eq!(acc[2].parent, "Radiohead - Creep");
    // Seeds: at most two per artist, best first.
    let seeds = chain_seeds(
        &[
            song("Radiohead", "A", 0.9),
            song("Radiohead", "B", 0.85),
            song("Radiohead", "C", 0.8),
            song("Blur", "D", 0.7),
        ],
        6,
    );
    assert_eq!(seeds.len(), 3);
    assert_eq!(seeds[2].artist, "Blur");
}

#[test]
fn history_db_stores_everything() {
    let dir = std::env::temp_dir().join(format!("oma-songdown-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let path = dir.join("history.db");
    let mut conn = open_history_at(&path).unwrap();

    // Candidate search with every candidate row.
    let search = SearchResult {
        candidates: vec![
            Candidate {
                source: "youtube".into(),
                id: "abc".into(),
                title: "Radiohead - Paranoid Android (Official Audio)".into(),
                uploader: "Radiohead".into(),
                duration: 387.0,
                url: "https://youtube.com/watch?v=abc".into(),
                score: 118,
                ..Default::default()
            },
            Candidate {
                source: "soundcloud".into(),
                title: "Paranoid Android".into(),
                url: "https://soundcloud.com/radiohead/paranoid-android".into(),
                score: 86,
                ..Default::default()
            },
        ],
        log: vec!["youtube: 후보 1개".into(), "soundcloud: 후보 1개".into()],
        history_id: 0,
    };
    let sid = record_search_candidates(
        &mut conn,
        "Paranoid Android",
        "Radiohead",
        "official audio",
        &["youtube".into(), "soundcloud".into()],
        &search,
    )
    .unwrap();

    // Tag lookup: per-source rows plus the merged row.
    let meta = MetaResult {
        meta: Meta {
            title: "Paranoid Android".into(),
            artist: "Radiohead".into(),
            album: "OK Computer".into(),
            year: "1997".into(),
            genre: "Alternative".into(),
            cover_url: "https://i/600.jpg".into(),
            source: "병합".into(),
            ..Default::default()
        },
        per_source: vec![
            ("iTunes".into(), vec![Meta {
                title: "Paranoid Android".into(), artist: "Radiohead".into(),
                album: "OK Computer".into(), source: "iTunes".into(), ..Default::default()
            }]),
            ("Deezer".into(), vec![]),
        ],
        log: vec!["iTunes: 1개 찾음".into(), "Deezer: 0개 찾음".into()],
        history_id: 0,
    };
    let mid = record_meta(&mut conn, "Paranoid Android", "Radiohead", &meta).unwrap();

    // Similar chain with depth and parent.
    let similar = SimilarResult {
        songs: vec![
            SimilarSong {
                title: "Creep".into(), artist: "Radiohead".into(), depth: 1,
                parent: "Radiohead - Paranoid Android".into(), match_score: 0.9,
                ..Default::default()
            },
            SimilarSong {
                title: "Hallelujah".into(), artist: "Jeff Buckley".into(), depth: 2,
                parent: "Radiohead - Creep".into(), match_score: 0.85,
                ..Default::default()
            },
        ],
        log: vec!["[1단계] 1개".into(), "[2단계] 합계 1개".into()],
        history_id: 0,
    };
    let cid = record_similar(&mut conn, "Paranoid Android", "Radiohead", 2, &similar).unwrap();

    // Download start + finish.
    let req = DownloadRequest {
        url: "https://youtube.com/watch?v=abc".into(),
        meta: meta.meta.clone(),
        output_dir: "/tmp".into(),
        format: "mp3".into(),
        quality: "best".into(),
        filename_pattern: "{artist} - {title}".into(),
        source: "youtube".into(),
    };
    let did = record_download_start(&conn, &req).unwrap();
    record_download_finish(
        &conn,
        did,
        "완료",
        "/tmp/Radiohead - Paranoid Android.mp3",
        "",
        &["다운로드 완료".into(), "태그·커버 임베드 완료".into()],
    )
    .unwrap();

    // List: all kinds together, filter, text search.
    let all = history_list(&conn, "", "", 100).unwrap();
    assert_eq!(all.len(), 4);
    assert_eq!(history_list(&conn, "candidates", "", 100).unwrap().len(), 1);
    assert_eq!(history_list(&conn, "similar_chain", "", 100).unwrap().len(), 1);
    assert_eq!(history_list(&conn, "download", "", 100).unwrap().len(), 1);
    assert_eq!(history_list(&conn, "", "Paranoid", 100).unwrap().len(), 4);
    assert_eq!(history_list(&conn, "", "없는곡", 100).unwrap().len(), 0);

    // Detail round-trips every stored row.
    let d = history_detail(&conn, "candidates", sid).unwrap();
    assert_eq!(d.candidates.len(), 2);
    assert_eq!(d.candidates[0].score, 118);
    assert_eq!(d.entry.extra, "official audio");
    assert_eq!(d.log.len(), 2);
    let d = history_detail(&conn, "meta", mid).unwrap();
    assert_eq!(d.metas.len(), 1);
    assert_eq!(d.merged.unwrap().album, "OK Computer");
    let d = history_detail(&conn, "similar_chain", cid).unwrap();
    assert_eq!(d.similars.len(), 2);
    assert_eq!(d.similars[1].depth, 2);
    assert_eq!(d.similars[1].parent, "Radiohead - Creep");
    let d = history_detail(&conn, "download", did).unwrap();
    assert_eq!(d.entry.status, "완료");
    assert_eq!(d.download_url, "https://youtube.com/watch?v=abc");
    assert_eq!(d.download_meta.unwrap().album, "OK Computer");

    let stats = history_stats(&conn).unwrap();
    assert_eq!(stats.searches, 3);
    assert_eq!(stats.candidates, 2);
    assert_eq!(stats.similar_results, 2);
    assert_eq!(stats.downloads_ok, 1);

    // Delete cascades to child rows; clear empties everything.
    history_delete(&conn, "candidates", sid).unwrap();
    assert_eq!(history_stats(&conn).unwrap().candidates, 0);
    history_clear(&conn).unwrap();
    assert_eq!(history_list(&conn, "", "", 100).unwrap().len(), 0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn probe_missing_file() {
    let p = probe_file("/tmp/oma-songdown-no-such-file-xyz.mp3");
    assert!(!p.exists);
    assert_eq!(p.size_bytes, 0);
}

#[test]
fn ytdlp_search_arg_url_goes_bare() {
    assert_eq!(ytdlp_search_arg("ytsearch", 8, "Radiohead Creep"), "ytsearch8:Radiohead Creep");
    assert_eq!(ytdlp_search_arg("scsearch", 5, "x"), "scsearch5:x");
    // Regression: a pasted URL was sent as "1:https://…" and yt-dlp
    // rejected it ("is not a valid URL"), so URL candidates never worked.
    assert_eq!(
        ytdlp_search_arg("", 1, "https://www.youtube.com/watch?v=abc"),
        "https://www.youtube.com/watch?v=abc"
    );
}

#[test]
fn song_url_injection_and_file_scheme_rejected() {
    assert!(omasongdown_core::validate_song_url("https://youtube.com/watch?v=x").is_ok());
    for bad in [
        "--exec=touch /tmp/pwned",
        "-o/tmp/pwned",
        "file:///etc/passwd",
        "file://localhost/etc/passwd",
        "ftp://example.com/song.mp3",
        "https://exa mple.com/x",
        "",
    ] {
        assert!(omasongdown_core::validate_song_url(bad).is_err(), "accepted: {bad}");
    }
}
