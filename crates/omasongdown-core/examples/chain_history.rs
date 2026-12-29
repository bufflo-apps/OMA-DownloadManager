//! Real-network check for v2: similar chain (depth 2), record the search,
//! candidates, meta, similar and a download into a history DB, read it
//! all back, and probe a downloaded file for the in-app player.
//! cargo run --release --example chain_history -- [db-path]
use omasongdown_core::*;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

fn main() {
    let db = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "/tmp/oma-songdown-v2-test/history.db".into());
    let _ = std::fs::remove_file(&db);
    let mut conn = open_history_at(std::path::Path::new(&db)).expect("DB 열기 실패");
    println!("[db] {db}");

    let (title, artist) = ("Paranoid Android", "Radiohead");

    // 1) External tags/cover, stored.
    let meta = lookup_meta(title, artist, "");
    for l in &meta.log {
        println!("[meta] {l}");
    }
    let mid = record_meta(&mut conn, title, artist, &meta).expect("meta 저장 실패");
    println!("[db] 태그 조회 저장 #{mid}, 병합: {} - {} / {}", meta.meta.artist, meta.meta.title, meta.meta.album);

    // 2) Candidate search, stored with every candidate.
    let search = search_candidates(
        title,
        artist,
        "",
        &["youtube".into(), "soundcloud".into()],
        8,
        meta.meta.duration,
    );
    for l in &search.log {
        println!("[search] {l}");
    }
    let sid = record_search_candidates(
        &mut conn,
        title,
        artist,
        "",
        &["youtube".into(), "soundcloud".into()],
        &search,
    )
    .expect("후보 저장 실패");
    println!("[db] 후보 검색 저장 #{sid}, 후보 {}개", search.candidates.len());

    // 3) Similar chain depth 2: similar, then similar of those.
    let chain = similar_chain(title, artist, "", 2, 120);
    for l in &chain.log {
        println!("[chain] {l}");
    }
    let d1 = chain.songs.iter().filter(|s| s.depth == 1).count();
    let d2 = chain.songs.iter().filter(|s| s.depth == 2).count();
    println!("[chain] 1단계 {d1}개, 2단계 {d2}개, 합계 {}개", chain.songs.len());
    for s in chain.songs.iter().filter(|s| s.depth == 2).take(8) {
        println!("[chain]   2단계 {} - {} (← {})", s.artist, s.title, s.parent);
    }
    assert!(d1 > 0, "1단계 유사곡 없음");
    assert!(d2 > 0, "2단계 유사곡 없음");
    let cid = record_similar(&mut conn, title, artist, 2, &chain).expect("유사곡 저장 실패");
    println!("[db] 유사곡 이어찾기 저장 #{cid}");

    // 4) Download the best candidate, stored start+finish, then probe it
    //    the way the in-app player check does.
    let best = search.candidates.first().expect("후보 없음");
    let out_dir = "/tmp/oma-songdown-v2-test/music".to_string();
    let req = DownloadRequest {
        url: best.url.clone(),
        meta: meta.meta.clone(),
        output_dir: out_dir,
        format: "mp3".into(),
        quality: "best".into(),
        filename_pattern: "{artist} - {title}".into(),
        source: best.source.clone(),
    };
    let did = record_download_start(&conn, &req).expect("다운로드 저장 실패");
    match download_song(&req, Arc::new(AtomicBool::new(false)), |_| {}) {
        Ok(r) => {
            record_download_finish(&conn, did, "완료", &r.path, "", &r.log).unwrap();
            println!("[download] 완료 #{did}: {}", r.path);
            let probe = probe_file(&r.path);
            println!(
                "[probe] exists={} size={} duration={:.1} codec={} bitrate={} cover={} tags={} - {} / {} / {} / {}",
                probe.exists, probe.size_bytes, probe.duration, probe.codec,
                probe.bitrate, probe.has_cover, probe.artist, probe.title,
                probe.album, probe.year, probe.genre
            );
            assert!(probe.exists && probe.size_bytes > 100_000, "다운로드 파일 이상");
            assert!(probe.duration > 60.0, "길이 이상: {}", probe.duration);
        }
        Err(e) => {
            record_download_finish(&conn, did, "실패", "", &e, &[]).unwrap();
            panic!("다운로드 실패: {e}");
        }
    }

    // 5) Read everything back.
    let stats = history_stats(&conn).unwrap();
    println!(
        "[db] 통계: 검색 {}건, 후보 {}개, 태그 {}개, 유사곡 {}개, 다운로드 {}/{} 완료",
        stats.searches, stats.candidates, stats.meta_results, stats.similar_results,
        stats.downloads_ok, stats.downloads
    );
    let list = history_list(&conn, "", "Paranoid", 100).unwrap();
    println!("[db] 'Paranoid' 기록 {}건", list.len());
    for e in &list {
        println!("[db]   #{} {} {} - {} 결과 {}개 {}", e.id, e.kind, e.artist, e.title, e.result_count, e.status);
    }
    assert_eq!(list.len(), 4);
    let detail = history_detail(&conn, "similar_chain", cid).unwrap();
    assert_eq!(detail.similars.len(), chain.songs.len());
    assert!(detail.similars.iter().any(|s| s.depth == 2 && !s.parent.is_empty()));
    let detail = history_detail(&conn, "candidates", sid).unwrap();
    assert_eq!(detail.candidates.len(), search.candidates.len());
    println!("[ok] 체인·DB 저장·조회·재생 확인 검사 전부 통과");
}
