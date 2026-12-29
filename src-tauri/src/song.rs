//! OMA-SongDown 통합 (노래 탭). 설정 ~/.config/oma-songdown/settings.json,
//! 이력 DB ~/.local/share/oma-songdown/history.db 그대로 사용해 기존 데이터 호환 유지.
use omasongdown_core as core;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, State};

#[derive(Default)]
pub struct SongDownloads(Mutex<HashMap<String, Arc<AtomicBool>>>);

#[derive(Clone, Serialize)]
struct ProgressEvent {
    id: String,
    percent: f64,
    speed: String,
    eta: String,
    status: String,
}

#[tauri::command]
pub fn song_version() -> String {
    core::VERSION.into()
}

#[tauri::command]
pub async fn song_detect_tools() -> core::Tools {
    tauri::async_runtime::spawn_blocking(core::detect_tools)
        .await
        .unwrap_or_default()
}

#[tauri::command]
pub async fn song_install_tools(which: Vec<String>) -> Result<Vec<String>, String> {
    tauri::async_runtime::spawn_blocking(move || core::install_tools(&which))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn song_search_candidates(
    title: String,
    artist: String,
    extra: String,
    sources: Vec<String>,
    limit: usize,
    want_duration: f64,
) -> core::SearchResult {
    tauri::async_runtime::spawn_blocking(move || {
        let mut r = core::search_candidates(&title, &artist, &extra, &sources, limit, want_duration);
        if let Ok(mut conn) = core::open_history() {
            r.history_id = core::record_search_candidates(
                &mut conn, &title, &artist, &extra, &sources, &r,
            )
            .unwrap_or(0);
        }
        r
    })
    .await
    .unwrap_or_default()
}

#[tauri::command]
pub async fn song_lookup_meta(title: String, artist: String, lastfm_key: String) -> core::MetaResult {
    tauri::async_runtime::spawn_blocking(move || {
        let mut r = core::lookup_meta(&title, &artist, &lastfm_key);
        if let Ok(mut conn) = core::open_history() {
            r.history_id = core::record_meta(&mut conn, &title, &artist, &r).unwrap_or(0);
        }
        r
    })
        .await
        .unwrap_or_default()
}

#[tauri::command]
pub async fn song_similar_songs(
    title: String,
    artist: String,
    lastfm_key: String,
    limit: usize,
) -> core::SimilarResult {
    tauri::async_runtime::spawn_blocking(move || {
        let mut r = core::similar_songs(&title, &artist, &lastfm_key, limit);
        if let Ok(mut conn) = core::open_history() {
            r.history_id = core::record_similar(&mut conn, &title, &artist, 1, &r).unwrap_or(0);
        }
        r
    })
        .await
        .unwrap_or_default()
}


#[tauri::command]
pub async fn song_similar_chain(
    title: String,
    artist: String,
    lastfm_key: String,
    depth: usize,
    limit: usize,
) -> core::SimilarResult {
    tauri::async_runtime::spawn_blocking(move || {
        let mut r = core::similar_chain(&title, &artist, &lastfm_key, depth, limit);
        if let Ok(mut conn) = core::open_history() {
            r.history_id =
                core::record_similar(&mut conn, &title, &artist, depth, &r).unwrap_or(0);
        }
        r
    })
    .await
    .unwrap_or_default()
}

#[tauri::command]
pub async fn song_history_list(
    kind: String,
    query: String,
    limit: usize,
) -> Result<Vec<core::HistoryEntry>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let conn = core::open_history()?;
        core::history_list(&conn, &kind, &query, limit)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn song_history_detail(kind: String, id: i64) -> Result<core::HistoryDetail, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let conn = core::open_history()?;
        core::history_detail(&conn, &kind, id)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn song_history_delete(kind: String, id: i64) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let conn = core::open_history()?;
        core::history_delete(&conn, &kind, id)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn song_history_clear() -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let conn = core::open_history()?;
        core::history_clear(&conn)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn song_history_stats() -> Result<core::HistoryStats, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let conn = core::open_history()?;
        core::history_stats(&conn)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn song_probe_file(path: String) -> core::FileProbe {
    tauri::async_runtime::spawn_blocking(move || core::probe_file(&path))
        .await
        .unwrap_or_default()
}

#[tauri::command]
pub async fn song_download_song(
    app: AppHandle,
    state: State<'_, SongDownloads>,
    id: String,
    request: core::DownloadRequest,
) -> Result<core::DownloadResult, String> {
    let cancel = Arc::new(AtomicBool::new(false));
    state.0.lock().unwrap().insert(id.clone(), cancel.clone());
    let history_id = core::open_history()
        .and_then(|conn| core::record_download_start(&conn, &request))
        .unwrap_or(0);
    let app2 = app.clone();
    let id2 = id.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        core::download_song(&request, cancel, move |p| {
            let _ = app2.emit(
                "dl-progress",
                ProgressEvent {
                    id: id2.clone(),
                    percent: p.percent,
                    speed: p.speed,
                    eta: p.eta,
                    status: p.status,
                },
            );
        })
    })
    .await
    .map_err(|e| e.to_string())?;
    state.0.lock().unwrap().remove(&id);
    if history_id > 0 {
        if let Ok(conn) = core::open_history() {
            match &result {
                Ok(r) => {
                    let _ = core::record_download_finish(
                        &conn, history_id, "완료", &r.path, "", &r.log,
                    );
                }
                Err(e) => {
                    let status = if e.contains("취소") { "취소됨" } else { "실패" };
                    let _ = core::record_download_finish(
                        &conn, history_id, status, "", e, &[],
                    );
                }
            }
        }
    }
    result
}

#[tauri::command]
pub fn song_cancel_download(state: State<'_, SongDownloads>, id: String) {
    if let Some(flag) = state.0.lock().unwrap().get(&id) {
        flag.store(true, Ordering::SeqCst);
    }
}

#[tauri::command]
pub fn song_load_settings() -> core::Settings {
    core::load_settings()
}

#[tauri::command]
pub fn song_save_settings(settings: core::Settings) -> Result<(), String> {
    core::save_settings(&settings)
}

#[tauri::command]
pub fn song_open_folder(path: String) -> Result<(), String> {
    std::fs::create_dir_all(&path).map_err(|e| e.to_string())?;
    Command_open(&path)
}

#[allow(non_snake_case)]
fn Command_open(path: &str) -> Result<(), String> {
    std::process::Command::new("xdg-open")
        .arg(path)
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

