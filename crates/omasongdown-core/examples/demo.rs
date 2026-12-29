//! Manual real-network demo: cargo run --release --example demo -- "제목" "가수" [출력폴더]
//! Searches candidates, looks up external tags/cover, downloads the best
//! candidate, then lists similar songs.
use omasongdown_core::*;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let title = args.get(1).cloned().unwrap_or_else(|| "Paranoid Android".into());
    let artist = args.get(2).cloned().unwrap_or_else(|| "Radiohead".into());
    let out = args.get(3).cloned().unwrap_or_else(|| "/tmp/oma-songdown-demo".into());

    let tools = detect_tools();
    println!("ffmpeg: {} {}", tools.ffmpeg.found, tools.ffmpeg.version);
    println!("yt-dlp: {} {}", tools.ytdlp.found, tools.ytdlp.version);
    println!("deno: {} {}", tools.deno.found, tools.deno.version);

    let meta = lookup_meta(&title, &artist, "");
    for l in &meta.log {
        println!("[meta] {l}");
    }
    println!("[meta] 병합: {:?}", meta.meta);

    let search = search_candidates(
        &title,
        &artist,
        "",
        &["youtube".into(), "soundcloud".into()],
        8,
        meta.meta.duration,
    );
    for l in &search.log {
        println!("[search] {l}");
    }
    for c in &search.candidates {
        println!("[cand] {}점 {} {}초 {}", c.score, c.source, c.duration, c.title);
    }
    let best = search.candidates.first().expect("후보 없음");
    println!("[download] {}", best.url);
    let req = DownloadRequest {
        url: best.url.clone(),
        meta: meta.meta.clone(),
        output_dir: out,
        format: "mp3".into(),
        quality: "best".into(),
        filename_pattern: "{artist} - {title}".into(),
        source: best.source.clone(),
    };
    let result = download_song(&req, Arc::new(AtomicBool::new(false)), |p| {
        if p.percent > 0.0 {
            println!("[progress] {:.1}% {} {}", p.percent, p.speed, p.status);
        }
    })
    .expect("다운로드 실패");
    for l in &result.log {
        println!("[dl] {l}");
    }
    println!("[done] {}", result.path);

    let similar = similar_songs(&title, &artist, "", 20);
    for l in &similar.log {
        println!("[similar] {l}");
    }
    for s in &similar.songs {
        println!("[similar] {} - {} ({})", s.artist, s.title, s.reason);
    }
}
